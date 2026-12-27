//! Quanto cada pasta ocupa. Só leitura, com várias threads; o resultado cresce enquanto a pessoa olha.
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use windows::core::HSTRING;
use windows::Win32::Storage::FileSystem::GetCompressedFileSizeW;

/// De que é feito um arquivo, para dar cor aos blocos.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Video,
    Photo,
    Music,
    Paper,
    Pack,
    App,
    Code,
    Other,
}
pub const KINDS: [(Kind, &str); 8] = [
    (Kind::Video, "Vídeos"),
    (Kind::Photo, "Imagens"),
    (Kind::Music, "Músicas"),
    (Kind::Paper, "Documentos"),
    (Kind::Pack, "Compactados"),
    (Kind::App, "Programas"),
    (Kind::Code, "Código"),
    (Kind::Other, "Outros"),
];
impl Kind {
    pub fn of(name: &str) -> Kind {
        let Some((_, e)) = name.rsplit_once('.') else { return Kind::Other };
        match e.to_ascii_lowercase().as_str() {
            "mp4" | "mkv" | "avi" | "mov" | "wmv" | "webm" | "m4v" | "mpg" | "mpeg" | "m2ts" | "flv" | "3gp" => Kind::Video,
            "jpg" | "jpeg" | "png" | "gif" | "bmp" | "tif" | "tiff" | "webp" | "heic" | "heif" | "avif" | "raw" | "cr2" | "nef" | "arw" | "dng" | "psd" | "svg" | "ico" => Kind::Photo,
            "mp3" | "wav" | "flac" | "m4a" | "aac" | "ogg" | "opus" | "wma" | "aif" | "aiff" => Kind::Music,
            "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "txt" | "odt" | "csv" | "epub" | "md" | "rtf" => Kind::Paper,
            "zip" | "rar" | "7z" | "gz" | "tar" | "xz" | "zst" | "bz2" | "iso" | "img" | "cab" | "tgz" | "vhd" | "vhdx" | "vmdk" | "vdi" | "pak" => Kind::Pack,
            "exe" | "dll" | "sys" | "msi" | "msix" | "appx" | "ocx" | "drv" | "apk" | "ipa" | "node" | "so" => Kind::App,
            "js" | "ts" | "tsx" | "jsx" | "json" | "rs" | "py" | "c" | "h" | "cpp" | "hpp" | "cs" | "java" | "kt" | "swift" | "go" | "rb" | "php" | "html" | "css" | "map" | "pdb" | "lib" | "rlib" | "rmeta" | "o" | "obj" | "wasm" | "class" | "jar" | "pyc" => Kind::Code,
            _ => Kind::Other,
        }
    }
}

/// Os maiores de cada pasta ficam com nome; o resto vira um número só, para caber na memória.
const NAMED: usize = 100;
const TINY: u64 = 64 << 10;
/// Só existe na nuvem: aqui não ocupa nada.
const AWAY: u32 = 0x1000 | 0x40000 | 0x400000;
/// Com buracos ou comprimido pelo Windows: o tamanho no disco é outro.
const ODD: u32 = 0x200 | 0x800;

#[derive(Clone, Debug)]
pub struct File {
    pub name: Box<str>,
    pub size: u64,
    pub time: u64,
}
#[derive(Clone, Debug, Default)]
pub struct Dir {
    pub name: Box<str>,
    pub up: u32,
    pub dirs: Vec<u32>,
    pub files: Vec<File>,
    /// Quantos arquivos pequenos, e quanto somam.
    pub small: (u32, u64),
    /// Com tudo o que há dentro.
    pub size: u64,
    pub count: u64,
    pub newest: u64,
    pub kinds: [u64; 8],
}
#[derive(Default)]
pub struct Tree {
    pub root: PathBuf,
    pub dirs: Vec<Dir>,
    /// Pastas que o Windows não deixou ler.
    pub denied: u32,
}
/// Um lugar da árvore. Arquivos pelo número dentro da pasta.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum At {
    Dir(u32),
    File(u32, u32),
    /// Os pequenos de uma pasta, juntos.
    Small(u32),
}

impl Tree {
    pub fn path(&self, at: At) -> PathBuf {
        let (d, tail) = match at {
            At::Dir(d) | At::Small(d) => (d, None),
            At::File(d, f) => (d, Some(&self.dirs[d as usize].files[f as usize].name)),
        };
        let mut v = vec![];
        let mut i = d;
        while i != 0 {
            v.push(&*self.dirs[i as usize].name);
            i = self.dirs[i as usize].up;
        }
        let mut p = self.root.clone();
        p.extend(v.iter().rev());
        if let Some(n) = tail {
            p.push(&**n);
        }
        p
    }
    pub fn size(&self, at: At) -> u64 {
        match at {
            At::Dir(d) => self.dirs[d as usize].size,
            At::File(d, f) => self.dirs[d as usize].files[f as usize].size,
            At::Small(d) => self.dirs[d as usize].small.1,
        }
    }
    pub fn time(&self, at: At) -> u64 {
        match at {
            At::Dir(d) => self.dirs[d as usize].newest,
            At::File(d, f) => self.dirs[d as usize].files[f as usize].time,
            At::Small(_) => 0,
        }
    }
    /// O que há numa pasta, do maior para o menor, sem o que não ocupa nada.
    pub fn inside(&self, d: u32) -> Vec<At> {
        let me = &self.dirs[d as usize];
        let mut v: Vec<At> = me.dirs.iter().map(|i| At::Dir(*i)).chain((0..me.files.len() as u32).map(|f| At::File(d, f))).collect();
        if me.small.0 > 0 {
            v.push(At::Small(d));
        }
        v.retain(|a| self.size(*a) > 0);
        v.sort_by_key(|a| std::cmp::Reverse(self.size(*a)));
        v
    }
    pub fn find(&self, p: &Path) -> Option<At> {
        let same = |a: &str, b: &std::ffi::OsStr| b.to_str().is_some_and(|b| a == b || a.to_lowercase() == b.to_lowercase());
        let mut d = 0u32;
        if self.dirs.is_empty() {
            return None;
        }
        let rest: Vec<_> = p.strip_prefix(&self.root).ok()?.iter().collect();
        for (i, part) in rest.iter().enumerate() {
            let me = &self.dirs[d as usize];
            match me.dirs.iter().find(|k| same(&self.dirs[**k as usize].name, part)) {
                Some(k) => d = *k,
                None if i + 1 == rest.len() => return me.files.iter().position(|f| same(&f.name, part)).map(|f| At::File(d, f as u32)),
                None => return None,
            }
        }
        Some(At::Dir(d))
    }
    /// Os maiores arquivos de todos.
    pub fn biggest(&self, n: usize) -> Vec<At> {
        let mut v: Vec<(u64, At)> = vec![];
        let mut least = 0;
        for (d, x) in self.dirs.iter().enumerate() {
            for (i, f) in x.files.iter().enumerate().filter(|f| f.1.size > least) {
                v.push((f.size, At::File(d as u32, i as u32)));
            }
            if v.len() > n * 8 {
                v.sort_by_key(|a| std::cmp::Reverse(a.0));
                v.truncate(n);
                least = v[n - 1].0;
            }
        }
        v.sort_by_key(|a| std::cmp::Reverse(a.0));
        v.truncate(n);
        v.into_iter().map(|a| a.1).collect()
    }
    /// Tira da conta o que saiu do disco.
    pub fn forget(&mut self, at: At) {
        let (size, count, kinds, up) = match at {
            At::Dir(0) | At::Small(_) => return,
            At::Dir(d) => {
                let x = std::mem::take(&mut self.dirs[d as usize]);
                self.dirs[x.up as usize].dirs.retain(|k| *k != d);
                (x.size, x.count, x.kinds, x.up)
            }
            At::File(d, f) => {
                let f = self.dirs[d as usize].files.remove(f as usize);
                let mut k = [0; 8];
                k[Kind::of(&f.name) as usize] = f.size;
                (f.size, 1, k, d)
            }
        };
        let mut i = up;
        loop {
            let x = &mut self.dirs[i as usize];
            x.size = x.size.saturating_sub(size);
            x.count = x.count.saturating_sub(count);
            x.kinds.iter_mut().zip(kinds).for_each(|(a, b)| *a = a.saturating_sub(b));
            if i == 0 {
                return;
            }
            i = x.up;
        }
    }
    /// Põe na árvore o que foi lido de uma pasta e soma em todas as de cima. Devolve as subpastas.
    fn add(&mut self, id: u32, r: Read) -> Vec<u32> {
        let first = self.dirs.len() as u32;
        let new: Vec<u32> = (0..r.dirs.len() as u32).map(|i| first + i).collect();
        self.dirs.extend(r.dirs.into_iter().map(|name| Dir { name, up: id, ..Default::default() }));
        let me = &mut self.dirs[id as usize];
        (me.dirs, me.files, me.small) = (new.clone(), r.files, r.small);
        let mut i = id;
        loop {
            let x = &mut self.dirs[i as usize];
            x.size += r.size;
            x.count += r.count;
            x.newest = x.newest.max(r.newest);
            x.kinds.iter_mut().zip(r.kinds).for_each(|(a, b)| *a += b);
            if i == 0 {
                return new;
            }
            i = x.up;
        }
    }
}

#[derive(Default)]
struct Read {
    dirs: Vec<Box<str>>,
    files: Vec<File>,
    small: (u32, u64),
    size: u64,
    count: u64,
    newest: u64,
    kinds: [u64; 8],
}
fn read(p: &Path) -> std::io::Result<Read> {
    let mut r = Read::default();
    for e in std::fs::read_dir(p)?.flatten() {
        let Ok(m) = e.metadata() else { continue };
        // Um link leva para outro lugar: contar de novo seria mentir, e pode dar voltas.
        if m.file_type().is_symlink() {
            continue;
        }
        let name = e.file_name().to_string_lossy().into_owned().into_boxed_str();
        if m.is_dir() {
            r.dirs.push(name);
            continue;
        }
        let a = m.file_attributes();
        let size = if a & AWAY != 0 {
            0
        } else if a & ODD != 0 {
            let mut high = 0;
            match unsafe { GetCompressedFileSizeW(&HSTRING::from(e.path().as_path()), Some(&mut high)) } {
                u32::MAX => m.file_size(),
                low => (high as u64) << 32 | low as u64,
            }
        } else {
            m.file_size()
        };
        let time = m.last_write_time();
        r.size += size;
        r.count += 1;
        r.newest = r.newest.max(time);
        r.kinds[Kind::of(&name) as usize] += size;
        r.files.push(File { name, size, time });
    }
    r.files.sort_by_key(|f| std::cmp::Reverse(f.size));
    let keep = r.files.iter().enumerate().take_while(|(i, f)| *i < 12 || *i < NAMED && f.size >= TINY).count();
    let mut marks = vec![];
    for f in r.files.drain(keep..) {
        // Estes dizem de que projeto é a pasta.
        if ["package.json", "Cargo.toml"].contains(&&*f.name) {
            marks.push(f);
        } else {
            r.small = (r.small.0 + 1, r.small.1 + f.size);
        }
    }
    r.files.extend(marks);
    r.files.shrink_to_fit();
    Ok(r)
}

/// Uma leitura em andamento ou terminada.
pub struct Scan {
    tree: Mutex<Tree>,
    stop: AtomicBool,
    done: AtomicBool,
    /// O que falta ler, e quantas pastas alguém está lendo agora.
    todo: Mutex<(Vec<(u32, PathBuf)>, usize)>,
    more: Condvar,
}
impl Scan {
    /// `bell` toca uma vez, quando termina.
    pub fn start(root: PathBuf, bell: impl Fn() + Send + Sync + Clone + 'static) -> Arc<Scan> {
        let name = root.file_name().map_or_else(|| root.to_string_lossy(), |n| n.to_string_lossy()).into_owned().into_boxed_str();
        let tree = Tree { root: root.clone(), dirs: vec![Dir { name, ..Default::default() }], denied: 0 };
        let s = Arc::new(Scan { tree: Mutex::new(tree), stop: AtomicBool::new(false), done: AtomicBool::new(false), todo: Mutex::new((vec![(0, root)], 0)), more: Condvar::new() });
        for _ in 0..std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(2, 8) {
            let (s, bell) = (s.clone(), bell.clone());
            std::thread::spawn(move || {
                if s.work() {
                    bell();
                }
            });
        }
        s
    }
    /// Devolve `true` na thread que fechou a conta.
    fn work(&self) -> bool {
        loop {
            let (id, p) = {
                let mut t = self.todo.lock().unwrap();
                loop {
                    if self.stop.load(Ordering::Relaxed) || t.0.is_empty() && t.1 == 0 {
                        self.more.notify_all();
                        return !self.done.swap(true, Ordering::Relaxed);
                    }
                    if let Some(x) = t.0.pop() {
                        t.1 += 1;
                        break x;
                    }
                    t = self.more.wait(t).unwrap();
                }
            };
            let next = match read(&p) {
                Ok(r) => {
                    let mut t = self.tree.lock().unwrap();
                    let ids = t.add(id, r);
                    ids.into_iter().map(|i| (i, p.join(&*t.dirs[i as usize].name))).collect()
                }
                Err(_) => {
                    self.tree.lock().unwrap().denied += 1;
                    vec![]
                }
            };
            let mut t = self.todo.lock().unwrap();
            t.0.extend(next);
            t.1 -= 1;
            self.more.notify_all();
        }
    }
    pub fn tree(&self) -> MutexGuard<'_, Tree> {
        self.tree.lock().unwrap()
    }
    pub fn done(&self) -> bool {
        self.done.load(Ordering::Relaxed)
    }
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
        self.more.notify_all();
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    pub fn wait(root: &Path) -> Arc<Scan> {
        let s = Scan::start(root.into(), || {});
        while !s.done() {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        s
    }
    pub fn place(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("smooth-disk-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    #[test]
    fn soma_tudo() {
        let d = place("soma");
        std::fs::create_dir_all(d.join("a/b/c")).unwrap();
        std::fs::create_dir_all(d.join("vazia")).unwrap();
        std::fs::write(d.join("raiz.mp4"), vec![1; 300_000]).unwrap();
        std::fs::write(d.join("a/b/c/fundo.zip"), vec![1; 200_000]).unwrap();
        for i in 0..40 {
            std::fs::write(d.join(format!("a/{i}.txt")), vec![1; 100 + i]).unwrap();
        }
        let s = wait(&d);
        let mut t = s.tree();
        let small: u64 = (0..40).map(|i| 100 + i).sum();
        assert_eq!((t.dirs[0].size, t.dirs[0].count, t.denied), (500_000 + small, 42, 0));
        assert_eq!((t.dirs[0].kinds[Kind::Video as usize], t.dirs[0].kinds[Kind::Pack as usize], t.dirs[0].kinds[Kind::Paper as usize]), (300_000, 200_000, small));
        // Do maior para o menor, e o que não ocupa nada nem aparece.
        let names: Vec<_> = t.inside(0).iter().map(|a| t.path(*a).file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(names, ["raiz.mp4", "a"]);
        let a = t.find(&d.join("A")).unwrap();
        let At::Dir(i) = a else { panic!() };
        assert_eq!(t.dirs[i as usize].files.len(), 12);
        assert_eq!(t.dirs[i as usize].small.0, 28);
        assert_eq!(t.path(t.biggest(1)[0]), d.join("raiz.mp4"));

        // Tirar um arquivo e uma pasta acerta as contas de todas as de cima.
        let f = t.find(&d.join("a/b/c/fundo.zip")).unwrap();
        assert_eq!(t.path(f), d.join("a").join("b").join("c").join("fundo.zip"));
        t.forget(f);
        assert_eq!((t.dirs[0].size, t.dirs[0].count, t.size(a)), (300_000 + small, 41, small));
        t.forget(a);
        assert_eq!((t.dirs[0].size, t.dirs[0].count), (300_000, 1));
        assert!(t.find(&d.join("a")).is_none());
        drop(t);
        std::fs::remove_dir_all(&d).unwrap();
    }
    #[test]
    fn nao_segue_links() {
        let d = place("links");
        std::fs::create_dir_all(d.join("real")).unwrap();
        std::fs::write(d.join("real/x.bin"), vec![1; 1000]).unwrap();
        // Uma junção para a própria raiz daria voltas sem fim.
        let ok = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(d.join("volta")).arg(&d).output().unwrap();
        assert!(ok.status.success());
        assert_eq!(wait(&d).tree().dirs[0].size, 1000);
        std::fs::remove_dir(d.join("volta")).unwrap();
        std::fs::remove_dir_all(&d).unwrap();
    }
    /// Num disco de verdade; à mão: `cargo test --release -p smooth-disk -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn disco_inteiro() {
        let t = std::time::Instant::now();
        let s = wait(Path::new("C:\\"));
        let x = s.tree();
        println!("{} arquivos, {} pastas, {} GB, {} sem permissão, {:.1} s", x.dirs[0].count, x.dirs.len(), x.dirs[0].size >> 30, x.denied, t.elapsed().as_secs_f32());
    }
    #[test]
    fn parar_no_meio() {
        let s = Scan::start(std::env::temp_dir(), || {});
        s.stop();
        let t = std::time::Instant::now();
        while !s.done() {
            assert!(t.elapsed().as_secs() < 10);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }
}
