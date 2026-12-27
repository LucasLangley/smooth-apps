//! A cópia de verdade, em pastas temporárias. `Plug` tira o disco da tomada em cada passo possível.
use crate::names::{key, long, stamp, DAY};
use crate::round::*;
use crate::shelf::{self, Clash, Shelf, Take};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};

const T0: i64 = 20_000 * DAY + 12 * 3600;
const ID: &str = "teste";

struct Plug {
    /// Quantos passos ainda dão certo; depois, nenhum.
    left: AtomicI64,
    /// Só um falha, e os outros seguem.
    once: bool,
    room: Option<Room>,
}
impl Plug {
    fn after(n: i64) -> Plug {
        Plug { left: AtomicI64::new(n), once: false, room: None }
    }
}
impl World for Plug {
    fn step(&self) -> io::Result<()> {
        let n = self.left.fetch_sub(1, Ordering::Relaxed);
        if n == 0 || n < 0 && !self.once { Err(io::Error::from_raw_os_error(if self.once { 32 } else { 21 })) } else { Ok(()) }
    }
    fn room(&self, _: &Path) -> Option<Room> {
        self.room.or(Some(Room { free: 1 << 40, total: 1 << 41, unit: 4096, most: u64::MAX }))
    }
}
struct Fine;
impl World for Fine {}

/// Uma pasta só deste teste, que some no fim.
struct Place(PathBuf);
impl Place {
    fn new(name: &str) -> Place {
        static N: AtomicUsize = AtomicUsize::new(0);
        let d = std::env::temp_dir().join(format!("smooth-backup-teste-{name}-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir_all(d.join("casa/Docs")).unwrap();
        fs::create_dir_all(d.join("fora")).unwrap();
        Place(d)
    }
    fn src(&self) -> PathBuf {
        self.0.join("casa").join("Docs")
    }
    fn root(&self) -> PathBuf {
        self.0.join("fora").join("Smooth Backup").join("Computador")
    }
    fn put(&self, rel: &str, text: &str) {
        let p = long(&self.src()).join(rel.replace('/', "\\"));
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }
    fn cut(&self, rel: &str) {
        let p = self.src().join(rel);
        if p.is_dir() { fs::remove_dir_all(p) } else { fs::remove_file(p) }.unwrap();
    }
    /// Muda a data do arquivo: escrito no mesmo segundo e do mesmo tamanho, pareceria igual.
    fn age(&self, rel: &str, secs: u64) {
        let f = fs::File::options().write(true).open(self.src().join(rel)).unwrap();
        f.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000 + secs)).unwrap();
    }
    fn go(&self, w: &dyn World, at: i64) -> Outcome {
        self.with(w, at, |_| {})
    }
    fn with<'a>(&self, w: &dyn World, at: i64, f: impl FnOnce(&mut Ask<'a>)) -> Outcome {
        let (root, folders) = (Box::leak(Box::new(self.root())), Box::leak(Box::new([self.src()])));
        let skip = Box::leak(Box::new(crate::set::SKIP.map(String::from)));
        let mut a: Ask<'a> = Ask { root, id: ID, fresh: true, folders, skip, keep: Some(30), check: true, allow: &[], now: T0 + at, calm: false };
        f(&mut a);
        run(w, &a, &Ctl::default())
    }
    fn now(&self) -> BTreeMap<String, String> {
        read(&self.root().join(NOW).join("Docs"))
    }
    /// Os arquivos das versões, com a data na frente.
    fn old(&self) -> BTreeMap<String, String> {
        read(&self.root().join(OLD))
    }
    fn shelf(&self) -> Shelf {
        Shelf::read(&self.root(), &AtomicBool::new(false)).unwrap()
    }
}
impl Drop for Place {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(long(&self.0));
    }
}
/// Caminho e conteúdo de cada arquivo, sem seguir links.
fn read(d: &Path) -> BTreeMap<String, String> {
    all(d).into_iter().map(|(k, v)| (k, v.0)).collect()
}
/// Também a data e os atributos: é o que prova que a origem ficou igual.
fn all(d: &Path) -> BTreeMap<String, (String, u64, u32)> {
    let mut out = BTreeMap::new();
    let root = long(d);
    let mut todo = vec![root.clone()];
    while let Some(p) = todo.pop() {
        for e in fs::read_dir(p).into_iter().flatten().flatten() {
            let (m, p) = (e.metadata().unwrap(), e.path());
            let k = p.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
            if m.is_dir() && !m.file_type().is_symlink() {
                out.insert(k + "/", (String::new(), 0, m.file_attributes()));
                todo.push(p);
            } else {
                let text = if m.is_dir() { "link".into() } else { fs::read_to_string(&p).unwrap_or("fechado".into()) };
                out.insert(k, (text, m.last_write_time(), m.file_attributes()));
            }
        }
    }
    out
}
fn files(m: &BTreeMap<String, String>) -> Vec<(&str, &str)> {
    m.iter().filter(|x| !x.0.ends_with('/')).map(|x| (x.0.as_str(), x.1.as_str())).collect()
}
fn day(n: i64) -> String {
    stamp(T0 + n * DAY)
}

#[test]
fn primeira_copia_mudanca_e_apagado() {
    let p = Place::new("base");
    p.put("carta.txt", "um");
    p.put("Fotos/ação é ñ 🌞.txt", "sol");
    p.put("vazio.txt", "");
    fs::create_dir(p.src().join("Pasta vazia")).unwrap();
    fs::write(p.src().join("fechada.txt"), "so leitura").unwrap();
    let mut a = fs::metadata(p.src().join("fechada.txt")).unwrap().permissions();
    a.set_readonly(true);
    fs::set_permissions(p.src().join("fechada.txt"), a.clone()).unwrap();
    let was = all(&p.src());
    let o = p.go(&Fine, 0);
    assert_eq!((o.end.clone(), o.sum.new, o.sum.files, o.sum.whole), (End::Done, 4, 4, true), "{o:?}");
    assert_eq!(all(&p.src()), was);
    assert_eq!(p.now(), read(&p.src()));
    // A data e o "somente leitura" vão junto.
    assert_eq!(all(&p.root().join(NOW).join("Docs")).get("fechada.txt"), was.get("fechada.txt"));
    assert!(fs::read_to_string(p.root().join("LEIA-ME.txt")).unwrap().contains("Versoes"));

    // Nada mudou: nada é copiado, e o índice de antes fica.
    let o = p.go(&Fine, DAY);
    assert_eq!((o.end, o.sum.still(), o.sum.files), (End::Done, true, 4));
    assert!(p.old().is_empty());

    p.put("carta.txt", "dois!");
    p.cut("Fotos");
    a.set_readonly(false);
    fs::set_permissions(p.src().join("fechada.txt"), a).unwrap();
    p.put("fechada.txt", "agora aberta");
    let was = all(&p.src());
    let o = p.go(&Fine, DAY * 2);
    assert_eq!((o.end.clone(), o.sum.new, o.sum.changed, o.sum.gone), (End::Done, 0, 2, 1), "{o:?}");
    assert_eq!(p.now(), read(&p.src()));
    assert_eq!(all(&p.src()), was);
    let d = day(2);
    assert_eq!(files(&p.old()), [(&*format!("{d}/Docs/Fotos/ação é ñ 🌞.txt"), "sol"), (&*format!("{d}/Docs/carta.txt"), "um"), (&*format!("{d}/Docs/fechada.txt"), "so leitura")]);

    // O índice é um texto que se lê sem o programa.
    let log = lines(&p.root().join(LOG).join(format!("{d}.txt"))).unwrap();
    assert!(log.contains(&("trocado".into(), "Docs\\carta.txt".into(), "5".into())) && log.contains(&("apagado".into(), "Docs\\Fotos\\ação é ñ 🌞.txt".into(), "3".into())));
}

#[test]
fn renomeado_e_pasta_no_lugar_de_arquivo() {
    let p = Place::new("troca");
    for i in 0..6 {
        p.put(&format!("fica{i}"), "x");
    }
    p.put("um.txt", "mesmo");
    p.put("coisa", "arquivo");
    p.put("outra/dentro/a.txt", "a");
    p.go(&Fine, 0);
    fs::rename(p.src().join("um.txt"), p.src().join("dois.txt")).unwrap();
    p.cut("coisa");
    p.put("coisa/b.txt", "b");
    p.cut("outra");
    p.put("outra", "virou arquivo");
    let o = p.go(&Fine, DAY);
    assert_eq!((o.end.clone(), o.missed.len()), (End::Done, 0), "{o:?}");
    assert_eq!(p.now(), read(&p.src()));
    let d = day(1);
    assert_eq!(files(&p.old()), [(&*format!("{d}/Docs/coisa"), "arquivo"), (&*format!("{d}/Docs/outra/dentro/a.txt"), "a"), (&*format!("{d}/Docs/um.txt"), "mesmo")]);
}

/// Em qualquer passo em que o disco saia: a origem fica igual, nenhum conteúdo já guardado some do
/// destino, `Atual` só tem arquivos inteiros, e a rodada seguinte deixa tudo certo.
#[test]
fn tirar_o_disco_em_cada_passo() {
    let build = |p: &Place| {
        for i in 0..5 {
            p.put(&format!("fica{i}"), "x");
        }
        p.put("muda.txt", "velho");
        p.put("some/a.txt", "apagado depois");
        p.put("vira", "era arquivo");
    };
    let change = |p: &Place| {
        p.put("muda.txt", "novo novo");
        p.put("nasce/b.txt", "nasceu");
        p.cut("some");
        p.cut("vira");
        p.put("vira/c.txt", "agora pasta");
    };
    for once in [false, true] {
        let mut n = 0;
        loop {
            let p = Place::new("tomada");
            build(&p);
            assert_eq!(p.go(&Fine, 0).end, End::Done);
            let first = p.now();
            change(&p);
            let was = all(&p.src());
            let w = Plug { once, ..Plug::after(n) };
            let o = p.go(&w, DAY);
            let cut = w.left.load(Ordering::Relaxed) < 0;
            assert_eq!(all(&p.src()), was, "passo {n}");
            let (now, old) = (p.now(), p.old());
            // Tudo o que estava guardado continua em algum lugar.
            for (k, v) in files(&first) {
                let kept = now.get(k).is_some_and(|x| x == v) || old.iter().any(|(o, x)| o.ends_with(&format!("/Docs/{k}")) && x == v);
                assert!(kept, "passo {n}: perdi {k}");
            }
            // E o que está em Atual é a versão velha ou a nova, inteira.
            for (k, v) in files(&now) {
                let new = was.get(k).is_some_and(|x| x.0 == v);
                assert!(new || first.get(k).is_some_and(|x| x == v), "passo {n}: {k} tem {v}");
            }
            if !cut {
                assert_eq!(o.end, End::Done);
                break;
            }
            let o = p.go(&Fine, DAY * 2);
            assert_eq!((o.end.clone(), o.missed.len()), (End::Done, 0), "passo {n}: {o:?}");
            assert_eq!(p.now(), read(&p.src()), "passo {n}");
            let old = p.old();
            for (k, v) in [("muda.txt", "velho"), ("some/a.txt", "apagado depois"), ("vira", "era arquivo")] {
                let n_of = old.iter().filter(|(o, x)| o.ends_with(&format!("/Docs/{k}")) && *x == v).count();
                assert_eq!(n_of, 1, "passo {n}: {k}");
            }
            // Nenhum pedaço de cópia sobra.
            assert_eq!(files(&read(&p.root().join("Andamento"))), [("trava", "")], "passo {n}");
            // E a data de antes da interrupção ainda se vê inteira.
            let s = p.shelf();
            let v = s.takes(Path::new("Docs"), 0, Some(&p.0.join("volta")));
            shelf::restore(&v, Clash::Rename, &|_| false, &AtomicBool::new(false), &|_| {});
            assert_eq!(files(&read(&p.0.join("volta").join("Docs"))), files(&first), "passo {n}");
            n += 1;
            assert!(n < 400);
        }
        assert!(n > 25, "só {n} passos");
    }
}
/// Se a troca de um arquivo é cortada e na volta ele está preso, a versão de antes volta para Atual.
#[test]
fn troca_cortada_com_o_arquivo_preso() {
    for once in [false, true] {
        for n in 0.. {
            let p = Place::new("cortada");
            p.put("muda.txt", "velho");
            p.put("fica.txt", "x");
            p.go(&Fine, 0);
            p.put("muda.txt", "novo novo");
            let w = Plug { once, ..Plug::after(n) };
            p.go(&w, DAY);
            if w.left.load(Ordering::Relaxed) >= 0 {
                break;
            }
            let held = fs::File::options().read(true).share_mode(0).open(p.src().join("muda.txt")).unwrap();
            // Um erro só, com o disco no lugar: a própria rodada desfaz.
            if !once {
                p.go(&Fine, DAY * 2);
            }
            let now = p.now();
            assert!(matches!(now.get("muda.txt").map(|s| s.as_str()), Some("velho" | "novo novo")), "{once} passo {n}: {now:?}");
            drop(held);
        }
    }
}
/// Também na primeira vez, quando nem a pasta do programa existe.
#[test]
fn tirar_o_disco_na_primeira_vez() {
    for n in 0.. {
        let p = Place::new("primeira");
        p.put("a.txt", "a");
        p.put("b/c.txt", "c");
        let w = Plug::after(n);
        p.go(&w, 0);
        if w.left.load(Ordering::Relaxed) >= 0 {
            return;
        }
        let o = p.go(&Fine, 60);
        assert_eq!(o.end, End::Done, "passo {n}: {o:?}");
        assert_eq!(p.now(), read(&p.src()), "passo {n}");
        assert_eq!(fs::read_dir(p.root().join(NOW)).unwrap().count(), 1, "passo {n}");
    }
}
#[test]
fn cancelar_no_meio() {
    struct Cancel(Ctl, Cell<u32>);
    unsafe impl Sync for Cancel {}
    impl World for Cancel {
        fn step(&self) -> io::Result<()> {
            self.1.set(self.1.get() + 1);
            if self.1.get() == 40 {
                self.0.stop.store(true, Ordering::Relaxed);
            }
            Ok(())
        }
    }
    let p = Place::new("cancela");
    for i in 0..60 {
        p.put(&format!("{i}.txt"), &i.to_string());
    }
    let w = Cancel(Ctl::default(), Cell::new(0));
    let (root, folders) = (p.root(), [p.src()]);
    let a = Ask { root: &root, id: ID, fresh: true, folders: &folders, skip: &[], keep: None, check: false, allow: &[], now: T0, calm: true };
    let o = run(&w, &a, &w.0);
    assert_eq!(o.end, End::Stopped);
    assert!(o.sum.new > 0 && o.sum.new < 60 && !o.sum.whole);
    assert_eq!(rounds(&root)[0].sum, Some(o.sum.clone()));
    let o2 = p.go(&Fine, 60);
    assert_eq!((o2.end, o2.sum.new), (End::Done, 60 - o.sum.new));
    assert_eq!(p.now(), read(&p.src()));
}

#[test]
fn preso_por_outro_programa() {
    let p = Place::new("preso");
    for n in ["a", "b", "c", "d"] {
        p.put(n, n);
    }
    p.go(&Fine, 0);
    p.put("b", "mudou");
    p.put("d", "tambem");
    // `share_mode(0)` é o que faz um programa que não deixa ninguém ler; vale entre processos.
    let held = fs::File::options().read(true).share_mode(0).open(p.src().join("b")).unwrap();
    let o = p.go(&Fine, DAY);
    assert_eq!((o.end.clone(), o.sum.changed, o.sum.missed), (End::Done, 1, 1), "{o:?}");
    assert_eq!(o.missed, [(PathBuf::from("Docs\\b"), "em uso por outro programa".to_string())]);
    // A cópia de antes continua lá.
    assert_eq!(p.now().get("b").unwrap(), "b");
    drop(held);
    assert_eq!(p.go(&Fine, DAY * 2).sum.changed, 1);
    assert_eq!(p.now(), read(&p.src()));
}
/// O mesmo com um processo de verdade segurando o arquivo.
#[test]
fn preso_por_outro_processo() {
    use std::io::{BufRead, Write};
    let p = Place::new("processo");
    p.put("livre", "1");
    p.put("preso", "2");
    let f = p.src().join("preso");
    let mut c = std::process::Command::new("powershell")
        .args(["-NoProfile", "-Command", "$f=[IO.File]::Open($env:PRESO,'Open','Read','None'); 'pronto'; [Console]::In.ReadLine() | Out-Null; $f.Close()"])
        .env("PRESO", &f)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut l = String::new();
    io::BufReader::new(c.stdout.take().unwrap()).read_line(&mut l).unwrap();
    assert_eq!(l.trim(), "pronto");
    let o = p.go(&Fine, 0);
    c.stdin.take().unwrap().write_all(b"\n").unwrap();
    c.wait().unwrap();
    assert_eq!((o.end, o.sum.new, o.sum.missed), (End::Done, 1, 1));
    assert_eq!(p.go(&Fine, 60).sum.new, 1);
    assert_eq!(p.now(), read(&p.src()));
}
#[test]
fn caminho_longo_e_nome_estranho() {
    let p = Place::new("longo");
    let deep = vec!["pasta com um nome bem comprido é"; 12].join("/");
    p.put(&format!("{deep}/fundo.txt"), "fundo");
    p.put("termina em ponto./espaço ", "estranho");
    assert!(p.src().join(&deep).as_os_str().len() > 400);
    let o = p.go(&Fine, 0);
    assert_eq!((o.end.clone(), o.sum.new, o.missed.len()), (End::Done, 2, 0), "{o:?}");
    assert_eq!(p.now(), read(&p.src()));
    p.put(&format!("{deep}/fundo.txt"), "mudou bem");
    p.go(&Fine, DAY);
    assert_eq!(p.now(), read(&p.src()));
    assert!(p.old().values().any(|v| v == "fundo"));
    // E a limpeza e a volta também alcançam o fundo.
    let s = p.shelf();
    let to = p.0.join("volta");
    let r = shelf::restore(&s.takes(Path::new("Docs"), 0, Some(&to)), Clash::Rename, &|_| false, &AtomicBool::new(false), &|_| {});
    assert_eq!((r.done, r.failed.len()), (2, 0), "{r:?}");
    assert!(read(&to).values().any(|v| v == "fundo"));
}
fn junction(at: &Path, to: &Path) {
    let ok = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(at).arg(to).output().unwrap();
    assert!(ok.status.success());
}
#[test]
fn juncao_e_excluidos() {
    let p = Place::new("juncao");
    p.put("a.txt", "a");
    p.put("Jogos/save.txt", "progresso");
    p.put("node_modules/x/y.js", "nao");
    p.put("Temp/z", "nao");
    p.put("rascunho.TMP", "nao");
    p.put("Temporada/ok.txt", "sim");
    let out = p.0.join("longe");
    fs::create_dir_all(&out).unwrap();
    fs::write(out.join("segredo.txt"), "fora").unwrap();
    junction(&p.src().join("atalho"), &out);
    junction(&p.src().join("volta"), &p.src());
    let was = all(&p.src());
    let o = p.go(&Fine, 0);
    assert_eq!((o.end.clone(), o.sum.links, o.sum.new), (End::Done, 2, 3), "{o:?}");
    assert_eq!(files(&p.now()), [("Jogos/save.txt", "progresso"), ("Temporada/ok.txt", "sim"), ("a.txt", "a")]);
    assert_eq!(all(&p.src()), was);
    // Uma pasta que virou junção não foi apagada: a cópia dela fica.
    fs::rename(p.src().join("Jogos"), p.0.join("Jogos")).unwrap();
    junction(&p.src().join("Jogos"), &p.0.join("Jogos"));
    let o = p.go(&Fine, DAY);
    assert_eq!((o.sum.gone, o.sum.links), (0, 3));
    assert_eq!(p.now().get("Jogos/save.txt").unwrap(), "progresso");
    // Uma exclusão nova também não apaga o que já se guardou.
    let skip = ["Temporada".to_string()];
    assert_eq!(p.with(&Fine, DAY * 2, |a| a.skip = &skip).sum.gone, 0);
    assert!(p.now().contains_key("Temporada/ok.txt"));
    for l in ["atalho", "volta", "Jogos"] {
        fs::remove_dir(p.src().join(l)).unwrap();
    }
    assert!(out.join("segredo.txt").exists());
}
#[test]
fn so_na_nuvem_nao_se_abre() {
    use windows::core::HSTRING;
    use windows::Win32::Storage::FileSystem::*;
    let p = Place::new("nuvem");
    p.put("aqui.txt", "aqui");
    p.put("longe.txt", "guardado antes");
    p.go(&Fine, 0);
    // Uma nuvem de verdade precisa do OneDrive; OFFLINE é o atributo que dá para pôr à mão.
    p.put("longe.txt", "outra versao");
    unsafe { SetFileAttributesW(&HSTRING::from(p.src().join("longe.txt").as_os_str()), FILE_ATTRIBUTE_OFFLINE) }.unwrap();
    let o = p.go(&Fine, DAY);
    assert_eq!((o.end, o.sum.cloud, o.sum.changed, o.sum.gone, o.sum.missed), (End::Done, 1, 0, 0, 0));
    assert_eq!(p.now().get("longe.txt").unwrap(), "guardado antes");
}
#[test]
fn mais_da_metade_sumiu() {
    let p = Place::new("sumiu");
    for i in 0..10 {
        p.put(&format!("{i}.txt"), "x");
    }
    p.go(&Fine, 0);
    let full = p.now();
    // Metade certa ainda passa; daqui em diante, pergunta.
    for i in 0..5 {
        p.cut(&format!("{i}.txt"));
    }
    assert_eq!(p.go(&Fine, DAY).sum.gone, 5);
    let half = p.now();
    for i in 5..8 {
        p.cut(&format!("{i}.txt"));
    }
    p.put("novo.txt", "n");
    let o = p.go(&Fine, DAY * 2);
    assert_eq!((o.held.len(), o.held[0].gone, o.held[0].total, o.sum.new), (1, 3, 5, 0));
    assert_eq!(p.now(), half);
    // A pasta vazia, e a pasta que nem abre: nada muda na cópia.
    let away = p.0.join("guardada");
    fs::rename(p.src(), &away).unwrap();
    let o = p.go(&Fine, DAY * 3);
    assert_eq!((o.shut.len(), o.held.len(), o.sum.gone), (1, 0, 0));
    fs::create_dir(p.src()).unwrap();
    let o = p.go(&Fine, DAY * 4);
    assert_eq!((o.shut.len(), o.held.len(), o.sum.gone), (0, 1, 0));
    assert_eq!(p.now(), half);
    fs::remove_dir(p.src()).unwrap();
    fs::rename(&away, p.src()).unwrap();
    // Com a pessoa confirmando, vai para as versões.
    let yes = [p.src()];
    let o = p.with(&Fine, DAY * 5, |a| a.allow = &yes);
    assert_eq!((o.sum.gone, o.sum.new, o.held.len()), (3, 1, 0));
    assert_eq!(p.now(), read(&p.src()));
    assert_eq!(files(&p.old()).len(), files(&full).len() - 2);
}
#[test]
fn limpeza_das_versoes() {
    let p = Place::new("limpeza");
    for i in 0..6 {
        p.put(&format!("fica{i}"), "x");
    }
    p.put("a.txt", "0");
    p.go(&Fine, 0);
    for d in 1..=45 {
        // Quase todas as rodadas sem mudança: o prazo corre do mesmo jeito.
        if [1, 20, 45].contains(&d) {
            p.put("a.txt", &"v".repeat(d + 1));
        }
        assert_eq!(p.go(&Fine, DAY * d as i64).sum.changed, [1, 20, 45].contains(&d) as u64);
        assert!(p.root().join(OLD).join(day(1)).exists() == (1..32).contains(&d) || d >= 32);
    }
    let old = p.root().join(OLD);
    // O que não é do programa, mesmo aqui dentro, não é tocado.
    fs::create_dir(old.join("minhas coisas")).unwrap();
    fs::write(old.join("minhas coisas/x"), "x").unwrap();
    fs::create_dir(old.join("2020-1-1")).unwrap();
    let out = p.0.join("longe");
    fs::create_dir(&out).unwrap();
    fs::write(out.join("x"), "x").unwrap();
    junction(&old.join(stamp(T0 - DAY * 90)), &out);
    junction(&old.join(day(20)).join("Docs").join("atalho"), &out);
    let names = || (old.join(day(1)).exists(), old.join(day(20)).exists(), old.join(day(45)).exists());
    assert_eq!(names(), (false, true, true));
    p.go(&Fine, DAY * 46);
    assert_eq!(names(), (false, true, true));
    assert!(old.join("minhas coisas/x").exists() && old.join("2020-1-1").exists() && out.join("x").exists());
    // Um relógio que pulou anos não leva as versões embora, nem na segunda rodada errada.
    p.go(&Fine, DAY * 9000);
    p.put("b.txt", "b");
    p.go(&Fine, DAY * 9000 + 3600);
    p.go(&Fine, DAY * 9000 + 7200);
    assert_eq!(names(), (false, false, true));
    // "Sempre" não apaga nada.
    for i in 1..10 {
        p.with(&Fine, DAY * (9000 + 7 * i), |a| a.keep = None);
    }
    assert_eq!(names(), (false, false, true));
    // Sem a marca, ou com a de outro computador, nada roda.
    assert_eq!(p.with(&Fine, DAY * 9101, |a| a.id = "outro").end, End::Alien);
    fs::remove_file(p.root().join("smooth-backup.txt")).unwrap();
    assert_eq!(p.go(&Fine, DAY * 9102).end, End::Alien);
}
/// Uma limpeza cortada no meio termina na próxima, e a data pela metade não aparece como inteira.
#[test]
fn limpeza_interrompida() {
    for n in 0.. {
        let p = Place::new("limpa-corte");
        for i in 0..4 {
            p.put(&format!("m{i}"), "1");
        }
        p.go(&Fine, 0);
        for i in 0..4 {
            p.put(&format!("m{i}"), "22");
        }
        p.go(&Fine, DAY);
        for d in 2..7 {
            p.go(&Fine, DAY * d * 7);
        }
        p.put("m0", "333");
        // Aqui o prazo ainda conta até a rodada de antes: a limpeza fica para a próxima.
        p.with(&Fine, DAY * 45, |a| a.keep = None);
        let w = Plug::after(n);
        p.go(&w, DAY * 46);
        let s = p.shelf();
        assert!(s.first == 0 || !p.root().join(OLD).join(day(1)).exists(), "passo {n}");
        if s.first == 0 {
            assert_eq!(s.takes(Path::new("Docs"), 0, Some(&p.0)).len(), 4);
        }
        if w.left.load(Ordering::Relaxed) >= 0 {
            return;
        }
        p.go(&Fine, DAY * 47);
        assert_eq!(fs::read_dir(p.root().join(OLD)).unwrap().count(), 1, "passo {n}");
        assert_eq!(p.now(), read(&p.src()));
    }
}
#[test]
fn falta_de_espaco() {
    let p = Place::new("espaco");
    p.put("a", "a");
    p.go(&Fine, 0);
    p.put("grande", &"g".repeat(100_000));
    let was = p.now();
    let small = |free, most| Plug { room: Some(Room { free, total: 1 << 30, unit: 4096, most }), ..Plug::after(i64::MAX) };
    let o = p.go(&small(32 << 20, u64::MAX), DAY);
    assert!(matches!(o.end, End::Full { need, .. } if need > 32 << 20), "{o:?}");
    // Avisa antes: nem o índice foi criado.
    assert_eq!((p.now(), rounds(&p.root()).len(), o.stamp), (was, 1, None));
    // Um disco FAT32 não aceita arquivo de 4 GB.
    let o = p.go(&small(1 << 29, 50_000), DAY);
    assert_eq!((o.end, o.sum.missed), (End::Done, 1));
}
#[test]
fn relogio_que_volta_e_duas_ao_mesmo_tempo() {
    let p = Place::new("relogio");
    p.put("a", "1");
    p.put("b", "1");
    p.go(&Fine, DAY * 10);
    p.put("a", "22");
    let o = p.go(&Fine, 0);
    assert_eq!(o.stamp.unwrap(), stamp(T0 + DAY * 10 + 1));
    let _lock = fs::File::options().write(true).share_mode(0).open(p.root().join("Andamento/trava")).unwrap();
    assert_eq!(p.go(&Fine, DAY * 11).end, End::Busy);
}
#[test]
fn disco_errado_na_mesma_letra() {
    let p = Place::new("errado");
    p.put("a", "a");
    assert_eq!(p.with(&Fine, 0, |a| a.fresh = false).end, End::Away);
    assert!(!p.root().exists());
    // Uma pasta com o mesmo nome que não é nossa não é tocada.
    fs::create_dir_all(p.root()).unwrap();
    fs::write(p.root().join("foto.jpg"), "x").unwrap();
    assert_eq!(p.go(&Fine, 0).end, End::Alien);
    assert_eq!(files(&read(&p.root())), [("foto.jpg", "x")]);
}
#[test]
fn duas_pastas_com_o_mesmo_nome() {
    let p = Place::new("nomes");
    p.put("a", "da primeira");
    let two = p.0.join("outra").join("Docs");
    fs::create_dir_all(&two).unwrap();
    fs::write(two.join("a"), "da segunda").unwrap();
    let both = [two.clone(), p.src()];
    p.go(&Fine, 0);
    let o = p.with(&Fine, DAY, |a| a.folders = &both);
    assert_eq!((o.sum.new, o.sum.changed), (1, 0));
    assert_eq!(files(&read(&p.root().join(NOW))), [("Docs (2)/a", "da segunda"), ("Docs/a", "da primeira")]);
    // Tirar uma da lista não mexe na cópia dela.
    assert_eq!(p.go(&Fine, DAY * 2).sum.gone, 0);
    assert_eq!(p.shelf().home(Path::new("docs (2)\\a")), Some(two.join("a")));
}

#[test]
fn ver_cada_data() {
    let p = Place::new("datas");
    for i in 0..4 {
        p.put(&format!("fica/{i}"), "x");
    }
    p.put("a.txt", "a0");
    p.put("Relatório.txt", "r0");
    p.go(&Fine, 0);
    p.put("a.txt", "a1!");
    p.put("b.txt", "b1");
    p.go(&Fine, DAY);
    p.cut("Relatório.txt");
    p.cut("b.txt");
    p.go(&Fine, DAY * 2);
    p.put("b.txt", "b de novo");
    p.go(&Fine, DAY * 3);
    let s = p.shelf();
    assert_eq!((s.rounds.len(), s.first), (4, 0));
    let see = |r: usize| -> Vec<(String, String)> {
        s.list(Path::new("Docs"), r)
            .iter()
            .map(|x| match x {
                shelf::Row::Dir { rel, count, .. } => (key(rel), count.to_string()),
                shelf::Row::File { key: k, copy } => (s.files[k].name(), fs::read_to_string(s.path(&s.files[k], copy)).unwrap()),
            })
            .collect()
    };
    let v = |a: &[(&str, &str)]| a.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect::<Vec<_>>();
    assert_eq!(see(0), v(&[("docs\\fica", "4"), ("a.txt", "a0"), ("Relatório.txt", "r0")]));
    assert_eq!(see(1), v(&[("docs\\fica", "4"), ("a.txt", "a1!"), ("b.txt", "b1"), ("Relatório.txt", "r0")]));
    assert_eq!(see(2), v(&[("docs\\fica", "4"), ("a.txt", "a1!")]));
    assert_eq!(see(3), v(&[("docs\\fica", "4"), ("a.txt", "a1!"), ("b.txt", "b de novo")]));
    assert!(matches!(&s.list(Path::new(""), 3)[..], [shelf::Row::Dir { count: 6, .. }]));
    // A busca acha o apagado, sem acento, e mostra as versões.
    let shelf::Row::File { key: k, .. } = &s.find("relatorio", 10)[0] else { panic!() };
    assert_eq!(s.files[k].all().len(), 1);
    assert_eq!(s.files["docs\\b.txt"].all().len(), 2);
}
#[test]
fn restaurar_com_e_sem_conflito() {
    let p = Place::new("volta");
    for i in 0..4 {
        p.put(&format!("fica{i}"), "x");
    }
    p.put("a.txt", "bom");
    p.put("sub/b.txt", "b");
    p.age("a.txt", 5);
    p.go(&Fine, 0);
    p.put("a.txt", "estragado");
    p.cut("sub");
    p.go(&Fine, DAY);
    let s = p.shelf();
    let kept = read(&p.root());
    let stop = AtomicBool::new(false);
    let v = s.takes(Path::new("Docs"), 0, None);
    assert_eq!((v.len(), shelf::clashes(&v)), (6, 1));
    // Com outro nome: o que estava lá fica ao lado.
    let r = shelf::restore(&v, Clash::Rename, &|_| panic!(), &stop, &|_| {});
    assert_eq!((r.done, r.same, r.failed.len()), (2, 4, 0), "{r:?}");
    let now = read(&p.src());
    assert_eq!((&*now["a.txt"], &*now["sub/b.txt"], &*now["a (antes de restaurar).txt"]), ("bom", "b", "estragado"));
    // A data volta junto: a próxima rodada vê o mesmo arquivo.
    let d = fs::metadata(p.src().join("a.txt")).unwrap().modified().unwrap();
    assert_eq!(d.duration_since(std::time::UNIX_EPOCH).unwrap().as_secs(), 1_700_000_005);
    // Para a Lixeira, que aqui é uma pasta.
    p.put("a.txt", "outro estrago");
    let bin = p.0.join("lixeira.txt");
    let one: Vec<Take> = s.takes(Path::new("Docs\\a.txt"), 0, None);
    assert_eq!(one.len(), 1);
    let r = shelf::restore(&one, Clash::Bin, &|f| fs::rename(f, &bin).is_ok(), &stop, &|_| {});
    assert_eq!((r.done, fs::read_to_string(&bin).unwrap().as_str()), (1, "outro estrago"));
    // A Lixeira que não aceita não faz perder nada.
    p.put("a.txt", "terceiro estrago");
    shelf::restore(&one, Clash::Bin, &|_| false, &stop, &|_| {});
    assert_eq!(read(&p.src())["a (antes de restaurar) (2).txt"], "terceiro estrago");
    // Do mesmo tamanho e com a mesma data, mas estragado por dentro: não passa por igual.
    p.put("a.txt", "b0m");
    p.age("a.txt", 5);
    assert_eq!(shelf::restore(&one, Clash::Rename, &|_| false, &stop, &|_| {}).done, 1);
    // Preso por outro programa: fica como está, e sem restos ao lado.
    p.put("a.txt", "em uso");
    let held = fs::File::options().read(true).share_mode(1).open(p.src().join("a.txt")).unwrap();
    let r = shelf::restore(&one, Clash::Rename, &|_| false, &stop, &|_| {});
    assert_eq!((r.done, r.failed.len()), (0, 1));
    drop(held);
    assert_eq!(read(&p.src())["a.txt"], "em uso");
    assert!(!read(&p.src()).keys().any(|k| k.contains("parcial")));
    // Restaurar só lê do destino.
    assert_eq!(read(&p.root()), kept);
}
