//! Mantém o índice em dia enquanto o programa está aberto e responde às buscas noutra thread.
use crate::index::{walk, Answer, Change, Index, Kind, Roads};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::time::{Duration, Instant};
use windows::core::HSTRING;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};

/// Os discos deste computador. Os da rede e os que só fingem ser disco ficam de fora: ler tudo
/// neles seria baixar.
#[cfg_attr(debug_assertions, allow(dead_code))]
pub fn roots() -> Vec<PathBuf> {
    let all = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|i| all >> i & 1 == 1)
        .map(|i| format!("{}:\\", (b'A' + i) as char))
        .filter(|r| unsafe {
            let h = HSTRING::from(r.as_str());
            let mut kind = [0u16; 32];
            // 3: fixo.
            GetDriveTypeW(&h) == 3 && GetVolumeInformationW(&h, None, None, None, None, Some(&mut kind)).is_ok() && ["NTFS", "ReFS"].contains(&String::from_utf16_lossy(&kind).trim_end_matches('\0'))
        })
        .map(PathBuf::from)
        .collect()
}

pub struct Live {
    index: RwLock<Arc<RwLock<Index>>>,
    ask: Mutex<(String, Kind)>,
    turn: AtomicU64,
    ring: (Mutex<bool>, Condvar),
    answer: Mutex<Option<(String, Kind, Answer)>>,
    /// Há um índice inteiro para procurar.
    pub ready: AtomicBool,
    /// Relendo os discos.
    pub reading: AtomicBool,
    stop: AtomicBool,
}
impl Live {
    pub fn start(roots: Vec<PathBuf>, file: Option<PathBuf>, bell: impl Fn() + Send + Sync + Clone + 'static) -> Arc<Live> {
        let l = Arc::new(Live {
            index: Default::default(),
            ask: Default::default(),
            turn: AtomicU64::new(0),
            ring: Default::default(),
            answer: Mutex::new(None),
            ready: AtomicBool::new(false),
            reading: AtomicBool::new(true),
            stop: AtomicBool::new(false),
        });
        let (tx, rx) = channel();
        for r in &roots {
            let (r, tx) = (r.clone(), tx.clone());
            std::thread::spawn(move || watch(&r, &tx));
        }
        let (a, b) = (l.clone(), bell.clone());
        std::thread::spawn(move || a.tend(roots, file, rx, b));
        let a = l.clone();
        std::thread::spawn(move || a.serve(bell));
        l
    }
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
    pub fn ask(&self, q: String, kind: Kind) {
        *self.ask.lock().unwrap() = (q, kind);
        self.again();
    }
    fn again(&self) {
        self.turn.fetch_add(1, Ordering::Relaxed);
        *self.ring.0.lock().unwrap() = true;
        self.ring.1.notify_one();
    }
    pub fn take(&self) -> Option<(String, Kind, Answer)> {
        self.answer.lock().unwrap().take()
    }
    pub fn len(&self) -> usize {
        let i = self.index.read().unwrap().clone();
        let n = i.read().unwrap().len();
        n
    }
    fn serve(&self, bell: impl Fn()) {
        loop {
            {
                let mut g = self.ring.0.lock().unwrap();
                while !*g {
                    g = self.ring.1.wait(g).unwrap();
                }
                *g = false;
            }
            let turn = self.turn.load(Ordering::Relaxed);
            let (q, kind) = self.ask.lock().unwrap().clone();
            let i = self.index.read().unwrap().clone();
            let a = i.read().unwrap().search(&q, kind, &|| self.turn.load(Ordering::Relaxed) != turn);
            if let Some(a) = a {
                *self.answer.lock().unwrap() = Some((q, kind, a));
                bell();
            }
        }
    }
    fn tend(&self, roots: Vec<PathBuf>, file: Option<PathBuf>, rx: Receiver<Change>, bell: impl Fn()) {
        unsafe {
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
        }
        // O índice da última vez já serve para procurar enquanto o novo é lido.
        let old = file.as_deref().and_then(Index::load);
        let had = old.is_some();
        if let Some(o) = old {
            *self.index.write().unwrap() = Arc::new(RwLock::new(o));
            self.ready.store(true, Ordering::Relaxed);
            self.again();
            bell();
        }
        let mut new = Index::default();
        let first = roots.iter().map(|r| (new.root(&r.to_string_lossy()), r.clone())).collect();
        let new = Arc::new(RwLock::new(new));
        if !had {
            *self.index.write().unwrap() = new.clone();
        }
        if !walk(&new, first, &self.stop) {
            return;
        }
        if had {
            *self.index.write().unwrap() = new.clone();
        }
        self.ready.store(true, Ordering::Relaxed);
        self.reading.store(false, Ordering::Relaxed);
        self.again();
        bell();
        let save = || {
            if let Some(f) = &file {
                let _ = new.read().unwrap().save(f);
            }
        };
        save();
        let mut roads = Roads::of(&new.read().unwrap());
        while let Ok(c) = rx.recv() {
            // Junta o que vier logo em seguida.
            let mut all = vec![c];
            let t = Instant::now();
            while let Some(left) = Duration::from_millis(400).checked_sub(t.elapsed()) {
                match rx.recv_timeout(left) {
                    Ok(c) => all.push(c),
                    Err(_) => break,
                }
            }
            let (fresh, n) = {
                let mut x = new.write().unwrap();
                let f = roads.apply(&mut x, &all);
                (f, x.dirs.len())
            };
            if !fresh.is_empty() {
                walk(&new, fresh, &self.stop);
                roads.learn(&new.read().unwrap(), n);
            }
            if self.stop.load(Ordering::Relaxed) {
                return;
            }
            self.again();
        }
    }
}
/// Ouve o que muda num disco, sem precisar de administrador.
fn watch(root: &Path, to: &Sender<Change>) {
    unsafe {
        let Ok(h) = CreateFileW(&HSTRING::from(root), FILE_LIST_DIRECTORY.0, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, None, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, None) else { return };
        // Alinhado em 4 bytes, como o Windows pede.
        let mut buf = vec![0u32; 16 << 10];
        loop {
            let mut n = 0;
            if ReadDirectoryChangesW(h, buf.as_mut_ptr() as _, (buf.len() * 4) as u32, true, FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME, Some(&mut n), None, None).is_err() {
                break;
            }
            // Zero: mudou coisa demais de uma vez. A próxima leitura do disco põe em dia.
            let mut at = 0usize;
            while at < n as usize {
                let e = (buf.as_ptr() as *const u8).add(at) as *const FILE_NOTIFY_INFORMATION;
                let name = std::slice::from_raw_parts(&raw const (*e).FileName as *const u16, (*e).FileNameLength as usize / 2);
                let p = root.join(HSTRING::from_wide(name).to_os_string());
                let c = match (*e).Action {
                    FILE_ACTION_ADDED | FILE_ACTION_RENAMED_NEW_NAME => Change::Came(p),
                    _ => Change::Went(p),
                };
                if to.send(c).is_err() {
                    let _ = CloseHandle(h);
                    return;
                }
                match (*e).NextEntryOffset {
                    0 => break,
                    d => at += d as usize,
                }
            }
        }
        let _ = CloseHandle(h);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn acompanha_ao_vivo() {
        let d = std::env::temp_dir().join(format!("smooth-find-vivo-{}", std::process::id()));
        std::fs::create_dir_all(d.join("pasta")).unwrap();
        std::fs::write(d.join("pasta/primeiro.txt"), "x").unwrap();
        let f = std::env::temp_dir().join(format!("smooth-find-vivo-{}.bin", std::process::id()));
        let (tx, rx) = channel();
        let tx = Mutex::new(tx);
        let bell = Arc::new(move || {
            let _ = tx.lock().unwrap().send(());
        });
        let b = bell.clone();
        let l = Live::start(vec![d.clone()], Some(f.clone()), move || b());
        let wait = |q: &str, n: usize| {
            l.ask(q.into(), Kind::All);
            let t = Instant::now();
            while t.elapsed() < Duration::from_secs(8) {
                let _ = rx.recv_timeout(Duration::from_millis(200));
                if l.take().is_some_and(|(w, _, a)| w == q && a.total == n) {
                    return true;
                }
            }
            false
        };
        assert!(wait("primeiro", 1));
        while l.reading.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(20));
        }
        std::fs::create_dir_all(d.join("nova/dentro")).unwrap();
        std::fs::write(d.join("nova/dentro/segundo.txt"), "x").unwrap();
        assert!(wait("segundo", 1));
        std::fs::remove_file(d.join("pasta/primeiro.txt")).unwrap();
        assert!(wait("primeiro", 0));
        l.stop();
        assert!(Index::load(&f).is_some());
        let _ = std::fs::remove_dir_all(d);
        let _ = std::fs::remove_file(f);
    }
}
