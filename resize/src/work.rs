//! As contas e a gravação. O original nunca é tocado: sempre sai um arquivo novo.
use crate::read::{self, Want};
use smooth_base::pic::{Format, Image};
use smooth_base::{lock, tr};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Size {
    /// O lado maior fica com este tanto de pontos.
    Long(u32),
    Percent(u32),
    /// Cabe nesta caixa; `true` corta o que sobra para preencher a caixa toda.
    Box(u32, u32, bool),
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Same,
    Jpeg,
    Png,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plan {
    pub size: Size,
    pub kind: Kind,
    /// De 1 a 100, só para JPEG.
    pub fine: u32,
    pub grow: bool,
    pub beside: bool,
}
pub const MOST: u32 = 16000;

/// O tamanho da imagem inteira já mudada, e a parte dela que fica no arquivo.
pub fn target(w: u32, h: u32, p: &Plan) -> ((u32, u32), (u32, u32)) {
    let (fw, fh) = (w.max(1) as f64, h.max(1) as f64);
    let k = match p.size {
        Size::Long(n) => n as f64 / fw.max(fh),
        Size::Percent(n) => n as f64 / 100.0,
        Size::Box(bw, bh, false) => (bw as f64 / fw).min(bh as f64 / fh),
        Size::Box(bw, bh, true) => (bw as f64 / fw).max(bh as f64 / fh),
    };
    let k = if p.grow { k } else { k.min(1.0) }.min(MOST as f64 / fw.max(fh));
    let side = |v: f64| ((v * k).round() as u32).clamp(1, MOST);
    let all = (side(fw), side(fh));
    match p.size {
        Size::Box(bw, bh, true) => (all, (all.0.min(bw.max(1)), all.1.min(bh.max(1)))),
        _ => (all, all),
    }
}
fn ext(p: &Path) -> String {
    p.extension().unwrap_or_default().to_string_lossy().to_lowercase()
}
/// O formato de saída. O Windows sabe ler WebP e HEIC, mas não gravar: viram JPG, ou PNG se houver
/// parte transparente.
pub fn format(p: &Path, clear: bool, k: Kind) -> (Format, &'static str) {
    match (k, ext(p).as_str()) {
        (Kind::Jpeg, _) => (Format::Jpeg, "jpg"),
        (Kind::Png, _) | (_, "png") => (Format::Png, "png"),
        (_, "bmp") => (Format::Bmp, "bmp"),
        (_, "jpg" | "jpeg") => (Format::Jpeg, "jpg"),
        _ if clear => (Format::Png, "png"),
        _ => (Format::Jpeg, "jpg"),
    }
}
/// Um nome que ninguém usa, nem no disco nem nesta mesma leva.
pub fn free(dir: &Path, stem: &str, ext: &str, used: &mut HashSet<String>, there: impl Fn(&Path) -> bool) -> PathBuf {
    for n in 1.. {
        let p = dir.join(if n == 1 { format!("{stem}.{ext}") } else { format!("{stem} ({n}).{ext}") });
        if used.insert(p.to_string_lossy().to_lowercase()) && !there(&p) {
            return p;
        }
    }
    unreachable!()
}
#[derive(Clone, Debug)]
pub struct Job {
    pub at: usize,
    pub from: PathBuf,
    pub to: PathBuf,
    pub format: Format,
}
pub fn jobs(all: &[(PathBuf, u32, u32, bool)], p: &Plan) -> Vec<Job> {
    let mut used = HashSet::new();
    all.iter()
        .enumerate()
        .map(|(at, (from, w, h, clear))| {
            let dir = from.parent().unwrap_or(Path::new("")).to_path_buf();
            let stem = from.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            let (format, x) = format(from, *clear, p.kind);
            let (_, (nw, nh)) = target(*w, *h, p);
            let to = if p.beside { free(&dir, &format!("{stem} {nw}x{nh}"), x, &mut used, |p| p.exists()) } else { free(&dir.join(tr!("Redimensionadas")), &stem, x, &mut used, |p| p.exists()) };
            Job { at, from: from.clone(), to, format }
        })
        .collect()
}
pub fn one(j: &Job, p: &Plan) -> Result<u64, String> {
    let bad = |_| tr!("O Windows não abriu esta imagem").to_string();
    // Primeiro só o tamanho, para ler a foto já perto do que se quer.
    let small = read::read(&j.from, Want::Fit(8, 8)).map_err(bad)?;
    let ((w, h), (cw, ch)) = target(small.w, small.h, p);
    let photo = read::read(&j.from, Want::Fit(w, h)).map_err(bad)?;
    let mut i = Image { w: photo.px.w, h: photo.px.h, px: photo.px.bgra };
    if (i.w, i.h) != (w, h) {
        i = i.resize(w, h).map_err(|e| e.message())?;
    }
    if (cw, ch) != (w, h) {
        i = i.crop(((w - cw) / 2) as i32, ((h - ch) / 2) as i32, cw as i32, ch as i32).ok_or_else(|| bad(windows::core::Error::empty()))?;
    }
    let b = i.encode_at(j.format, p.fine as f32 / 100.0).map_err(|e| e.message())?;
    if let Some(d) = j.to.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    if j.to.exists() || !lock::swap(&j.to, &b) {
        return Err(tr!("Não consegui gravar nesta pasta").into());
    }
    Ok(b.len() as u64)
}
pub struct Run {
    pub got: Receiver<(usize, Result<(PathBuf, u64), String>)>,
    pub stop: Arc<AtomicBool>,
}
pub fn start(v: Vec<Job>, p: Plan, bell: impl Fn() + Send + Clone + 'static) -> Run {
    let (tx, got) = channel();
    let (stop, next, v) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicUsize::new(0)), Arc::new(v));
    // Metade do computador fica livre para quem o usa.
    let n = std::thread::available_parallelism().map_or(2, |n| n.get() / 2).clamp(1, 4).min(v.len().max(1));
    for _ in 0..n {
        let (tx, stop, next, v, bell) = (tx.clone(), stop.clone(), next.clone(), v.clone(), bell.clone());
        std::thread::spawn(move || {
            unsafe {
                let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
            }
            while !stop.load(Ordering::Relaxed) {
                let Some(j) = v.get(next.fetch_add(1, Ordering::Relaxed)) else { return };
                let r = one(j, &p).map(|n| (j.to.clone(), n));
                if tx.send((j.at, r)).is_err() {
                    return;
                }
                bell();
            }
        });
    }
    Run { got, stop }
}

#[cfg(test)]
mod tests {
    use super::*;
    const P: Plan = Plan { size: Size::Long(1920), kind: Kind::Same, fine: 85, grow: false, beside: false };
    #[test]
    fn contas_do_tamanho() {
        let t = |w, h, size, grow| target(w, h, &Plan { size, grow, ..P });
        assert_eq!(t(4000, 3000, Size::Long(1920), false).1, (1920, 1440));
        assert_eq!(t(3000, 4000, Size::Long(1920), false).1, (1440, 1920));
        assert_eq!(t(800, 600, Size::Long(1920), false).1, (800, 600));
        assert_eq!(t(800, 600, Size::Long(1600), true).1, (1600, 1200));
        assert_eq!(t(801, 1, Size::Percent(50), false).1, (401, 1));
        assert_eq!(t(4000, 3000, Size::Box(1000, 1000, false), false).1, (1000, 750));
        assert_eq!(t(4000, 3000, Size::Box(1000, 1000, true), false), ((1333, 1000), (1000, 1000)));
        assert_eq!(t(500, 300, Size::Box(1000, 200, true), false), ((500, 300), (500, 200)));
        assert_eq!(t(10, 10, Size::Percent(9_999_999), true).0, (MOST, MOST));
        assert_eq!(t(0, 0, Size::Long(0), true).1, (1, 1));
    }
    #[test]
    fn nomes_sem_repetir() {
        let mut u = HashSet::new();
        let d = Path::new("C:/x");
        assert_eq!(free(d, "a", "jpg", &mut u, |_| false), d.join("a.jpg"));
        assert_eq!(free(d, "A", "jpg", &mut u, |_| false), d.join("A (2).jpg"));
        assert_eq!(free(d, "b", "jpg", &mut u, |p| p.ends_with("b.jpg")), d.join("b (2).jpg"));
        assert_eq!(format(Path::new("x.WEBP"), false, Kind::Same).1, "jpg");
        assert_eq!(format(Path::new("x.webp"), true, Kind::Same).1, "png");
        assert_eq!(format(Path::new("x.JPEG"), false, Kind::Same).1, "jpg");
        assert_eq!(format(Path::new("x.png"), false, Kind::Jpeg).1, "jpg");
    }
    #[test]
    fn grava_e_nunca_por_cima() {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        }
        let d = std::env::temp_dir().join(format!("smooth-resize-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let mut i = Image::new(400, 200, [200, 120, 40, 255]);
        i.px[..4].copy_from_slice(&[0, 0, 0, 0]);
        let from = d.join("foto.png");
        i.save(&from).unwrap();
        let was = std::fs::read(&from).unwrap();
        std::fs::write(d.join("ruim.jpg"), b"isto nao e uma foto").unwrap();
        let p = Plan { size: Size::Long(100), ..P };
        let v = jobs(&[(from.clone(), 400, 200, true), (d.join("ruim.jpg"), 0, 0, false)], &p);
        assert!(one(&v[0], &p).unwrap() > 0);
        let out = Image::load(&v[0].to).unwrap();
        assert_eq!((out.w, out.h), (100, 50));
        assert!(one(&v[0], &p).is_err(), "já existe");
        assert!(one(&v[1], &p).is_err());
        assert!(!v[1].to.exists());
        // Aumentar e cortar.
        let q = Plan { size: Size::Box(500, 500, true), grow: true, kind: Kind::Jpeg, beside: true, ..P };
        let w = jobs(&[(from.clone(), 400, 200, true)], &q);
        assert!(w[0].to.ends_with("foto 500x500.jpg"));
        one(&w[0], &q).unwrap();
        let out = Image::load(&w[0].to).unwrap();
        assert_eq!((out.w, out.h), (500, 500));
        assert_eq!(std::fs::read(&from).unwrap(), was);
        let _ = std::fs::remove_dir_all(&d);
    }
}
