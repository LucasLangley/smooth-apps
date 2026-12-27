//! O que há nas pastas. Só leitura: nada aqui cria, muda ou apaga arquivo; isso é com `ops`.
use crate::tr;
use std::cmp::Ordering;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Time::*;
use windows::Win32::UI::Shell::*;

const HIDDEN: u32 = 0x2;
const SYSTEM: u32 = 0x4;
/// O conteúdo está na nuvem: abrir o arquivo faria baixar.
const AWAY: u32 = 0x1000 | 0x40000 | 0x400000;

/// Imagens que o Windows sabe ler; as últimas dependem de extensões da loja dele.
const PHOTOS: [&str; 16] = ["jpg", "jpeg", "jpe", "jfif", "png", "bmp", "dib", "gif", "tif", "tiff", "ico", "webp", "heic", "heif", "avif", "jxl"];

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub name: String,
    /// O nome que o Windows mostra no lugar do verdadeiro: "Screenshots" aparece como "Capturas de Tela".
    pub alias: Option<String>,
    pub path: PathBuf,
    pub dir: bool,
    pub size: u64,
    /// Data de modificação como FILETIME.
    pub time: u64,
    pub cloud: bool,
    /// Está dentro de um .zip.
    pub packed: bool,
}

impl Entry {
    /// O nome para a pessoa ler; `name` é o do disco.
    pub fn shown(&self) -> &str {
        self.alias.as_deref().unwrap_or(&self.name)
    }
    /// Vale pelos dois nomes. `q` já vem de `plain`.
    pub fn has(&self, q: &str) -> bool {
        plain(&self.name).contains(q) || self.alias.as_ref().is_some_and(|a| plain(a).contains(q))
    }
    pub fn ext(&self) -> String {
        if self.dir {
            return String::new();
        }
        self.path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
    }
    /// O visualizador sabe abrir.
    pub fn photo(&self) -> bool {
        PHOTOS.contains(&self.ext().as_str())
    }
    pub fn kind(&self) -> String {
        match (self.dir, self.ext()) {
            (true, _) => tr!("Pasta").into(),
            (_, e) if e.is_empty() => tr!("Arquivo").into(),
            (_, e) => e.to_uppercase(),
        }
    }
}

static ALIASES: std::sync::Mutex<std::collections::BTreeMap<PathBuf, String>> = std::sync::Mutex::new(std::collections::BTreeMap::new());

/// O nome traduzido de uma pasta por onde já se passou. Não toca no disco.
pub fn alias(p: &Path) -> Option<String> {
    ALIASES.lock().ok()?.get(p).cloned()
}
/// Lê o nome traduzido do `desktop.ini`, que o Windows só considera em pastas marcadas.
fn translated(p: &Path, a: u32) -> Option<String> {
    use windows::Win32::System::WindowsProgramming::GetPrivateProfileStringW;
    if a & 0x10 == 0 || a & (0x1 | SYSTEM) == 0 {
        return None;
    }
    let mut b = [0u16; 512];
    let n = unsafe { GetPrivateProfileStringW(w!(".ShellClassInfo"), w!("LocalizedResourceName"), None, Some(&mut b), &HSTRING::from(p.join("desktop.ini").as_os_str())) };
    let from = String::from_utf16_lossy(&b[..n as usize]).to_lowercase();
    // Só textos do próprio Windows: uma pasta vinda de fora não escolhe que arquivo é aberto aqui.
    let own = ["@%systemroot%\\system32\\", "@%windir%\\system32\\"].iter().find_map(|w| from.strip_prefix(w)).or(from.strip_prefix('@'))?;
    if own.contains(['\\', '/', ':', '%']) {
        return None;
    }
    let mut out = [0u16; 260];
    unsafe { SHLoadIndirectString(&HSTRING::from(format!("@%SystemRoot%\\system32\\{own}")), &mut out, None) }.ok()?;
    let s = String::from_utf16_lossy(&out[..out.iter().position(|c| *c == 0)?]);
    if s.is_empty() {
        return None;
    }
    if let Ok(mut m) = ALIASES.lock() {
        m.insert(p.into(), s.clone());
    }
    Some(s)
}

/// As pastas da pessoa que o Windows mostra com outro nome, já com os dois lados: onde estão e como se chamam na tela.
pub fn known() -> &'static [(PathBuf, String)] {
    static ALL: std::sync::OnceLock<Vec<(PathBuf, String)>> = std::sync::OnceLock::new();
    ALL.get_or_init(|| {
        [&FOLDERID_Desktop, &FOLDERID_Documents, &FOLDERID_Downloads, &FOLDERID_Pictures, &FOLDERID_Music, &FOLDERID_Videos, &FOLDERID_Screenshots, &FOLDERID_CameraRoll, &FOLDERID_SavedPictures, &FOLDERID_AppCaptures]
            .into_iter()
            .filter_map(|id| {
                let p = unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None) }.ok()?;
                let path = PathBuf::from(unsafe { p.to_hstring() }.to_os_string());
                unsafe { CoTaskMemFree(Some(p.0 as _)) };
                let e = one(&path)?;
                Some((path, e.alias?))
            })
            .collect()
    })
}
/// O nome na tela de uma pasta com este nome no disco. O caminho só é montado quando há chance de ser uma das conhecidas.
pub fn known_as(name: &str, path: impl FnOnce() -> PathBuf) -> Option<&'static str> {
    if !known().iter().any(|(p, _)| p.file_name().is_some_and(|n| n == name)) {
        return None;
    }
    let path = path();
    known().iter().find(|(p, _)| *p == path).map(|x| x.1.as_str())
}

/// O segundo valor diz se é um link para outro lugar.
fn entry(d: &std::fs::DirEntry) -> Option<(Entry, bool)> {
    let e = make(d.path(), d.metadata().ok()?)?;
    Some((e, d.file_type().is_ok_and(|t| t.is_symlink())))
}
/// Um item só, como apareceria na pasta dele.
pub fn one(p: &Path) -> Option<Entry> {
    make(p.to_path_buf(), std::fs::symlink_metadata(p).ok()?)
}
fn make(path: PathBuf, m: std::fs::Metadata) -> Option<Entry> {
    let a = m.file_attributes();
    if a & (HIDDEN | SYSTEM) != 0 {
        return None;
    }
    // Um atalho de pasta (junção, link) conta como pasta.
    let dir = a & 0x10 != 0;
    let name = path.file_name()?.to_string_lossy().into_owned();
    let alias = translated(&path, a).filter(|s| *s != name);
    Some(Entry { name, alias, path, dir, size: m.file_size(), time: m.last_write_time(), cloud: a & AWAY != 0, packed: false })
}

/// Para um caminho que passa por dentro de um .zip, .7z, .rar ou .tar: o arquivo e o resto do caminho, com "/".
pub fn zipped(p: &Path) -> Option<(PathBuf, String)> {
    // Uma pasta também pode se chamar "algo.zip".
    let z = p.ancestors().filter(|a| smooth_zip::known(a)).find(|a| a.is_file())?;
    let rest: Vec<_> = p.strip_prefix(z).ok()?.components().map(|c| c.as_os_str().to_string_lossy()).collect();
    Some((z.into(), rest.join("/")))
}
fn packed(z: &Path, i: &smooth_zip::Item) -> Entry {
    let path = i.name.split('/').fold(z.to_path_buf(), |p, x| p.join(x));
    Entry { name: i.name.rsplit('/').next().unwrap_or_default().into(), alias: None, path, dir: i.dir, size: i.size, time: i.time, cloud: false, packed: true }
}
fn list_zip(z: &Path, dir: &str) -> std::io::Result<Vec<Entry>> {
    let a = smooth_zip::Archive::open(z)?;
    let (mut out, mut seen) = (vec![], std::collections::HashMap::<String, usize>::new());
    for i in a.under(dir) {
        let rest = i.name[dir.len()..].trim_start_matches('/');
        let Some(name) = rest.split('/').next().filter(|n| !n.is_empty()) else { continue };
        let deep = rest.len() > name.len();
        let at = *seen.entry(name.to_lowercase()).or_insert(out.len());
        if at < out.len() {
            // Muitos não anotam as pastas; a data delas é a do que há de mais novo dentro.
            if deep {
                let e: &mut Entry = &mut out[at];
                e.time = e.time.max(i.time);
            }
            continue;
        }
        let e = packed(z, i);
        out.push(if deep { Entry { name: name.into(), path: e.path.ancestors().nth(rest.matches('/').count()).unwrap_or(z).into(), dir: true, size: 0, ..e } } else { e });
    }
    if out.is_empty() && !dir.is_empty() && a.under(dir).next().is_none() {
        return Err(std::io::ErrorKind::NotFound.into());
    }
    Ok(out)
}

pub fn list(p: &Path) -> std::io::Result<Vec<Entry>> {
    if let Some((z, dir)) = zipped(p) {
        return list_zip(&z, &dir);
    }
    let all = std::fs::read_dir(p)?;
    // Quem veio direto para cá também quer ver os nomes traduzidos do caminho.
    for a in p.ancestors().filter(|_| !p.to_string_lossy().starts_with("\\\\")) {
        if let Ok(m) = std::fs::symlink_metadata(a) {
            translated(a, m.file_attributes());
        }
    }
    Ok(all.flatten().filter_map(|d| entry(&d)).map(|e| e.0).collect())
}

/// Procura pelo nome em todas as subpastas. `found` recebe os achados aos poucos e diz se continua.
pub fn search(root: &Path, query: &str, mut found: impl FnMut(Vec<Entry>) -> bool) {
    let q = plain(query);
    if let Some((z, dir)) = zipped(root) {
        let v = smooth_zip::Archive::open(&z).map(|a| a.under(&dir).filter(|i| i.name != dir).map(|i| packed(&z, i)).filter(|e| plain(&e.name).contains(&q)).collect());
        found(v.unwrap_or_default());
        return;
    }
    let mut todo = std::collections::VecDeque::from([root.to_path_buf()]);
    let mut out = vec![];
    let mut last = std::time::Instant::now();
    while let Some(p) = todo.pop_front() {
        for (e, link) in std::fs::read_dir(&p).into_iter().flatten().flatten().filter_map(|d| entry(&d)) {
            // Não entra em links, que podem dar voltas.
            if e.dir && !link {
                todo.push_back(e.path.clone());
            }
            if e.has(&q) {
                out.push(e);
            }
        }
        if last.elapsed().as_millis() > 120 {
            last = std::time::Instant::now();
            if !found(std::mem::take(&mut out)) {
                return;
            }
        }
    }
    found(out);
}

/// Minúsculas e sem acentos, para a busca achar "Relatório" com "relatorio".
pub fn plain(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' | 'å' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            c => c,
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Name,
    Time,
    Size,
}

/// "foto 2" antes de "foto 10", como o Windows faz.
fn natural(a: &str, b: &str) -> Ordering {
    unsafe { StrCmpLogicalW(&HSTRING::from(a), &HSTRING::from(b)) }.cmp(&0)
}
/// Pastas sempre na frente, e as de programas (`.cache`) depois das outras. `down` inverte a ordem.
pub fn sort(v: &mut [Entry], by: Sort, down: bool) {
    v.sort_by(|a, b| {
        let o = match by {
            Sort::Name => natural(a.shown(), b.shown()),
            Sort::Time => a.time.cmp(&b.time).then_with(|| natural(&b.name, &a.name)),
            Sort::Size => a.size.cmp(&b.size).then_with(|| natural(&b.name, &a.name)),
        };
        let dot = |e: &Entry| e.dir && e.name.starts_with('.');
        b.dir.cmp(&a.dir).then(dot(a).cmp(&dot(b))).then(if down { o.reverse() } else { o })
    });
}

pub fn size(n: u64) -> String {
    const U: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let (mut v, mut i) = (n as f64, 0);
    while v >= 1000.0 && i < 4 {
        v /= 1024.0;
        i += 1;
    }
    let s = if i == 0 || v >= 100.0 { format!("{v:.0}") } else { format!("{v:.1}") };
    format!("{} {}", s.trim_end_matches(".0").replace('.', crate::lang::comma()), U[i])
}

fn local(t: u64) -> Option<SYSTEMTIME> {
    unsafe {
        let f = FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 };
        let (mut u, mut l) = (SYSTEMTIME::default(), SYSTEMTIME::default());
        FileTimeToSystemTime(&f, &mut u).ok()?;
        SystemTimeToTzSpecificLocalTime(None, &u, &mut l).ok()?;
        Some(l)
    }
}
pub fn when(t: u64) -> String {
    const DAY: u64 = 864_000_000_000;
    if t == 0 {
        return String::new();
    }
    let Some(d) = local(t) else { return String::new() };
    let now = unsafe { windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime() };
    let now = (now.dwHighDateTime as u64) << 32 | now.dwLowDateTime as u64;
    let same = |t: u64| local(t).is_some_and(|n| (n.wYear, n.wMonth, n.wDay) == (d.wYear, d.wMonth, d.wDay));
    let at = format!("{:02}:{:02}", d.wHour, d.wMinute);
    if same(now) {
        tr!("Hoje {}", at)
    } else if same(now.saturating_sub(DAY)) {
        tr!("Ontem {}", at)
    } else {
        tr!("{}/{}/{} {}", format_args!("{:02}", d.wDay), format_args!("{:02}", d.wMonth), d.wYear, at)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub name: String,
    pub path: PathBuf,
    pub icon: char,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Drive {
    pub name: String,
    pub path: PathBuf,
    pub icon: char,
    /// Livre e total, quando o disco responde.
    pub room: Option<(u64, u64)>,
}

pub fn places() -> Vec<Place> {
    let one = |name: &str, id: &GUID, icon: char| {
        let p = unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None) }.ok()?;
        let path = PathBuf::from(unsafe { p.to_hstring() }.to_os_string());
        unsafe { CoTaskMemFree(Some(p.0 as _)) };
        path.is_dir().then(|| Place { name: name.into(), path, icon })
    };
    [
        one(tr!("Início"), &FOLDERID_Profile, '\u{E80F}'),
        one(tr!("Área de Trabalho"), &FOLDERID_Desktop, '\u{E7F4}'),
        one(tr!("Downloads"), &FOLDERID_Downloads, '\u{E896}'),
        one(tr!("Documentos"), &FOLDERID_Documents, '\u{E8A5}'),
        one(tr!("Imagens"), &FOLDERID_Pictures, '\u{E8B9}'),
        one(tr!("Músicas"), &FOLDERID_Music, '\u{E8D6}'),
        one(tr!("Vídeos"), &FOLDERID_Videos, '\u{E8B2}'),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// Pode demorar com discos de rede ou parados; chamar fora da thread da janela.
pub fn drives() -> Vec<Drive> {
    let all = unsafe { GetLogicalDrives() };
    let mut out = vec![];
    for i in (0..26).filter(|i| all >> i & 1 == 1) {
        let letter = (b'A' + i as u8) as char;
        let root = format!("{letter}:\\");
        let h = HSTRING::from(&root);
        let kind = unsafe { GetDriveTypeW(&h) };
        let (icon, plain) = match kind {
            2 => ('\u{E88E}', tr!("Removível")),
            4 => ('\u{E968}', tr!("Rede")),
            5 => ('\u{E958}', tr!("Disco óptico")),
            _ => ('\u{EDA2}', tr!("Disco local")),
        };
        let mut label = [0u16; 64];
        let named = unsafe { GetVolumeInformationW(&h, Some(&mut label), None, None, None, None) }.is_ok();
        // Um leitor vazio não é lugar nenhum.
        if !named && kind != 4 && kind != 3 {
            continue;
        }
        let n = label.iter().position(|c| *c == 0).unwrap_or(0);
        let name = if n > 0 { String::from_utf16_lossy(&label[..n]) } else { plain.into() };
        let (mut free, mut total) = (0, 0);
        let ok = unsafe { GetDiskFreeSpaceExW(&h, Some(&mut free), Some(&mut total), None) }.is_ok() && total > 0;
        out.push(Drive { name: format!("{name} ({letter}:)"), path: root.into(), icon, room: ok.then_some((free, total)) });
    }
    out
}

/// Para onde aponta um atalho `.lnk`, se for uma pasta.
pub fn shortcut(p: &Path) -> Option<PathBuf> {
    target(p).filter(|t| t.is_dir())
}
/// Para onde aponta um atalho `.lnk`.
pub fn target(p: &Path) -> Option<PathBuf> {
    unsafe {
        let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        l.cast::<IPersistFile>().ok()?.Load(&HSTRING::from(p.as_os_str()), STGM_READ).ok()?;
        let mut buf = [0u16; 1024];
        l.GetPath(&mut buf, std::ptr::null_mut(), 0).ok()?;
        let n = buf.iter().position(|c| *c == 0)?;
        (n > 0).then(|| PathBuf::from(String::from_utf16_lossy(&buf[..n])))
    }
}

/// Abre com o programa que o Windows usa para esse tipo, ou com o nosso no lugar do da Microsoft. Devolve se deu certo.
pub fn open(p: &Path) -> bool {
    if crate::stand::open(p) {
        return true;
    }
    let wide: Vec<u16> = p.as_os_str().encode_wide().chain([0]).collect();
    // Um endereço, como `windowsdefender://network`, não tem pasta.
    let home = if p.is_absolute() { p.parent().unwrap_or(p) } else { Path::new("") };
    let dir: Vec<u16> = home.as_os_str().encode_wide().chain([0]).collect();
    let r = unsafe { ShellExecuteW(None, PCWSTR::null(), PCWSTR(wide.as_ptr()), None, PCWSTR(dir.as_ptr()), windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL) };
    r.0 as usize > 32
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn um_zip_e_como_uma_pasta() {
        let d = std::env::temp_dir().join(format!("smooth-files-zip-{}", std::process::id()));
        std::fs::create_dir_all(d.join("Fotos/praia")).unwrap();
        std::fs::write(d.join("Fotos/praia/mar.txt"), "azul").unwrap();
        std::fs::write(d.join("Fotos/leia.txt"), "oi").unwrap();
        let z = d.join("x.ZIP");
        smooth_zip::pack(&[d.join("Fotos")], &z, &mut |_, _| true).unwrap();
        let names = |p: &Path| {
            let mut v: Vec<_> = list(p).unwrap().into_iter().map(|e| (e.name, e.dir, e.path)).collect();
            v.sort();
            v
        };
        let f = z.join("Fotos");
        assert_eq!(names(&z), [("Fotos".into(), true, f.clone())]);
        assert_eq!(names(&f), [("leia.txt".into(), false, f.join("leia.txt")), ("praia".into(), true, f.join("praia"))]);
        assert_eq!(zipped(&f.join("praia")), Some((z.clone(), "Fotos/praia".into())));
        assert!(list(&z.join("nada")).is_err() && zipped(&d).is_none());
        let mut hit = vec![];
        search(&z, "MAR", |v| {
            hit.extend(v);
            true
        });
        assert!(hit.len() == 1 && hit[0].path == f.join("praia").join("mar.txt") && hit[0].size == 4);
        std::fs::remove_dir_all(&d).unwrap();
    }
    fn e(name: &str, dir: bool, size: u64) -> Entry {
        Entry { name: name.into(), alias: None, path: name.into(), dir, size, time: size, cloud: false, packed: false }
    }
    #[test]
    fn pastas_primeiro_e_numeros_em_ordem() {
        let mut v = vec![e("foto 10.jpg", false, 1), e("foto 2.jpg", false, 5), e("zebra", true, 0)];
        sort(&mut v, Sort::Name, false);
        assert_eq!(v.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), ["zebra", "foto 2.jpg", "foto 10.jpg"]);
        sort(&mut v, Sort::Size, true);
        assert_eq!(v.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), ["zebra", "foto 2.jpg", "foto 10.jpg"]);
        sort(&mut v, Sort::Size, false);
        assert_eq!(v[1].name, "foto 10.jpg");
    }
    #[test]
    fn busca_sem_acento() {
        assert_eq!(plain("Relatório AÇÃO"), "relatorio acao");
        assert!(plain("Área de Trabalho").contains(&plain("area")));
    }
    #[test]
    fn nomes_traduzidos_pelo_windows() {
        let d = std::env::temp_dir().join(format!("smooth-files-nome-{}", std::process::id()));
        let make = |n: &str, text: &str| {
            let p = d.join(n);
            std::fs::create_dir_all(&p).unwrap();
            std::fs::write(p.join("desktop.ini"), format!("[.ShellClassInfo]\r\nLocalizedResourceName={text}\r\n")).unwrap();
            unsafe { SetFileAttributesW(&HSTRING::from(p.as_os_str()), FILE_ATTRIBUTE_READONLY).unwrap() };
        };
        make("Screenshots", "@%SystemRoot%\\system32\\windows.storage.dll,-21823");
        make("Fora", "@\\\\servidor\\x\\y.dll,-1");
        make("Falso", "Outra coisa");
        let v = list(&d).unwrap();
        let of = |n: &str| v.iter().find(|e| e.name == n).unwrap();
        let s = of("Screenshots");
        // O nome vem na língua do Windows.
        let pt = unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() } == 0x416;
        if pt {
            assert_eq!(s.shown(), "Capturas de Tela");
            assert!(s.has("capturas de tela") && s.has("screens") && alias(&s.path).is_some());
        }
        assert_eq!((of("Fora").shown(), of("Falso").shown()), ("Fora", "Falso"));
        std::fs::remove_dir_all(&d).unwrap();
    }
    #[test]
    fn tamanhos() {
        assert_eq!(size(0), "0 B");
        assert_eq!(size(1536), "1,5 KB");
        assert_eq!(size(5 << 30), "5 GB");
    }
    #[test]
    fn acha_nas_subpastas_e_nao_muda_nada() {
        let d = std::env::temp_dir().join(format!("smooth-files-{}", std::process::id()));
        std::fs::create_dir_all(d.join("a/b")).unwrap();
        std::fs::write(d.join("a/b/Relatório final.txt"), "x").unwrap();
        let mut n = vec![];
        search(&d, "relatorio", |v| {
            n.extend(v);
            true
        });
        assert_eq!(n.len(), 1);
        assert_eq!(list(&d).unwrap().len(), 1);
        std::fs::remove_dir_all(&d).unwrap();
    }
}
