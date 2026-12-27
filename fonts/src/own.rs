//! Instalar e tirar, só para esta pessoa: a pasta de fontes dela e a parte dela no Registro.
//! Na versão de teste nada disto acontece de verdade.
use crate::kin;
use crate::sfnt::{self, Bad};
use smooth_base::{ops, shell};
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{AddFontResourceW, RemoveFontResourceW};
use windows::Win32::System::Registry::*;
use windows::Win32::UI::WindowsAndMessaging::{SendNotifyMessageW, HWND_BROADCAST, WM_FONTCHANGE};

const KEY: PCWSTR = w!("Software\\Microsoft\\Windows NT\\CurrentVersion\\Fonts");
/// Nenhuma fonte de verdade chega perto disto.
const MOST: u64 = 300 << 20;

/// Uma fonte registrada: o nome do valor e o arquivo.
#[derive(Clone, Debug, PartialEq)]
pub struct Owned {
    pub value: String,
    pub file: PathBuf,
}
/// O que instalar este arquivo quer dizer.
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    New,
    /// É a mesma que já está instalada.
    Have,
    /// Já há outra com este nome, que é da pessoa: a nova toma o lugar dela.
    Swap(Owned),
    /// Já vem no Windows, ou alguém a instalou para todos.
    All,
}
/// Um arquivo aberto só para ver.
#[derive(Clone, Debug)]
pub struct Loose {
    pub file: PathBuf,
    pub value: String,
    pub kind: Kind,
}

/// O que há no Registro: nome do valor e o arquivo, que pode vir sem a pasta.
fn values(root: HKEY) -> Vec<Owned> {
    let (mut v, mut k) = (vec![], HKEY::default());
    unsafe {
        if RegOpenKeyExW(root, KEY, None, KEY_READ, &mut k).is_err() {
            return v;
        }
        for i in 0.. {
            let (mut b, mut d) = (vec![0u16; 16384], vec![0u16; 4096]);
            let (mut n, mut m) = (b.len() as u32, d.len() as u32 * 2);
            match RegEnumValueW(k, i, Some(PWSTR(b.as_mut_ptr())), &mut n, None, None, Some(d.as_mut_ptr() as _), Some(&mut m)) {
                ERROR_SUCCESS => {
                    let d = &d[..m as usize / 2];
                    let d = &d[..d.iter().position(|c| *c == 0).unwrap_or(d.len())];
                    let base = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_default().join("Fonts");
                    v.push(Owned { value: String::from_utf16_lossy(&b[..n as usize]), file: base.join(HSTRING::from_wide(d).to_os_string()) });
                }
                ERROR_MORE_DATA => {}
                _ => break,
            }
        }
        let _ = RegCloseKey(k);
    }
    v
}
/// As que esta pessoa instalou.
pub fn mine() -> Vec<Owned> {
    if ops::pretend() { vec![] } else { values(HKEY_CURRENT_USER) }
}
pub fn everyone() -> Vec<Owned> {
    values(HKEY_LOCAL_MACHINE)
}
fn named<'a>(all: &'a [Owned], value: &str) -> Option<&'a Owned> {
    all.iter().find(|o| o.value.to_lowercase() == value.to_lowercase())
}
/// `same`: se os dois arquivos têm o mesmo conteúdo.
pub fn plan(value: &str, file: &Path, mine: &[Owned], everyone: &[Owned], same: impl Fn(&Path, &Path) -> bool) -> Kind {
    match named(mine, value) {
        Some(o) if same(&o.file, file) => Kind::Have,
        Some(o) => Kind::Swap(o.clone()),
        None if named(everyone, value).is_some() => Kind::All,
        None => Kind::New,
    }
}
fn same(a: &Path, b: &Path) -> bool {
    let long = |p: &Path| std::fs::metadata(p).map(|m| m.len()).ok();
    a == b || long(a).is_some() && long(a) == long(b) && std::fs::read(a).ok() == std::fs::read(b).ok()
}
pub fn open(file: &Path, mine: &[Owned], everyone: &[Owned]) -> std::result::Result<Loose, Bad> {
    if std::fs::metadata(file).map_err(|_| Bad::Broken)?.len() > MOST {
        return Err(Bad::Other);
    }
    let faces = sfnt::read(&std::fs::read(file).map_err(|_| Bad::Broken)?)?;
    if !kin::valid(file) {
        return Err(Bad::Broken);
    }
    let value = sfnt::value(&faces);
    let kind = plan(&value, file, mine, everyone, same);
    Ok(Loose { file: file.into(), value, kind })
}

fn folder() -> Option<PathBuf> {
    shell::folder(r"Microsoft\Windows\Fonts")
}
fn register(o: &Owned) -> bool {
    let d: Vec<u16> = o.file.to_string_lossy().encode_utf16().chain([0]).collect();
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, KEY, &HSTRING::from(&o.value), REG_SZ.0, Some(d.as_ptr() as _), d.len() as u32 * 2) == ERROR_SUCCESS }
}
fn load(p: &Path, on: bool) -> bool {
    let p = HSTRING::from(p.as_os_str());
    unsafe { if on { AddFontResourceW(&p) > 0 } else { RemoveFontResourceW(&p).as_bool() } }
}
/// Avisa os programas abertos, sem esperar por eles.
pub fn tell() {
    if !ops::pretend() {
        let _ = unsafe { SendNotifyMessageW(HWND_BROADCAST, WM_FONTCHANGE, WPARAM(0), LPARAM(0)) };
    }
}
/// Copia, registra e já deixa pronta para usar. Se algo falhar no meio, desfaz.
pub fn install(l: &Loose) -> Option<Owned> {
    if ops::pretend() {
        return Some(Owned { value: l.value.clone(), file: l.file.clone() });
    }
    let bytes = std::fs::read(&l.file).ok()?;
    // O arquivo pode ter mudado desde que foi aberto.
    if sfnt::value(&sfnt::read(&bytes).ok()?) != l.value {
        return None;
    }
    let o = Owned { value: l.value.clone(), file: put(&folder()?, &l.file, &bytes)? };
    if !register(&o) {
        let _ = std::fs::remove_file(&o.file);
        return None;
    }
    load(&o.file, true);
    if let Kind::Swap(old) = &l.kind {
        discard(&old.file);
    }
    Some(o)
}
/// Escreve na pasta, sem nunca passar por cima de outra.
fn put(dir: &Path, from: &Path, bytes: &[u8]) -> Option<PathBuf> {
    std::fs::create_dir_all(dir).ok()?;
    let ext = from.extension().map(|e| format!(".{}", e.to_string_lossy().to_lowercase())).unwrap_or_default();
    let to = ops::free(dir, &from.file_stem()?.to_string_lossy(), &ext);
    if std::fs::write(&to, bytes).is_err() {
        let _ = std::fs::remove_file(&to);
        return None;
    }
    Some(to)
}
/// Tira do Registro e manda o arquivo para a Lixeira. `Some(false)`: saiu, mas o arquivo ainda está
/// em uso; `None`: não deu.
pub fn remove(o: &Owned) -> Option<bool> {
    if ops::pretend() {
        return Some(true);
    }
    let r = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, KEY, &HSTRING::from(&o.value)) };
    (r == ERROR_SUCCESS).then(|| discard(&o.file))
}
fn left() -> Option<PathBuf> {
    Some(shell::folder("Smooth Fonts")?.join("restos.txt"))
}
/// Para a Lixeira. Se algum programa ainda usa a fonte, o arquivo fica anotado para a próxima vez.
/// Só mexe no que está na pasta de fontes da pessoa: um arquivo registrado de outro lugar é dela.
fn discard(p: &Path) -> bool {
    load(p, false);
    if !inside(p) || recycle(p) {
        return true;
    }
    if let Some(f) = left() {
        let old = std::fs::read_to_string(&f).unwrap_or_default();
        let _ = f.parent().map(std::fs::create_dir_all);
        let _ = std::fs::write(f, format!("{old}{}\n", p.display()));
    }
    false
}
/// Está na pasta de fontes da pessoa.
pub fn inside(p: &Path) -> bool {
    if ops::pretend() {
        return true;
    }
    let low = |p: &Path| p.to_string_lossy().to_lowercase();
    folder().is_some_and(|f| p.parent().is_some_and(|d| low(d) == low(&f)))
}
fn recycle(p: &Path) -> bool {
    !ops::exists(p) || matches!(ops::run(&ops::Op::Recycle(vec![p.into()]), 0, true), Ok(true)) && !ops::exists(p)
}
/// Os que ficaram da última vez, se ninguém os instalou de novo.
pub fn sweep(mine: &[Owned]) {
    let Some(f) = left().filter(|_| !ops::pretend()) else { return };
    let Ok(s) = std::fs::read_to_string(&f) else { return };
    let low = |p: &Path| p.to_string_lossy().to_lowercase();
    let rest: String = s.lines().map(Path::new).filter(|p| inside(p) && !mine.iter().any(|o| low(&o.file) == low(p)) && !recycle(p)).map(|p| format!("{}\n", p.display())).collect();
    let _ = if rest.is_empty() { std::fs::remove_file(f) } else { std::fs::write(f, rest) };
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn o_que_instalar_quer_dizer() {
        let o = |v: &str, f: &str| Owned { value: v.into(), file: f.into() };
        let (mine, all) = ([o("Praia (TrueType)", "a.ttf")], [o("Arial (TrueType)", "arial.ttf")]);
        let k = |v: &str, eq: bool| plan(v, Path::new("nova.ttf"), &mine, &all, |_, _| eq);
        assert_eq!(k("Serra (TrueType)", true), Kind::New);
        assert_eq!(k("PRAIA (TrueType)", true), Kind::Have);
        assert_eq!(k("Praia (TrueType)", false), Kind::Swap(mine[0].clone()));
        assert_eq!(k("Arial (TrueType)", true), Kind::All);
    }
    #[test]
    fn abre_e_recusa() {
        let all = [Owned { value: "Arial (TrueType)".into(), file: r"C:\Windows\Fonts\arial.ttf".into() }];
        let l = open(Path::new(r"C:\Windows\Fonts\arial.ttf"), &[], &all).unwrap();
        assert_eq!((l.value.as_str(), &l.kind), ("Arial (TrueType)", &Kind::All));
        let d = std::env::temp_dir().join(format!("smooth-fonts-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("falsa.ttf");
        std::fs::write(&f, "isto é um texto").unwrap();
        assert_eq!(open(&f, &[], &[]).unwrap_err(), Bad::Other);
        assert_eq!(open(&d.join("sumiu.ttf"), &[], &[]).unwrap_err(), Bad::Broken);
        // Duas com o mesmo nome de arquivo ficam lado a lado.
        let (a, b) = (put(&d.join("x"), &f, b"1").unwrap(), put(&d.join("x"), &f, b"2").unwrap());
        assert_eq!((a.file_name().unwrap(), b.file_name().unwrap()), ("falsa.ttf".as_ref(), "falsa (2).ttf".as_ref()));
        assert_eq!(std::fs::read(a).unwrap(), b"1");
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn nos_testes_nada_muda() {
        let l = Loose { file: r"C:\nao existe\x.ttf".into(), value: "X (TrueType)".into(), kind: Kind::New };
        assert_eq!(install(&l).unwrap().file, l.file);
        assert!(mine().is_empty() && remove(&install(&l).unwrap()) == Some(true));
    }
}
