//! As figuras prontas. O Windows demora uns milissegundos em cada emoji colorido, e uma parte
//! inteira levaria um segundo; aqui cada um é desenhado uma vez, em outras threads, e guardado
//! em disco para as próximas.
use smooth_base::win;
use smooth_compose::Bitmap;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Condvar, Mutex};
use windows::core::*;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows_numerics::Vector2;

/// O lado do quadrado de cada figura, e o tamanho da letra dentro dele.
pub const SIDE: f32 = 34.0;
const LETTER: f32 = 22.0;

type Drawn = (String, Vec<u8>);
#[derive(Default)]
struct Queue {
    jobs: Mutex<Vec<String>>,
    bell: Condvar,
    over: std::sync::atomic::AtomicBool,
}
impl Drop for Sheet {
    fn drop(&mut self) {
        self.queue.over.store(true, Relaxed);
        self.queue.bell.notify_all();
    }
}

pub struct Sheet {
    px: u32,
    done: HashMap<String, Rc<Bitmap>>,
    asked: HashSet<String>,
    queue: Arc<Queue>,
    from: Receiver<Drawn>,
    file: Option<PathBuf>,
    /// Há figuras que ainda não foram para o disco.
    fresh: bool,
}

/// Muda quando a letra do Windows ou o tamanho mudam: aí as figuras guardadas não servem mais.
fn stamp(px: u32) -> String {
    let font = std::env::var_os("WINDIR").map(PathBuf::from).unwrap_or_default().join("Fonts").join("seguiemj.ttf");
    let m = std::fs::metadata(font).ok();
    let time = m.as_ref().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
    format!("figuras 1 {px} {} {time}", m.map_or(0, |m| m.len()))
}
fn load(data: &[u8], px: u32) -> Option<Vec<Drawn>> {
    let end = data.iter().position(|b| *b == b'\n')?;
    if data[..end] != *stamp(px).as_bytes() {
        return None;
    }
    let (mut at, size, mut out) = (end + 1, (px * px * 4) as usize, vec![]);
    while at < data.len() {
        let n = data[at] as usize;
        let name = std::str::from_utf8(data.get(at + 1..at + 1 + n)?).ok()?;
        out.push((name.to_string(), data.get(at + 1 + n..at + 1 + n + size)?.to_vec()));
        at += 1 + n + size;
    }
    Some(out)
}

impl Sheet {
    pub fn new(hwnd: HWND, k: f32, file: Option<PathBuf>) -> Sheet {
        let px = (SIDE * k).round() as u32;
        let queue = Arc::new(Queue::default());
        let (to, from) = channel();
        let to_window = hwnd.0 as isize;
        let n = std::thread::available_parallelism().map_or(2, |n| n.get() / 2).clamp(1, 6);
        for _ in 0..n {
            let (q, to) = (queue.clone(), to.clone());
            std::thread::spawn(move || unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                let Ok(pen) = Pen::new(px) else { return };
                loop {
                    let mut g = q.jobs.lock().unwrap();
                    let s = loop {
                        if q.over.load(Relaxed) {
                            return;
                        }
                        match g.pop() {
                            Some(s) => break s,
                            None => g = q.bell.wait(g).unwrap(),
                        }
                    };
                    drop(g);
                    let px = pen.draw(&s).unwrap_or_default();
                    if to.send((s, px)).is_err() {
                        return;
                    }
                    let _ = PostMessageW(Some(HWND(to_window as _)), win::WAKE, WPARAM(0), LPARAM(0));
                }
            });
        }
        let mut s = Sheet { px, done: HashMap::new(), asked: HashSet::new(), queue, from, file, fresh: false };
        if let Some(v) = s.file.as_ref().and_then(|f| std::fs::read(f).ok()).and_then(|d| load(&d, px)) {
            for (name, bgra) in v {
                s.asked.insert(name.clone());
                s.done.insert(name, Bitmap::new(px, px, bgra));
            }
        }
        s
    }
    pub fn get(&self, s: &str) -> Option<&Rc<Bitmap>> {
        self.done.get(s)
    }
    /// Pede as que faltam; as últimas pedidas passam na frente, na ordem dada.
    pub fn want<'a>(&mut self, v: impl DoubleEndedIterator<Item = &'a str>) {
        let new: Vec<String> = v.rev().filter(|s| !self.done.contains_key(*s)).map(str::to_string).collect();
        if new.is_empty() {
            return;
        }
        let mut g = self.queue.jobs.lock().unwrap();
        // As que já esperavam só mudam de lugar; as que estão sendo feitas ficam como estão.
        let waiting: HashSet<String> = g.iter().cloned().collect();
        let new: Vec<String> = new.into_iter().filter(|s| self.asked.insert(s.clone()) || waiting.contains(s)).collect();
        let moved: HashSet<&String> = new.iter().collect();
        g.retain(|s| !moved.contains(s));
        g.extend(new.iter().cloned());
        drop(g);
        self.queue.bell.notify_all();
    }
    /// Recolhe as que ficaram prontas e diz quais.
    pub fn take(&mut self) -> Vec<String> {
        let mut came = vec![];
        while let Ok((s, bgra)) = self.from.try_recv() {
            if bgra.len() == (self.px * self.px * 4) as usize {
                self.done.insert(s.clone(), Bitmap::new(self.px, self.px, bgra));
                self.fresh = true;
                came.push(s);
            }
        }
        came
    }
    /// Guarda em disco o que é novo.
    pub fn save(&mut self) {
        let Some(f) = self.file.clone().filter(|_| std::mem::take(&mut self.fresh)) else { return };
        let mut out = stamp(self.px).into_bytes();
        out.push(b'\n');
        for (s, b) in self.done.iter().filter(|x| x.0.len() < 256) {
            out.push(s.len() as u8);
            out.extend(s.as_bytes());
            out.extend(&b.bgra);
        }
        let part = f.with_extension("parte");
        let _ = f.parent().map(std::fs::create_dir_all);
        if std::fs::write(&part, out).is_ok() {
            let _ = std::fs::rename(part, f);
        }
    }
}

struct Pen {
    px: u32,
    bitmap: IWICBitmap,
    target: ID2D1RenderTarget,
    brush: ID2D1SolidColorBrush,
    write: IDWriteFactory,
    format: IDWriteTextFormat,
}
impl Pen {
    unsafe fn new(px: u32) -> Result<Pen> {
        unsafe {
            let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let bitmap = wic.CreateBitmap(px, px, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)?;
            let target = d2d.CreateWicBitmapRenderTarget(&bitmap, &D2D1_RENDER_TARGET_PROPERTIES { dpiX: 96.0, dpiY: 96.0, ..Default::default() })?;
            let brush = target.CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.5, g: 0.5, b: 0.5, a: 1.0 }, None)?;
            let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let format = write.CreateTextFormat(w!("Segoe UI Emoji"), None, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, LETTER * px as f32 / SIDE, w!("pt-BR"))?;
            format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            Ok(Pen { px, bitmap, target, brush, write, format })
        }
    }
    unsafe fn draw(&self, s: &str) -> Result<Vec<u8>> {
        unsafe {
            let utf: Vec<u16> = s.encode_utf16().collect();
            let side = self.px as f32;
            let l = self.write.CreateTextLayout(&utf, &self.format, side, side)?;
            self.target.BeginDraw();
            self.target.Clear(None);
            self.target.DrawTextLayout(Vector2 { X: 0.0, Y: 0.0 }, &l, &self.brush, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT);
            self.target.EndDraw(None, None)?;
            let mut px = vec![0u8; (self.px * self.px * 4) as usize];
            self.bitmap.CopyPixels(std::ptr::null(), self.px * 4, &mut px)?;
            Ok(px)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn desenha_em_cor_e_guarda() {
        let f = std::env::temp_dir().join(format!("smooth-emoji-teste-{}", std::process::id())).join("figuras.bin");
        let all = ["😀", "❤️", "👍🏽", "🧑‍🚀"];
        let mut s = Sheet::new(HWND::default(), 1.5, Some(f.clone()));
        s.want(all.into_iter());
        for _ in 0..200 {
            s.take();
            if s.done.len() == all.len() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert_eq!(s.done.len(), all.len());
        // Vermelho de verdade no meio do coração, e nada no canto.
        let b = s.get("❤️").unwrap().clone();
        let mid = ((b.h / 2 * b.w + b.w / 2) * 4) as usize;
        assert!(b.bgra[mid + 2] as i32 - b.bgra[mid + 1] as i32 > 80, "{:?}", &b.bgra[mid..mid + 4]);
        assert_eq!(b.bgra[3], 0);
        s.save();
        let again = Sheet::new(HWND::default(), 1.5, Some(f.clone()));
        assert_eq!(again.done.len(), all.len());
        assert!(again.get("❤️").unwrap().bgra == b.bgra);
        // Em outro tamanho não servem.
        assert_eq!(Sheet::new(HWND::default(), 1.0, Some(f.clone())).done.len(), 0);
        let _ = std::fs::remove_dir_all(f.parent().unwrap());
    }
}
