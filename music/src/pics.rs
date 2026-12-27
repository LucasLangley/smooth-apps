//! As capas: chegam por fora, uma vez cada, no tamanho em que aparecem.
use smooth_base::pic::Image;
use smooth_compose::Bitmap;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

/// Quanto de capa fica na memória, em bytes.
const ROOM: usize = 24 << 20;
type Key = (String, u32);
struct Have {
    pic: Option<Rc<Bitmap>>,
    size: usize,
    used: u64,
}
type Line = Arc<(Mutex<Vec<Key>>, Condvar)>;
pub struct Pics {
    have: RefCell<HashMap<Key, Have>>,
    asked: RefCell<HashSet<Key>>,
    line: Line,
    rx: Receiver<(Key, Option<Image>)>,
    now: std::cell::Cell<u64>,
}
/// O endereço da mesma imagem no tamanho pedido, nos servidores que sabem fazer isso.
pub fn sized(url: &str, n: u32) -> String {
    let host = url.strip_prefix("https://").and_then(|s| s.split('/').next()).unwrap_or("");
    if host.ends_with(".googleusercontent.com") || host.ends_with(".ggpht.com") {
        let from = url.rfind('/').unwrap_or(0);
        let base = url[from..].find('=').map_or(url, |i| &url[..from + i]);
        return format!("{base}=w{n}-h{n}-p-l90-rj");
    }
    url.into()
}
/// Só os servidores de imagem do YouTube.
fn known(url: &str) -> bool {
    let host = url.strip_prefix("https://").and_then(|s| s.split('/').next()).unwrap_or("");
    [".googleusercontent.com", ".ggpht.com", ".ytimg.com", ".gstatic.com"].iter().any(|h| host.ends_with(h))
}
fn get(k: &Key) -> Option<Image> {
    if cfg!(debug_assertions) {
        return super::fake::cover(&k.0, k.1);
    }
    if !known(&k.0) {
        return None;
    }
    let i = Image::read(&smooth_base::net::fetch(&sized(&k.0, k.1), 6 << 20, |_| true).ok()?).ok()?;
    let z = k.1 as f32 / i.w.min(i.h) as f32;
    if z < 0.8 { i.resize((i.w as f32 * z) as u32, (i.h as f32 * z) as u32).ok() } else { Some(i) }
}
impl Pics {
    pub fn new(bell: impl Fn() + Send + Clone + 'static) -> Pics {
        let line: Line = Default::default();
        let (tx, rx) = channel();
        for _ in 0..4 {
            let (line, tx, bell): (Line, Sender<_>, _) = (line.clone(), tx.clone(), bell.clone());
            std::thread::spawn(move || {
                let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
                loop {
                    let k = {
                        let mut q = line.0.lock().unwrap();
                        loop {
                            // O último pedido é o que está na tela agora.
                            if let Some(k) = q.pop() {
                                break k;
                            }
                            q = line.1.wait(q).unwrap();
                        }
                    };
                    let i = get(&k);
                    if tx.send((k, i)).is_err() {
                        return;
                    }
                    bell();
                }
            });
        }
        Pics { have: Default::default(), asked: Default::default(), line, rx, now: Default::default() }
    }
    /// A capa, se já chegou; senão, manda buscar.
    pub fn get(&self, url: &str, n: u32) -> Option<Rc<Bitmap>> {
        if url.is_empty() {
            return None;
        }
        let k = (url.to_string(), n);
        self.now.set(self.now.get() + 1);
        if let Some(h) = self.have.borrow_mut().get_mut(&k) {
            h.used = self.now.get();
            return h.pic.clone();
        }
        if self.asked.borrow_mut().insert(k.clone()) {
            self.line.0.lock().unwrap().push(k);
            self.line.1.notify_one();
        }
        None
    }
    /// Recebe o que chegou; `true` se há algo novo para mostrar.
    pub fn take(&self) -> bool {
        let mut any = false;
        while let Ok((k, i)) = self.rx.try_recv() {
            self.asked.borrow_mut().remove(&k);
            let size = i.as_ref().map_or(0, |i| i.px.len());
            self.have.borrow_mut().insert(k, Have { pic: i.map(|i| i.bitmap()), size, used: self.now.get() });
            any = true;
        }
        if any {
            let mut h = self.have.borrow_mut();
            let mut all: usize = h.values().map(|h| h.size).sum();
            while all > ROOM {
                let Some(k) = h.iter().filter(|h| h.1.size > 0).min_by_key(|h| h.1.used).map(|h| h.0.clone()) else { break };
                all -= h.remove(&k).map_or(0, |h| h.size);
            }
        }
        any
    }
    /// Saiu da tela antes de chegar a vez: não busca mais.
    pub fn forget(&self) {
        for k in self.line.0.lock().unwrap().drain(..) {
            self.asked.borrow_mut().remove(&k);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pede_no_tamanho_certo() {
        assert_eq!(sized("https://lh3.googleusercontent.com/ab_c=w60-h60-l90-rj", 88), "https://lh3.googleusercontent.com/ab_c=w88-h88-p-l90-rj");
        assert_eq!(sized("https://yt3.ggpht.com/ab/c", 88), "https://yt3.ggpht.com/ab/c=w88-h88-p-l90-rj");
        assert_eq!(sized("https://i.ytimg.com/vi/x/sddefault.jpg?a=1", 88), "https://i.ytimg.com/vi/x/sddefault.jpg?a=1");
    }
    #[test]
    fn so_os_servidores_conhecidos() {
        assert!(known("https://i.ytimg.com/vi/x.jpg"));
        for u in ["https://ytimg.com.exemplo.com/a", "http://i.ytimg.com/a", "https://exemplo.com/.ytimg.com", ""] {
            assert!(!known(u), "{u}");
        }
    }
}
