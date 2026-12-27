//! Uma rodada de cópia. A ordem dos passos é o que protege: o arquivo novo só entra no lugar depois
//! de inteiro, gravado e conferido, e o que ele troca vai antes para `Versoes`. Parar em qualquer
//! ponto deixa no destino a versão velha ou a nova, nunca meia, e `mend` acerta o resto na próxima.
//! Da origem, aqui só se lê.
use crate::names::{key, long, read_stamp, stamp, DAY};
use crate::walk::{self, Tree, AWAY};
use smooth_base::tr;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File, FileTimes};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Instant;
use windows::core::HSTRING;
use windows::Win32::Security::Cryptography::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN};

pub const NOW: &str = "Atual";
pub const OLD: &str = "Versoes";
pub const LOG: &str = "Rodadas";
const WORK: &str = "Andamento";
const MARK: &str = "smooth-backup.txt";
const HALF: &str = "smooth-backup.novo";
const DYING: &str = ".apagando";
const PART: &str = "parcial";

/// O que a rodada pergunta ao mundo. Os testes trocam para puxar o disco da tomada no meio.
pub trait World: Send + Sync {
    /// Chamado antes de cada passo que muda ou confere o destino.
    fn step(&self) -> io::Result<()> {
        Ok(())
    }
    fn room(&self, p: &Path) -> Option<Room> {
        crate::place::room(p)
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Room {
    pub free: u64,
    pub total: u64,
    /// O menor pedaço que um arquivo ocupa.
    pub unit: u64,
    /// O maior arquivo que cabe.
    pub most: u64,
}

#[derive(Clone, Default, Debug)]
pub struct Prog {
    pub moving: bool,
    pub files: (u64, u64),
    pub bytes: (u64, u64),
    pub name: String,
}
#[derive(Default)]
pub struct Ctl {
    pub stop: AtomicBool,
    pub at: Mutex<Prog>,
}
impl Ctl {
    fn halted(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}

/// Quem é o dono da pasta no destino, e de onde veio cada uma das que estão em `Atual`.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Mark {
    pub id: String,
    pub folders: Vec<(String, PathBuf)>,
}
impl Mark {
    pub fn read(root: &Path) -> Option<Mark> {
        let s = fs::read_to_string(root.join(MARK)).ok()?;
        let mut m = Mark::default();
        for l in s.lines() {
            if let Some(v) = l.strip_prefix("id=") {
                m.id = v.into();
            } else if let Some((n, p)) = l.strip_prefix("pasta=").and_then(|v| v.split_once('\t')) {
                m.folders.push((n.into(), p.into()));
            }
        }
        (!m.id.is_empty()).then_some(m)
    }
    fn write(&self, w: &dyn World, root: &Path) -> io::Result<()> {
        let mut s = format!("Smooth Backup 1\r\nid={}\r\n", self.id);
        for (n, p) in &self.folders {
            s += &format!("pasta={n}\t{}\r\n", p.display());
        }
        let new = root.join(HALF);
        w.step()?;
        let mut f = File::create(&new)?;
        f.write_all(s.as_bytes())?;
        f.sync_all()?;
        drop(f);
        w.step()?;
        fs::rename(&new, root.join(MARK))
    }
    pub fn label(&self, p: &Path) -> Option<&str> {
        self.folders.iter().find(|f| key(&f.1) == key(p)).map(|f| f.0.as_str())
    }
    /// O nome da pasta em `Atual`. Uma de outro lugar com o mesmo nome ganha um número: as duas não se misturam.
    fn name(&mut self, root: &Path, p: &Path) -> String {
        if let Some(n) = self.label(p) {
            return n.into();
        }
        let plain = match p.file_name() {
            Some(n) => n.to_string_lossy().into_owned(),
            None => format!("Disco {}", p.to_string_lossy().chars().filter(|c| c.is_alphanumeric()).collect::<String>()),
        };
        let taken = |n: &str| self.folders.iter().any(|f| f.0.to_lowercase() == n.to_lowercase()) || fs::symlink_metadata(root.join(NOW).join(n)).is_ok();
        let n = (1..).map(|i| if i == 1 { plain.clone() } else { format!("{plain} ({i})") }).find(|n| !taken(n)).unwrap();
        self.folders.push((n.clone(), p.into()));
        n
    }
}
pub fn new_id() -> String {
    let mut b = [0u8; 16];
    let _ = unsafe { BCryptGenRandom(None, &mut b, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
    b.iter().map(|b| format!("{b:02x}")).collect()
}
/// O que há no lugar onde a cópia ficaria.
#[derive(Clone, Debug, PartialEq)]
pub enum Found {
    Nothing,
    Ours(Mark),
    /// Uma pasta com este nome que não é nossa.
    Alien,
}
pub fn look(root: &Path) -> io::Result<Found> {
    let root = long(root);
    if let Some(m) = Mark::read(&root) {
        return Ok(Found::Ours(m));
    }
    match fs::read_dir(&root) {
        // Uma primeira vez cortada antes de a marca ganhar o nome certo ainda é nada.
        Ok(mut d) => Ok(if d.any(|e| e.is_ok_and(|e| e.file_name() != HALF)) { Found::Alien } else { Found::Nothing }),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Found::Nothing),
        Err(e) => Err(e),
    }
}

pub struct Ask<'a> {
    /// `...\Smooth Backup\<computador>`.
    pub root: &'a Path,
    pub id: &'a str,
    /// A primeira vez: só então a pasta pode ser criada. Depois, não achar é o disco errado.
    pub fresh: bool,
    pub folders: &'a [PathBuf],
    pub skip: &'a [String],
    /// Dias; `None` guarda para sempre.
    pub keep: Option<i64>,
    pub check: bool,
    /// Pastas em que a pessoa confirmou que mais da metade sumiu mesmo.
    pub allow: &'a [PathBuf],
    pub now: i64,
    /// Cede a vez a tudo o que a pessoa estiver fazendo.
    pub calm: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub enum End {
    Done,
    Stopped,
    /// O destino não está mais lá, ou nunca esteve.
    Away,
    /// Não é a cópia deste programa neste computador.
    Alien,
    /// Outra cópia está gravando no mesmo lugar.
    Busy,
    Full { need: u64, free: u64 },
    Bad(String),
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sum {
    pub new: u64,
    pub changed: u64,
    pub gone: u64,
    pub bytes: u64,
    pub missed: u64,
    pub cloud: u64,
    pub links: u64,
    pub secs: u64,
    /// Quantos arquivos ficaram guardados ao todo.
    pub files: u64,
    /// Segundos desde a primeira rodada, em que cada espera conta no máximo `STEP`. É por ele que as
    /// versões vencem: um relógio que pula anos não leva todas embora.
    pub age: Option<i64>,
    /// Chegou ao fim.
    pub whole: bool,
}
impl Sum {
    pub fn still(&self) -> bool {
        self.new + self.changed + self.gone + self.missed == 0
    }
    fn line(&self) -> String {
        let how = if self.whole { "completa" } else { "interrompida" };
        format!(
            "fim\t{how}\tnovos={}\ttrocados={}\tapagados={}\tbytes={}\tfalhas={}\tnuvem={}\tlinks={}\tsegundos={}\tarquivos={}{}\r\n",
            self.new,
            self.changed,
            self.gone,
            self.bytes,
            self.missed,
            self.cloud,
            self.links,
            self.secs,
            self.files,
            self.age.map(|a| format!("\tidade={a}")).unwrap_or_default()
        )
    }
    fn read(l: &str) -> Option<Sum> {
        let mut p = l.strip_prefix("fim\t")?.split('\t');
        let mut s = Sum { whole: p.next()? == "completa", ..Default::default() };
        for (k, v) in p.filter_map(|x| x.split_once('=')) {
            let to = match k {
                "novos" => &mut s.new,
                "trocados" => &mut s.changed,
                "apagados" => &mut s.gone,
                "bytes" => &mut s.bytes,
                "falhas" => &mut s.missed,
                "nuvem" => &mut s.cloud,
                "links" => &mut s.links,
                "segundos" => &mut s.secs,
                "arquivos" => &mut s.files,
                "idade" => {
                    s.age = v.parse().ok();
                    continue;
                }
                _ => continue,
            };
            *to = v.parse().ok()?;
        }
        Some(s)
    }
}
#[derive(Clone, Debug)]
pub struct Held {
    pub path: PathBuf,
    pub gone: u64,
    pub total: u64,
}
#[derive(Clone, Debug)]
pub struct Outcome {
    pub end: End,
    pub sum: Sum,
    pub stamp: Option<String>,
    pub missed: Vec<(PathBuf, String)>,
    /// Pastas não mexidas: sumiu mais da metade, e a pessoa ainda não confirmou.
    pub held: Vec<Held>,
    /// Pastas que não abriram: a cópia delas fica como está.
    pub shut: Vec<(PathBuf, String)>,
    /// Quanto há em cada pasta escolhida.
    pub sizes: Vec<(PathBuf, u64, u64)>,
}

pub fn reason(e: &io::Error) -> String {
    match e.raw_os_error() {
        Some(32 | 33) => tr!("em uso por outro programa").into(),
        Some(5) => tr!("sem permissão").into(),
        Some(2 | 3) => tr!("não está mais lá").into(),
        Some(23 | 1117) => tr!("o disco não conseguiu ler").into(),
        Some(123 | 206 | 161) => tr!("o nome não é aceito").into(),
        Some(223) => tr!("grande demais para este disco").into(),
        Some(362..=404) => tr!("está só na nuvem").into(),
        _ => e.to_string(),
    }
}
/// O que fazer depois de um erro.
enum Stop {
    /// Só este arquivo fica de fora.
    Miss(String),
    Halt(End),
}
type Step<T> = std::result::Result<T, Stop>;
fn miss<T>(r: io::Result<T>) -> Step<T> {
    r.map_err(|e| Stop::Miss(reason(&e)))
}

/// A folga é do FAT, que só guarda segundos pares.
pub fn same(size: u64, time: u64, b: &walk::File) -> bool {
    size == b.size && time.abs_diff(b.time) <= 20_000_000
}
fn attr(p: &Path, a: u32) -> io::Result<()> {
    let keep = a & (FILE_ATTRIBUTE_READONLY | FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM | FILE_ATTRIBUTE_ARCHIVE).0;
    let a = if keep == 0 { FILE_ATTRIBUTE_NORMAL } else { FILE_FLAGS_AND_ATTRIBUTES(keep) };
    unsafe { SetFileAttributesW(&HSTRING::from(p.as_os_str()), a) }.map_err(raw)
}
fn raw(e: windows::core::Error) -> io::Error {
    io::Error::from_raw_os_error(e.code().0 & 0xffff)
}
/// Muda de lugar sem nunca passar por cima do que já existe.
pub fn shift(a: &Path, b: &Path) -> io::Result<()> {
    unsafe { MoveFileExW(&HSTRING::from(a.as_os_str()), &HSTRING::from(b.as_os_str()), MOVE_FILE_FLAGS(0)) }.map_err(raw)
}
/// Apaga um arquivo que o próprio programa fez.
pub fn unmake(p: &Path) -> io::Result<()> {
    let _ = attr(p, 0);
    fs::remove_file(p)
}
fn real_dir(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink())
}

pub struct Hash(BCRYPT_HASH_HANDLE);
impl Hash {
    pub fn new() -> Hash {
        let mut h = BCRYPT_HASH_HANDLE::default();
        let _ = unsafe { BCryptCreateHash(BCRYPT_SHA256_ALG_HANDLE, &mut h, None, None, 0) };
        Hash(h)
    }
    fn add(&mut self, b: &[u8]) {
        let _ = unsafe { BCryptHashData(self.0, b, 0) };
    }
    /// `None` se a conta falhou: nunca serve de prova.
    fn end(self) -> Option<[u8; 32]> {
        let mut o = [0; 32];
        unsafe { BCryptFinishHash(self.0, &mut o, 0) }.is_ok().then_some(o)
    }
}
impl Drop for Hash {
    fn drop(&mut self) {
        let _ = unsafe { BCryptDestroyHash(self.0) };
    }
}
const BLOCK: usize = 1 << 20;
/// Um bloco alinhado, como a leitura direto do disco pede.
pub struct Block(Vec<u8>, usize);
impl Block {
    pub fn new() -> Block {
        let v = vec![0u8; BLOCK + 4096];
        let at = v.as_ptr().align_offset(4096);
        Block(v, at)
    }
    pub fn get(&mut self) -> &mut [u8] {
        &mut self.0[self.1..self.1 + BLOCK]
    }
}
/// A conta do que está mesmo no disco, sem passar pela memória do Windows quando ele deixa.
fn hash_of(p: &Path, buf: &mut Block, go: &dyn Fn() -> io::Result<()>) -> io::Result<Option<[u8; 32]>> {
    let mut f = File::options().read(true).custom_flags(FILE_FLAG_NO_BUFFERING.0 | FILE_FLAG_SEQUENTIAL_SCAN.0).open(p).or_else(|_| File::open(p))?;
    let mut h = Hash::new();
    loop {
        go()?;
        let n = f.read(buf.get())?;
        if n == 0 {
            return Ok(h.end());
        }
        h.add(&buf.get()[..n]);
    }
}
/// Copia um arquivo para um nome que ainda não existe, e só diz que deu certo com ele inteiro no disco.
/// `Ok(None)`: mudou enquanto era lido.
pub fn copy(from: &Path, to: &Path, check: bool, buf: &mut Block, go: &dyn Fn() -> io::Result<()>, more: &mut dyn FnMut(u64)) -> std::result::Result<Option<u64>, (bool, io::Error)> {
    // O primeiro valor do erro: se foi no destino.
    let (src, dst) = (|e| (false, e), |e| (true, e));
    let mut f = File::options().read(true).custom_flags(FILE_FLAG_SEQUENTIAL_SCAN.0).open(from).map_err(src)?;
    let was = f.metadata().map_err(src)?;
    go().map_err(dst)?;
    let mut o = File::options().write(true).create_new(true).open(to).map_err(dst)?;
    let mut h = check.then(Hash::new);
    let mut sum = 0;
    loop {
        let n = f.read(buf.get()).map_err(src)?;
        if n == 0 {
            break;
        }
        go().map_err(dst)?;
        let b = &buf.get()[..n];
        o.write_all(b).map_err(dst)?;
        if let Some(h) = &mut h {
            h.add(b);
        }
        sum += n as u64;
        more(n as u64);
    }
    let is = f.metadata().map_err(src)?;
    if sum != is.len() || is.len() != was.len() || is.last_write_time() != was.last_write_time() {
        return Ok(None);
    }
    o.set_times(FileTimes::new().set_modified(is.modified().map_err(src)?)).map_err(dst)?;
    go().map_err(dst)?;
    // Antes do rename: um nome certo com o conteúdo ainda na memória seria uma cópia falsa se faltasse luz.
    o.sync_all().map_err(dst)?;
    drop(o);
    go().map_err(dst)?;
    let done = fs::symlink_metadata(to).map_err(dst)?;
    let bad = || dst(io::Error::other(tr!("a cópia não saiu igual")));
    if done.len() != sum {
        return Err(bad());
    }
    if let Some(h) = h {
        let want = h.end();
        if want.is_none() || hash_of(to, buf, go).map_err(dst)? != want {
            return Err(bad());
        }
    }
    attr(to, is.file_attributes()).map_err(dst)?;
    Ok(Some(sum))
}

struct Item {
    src: PathBuf,
    /// Já com o nome da pasta na frente.
    rel: PathBuf,
    size: u64,
    old: bool,
}
struct Job<'a> {
    w: &'a dyn World,
    ctl: &'a Ctl,
    root: PathBuf,
    ask: &'a Ask<'a>,
    /// `Versoes\<data>` desta rodada.
    old: PathBuf,
    log: Option<File>,
    made: HashSet<PathBuf>,
    out: Outcome,
    buf: Block,
    turn: u64,
}

/// Baixa a prioridade desta thread, no processador e no disco.
fn calm(on: bool) {
    if on {
        let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN) };
    }
}
/// Faz uma rodada inteira. Não mostra nada nem pergunta: devolve o que aconteceu.
pub fn run(w: &dyn World, a: &Ask, ctl: &Ctl) -> Outcome {
    let begin = Instant::now();
    calm(a.calm);
    let mut j = Job {
        w,
        ctl,
        root: long(a.root),
        ask: a,
        old: PathBuf::new(),
        log: None,
        made: HashSet::new(),
        out: Outcome { end: End::Done, sum: Sum::default(), stamp: None, missed: vec![], held: vec![], shut: vec![], sizes: vec![] },
        buf: Block::new(),
        turn: 0,
    };
    let end = match j.go() {
        Ok(()) => End::Done,
        Err(Stop::Halt(e)) => e,
        Err(Stop::Miss(s)) => End::Bad(s),
    };
    j.out.sum.secs = begin.elapsed().as_secs();
    j.out.sum.missed = j.out.missed.len() as u64;
    j.out.sum.whole = end == End::Done;
    if let Some(mut f) = j.log.take() {
        // Sem esta linha, a próxima rodada trata esta como interrompida.
        let _ = w.step().and_then(|_| f.write_all(j.out.sum.line().as_bytes())).and_then(|_| f.sync_all());
    }
    j.out.end = end;
    if j.out.end == End::Done {
        let _ = j.quiet();
    }
    j.out
}

impl Job<'_> {
    fn alive(&self) -> bool {
        self.w.step().is_ok() && Mark::read(&self.root).is_some_and(|m| m.id == self.ask.id)
    }
    /// Um erro do lado do destino: acabou o espaço, o disco saiu, ou foi só este arquivo.
    fn fate(&self, e: io::Error) -> Stop {
        if e.kind() == io::ErrorKind::Interrupted && self.ctl.halted() {
            return Stop::Halt(End::Stopped);
        }
        if matches!(e.raw_os_error(), Some(39 | 112)) {
            return Stop::Halt(End::Full { need: 0, free: self.w.room(&self.root).map_or(0, |r| r.free) });
        }
        if !self.alive() {
            return Stop::Halt(End::Away);
        }
        Stop::Miss(reason(&e))
    }
    fn on<T>(&self, r: io::Result<T>) -> Step<T> {
        r.map_err(|e| self.fate(e))
    }
    /// O mesmo, para o que a rodada toda precisa: sem isso não há como seguir.
    fn must<T>(&self, r: io::Result<T>) -> Step<T> {
        self.on(r).map_err(|s| match s {
            Stop::Miss(s) => Stop::Halt(End::Bad(s)),
            s => s,
        })
    }
    fn pause(&self) -> Step<()> {
        if self.ctl.halted() { Err(Stop::Halt(End::Stopped)) } else { Ok(()) }
    }
    fn mkdir(&mut self, p: &Path) -> io::Result<()> {
        if !self.made.contains(p) {
            self.w.step()?;
            fs::create_dir_all(p)?;
            self.made.insert(p.into());
        }
        Ok(())
    }
    fn note(&mut self, what: &str, rel: &Path, tail: &str) -> io::Result<()> {
        let rel = rel.to_string_lossy().replace(['\t', '\r', '\n'], " ");
        self.w.step()?;
        self.log.as_mut().map_or(Ok(()), |f| f.write_all(format!("{what}\t{rel}\t{tail}\r\n").as_bytes()))
    }

    fn go(&mut self) -> Step<()> {
        let a = self.ask;
        let mut mark = match self.w.step().and_then(|_| look(&self.root)) {
            Ok(Found::Ours(m)) if m.id == a.id => m,
            Ok(Found::Nothing) if a.fresh => Mark { id: a.id.into(), folders: vec![] },
            Ok(Found::Ours(_) | Found::Alien) => return Err(Stop::Halt(End::Alien)),
            _ => return Err(Stop::Halt(End::Away)),
        };
        if mark.folders.is_empty() && !self.root.join(MARK).exists() {
            let r = fs::create_dir_all(&self.root).and_then(|_| mark.write(self.w, &self.root));
            // Aqui ainda não há marca para `fate` procurar.
            r.map_err(|e| Stop::Halt(End::Bad(reason(&e))))?;
        }
        for d in [NOW, OLD, LOG, WORK] {
            let p = self.root.join(d);
            let r = self.mkdir(&p);
            self.must(r)?;
            // Um link aqui levaria a gravar, e a apagar, em outro lugar.
            if !real_dir(&p) {
                return Err(Stop::Halt(if self.alive() { End::Alien } else { End::Away }));
            }
        }
        // Presa até o fim da rodada: duas cópias ao mesmo tempo se atrapalhariam.
        let lock = File::options().write(true).create(true).truncate(false).share_mode(0).open(self.root.join(WORK).join("trava"));
        let _lock = match lock {
            Err(e) if e.raw_os_error() == Some(32) => return Err(Stop::Halt(End::Busy)),
            r => self.must(r)?,
        };
        let r = readme(self.w, &self.root);
        self.must(r)?;
        let r = mend(self.w, &self.root);
        self.must(r)?;

        // Primeiro só olha, tudo; daqui sai o plano.
        let known = mark.clone();
        let names: Vec<PathBuf> = a.folders.iter().map(|p| mark.name(&self.root, p).into()).collect();
        if mark != known {
            let r = mark.write(self.w, &self.root);
            self.must(r)?;
        }
        let mut plan: Vec<(Tree, Tree, PathBuf, PathBuf)> = vec![];
        for (src, name) in a.folders.iter().zip(names) {
            self.pause()?;
            self.ctl.at.lock().unwrap().name = src.file_name().unwrap_or(src.as_os_str()).to_string_lossy().into_owned();
            let (from, to) = (long(src), self.root.join(NOW).join(&name));
            let r = self.mkdir(&to);
            self.must(r)?;
            let (new, now) = std::thread::scope(|s| {
                let now = s.spawn(|| {
                    calm(a.calm);
                    walk::walk(&to, a.skip, &self.ctl.stop)
                });
                (walk::walk(&from, a.skip, &self.ctl.stop), now.join().unwrap())
            });
            self.pause()?;
            // O que já está guardado precisa ser lido inteiro, senão pareceria faltar.
            let now = self.must(now)?;
            if let Some((_, e)) = now.denied.into_iter().next() {
                return Err(self.must::<()>(Err(e)).unwrap_err());
            }
            let now = Tree { denied: vec![], ..now };
            let new = match new {
                Ok(t) => t,
                Err(e) => {
                    self.out.shut.push((src.clone(), reason(&e)));
                    self.out.missed.push((name, reason(&e)));
                    continue;
                }
            };
            self.out.sizes.push((src.clone(), new.files.len() as u64, new.bytes));
            let gone = now.files.keys().filter(|k| !new.files.contains_key(*k) && !new.hides(k)).count() as u64;
            let total = now.files.len() as u64;
            if gone * 2 > total && !a.allow.contains(src) {
                self.out.held.push(Held { path: src.clone(), gone, total });
                self.out.missed.push((name, tr!("mais da metade sumiu, e a cópia não foi mexida").into()));
                continue;
            }
            plan.push((new, now, from, name));
        }
        self.clean()?;

        let room = self.w.room(&self.root);
        let (mut items, mut gone, mut dirs, mut spare) = (vec![], vec![], vec![], vec![]);
        for (new, now, from, name) in &plan {
            self.out.sum.cloud += new.cloud;
            self.out.sum.links += new.links;
            self.out.sum.files += new.files.len() as u64;
            for (p, e) in &new.denied {
                self.out.missed.push((name.join(p), reason(e)));
            }
            for p in &new.twins {
                self.out.missed.push((name.join(p), tr!("há outro com o mesmo nome, só com outras maiúsculas").into()));
            }
            for (k, f) in &new.files {
                let old = now.files.get(k);
                if old.is_some_and(|o| same(o.size, o.time, f)) {
                    continue;
                }
                let rel = name.join(&f.rel);
                if now.hides(k) {
                    self.out.missed.push((rel, tr!("no destino há um atalho no lugar dele").into()));
                } else if room.is_some_and(|r| f.size > r.most) {
                    self.out.missed.push((rel, tr!("grande demais para este disco").into()));
                } else {
                    items.push(Item { src: from.join(&f.rel), rel, size: f.size, old: old.is_some() });
                }
            }
            gone.extend(now.files.iter().filter(|(k, _)| !new.files.contains_key(*k) && !new.hides(k)).map(|(_, f)| (name.join(&f.rel), f.size)));
            dirs.extend(new.dirs.iter().filter(|(k, _)| !now.dirs.contains_key(*k) && !now.hides(k)).map(|(_, d)| name.join(d)));
            // As de dentro primeiro.
            spare.extend(now.dirs.iter().rev().filter(|(k, _)| !new.dirs.contains_key(*k) && !new.hides(k)).map(|(_, d)| name.join(d)));
        }
        let unit = room.map_or(4096, |r| r.unit.max(1));
        let need: u64 = items.iter().map(|i| i.size.div_ceil(unit) * unit).sum::<u64>() + (dirs.len() + items.len()) as u64 * 1024;
        if let Some(r) = room.filter(|r| !items.is_empty() && need + SPARE > r.free) {
            return Err(Stop::Halt(End::Full { need: need + SPARE, free: r.free }));
        }

        let logs = self.root.join(LOG);
        let past = rounds(&self.root);
        let last = past.last();
        // Se o relógio andou para trás, a ordem das rodadas ainda vale.
        let at = last.map_or(a.now, |l| a.now.max(l.t + 1));
        self.out.sum.age = last.map_or(Some(0), |l| Some(l.sum.as_ref()?.age? + (at - l.t).min(STEP)));
        let name = stamp(at);
        self.old = self.root.join(OLD).join(&name);
        let r = self.w.step().and_then(|_| File::options().append(true).create_new(true).open(logs.join(format!("{name}.txt"))));
        self.log = Some(self.must(r)?);
        self.out.stamp = Some(name.clone());
        let r = self.log.as_mut().unwrap().write_all(format!("Smooth Backup\t{name}\r\n").as_bytes());
        self.must(r)?;

        *self.ctl.at.lock().unwrap() = Prog { moving: true, files: (0, items.len() as u64), bytes: (0, items.iter().map(|i| i.size).sum()), name: String::new() };
        for (p, why) in std::mem::take(&mut self.out.missed) {
            self.fail(p, why)?;
        }
        for (rel, size) in gone {
            self.pause()?;
            match self.retire(&rel, "apagado", size) {
                Ok(()) => self.out.sum.gone += 1,
                Err(Stop::Miss(s)) => self.fail(rel, s)?,
                Err(e) => return Err(e),
            }
        }
        // Só sai pasta vazia: `remove_dir` não apaga nada que tenha algo dentro.
        for d in spare {
            let r = self.w.step();
            self.must(r)?;
            let p = self.root.join(NOW).join(d);
            let _ = fs::remove_dir(&p);
            self.made.remove(&p);
        }
        for d in dirs {
            let r = self.mkdir(&self.root.join(NOW).join(&d));
            match self.on(r) {
                Err(Stop::Miss(s)) => self.fail(d, s)?,
                r => r?,
            }
        }
        for i in items {
            self.pause()?;
            self.ctl.at.lock().unwrap().name = i.rel.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let was = self.ctl.at.lock().unwrap().bytes.0;
            match self.put(&i) {
                Ok(()) => {}
                Err(Stop::Miss(s)) => self.fail(i.rel, s)?,
                Err(e) => return Err(e),
            }
            let mut p = self.ctl.at.lock().unwrap();
            p.files.0 += 1;
            p.bytes.0 = was + i.size;
        }
        Ok(())
    }
    fn fail(&mut self, rel: PathBuf, why: String) -> Step<()> {
        let r = self.note("nao copiado", &rel, &why);
        self.out.missed.push((rel, why));
        self.must(r)
    }
    /// Tira de `Atual` e põe em `Versoes`. A intenção é anotada antes, para a próxima rodada entender.
    fn retire(&mut self, rel: &Path, what: &str, size: u64) -> Step<()> {
        let to = self.old.join(rel);
        let r = self.mkdir(to.parent().unwrap()).and_then(|_| self.note(what, rel, &size.to_string())).and_then(|_| self.w.step()).and_then(|_| shift(&self.root.join(NOW).join(rel), &to));
        self.on(r)
    }
    fn put(&mut self, i: &Item) -> Step<()> {
        for again in [true, false] {
            // O que a lista da pasta disse pode estar velho: vale o que o arquivo diz agora.
            let m = miss(fs::symlink_metadata(&i.src))?;
            if m.file_type().is_symlink() || m.is_dir() {
                return Err(Stop::Miss(tr!("mudou durante a cópia").into()));
            }
            if m.file_attributes() & AWAY != 0 {
                return Err(Stop::Miss(tr!("está só na nuvem").into()));
            }
            let to = self.root.join(NOW).join(&i.rel);
            if i.old && fs::symlink_metadata(&to).is_ok_and(|o| same(o.len(), o.last_write_time(), &walk::File { rel: PathBuf::new(), size: m.len(), time: m.last_write_time() })) {
                return Ok(());
            }
            self.turn += 1;
            let tmp = self.root.join(WORK).join(format!("{}.{PART}", self.turn));
            let (w, ctl) = (self.w, self.ctl);
            let go = || if ctl.halted() { Err(walk::halted()) } else { w.step() };
            let from = ctl.at.lock().unwrap().bytes.0;
            let r = copy(&i.src, &tmp, self.ask.check, &mut self.buf, &go, &mut |n| ctl.at.lock().unwrap().bytes.0 += n);
            let r = match r {
                Ok(Some(n)) => self.place(i, &tmp, &to).map(|_| Some(n)),
                Ok(None) => Ok(None),
                Err((true, e)) => Err(self.fate(e)),
                Err((false, e)) => Err(Stop::Miss(reason(&e))),
            };
            match r {
                Ok(Some(n)) => {
                    self.out.sum.bytes += n;
                    *(if i.old { &mut self.out.sum.changed } else { &mut self.out.sum.new }) += 1;
                    return Ok(());
                }
                r => {
                    // Se nem isto der, `mend` tira na próxima.
                    if self.w.step().is_ok() {
                        let _ = unmake(&tmp);
                    }
                    ctl.at.lock().unwrap().bytes.0 = from;
                    r?;
                    if !again {
                        return Err(Stop::Miss(tr!("mudou durante a cópia").into()));
                    }
                }
            }
        }
        Ok(())
    }
    /// A versão velha sai e a nova, já conferida, entra. Se a nova não entrar, a velha volta.
    fn place(&mut self, i: &Item, tmp: &Path, to: &Path) -> Step<()> {
        let r = self.mkdir(to.parent().unwrap());
        self.on(r)?;
        if i.old {
            self.retire(&i.rel, "trocado", i.size)?;
        } else {
            let r = self.note("novo", &i.rel, &i.size.to_string());
            self.on(r)?;
        }
        let r = self.w.step().and_then(|_| shift(tmp, to));
        if r.is_err() && i.old && self.w.step().is_ok() {
            let _ = shift(&self.old.join(&i.rel), to);
        }
        self.on(r)
    }

    /// Tira as versões que passaram do prazo, contado até a última rodada completa.
    fn clean(&mut self) -> Step<()> {
        let dir = self.root.join(OLD);
        let past = rounds(&self.root);
        let age = |r: &Round| r.sum.as_ref().and_then(|s| s.age);
        let last = past.iter().rfind(|r| r.sum.as_ref().is_some_and(|s| s.whole)).and_then(age);
        let over = |name: &str| {
            let was = past.iter().find(|r| r.stamp == name).and_then(age);
            read_stamp(name).is_some() && was.zip(last).zip(self.ask.keep).is_some_and(|((was, last), keep)| last - was > keep * DAY)
        };
        let r = fs::read_dir(&dir);
        for e in self.must(r)?.flatten() {
            self.pause()?;
            let name = e.file_name().to_string_lossy().into_owned();
            let half = name.strip_suffix(DYING).and_then(read_stamp).is_some();
            let old = over(&name);
            if !half && !old {
                continue;
            }
            // Troca o nome antes: pela metade, não pode passar por uma pasta de versões inteira.
            let mut p = e.path();
            if old {
                let to = dir.join(name + DYING);
                if self.w.step().and_then(|_| shift(&p, &to)).is_err() {
                    continue;
                }
                p = to;
            }
            let r = wipe(self.w, &self.root, self.ask.id, &p);
            if r.is_err() && !self.alive() {
                return Err(Stop::Halt(End::Away));
            }
        }
        Ok(())
    }
    /// De rodadas seguidas sem nenhuma mudança fica só a mais nova: de hora em hora seriam milhares.
    fn quiet(&self) -> io::Result<()> {
        if !self.out.sum.still() {
            return Ok(());
        }
        let v = rounds(&self.root);
        let still = |r: &Round| r.sum.as_ref().is_some_and(|s| s.whole && s.still());
        for r in v.iter().rev().skip(1).take_while(|r| still(r)) {
            self.w.step()?;
            fs::remove_file(self.root.join(LOG).join(format!("{}.txt", r.stamp)))?;
        }
        Ok(())
    }
}
/// Quanto uma espera entre rodadas conta, no máximo, para o prazo das versões.
const STEP: i64 = 7 * DAY;
/// O espaço que sempre sobra no destino.
const SPARE: u64 = 32 << 20;

/// Este caminho é uma pasta de versões já marcada para sair, dentro de uma cópia que é mesmo nossa.
fn mine(root: &Path, id: &str, p: &Path) -> bool {
    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let old = root.join(OLD);
    !id.is_empty()
        && Mark::read(root).is_some_and(|m| m.id == id)
        && p.parent() == Some(&old)
        && name.strip_suffix(DYING).and_then(read_stamp).is_some()
        && real_dir(root)
        && real_dir(&old)
        && real_dir(p)
}
fn wipe(w: &dyn World, root: &Path, id: &str, p: &Path) -> io::Result<()> {
    fn go(w: &dyn World, p: &Path) -> io::Result<()> {
        for e in fs::read_dir(p)? {
            let e = e?;
            let (p, t) = (e.path(), e.file_type()?);
            w.step()?;
            if t.is_symlink() {
                // Sai o link, nunca o que ele aponta.
                fs::remove_dir(&p).or_else(|_| fs::remove_file(&p))?;
            } else if t.is_dir() {
                go(w, &p)?;
            } else {
                unmake(&p)?;
            }
        }
        w.step()?;
        fs::remove_dir(p)
    }
    if !mine(root, id, p) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    go(w, p)
}

/// Acerta o que uma rodada interrompida deixou: a versão que saiu de `Atual` sem a nova ter entrado
/// volta para o lugar, e os pedaços de cópia somem.
fn mend(w: &dyn World, root: &Path) -> io::Result<()> {
    for e in fs::read_dir(root.join(WORK))?.flatten() {
        let p = e.path();
        if e.file_type()?.is_file() && p.extension().is_some_and(|x| x == PART) {
            w.step()?;
            unmake(&p)?;
        }
    }
    let past = rounds(root);
    let age = past.iter().filter_map(|r| r.sum.as_ref()?.age).max();
    for r in past.into_iter().filter(|r| r.sum.is_none()) {
        let log = root.join(LOG).join(format!("{}.txt", r.stamp));
        let old = root.join(OLD).join(&r.stamp);
        let mut sum = Sum { age: age.or(Some(0)), ..Default::default() };
        let mut gone = HashSet::new();
        for l in lines(&log)? {
            match l.0.as_str() {
                "novo" if root.join(NOW).join(&l.1).is_file() => sum.new += 1,
                "apagado" => {
                    gone.insert(key(Path::new(&l.1)));
                }
                "nao copiado" => sum.missed += 1,
                _ => {}
            }
        }
        if real_dir(&old) {
            let t = walk::walk(&old, &[], &AtomicBool::new(false))?;
            for (k, f) in &t.files {
                if gone.contains(k) {
                    sum.gone += 1;
                    continue;
                }
                let to = root.join(NOW).join(&f.rel);
                if fs::symlink_metadata(&to).is_err() {
                    w.step()?;
                    if fs::create_dir_all(to.parent().unwrap()).and_then(|_| shift(&old.join(&f.rel), &to)).is_ok() {
                        continue;
                    }
                }
                sum.changed += 1;
            }
        }
        w.step()?;
        let mut f = File::options().read(true).append(true).open(&log)?;
        // A última linha pode ter ficado pela metade.
        let mut end = [0];
        let torn = f.seek(SeekFrom::End(-1)).is_ok() && f.read_exact(&mut end).is_ok() && end[0] != b'\n';
        f.write_all(format!("{}{}", if torn { "\r\n" } else { "" }, sum.line()).as_bytes())?;
        f.sync_all()?;
    }
    Ok(())
}

#[derive(Clone, Debug)]
pub struct Round {
    pub stamp: String,
    pub t: i64,
    /// Sem ele, a rodada foi cortada e ainda não consertada.
    pub sum: Option<Sum>,
}
/// Da mais velha para a mais nova.
pub fn rounds(root: &Path) -> Vec<Round> {
    let mut v: Vec<Round> = fs::read_dir(long(root).join(LOG))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            let stamp = p.file_name()?.to_str()?.strip_suffix(".txt")?.to_string();
            let t = read_stamp(&stamp)?;
            Some(Round { stamp, t, sum: tail(&p) })
        })
        .collect();
    v.sort_by_key(|r| r.t);
    v
}
/// Só o fim do índice, que diz como a rodada acabou.
fn tail(p: &Path) -> Option<Sum> {
    let mut f = File::open(p).ok()?;
    let n = f.metadata().ok()?.len();
    f.seek(SeekFrom::Start(n.saturating_sub(1024))).ok()?;
    let mut b = vec![];
    f.read_to_end(&mut b).ok()?;
    let s = String::from_utf8_lossy(&b);
    Sum::read(s.strip_suffix("\r\n")?.rsplit("\r\n").next()?)
}
/// O que foi feito, o caminho com o nome da pasta na frente, e o resto da linha.
pub type Line = (String, String, String);
pub fn lines(log: &Path) -> io::Result<Vec<Line>> {
    let s = fs::read(log)?;
    let s = String::from_utf8_lossy(&s);
    Ok(s.split("\r\n")
        .filter_map(|l| {
            let mut p = l.splitn(3, '\t');
            let what = p.next().filter(|w| ["novo", "trocado", "apagado", "nao copiado"].contains(w))?;
            Some((what.into(), p.next()?.into(), p.next()?.into()))
        })
        .collect())
}
fn readme(w: &dyn World, root: &Path) -> io::Result<()> {
    let p = root.join("LEIA-ME.txt");
    if p.exists() {
        return Ok(());
    }
    w.step()?;
    fs::write(p, tr!("Esta pasta é a cópia de segurança feita pelo Smooth Backup. São arquivos comuns: dá para abrir e copiar tudo daqui sem o programa.\r\n\r\nAtual\r\n  A cópia mais nova de cada pasta escolhida.\r\n\r\nVersoes\r\n  Uma pasta por data e hora, com os arquivos que naquele momento foram trocados por outros mais novos ou apagados. Para voltar um arquivo, copie-o daqui para onde quiser.\r\n\r\nRodadas\r\n  Um texto por cópia feita, dizendo o que entrou, o que foi trocado, o que foi apagado e o que não deu para copiar. De cópias seguidas sem nenhuma mudança fica só o texto da mais nova.\r\n\r\nAndamento\r\n  Usada durante a cópia.\r\n\r\nsmooth-backup.txt\r\n  Diz de quem é esta cópia e de onde veio cada pasta. Sem ele, o programa não mexe em nada aqui.\r\n\r\nPara guardar outros arquivos neste disco, use uma pasta fora desta.\r\n"))
}
/// A primeira data que ainda se pode ver inteira, e as rodadas: serve ao `shelf`.
pub fn whole_from(root: &Path, v: &[Round]) -> usize {
    let root = long(root);
    let old: HashMap<&str, bool> = v.iter().map(|r| (r.stamp.as_str(), root.join(OLD).join(&r.stamp).is_dir())).collect();
    v.iter().rposition(|r| r.sum.as_ref().is_some_and(|s| s.changed + s.gone > 0) && !old[r.stamp.as_str()]).unwrap_or(0)
}
