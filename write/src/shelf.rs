//! As imagens do documento prontas para desenhar. Abrir uma foto grande demora: outra thread faz.
use crate::model::Pic;
use smooth_base::pic::Image;
use smooth_compose::Bitmap;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

/// Mais larga que isto não muda nada na folha.
const WIDE: u32 = 1800;
/// Quanto guardar antes de esquecer tudo e abrir de novo o que se vê.
const ROOM: usize = 400 << 20;

pub enum Shot {
    Wait,
    Bad,
    Ready(Rc<Bitmap>),
}
type Data = Arc<Vec<u8>>;
pub struct Shelf {
    /// A imagem fica junto, para que o endereço dela não passe a ser de outra.
    all: HashMap<usize, (Data, Shot)>,
    ask: Sender<Data>,
    done: Receiver<(Data, Option<Image>)>,
    used: usize,
}
pub fn load(b: &[u8]) -> Option<Image> {
    let i = crate::form::fits(b).then(|| Image::read(b).ok()).flatten()?;
    if i.w > WIDE { i.resize(WIDE, (i.h as u64 * WIDE as u64 / i.w as u64).max(1) as u32).ok() } else { Some(i) }
}
impl Shelf {
    pub fn new(ring: impl Fn() + Send + 'static) -> Shelf {
        let (ask, jobs) = channel::<Data>();
        let (tx, done) = channel();
        std::thread::spawn(move || {
            unsafe {
                let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
            }
            for d in jobs {
                let i = load(&d);
                if tx.send((d, i)).is_err() {
                    break;
                }
                ring();
            }
        });
        Shelf { all: HashMap::new(), ask, done, used: 0 }
    }
    pub fn get(&mut self, p: &Pic) -> &Shot {
        &self.all.entry(Arc::as_ptr(&p.data) as usize).or_insert_with(|| {
            let _ = self.ask.send(p.data.clone());
            (p.data.clone(), Shot::Wait)
        }).1
    }
    /// Guarda o que ficou pronto; `true` se algo mudou.
    pub fn collect(&mut self) -> bool {
        let mut any = false;
        while let Ok((d, i)) = self.done.try_recv() {
            any = true;
            if self.used > ROOM {
                self.all.clear();
                self.used = 0;
            }
            self.used += i.as_ref().map_or(0, |i| i.px.len());
            let s = i.map_or(Shot::Bad, |i| Shot::Ready(i.bitmap()));
            self.all.insert(Arc::as_ptr(&d) as usize, (d, s));
        }
        any
    }
}
