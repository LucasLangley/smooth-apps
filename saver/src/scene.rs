//! As cenas. Quem as move é o compositor do Windows, no passo do monitor: este programa só acorda
//! para trocar a hora ou a foto.
use crate::read;
use smooth_base::{style, tr};
use smooth_compose::glass::{fade, span, ui_color};
use smooth_compose::{Align, Bitmap, Gfx, Layer};
use smooth_shapes::color::{rgb, Color};
use smooth_shapes::rect;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Globalization::{GetDateFormatEx, GetTimeFormatEx, ENUM_DATE_FORMATS_FLAGS, TIME_NOSECONDS};
use windows::UI::Composition::*;
use windows_numerics::{Vector2, Vector3};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Scene {
    Aurora,
    Clock,
    Photos,
    Stars,
    Bubbles,
    Black,
}
pub const ALL: [Scene; 6] = [Scene::Aurora, Scene::Clock, Scene::Photos, Scene::Stars, Scene::Bubbles, Scene::Black];
impl Scene {
    pub fn key(self) -> &'static str {
        ["aurora", "relogio", "fotos", "estrelas", "bolhas", "preto"][self as usize]
    }
    pub fn of(s: &str) -> Scene {
        ALL.into_iter().find(|x| x.key() == s).unwrap_or(Scene::Aurora)
    }
}

/// Sorteio simples; nas versões de teste a semente é sempre a mesma, para as fotos saírem iguais.
pub struct Dice(u64);
impl Dice {
    pub fn new() -> Dice {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(7, |d| d.as_nanos() as u64);
        Dice(if cfg!(debug_assertions) { 0x9e3779b97f4a7c15 } else { t | 1 })
    }
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    pub fn within(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * ((self.next() >> 40) as f32 / (1u64 << 24) as f32)
    }
    pub fn shuffle<T>(&mut self, v: &mut [T]) {
        for i in (1..v.len()).rev() {
            v.swap(i, (self.next() % (i as u64 + 1)) as usize);
        }
    }
}
fn secs(s: f32) -> Duration {
    Duration::from_secs_f32(s)
}
/// Leva um número por vários valores e recomeça, para sempre. `first`: quanto espera na primeira vez.
fn cycle(v: &impl Interface, name: &HSTRING, steps: &[(f32, f32)], time: f32, soft: bool, first: f32) -> Result<()> {
    let o: CompositionObject = v.cast()?;
    let c = o.Compositor()?;
    let a = c.CreateScalarKeyFrameAnimation()?;
    let ease = if soft { c.CreateCubicBezierEasingFunction(Vector2 { X: 0.42, Y: 0.0 }, Vector2 { X: 0.58, Y: 1.0 })?.cast::<CompositionEasingFunction>()? } else { c.CreateLinearEasingFunction()?.cast()? };
    for (t, x) in steps {
        a.InsertKeyFrameWithEasingFunction(*t, *x, &ease)?;
    }
    a.SetDuration(span(secs(time)))?;
    a.SetIterationBehavior(AnimationIterationBehavior::Forever)?;
    if first > 0.0 {
        a.SetDelayTime(span(secs(first)))?;
        a.SetDelayBehavior(AnimationDelayBehavior::SetInitialValueBeforeDelay)?;
    }
    o.StartAnimation(name, &a)
}
/// Um círculo de cor que se apaga para as bordas.
fn glow(c: &Compositor, side: f32, stops: &[(f32, Color)]) -> Result<SpriteVisual> {
    let b = c.CreateRadialGradientBrush()?;
    for (at, col) in stops {
        b.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(*at, ui_color(*col))?)?;
    }
    let v = c.CreateSpriteVisual()?;
    v.SetSize(Vector2 { X: side, Y: side })?;
    v.SetAnchorPoint(Vector2 { X: 0.5, Y: 0.5 })?;
    v.SetBrush(&b)?;
    Ok(v)
}

struct Face {
    layers: Vec<Layer>,
    said: String,
    moved: Instant,
}
struct Album {
    ask: Sender<PathBuf>,
    got: Receiver<Option<read::Px>>,
    all: Vec<PathBuf>,
    at: usize,
    shown: Option<(Layer, Instant)>,
    old: Option<(Layer, Instant)>,
    waiting: bool,
    ready: Option<Rc<Bitmap>>,
    misses: usize,
}
pub struct Stage {
    pub root: ContainerVisual,
    gfx: Rc<Gfx>,
    size: (f32, f32),
    dice: Dice,
    face: Option<Face>,
    album: Option<Album>,
    _keep: Vec<Layer>,
}
/// Quanto cada foto fica, e quanto leva para dar lugar à outra.
const STAY: Duration = Duration::from_secs(9);
const CROSS: Duration = Duration::from_millis(1600);
const PICTURES: [&str; 10] = ["jpg", "jpeg", "png", "webp", "heic", "heif", "avif", "bmp", "tif", "tiff"];

/// As fotos de uma pasta e das que estão dentro dela, sem seguir atalhos e com limite.
pub fn pictures(dir: &Path) -> Vec<PathBuf> {
    let (mut out, mut todo) = (vec![], vec![(dir.to_path_buf(), 0)]);
    let mut seen = 0;
    while let Some((d, deep)) = todo.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            seen += 1;
            if seen > 40_000 || out.len() >= 5000 {
                return out;
            }
            let Ok(t) = e.file_type() else { continue };
            let p = e.path();
            if t.is_dir() && !t.is_symlink() && deep < 6 {
                todo.push((p, deep + 1));
            } else if t.is_file() && p.extension().is_some_and(|x| PICTURES.contains(&x.to_string_lossy().to_lowercase().as_str())) {
                out.push(p);
            }
        }
    }
    out
}
fn now() -> (String, String) {
    if cfg!(debug_assertions) {
        return ("10:24".into(), if smooth_base::lang::english() { "Tuesday, March 9" } else { "terça-feira, 9 de março" }.into());
    }
    let mut b = [0u16; 128];
    let text = |b: &[u16], n: i32| String::from_utf16_lossy(&b[..(n - 1).max(0) as usize]);
    unsafe {
        let n = GetTimeFormatEx(PCWSTR::null(), TIME_NOSECONDS, None, None, Some(&mut b));
        let time = text(&b, n);
        let form = if smooth_base::lang::english() { w!("dddd, MMMM d") } else { w!("dddd, d 'de' MMMM") };
        let n = GetDateFormatEx(&HSTRING::from(smooth_base::lang::locale()), ENUM_DATE_FORMATS_FLAGS(0), None, form, Some(&mut b), None);
        (time, text(&b, n))
    }
}

impl Stage {
    pub fn new(gfx: &Rc<Gfx>, scene: Scene, (w, h): (f32, f32), folder: &Path) -> Result<Stage> {
        let c = &gfx.compositor;
        let root = c.CreateContainerVisual()?;
        root.SetSize(Vector2 { X: w, Y: h })?;
        let clip = c.CreateRectangleClip()?;
        (clip.SetRight(w)?, clip.SetBottom(h)?);
        root.SetClip(&clip)?;
        let mut s = Stage { root, gfx: gfx.clone(), size: (w, h), dice: Dice::new(), face: None, album: None, _keep: vec![] };
        s.plain(rgb(0x000000))?;
        match scene {
            Scene::Black => {}
            Scene::Aurora => s.aurora(1.0)?,
            Scene::Clock => {
                s.aurora(0.42)?;
                s.face = Some(Face { layers: vec![], said: String::new(), moved: Instant::now() });
            }
            Scene::Stars => s.stars()?,
            Scene::Bubbles => s.bubbles()?,
            Scene::Photos => {
                let (mut all, (iw, ih)) = (pictures(folder), (w as u32, h as u32));
                s.dice.shuffle(&mut all);
                let (ask, asked) = channel::<PathBuf>();
                let (tx, got) = channel();
                std::thread::spawn(move || {
                    unsafe {
                        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
                    }
                    for p in asked {
                        // Pede com folga: a foto cobre a tela e ainda se aproxima devagar.
                        let side = (iw.max(ih) * 5 / 4).max(64);
                        if tx.send(read::read(&p, read::Want::Fit(side, side)).ok().map(|x| x.px)).is_err() {
                            return;
                        }
                    }
                });
                if all.is_empty() {
                    s.aurora(0.6)?;
                    s.hint(tr!("Nenhuma foto nesta pasta"))?;
                } else {
                    s.album = Some(Album { ask, got, all, at: 0, shown: None, old: None, waiting: false, ready: None, misses: 0 });
                }
            }
        }
        s.tick()?;
        Ok(s)
    }
    fn plain(&self, col: Color) -> Result<()> {
        let v = self.gfx.compositor.CreateSpriteVisual()?;
        v.SetSize(Vector2 { X: self.size.0, Y: self.size.1 })?;
        v.SetBrush(&self.gfx.compositor.CreateColorBrushWithColor(ui_color(col))?)?;
        self.root.Children()?.InsertAtBottom(&v)
    }
    fn hint(&mut self, s: &str) -> Result<()> {
        let (w, h) = self.size;
        let (l, k) = (self.gfx.layer()?, (h / 700.0).clamp(0.5, 2.5));
        l.paint(w / k, 60.0, k, |p| p.text(s, p.area(), style(20.0, 600, Color::WHITE.alpha(0.85), Align::Center)))?;
        l.visual.SetOffset(Vector3 { X: 0.0, Y: h / 2.0 - 30.0 * k, Z: 0.0 })?;
        self.root.Children()?.InsertAtTop(&l.visual)?;
        self._keep.push(l);
        Ok(())
    }
    fn aurora(&mut self, bright: f32) -> Result<()> {
        let (w, h) = self.size;
        let (gfx, big) = (self.gfx.clone(), w.max(h));
        let c = &gfx.compositor;
        let sky = c.CreateContainerVisual()?;
        sky.SetSize(Vector2 { X: w, Y: h })?;
        sky.SetOpacity(bright)?;
        self.root.Children()?.InsertAtTop(&sky)?;
        for (i, col) in [0x1e3a8a, 0x0f766e, 0x6d28d9, 0x0e7490, 0xbe185d, 0x4338ca].into_iter().enumerate() {
            let side = big * self.dice.within(0.85, 1.25);
            let col = rgb(col);
            // A queda é a de um borrão, não uma reta: sem ela o círculo aparece.
            let v = glow(c, side, &[(0.0, col.alpha(0.85)), (0.25, col.alpha(0.62)), (0.5, col.alpha(0.27)), (0.75, col.alpha(0.06)), (1.0, col.alpha(0.0))])?;
            sky.Children()?.InsertAtTop(&v)?;
            let time = 46.0 + i as f32 * 9.0;
            for (name, end) in [(h!("Offset.X"), w), (h!("Offset.Y"), h)] {
                let a: Vec<f32> = (0..4).map(|_| self.dice.within(0.02, 0.98) * end).collect();
                cycle(&v, name, &[(0.0, a[0]), (0.25, a[1]), (0.5, a[2]), (0.75, a[3]), (1.0, a[0])], time, true, 0.0)?;
            }
            let (a, b) = (self.dice.within(0.7, 1.0), self.dice.within(0.35, 0.6));
            cycle(&v, h!("Opacity"), &[(0.0, a), (0.5, b), (1.0, a)], time * 0.37, true, 0.0)?;
        }
        self.grain()
    }
    /// Um chuvisco que não se vê, mas quebra as faixas dos degradês escuros.
    fn grain(&mut self) -> Result<()> {
        let (w, h) = (self.size.0.max(1.0) as u32, self.size.1.max(1.0) as u32);
        let mut px = vec![0u8; (w * h * 4) as usize];
        for c in px.chunks_exact_mut(4) {
            let r = self.dice.next();
            let a = (r % 5) as u8;
            let v = if r & 64 == 0 { a } else { 0 };
            c.copy_from_slice(&[v, v, v, a]);
        }
        let (l, b) = (self.gfx.layer()?, Bitmap::new(w, h, px));
        l.paint(w as f32, h as f32, 1.0, |p| p.image(&b, p.area(), 0.0, 1.0))?;
        self.root.Children()?.InsertAtTop(&l.visual)?;
        self._keep.push(l);
        Ok(())
    }
    fn stars(&mut self) -> Result<()> {
        let (w, h) = self.size;
        let gfx = self.gfx.clone();
        let c = &gfx.compositor;
        let far = (w * w + h * h).sqrt() / 2.0;
        for i in 0..190 {
            let col = rgb([0xffffff, 0xdbe7ff, 0xffe9cf, 0xc7d9ff][i % 4]);
            let side = h * self.dice.within(0.006, 0.013);
            let v = glow(c, side, &[(0.0, col), (0.35, col.alpha(0.8)), (1.0, col.alpha(0.0))])?;
            self.root.Children()?.InsertAtTop(&v)?;
            // Vem do meio para fora, cada vez mais depressa, como quem anda para a frente.
            let (a, near) = (self.dice.within(0.0, std::f32::consts::TAU), self.dice.within(0.02, 0.3));
            let time = self.dice.within(7.0, 16.0);
            let first = self.dice.within(0.0, time);
            let at = |t: f32| near + (1.12 - near) * t.powf(2.4);
            for (name, mid, dir) in [(h!("Offset.X"), w / 2.0, a.cos()), (h!("Offset.Y"), h / 2.0, a.sin())] {
                let steps: Vec<(f32, f32)> = (0..=8).map(|n| n as f32 / 8.0).map(|t| (t, mid + dir * far * at(t))).collect();
                cycle(&v, name, &steps, time, false, first)?;
            }
            for name in [h!("Scale.X"), h!("Scale.Y")] {
                cycle(&v, name, &[(0.0, 0.25), (0.6, 0.8), (1.0, 2.0)], time, false, first)?;
            }
            cycle(&v, h!("Opacity"), &[(0.0, 0.0), (0.18, 0.75), (1.0, 1.0)], time, false, first)?;
        }
        Ok(())
    }
    fn bubbles(&mut self) -> Result<()> {
        self.aurora(0.3)?;
        let (w, h) = self.size;
        let gfx = self.gfx.clone();
        let c = &gfx.compositor;
        for i in 0..26 {
            let side = h * self.dice.within(0.05, 0.24);
            let col = rgb([0x7aa2ff, 0x5eead4, 0xc4b5fd, 0xfda4af, 0x93c5fd][i % 5]);
            let v = c.CreateContainerVisual()?;
            v.SetSize(Vector2 { X: side, Y: side })?;
            v.SetAnchorPoint(Vector2 { X: 0.5, Y: 0.5 })?;
            // A casca clara na borda, e um brilho no alto.
            let shell = glow(c, side, &[(0.0, col.alpha(0.03)), (0.7, col.alpha(0.08)), (0.9, col.alpha(0.3)), (0.965, col.alpha(0.62)), (0.99, col.alpha(0.5)), (1.0, col.alpha(0.0))])?;
            let shine = glow(c, side * 0.34, &[(0.0, Color::WHITE.alpha(0.55)), (0.4, Color::WHITE.alpha(0.2)), (1.0, Color::WHITE.alpha(0.0))])?;
            shell.SetOffset(Vector3 { X: side / 2.0, Y: side / 2.0, Z: 0.0 })?;
            shine.SetOffset(Vector3 { X: side * 0.31, Y: side * 0.29, Z: 0.0 })?;
            v.Children()?.InsertAtTop(&shell)?;
            v.Children()?.InsertAtTop(&shine)?;
            self.root.Children()?.InsertAtTop(&v)?;
            let (time, x) = (self.dice.within(16.0, 38.0), self.dice.within(0.0, w));
            // Começa já no meio do caminho: a tela não espera as primeiras subirem.
            let (low, high, part) = (h + side, -side, self.dice.within(0.0, 1.0));
            let start = low + (high - low) * part;
            let turn = 1.0 - part;
            cycle(&v, h!("Offset.Y"), &[(0.0, start), (turn.clamp(0.001, 0.998), high), (turn.clamp(0.001, 0.998) + 0.001, low), (1.0, start)], time, false, 0.0)?;
            let sway = self.dice.within(0.02, 0.07) * w;
            cycle(&v, h!("Offset.X"), &[(0.0, x - sway), (0.5, x + sway), (1.0, x - sway)], self.dice.within(6.0, 13.0), true, 0.0)?;
        }
        Ok(())
    }

    /// De tempo em tempo: a hora anda, a foto troca.
    pub fn tick(&mut self) -> Result<()> {
        if self.face.is_some() {
            self.clock()?;
        }
        if self.album.is_some() {
            self.turn()?;
        }
        Ok(())
    }
    fn clock(&mut self) -> Result<()> {
        let (w, h) = self.size;
        let (time, day) = now();
        let Some(f) = &mut self.face else { return Ok(()) };
        if f.said == time {
            return Ok(());
        }
        let fresh = f.layers.is_empty();
        f.said = time.clone();
        let k = h / 700.0;
        let wide = self.gfx.shared.measure(&time, 170.0, 250, None).0.max(self.gfx.shared.measure(&day, 26.0, 450, None).0) + 40.0;
        let l = self.gfx.layer()?;
        l.paint(wide, 270.0, k, |p| {
            p.text(&time, rect(0.0, 0.0, wide, 210.0), style(170.0, 250, Color::WHITE.alpha(0.96), Align::Center));
            p.text(&day, rect(0.0, 214.0, wide, 40.0), style(26.0, 450, Color::WHITE.alpha(0.78), Align::Center));
        })?;
        // Um lugar novo a cada dois minutos: nenhum ponto da tela fica aceso o tempo todo.
        let (pw, ph) = (wide * k, 270.0 * k);
        let old = f.layers.last().map(|l| l.visual.Offset()).transpose()?;
        let at = match old {
            Some(o) if f.moved.elapsed() < Duration::from_secs(110) => o,
            _ if fresh => Vector3 { X: ((w - pw) / 2.0).round(), Y: ((h - ph) * 0.46).round(), Z: 0.0 },
            _ => {
                f.moved = Instant::now();
                Vector3 { X: (self.dice.within(0.06, 0.94) * (w - pw).max(0.0)).round(), Y: (self.dice.within(0.08, 0.92) * (h - ph).max(0.0)).round(), Z: 0.0 }
            }
        };
        l.visual.SetOffset(at)?;
        self.root.Children()?.InsertAtTop(&l.visual)?;
        let f = self.face.as_mut().unwrap();
        if !fresh {
            fade(&l.visual, Some(0.0), 1.0, secs(1.2), Duration::ZERO)?;
        }
        if let Some(o) = f.layers.last() {
            fade(&o.visual, None, 0.0, secs(0.9), Duration::ZERO)?;
        }
        f.layers.push(l);
        // O de antes do anterior já sumiu.
        if f.layers.len() > 2 {
            let gone = f.layers.remove(0);
            self.root.Children()?.Remove(&gone.visual)?;
        }
        Ok(())
    }
    fn turn(&mut self) -> Result<()> {
        let (w, h) = self.size;
        let Some(a) = &mut self.album else { return Ok(()) };
        if let Some((l, _)) = a.old.take_if(|o| o.1.elapsed() > CROSS) {
            self.root.Children()?.Remove(&l.visual)?;
        }
        if a.waiting {
            match a.got.try_recv() {
                Ok(Some(px)) => (a.waiting, a.misses, a.ready) = (false, 0, Some(Bitmap::new(px.w, px.h, px.bgra))),
                Ok(None) => (a.waiting, a.misses) = (false, a.misses + 1),
                Err(_) => {}
            }
        }
        // A próxima já fica lida, à espera da vez. Uma pasta só de fotos estragadas não gira à toa.
        if a.ready.is_none() && !a.waiting && a.misses < a.all.len() && !(a.shown.is_some() && a.all.len() == 1) {
            if a.at >= a.all.len() {
                a.at = 0;
                self.dice.shuffle(&mut a.all);
            }
            a.waiting = a.ask.send(a.all[a.at].clone()).is_ok();
            a.at += 1;
        }
        if a.old.is_some() || a.shown.as_ref().is_some_and(|s| s.1.elapsed() < STAY) {
            return Ok(());
        }
        let Some(b) = a.ready.take() else { return Ok(()) };
        // Cobre a tela inteira; o que sobra fica de fora.
        let k = (w / b.w as f32).max(h / b.h as f32);
        let tall = b.h as f32 > b.w as f32 && w > h;
        let l = self.gfx.layer()?;
        l.paint(w, h, 1.0, |p| {
            if tall {
                // Uma foto em pé cortada perde o assunto: fica inteira, sobre ela mesma bem escura.
                let (bw, bh) = (b.w as f32 * k, b.h as f32 * k);
                p.image(&b, rect((w - bw) / 2.0, (h - bh) / 2.0, bw, bh), 0.0, 0.22);
                p.image_fit(&b, rect(0.0, 0.0, w, h), 1.0);
            } else {
                let (bw, bh) = (b.w as f32 * k, b.h as f32 * k);
                p.image(&b, rect((w - bw) / 2.0, (h - bh) / 2.0, bw, bh), 0.0, 1.0);
            }
        })?;
        let c = &self.gfx.compositor;
        l.visual.SetCenterPoint(Vector3 { X: w * self.dice.within(0.25, 0.75), Y: h * self.dice.within(0.25, 0.75), Z: 0.0 })?;
        let near = self.dice.next() % 2 == 0;
        for name in [h!("Scale.X"), h!("Scale.Y")] {
            let z = c.CreateScalarKeyFrameAnimation()?;
            let line = c.CreateLinearEasingFunction()?;
            z.InsertKeyFrame(0.0, if near { 1.0 } else { 1.1 })?;
            z.InsertKeyFrameWithEasingFunction(1.0, if near { 1.1 } else { 1.0 }, &line)?;
            z.SetDuration(span(STAY + CROSS * 2))?;
            l.visual.StartAnimation(name, &z)?;
        }
        self.root.Children()?.InsertAtTop(&l.visual)?;
        let a = self.album.as_mut().unwrap();
        fade(&l.visual, Some(0.0), 1.0, CROSS, Duration::ZERO)?;
        a.old = a.shown.take().map(|x| (x.0, Instant::now()));
        a.shown = Some((l, Instant::now()));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sorteio_fica_dentro_e_embaralha_tudo() {
        let mut d = Dice::new();
        assert!((0..5000).map(|_| d.within(2.0, 3.0)).all(|v| (2.0..=3.0).contains(&v)));
        let mut v: Vec<u32> = (0..100).collect();
        d.shuffle(&mut v);
        assert_ne!(v, (0..100).collect::<Vec<_>>());
        v.sort();
        assert_eq!(v, (0..100).collect::<Vec<_>>());
    }
    #[test]
    fn acha_as_fotos() {
        let d = std::env::temp_dir().join(format!("smooth-saver-{}", std::process::id()));
        std::fs::create_dir_all(d.join("a/b")).unwrap();
        for f in ["1.JPG", "x.txt", "a/2.png", "a/b/3.heic", "a/b/nada"] {
            std::fs::write(d.join(f), b"").unwrap();
        }
        assert_eq!(pictures(&d).len(), 3);
        assert!(pictures(&d.join("nao existe")).is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }
    #[test]
    fn nomes_das_cenas() {
        assert!(ALL.into_iter().all(|s| Scene::of(s.key()) == s));
        assert_eq!(Scene::of("outra"), Scene::Aurora);
    }
}
