//! O que sobra no disco, quanto ocupa e como sai. Só entra aqui o que o Windows ou os programas refazem
//! sozinhos ou não usam mais; nada da pessoa.
use smooth_base::tr;
use std::fs::{File, OpenOptions};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, SystemTime};
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ, FILE_SHARE_WRITE};
use windows::Win32::UI::Shell::*;

/// Uma pasta de onde se tira o que tem o nome certo e está parado há `days` dias. A pasta em si fica.
#[derive(Clone, Debug)]
pub struct Root {
    pub dir: PathBuf,
    pub days: u64,
    /// Começos e fins de nome aceitos no primeiro nível; vazio aceita tudo.
    pub names: &'static [(&'static str, &'static str)],
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum How {
    Files,
    Bin,
    /// O próprio Windows arruma, com o DISM.
    Parts,
}
#[derive(Clone, Debug)]
pub struct Kind {
    pub key: &'static str,
    pub icon: char,
    pub name: &'static str,
    pub about: &'static str,
    /// É do Windows: só como administrador.
    pub boss: bool,
    /// Já vem marcado.
    pub on: bool,
    pub how: How,
    pub roots: Vec<Root>,
}
/// Itens e tamanho.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Sum {
    pub size: u64,
    pub count: u64,
    /// O que estava em uso ou não deixou apagar.
    pub kept: u64,
}

pub fn kinds() -> Vec<Kind> {
    let env = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from).filter(|p| p.is_absolute() && p.components().count() > 1);
    let at = |base: &Option<PathBuf>, more: &str, days, names| base.as_ref().map(|b| Root { dir: if more.is_empty() { b.clone() } else { b.join(more) }, days, names });
    let (local, win, data, temp) = (env("LOCALAPPDATA"), env("SystemRoot"), env("ProgramData"), env("TEMP"));
    // Uma pasta de temporários apontada para um lugar estranho não é tocada.
    let temp = temp.filter(|t| t.file_name().is_some_and(|n| ["temp", "tmp"].contains(&&*n.to_string_lossy().to_lowercase())) || local.as_ref().is_some_and(|l| t.starts_with(l.join("Temp"))));
    let all: &[(&str, &str)] = &[];
    let kind = |key, icon, name, about, boss, on, how, roots: Vec<Option<Root>>| Kind { key, icon, name, about, boss, on, how, roots: roots.into_iter().flatten().collect() };
    vec![
        kind("temp", '\u{E823}', tr!("Temporários dos programas"), tr!("Parados há mais de 7 dias"), false, true, How::Files, vec![at(&temp, "", 7, all)]),
        kind("erros", '\u{E783}', tr!("Relatórios de erro"), tr!("De programas que travaram ou fecharam sozinhos"), false, true, How::Files, vec![at(&local, r"Microsoft\Windows\WER\ReportArchive", 0, all), at(&local, r"Microsoft\Windows\WER\ReportQueue", 0, all), at(&local, "CrashDumps", 0, all)]),
        kind("internet", '\u{E774}', tr!("Arquivos de internet do Windows"), tr!("Guardados por programas que mostram páginas; os navegadores não entram"), false, true, How::Files, vec![at(&local, r"Microsoft\Windows\INetCache\IE", 1, all)]),
        kind("placa", '\u{E950}', tr!("Efeitos da placa de vídeo"), tr!("Os jogos refazem; a primeira abertura fica mais lenta"), false, false, How::Files, vec![at(&local, "D3DSCache", 1, all), at(&local, r"NVIDIA\DXCache", 1, all), at(&local, r"NVIDIA\GLCache", 1, all), at(&local, r"AMD\DxCache", 1, all), at(&local, r"AMD\DxcCache", 1, all)]),
        kind("miniaturas", '\u{E8B9}', tr!("Miniaturas"), tr!("O Windows refaz ao abrir as pastas"), false, false, How::Files, vec![at(&local, r"Microsoft\Windows\Explorer", 0, &[("thumbcache_", ".db"), ("iconcache_", ".db")])]),
        kind("lixeira", '\u{E74D}', tr!("Lixeira"), tr!("O que você já jogou fora, de todos os discos"), false, false, How::Bin, vec![]),
        kind("windows", '\u{E823}', tr!("Temporários do Windows"), tr!("Parados há mais de 7 dias"), true, true, How::Files, vec![at(&win, "Temp", 7, all)]),
        kind("atualizacoes", '\u{E777}', tr!("Atualizações já baixadas"), tr!("Baixadas há mais de 10 dias; o Windows baixa de novo se precisar"), true, true, How::Files, vec![at(&win, r"SoftwareDistribution\Download", 10, all)]),
        kind("entrega", '\u{E896}', tr!("Atualizações guardadas para outros computadores"), tr!("A Otimização de Entrega reparte pela rede"), true, true, How::Files, vec![at(&win, r"ServiceProfiles\NetworkService\AppData\Local\Microsoft\Windows\DeliveryOptimization\Cache", 1, all)]),
        kind("erros-windows", '\u{E783}', tr!("Relatórios de erro do Windows"), tr!("Servem só para investigar um travamento"), true, true, How::Files, vec![at(&data, r"Microsoft\Windows\WER\ReportArchive", 0, all), at(&data, r"Microsoft\Windows\WER\ReportQueue", 0, all)]),
        kind("memoria", '\u{E7BA}', tr!("Retratos da memória"), tr!("Feitos nas telas azuis; guarde se for pedir ajuda"), true, false, How::Files, vec![at(&win, "Minidump", 0, all), at(&win, "LiveKernelReports", 0, all), at(&win, "", 0, &[("memory", ".dmp")])]),
        kind("registros", '\u{E7C3}', tr!("Registros antigos do Windows"), tr!("De instalações feitas há mais de 10 dias"), true, false, How::Files, vec![at(&win, r"Logs\CBS", 10, &[("cbspersist_", ""), ("", ".cab")]), at(&win, r"Logs\DISM", 10, all)]),
        kind("pecas", '\u{EA86}', tr!("Peças que as atualizações trocaram"), tr!("O próprio Windows arruma. Demora alguns minutos e não dá para medir antes"), true, false, How::Parts, vec![]),
    ]
}

fn fits(name: &str, names: &[(&str, &str)]) -> bool {
    let n = name.to_lowercase();
    names.is_empty() || names.iter().any(|(a, b)| n.starts_with(a) && n.ends_with(b))
}
/// Segura a pasta aberta enquanto se mexe dentro: assim ninguém a troca por um atalho para outro lugar
/// no meio do caminho. `None` se ela já é um atalho.
fn hold(p: &Path) -> Option<File> {
    let f = OpenOptions::new().access_mode(0x0001 | 0x0080).share_mode((FILE_SHARE_READ | FILE_SHARE_WRITE).0).custom_flags((FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).0).open(p).ok()?;
    let a = f.metadata().ok()?.file_attributes();
    (a & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0 && a & FILE_ATTRIBUTE_DIRECTORY.0 != 0).then_some(f)
}
/// Soma o que pode sair de `dir`; com `cut`, também apaga. Atalhos para outras pastas nunca são seguidos.
fn walk(dir: &Path, before: SystemTime, names: &[(&str, &str)], cut: bool, s: &mut Sum, live: &AtomicU64, stop: &AtomicBool) {
    let Some(_held) = hold(dir) else { return };
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        let Ok(m) = e.metadata() else { continue };
        if m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 || !fits(&e.file_name().to_string_lossy(), names) {
            continue;
        }
        // Copiar um arquivo guarda a data antiga dele: vale também quando ele chegou aqui.
        let old = [m.modified(), m.created()].into_iter().all(|t| t.is_ok_and(|t| t <= before));
        let p = e.path();
        if m.is_dir() {
            // Com nomes escolhidos, só os arquivos do primeiro nível.
            if names.is_empty() {
                walk(&p, before, &[], cut, s, live, stop);
                if cut && old {
                    // Só sai se ficou vazia.
                    let _ = std::fs::remove_dir(&p);
                }
            }
        } else if old {
            if cut && std::fs::remove_file(&p).is_err() {
                s.kept += 1;
                continue;
            }
            s.size += m.len();
            s.count += 1;
            live.fetch_add(m.len(), Ordering::Relaxed);
        }
    }
}
pub fn files(k: &Kind, cut: bool, live: &AtomicU64, stop: &AtomicBool) -> Sum {
    let mut s = Sum::default();
    for r in &k.roots {
        let before = SystemTime::now() - Duration::from_secs(r.days * 86400);
        walk(&r.dir, before, r.names, cut, &mut s, live, stop);
    }
    s
}
pub fn bin() -> Sum {
    let mut q = SHQUERYRBINFO { cbSize: size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
    if unsafe { SHQueryRecycleBinW(PCWSTR::null(), &mut q) }.is_err() {
        return Sum::default();
    }
    Sum { size: q.i64Size.max(0) as u64, count: q.i64NumItems.max(0) as u64, kept: 0 }
}
pub fn measure(k: &Kind, live: &AtomicU64, stop: &AtomicBool) -> Sum {
    match k.how {
        How::Files => files(k, false, live, stop),
        How::Bin => bin(),
        How::Parts => Sum::default(),
    }
}
/// Apaga de vez e conta o que saiu.
pub fn clean(k: &Kind, h: isize, live: &AtomicU64, stop: &AtomicBool) -> Sum {
    match k.how {
        How::Files => files(k, true, live, stop),
        How::Bin => {
            let was = bin();
            // A pessoa já respondeu à pergunta deste programa.
            let _ = unsafe { SHEmptyRecycleBinW(Some(HWND(h as _)), PCWSTR::null(), SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND) };
            let now = bin();
            let s = Sum { size: was.size.saturating_sub(now.size), count: was.count.saturating_sub(now.count), kept: now.count };
            live.fetch_add(s.size, Ordering::Relaxed);
            s
        }
        How::Parts => {
            use std::os::windows::process::CommandExt;
            let Some(win) = std::env::var_os("SystemRoot") else { return Sum::default() };
            let ok = std::process::Command::new(Path::new(&win).join(r"System32\Dism.exe")).args(["/Online", "/Cleanup-Image", "/StartComponentCleanup", "/Quiet", "/NoRestart"]).creation_flags(0x0800_0000).status();
            Sum { kept: !ok.is_ok_and(|s| matches!(s.code(), Some(0 | 3010))) as u64, ..Default::default() }
        }
    }
}
/// Livre e total de um disco.
pub fn room(p: &Path) -> Option<(u64, u64)> {
    let (mut free, mut all) = (0, 0);
    unsafe { GetDiskFreeSpaceExW(&HSTRING::from(p), Some(&mut free), Some(&mut all), None) }.ok().map(|_| (free, all))
}
/// O Windows de antes da última instalação ainda está guardado. Ele mesmo é que o tira.
pub fn old_windows() -> bool {
    std::env::var_os("SystemDrive").is_some_and(|d| Path::new(&format!("{}\\Windows.old", d.to_string_lossy())).is_dir())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn place(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("smooth-clean-{n}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    /// Um arquivo de `days` dias atrás, na escrita e na chegada.
    fn put(d: &Path, name: &str, n: usize, days: u64) -> PathBuf {
        use std::os::windows::fs::FileTimesExt;
        let p = d.join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, vec![1; n]).unwrap();
        let t = SystemTime::now() - Duration::from_secs(days * 86400 + 60);
        File::options().write(true).open(&p).unwrap().set_times(std::fs::FileTimes::new().set_modified(t).set_created(t)).unwrap();
        p
    }
    fn kind(dir: &Path, days: u64, names: &'static [(&'static str, &'static str)]) -> Kind {
        Kind { key: "x", icon: ' ', name: "", about: "", boss: false, on: true, how: How::Files, roots: vec![Root { dir: dir.into(), days, names }] }
    }
    fn go(k: &Kind, cut: bool) -> Sum {
        files(k, cut, &AtomicU64::new(0), &AtomicBool::new(false))
    }
    #[test]
    fn so_o_que_esta_parado() {
        let d = place("velhos");
        let (a, b, c) = (put(&d, "velho.tmp", 1000, 9), put(&d, "novo.tmp", 500, 1), put(&d, "sub/fundo/velho.log", 200, 30));
        let k = kind(&d, 7, &[]);
        // Medir não apaga nada, e diz o mesmo que limpar vai dizer.
        let m = go(&k, false);
        assert_eq!(m, Sum { size: 1200, count: 2, kept: 0 });
        assert!(a.exists() && c.exists());
        assert_eq!(go(&k, true), m);
        assert!(!a.exists() && b.exists() && !c.exists() && d.exists());
        // As pastas são de agora: ficam.
        assert!(d.join("sub").exists());
        // Escrito há muito tempo, mas copiado para cá hoje: fica.
        let t = put(&d, "copiado.tmp", 10, 0);
        File::options().write(true).open(&t).unwrap().set_modified(SystemTime::now() - Duration::from_secs(90 * 86400)).unwrap();
        assert_eq!(go(&k, true).count, 0);
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn em_uso_fica() {
        let d = place("uso");
        let p = put(&d, "aberto.tmp", 300, 9);
        put(&d, "livre.tmp", 100, 9);
        let f = OpenOptions::new().read(true).share_mode(FILE_SHARE_READ.0).open(&p).unwrap();
        assert_eq!(go(&kind(&d, 7, &[]), true), Sum { size: 100, count: 1, kept: 1 });
        assert!(p.exists());
        drop(f);
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn nunca_segue_atalhos() {
        let (d, fora) = (place("atalho"), place("fora"));
        let bom = put(&fora, "importante.txt", 50, 90);
        // Uma junção dentro da pasta, e a própria pasta sendo uma junção.
        let link = |at: &Path, to: &Path| {
            let ok = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(at).arg(to).output().unwrap();
            assert!(ok.status.success());
        };
        link(&d.join("ponte"), &fora);
        let raiz = d.join("raiz");
        link(&raiz, &fora);
        assert_eq!(go(&kind(&d, 0, &[]), true), Sum::default());
        assert_eq!(go(&kind(&raiz, 0, &[]), true), Sum::default());
        assert!(bom.exists() && d.join("ponte").exists());
        std::fs::remove_dir(d.join("ponte")).unwrap();
        std::fs::remove_dir(&raiz).unwrap();
        std::fs::remove_dir_all(d).unwrap();
        std::fs::remove_dir_all(fora).unwrap();
    }
    #[test]
    fn so_os_nomes_pedidos() {
        let d = place("nomes");
        let (a, b, c) = (put(&d, "ThumbCache_256.db", 10, 1), put(&d, "outra.db", 10, 1), put(&d, "sub/thumbcache_1.db", 10, 1));
        assert_eq!(go(&kind(&d, 0, &[("thumbcache_", ".db")]), true).count, 1);
        assert!(!a.exists() && b.exists() && c.exists());
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn segura_a_pasta() {
        // Enquanto se limpa, a pasta não pode ser trocada por outra coisa.
        let d = place("segura");
        let s = d.join("a");
        std::fs::create_dir(&s).unwrap();
        let h = hold(&s).unwrap();
        assert!(std::fs::rename(&s, d.join("b")).is_err());
        drop(h);
        assert!(std::fs::rename(&s, d.join("b")).is_ok());
        std::fs::remove_dir_all(d).unwrap();
    }
    /// Nenhum lugar desta lista pode ser a raiz de um disco, a pasta da pessoa ou a do Windows inteira.
    #[test]
    fn lugares_estreitos() {
        let home = PathBuf::from(std::env::var_os("USERPROFILE").unwrap());
        let win = PathBuf::from(std::env::var_os("SystemRoot").unwrap());
        for k in kinds() {
            for r in &k.roots {
                assert!(r.dir.is_absolute() && r.dir.components().count() > 2, "{r:?}");
                assert!(!home.starts_with(&r.dir), "{r:?}");
                // A pasta do Windows em si só com nomes escolhidos.
                assert!(!win.starts_with(&r.dir) || !r.names.is_empty(), "{r:?}");
            }
            assert_eq!(k.roots.is_empty(), k.how != How::Files);
        }
    }
    /// Só mede, sem mostrar nomes.
    #[test]
    #[ignore]
    fn este_computador() {
        for k in kinds() {
            println!("{} {:?}", k.key, measure(&k, &AtomicU64::new(0), &AtomicBool::new(false)));
        }
    }
}
