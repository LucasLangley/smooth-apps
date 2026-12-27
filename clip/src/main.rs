#![windows_subsystem = "windows"]
//! Smooth Clip: cortar, juntar e exportar vídeos. Os arquivos originais nunca mudam.
mod cut;
mod eye;
mod reel;

use smooth_base::tr;
use cut::{clock, Cut, Music, Piece, LEAST};
use eye::Eye;
use reel::{is, secs, ticks, Kind, Source, Work, PHOTO, SOUND, VIDEO};
use smooth_base::halo::Halo;
use smooth_base::menu::{Item, Row};
use smooth_base::pic::Image;
use smooth_base::shell::{self, About, Desk, Program, Reply, Tone, Ui, BAR, MINE, PAD};
use smooth_base::win::{self, Ev};
use smooth_base::{item, ops, pick, style};
use smooth_compose::glass::ui_color;
use smooth_compose::{Align, Bitmap, Painter};
use smooth_shapes::color::Color;
use smooth_shapes::{rect, Rect};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::Duration;
use windows::core::*;
use windows::Foundation::{Size, TypedEventHandler};
use windows::Media::Playback::*;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::System::Power::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::UI::Composition::*;
use windows_numerics::{Vector2, Vector3};

const TICK: usize = MINE;
/// Altura da faixa de botões e a da linha do tempo.
const TOOLS: f32 = 52.0;
const LINE: f32 = 146.0;
const RULER: f32 = 24.0;
const TALL: f32 = 66.0;
const SONG: f32 = 30.0;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Act {
    Add,
    Again,
    New,
    NewYes,
    Play,
    Cut,
    Head,
    Tail,
    Double,
    Delete,
    Undo,
    Redo,
    Closer,
    Wider,
    Ruler,
    Piece(usize),
    Edge(usize, bool),
    Volume,
    Hush,
    Song,
    SongVolume,
    NoSong,
    Export,
    Save(Kind),
    Stop,
    Watch,
    Show,
    LeaveYes,
}
enum Msg {
    Opened(PathBuf, Result<Source>, bool),
    Thumb(PathBuf, i64, Option<Image>),
    Made(PathBuf, Result<bool>),
    Ready,
    Ended,
    Failed,
    Sought,
    State,
}
struct Stage {
    black: SpriteVisual,
    video: SpriteVisual,
    clip: RectangleClip,
    /// Por cima da linha do tempo: onde está, onde vai cair, e o que está na mão.
    needle: Halo,
    knob: Halo,
    mark: Halo,
    ghost: Halo,
}
enum Hold {
    Piece { from: (f32, f32), off: bool },
    /// O que era antes de puxar a ponta, e a que distância dela o ponteiro pegou.
    Edge { was: Cut, off: f32 },
    Volume(Cut),
}
struct Clip {
    player: MediaPlayer,
    session: MediaPlaybackSession,
    _surface: Option<MediaPlayerSurface>,
    stage: Stage,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    asks: Sender<(PathBuf, bool)>,
    thumbs: Sender<(PathBuf, i64)>,
    pictures: HashMap<(PathBuf, i64), Option<Rc<Bitmap>>>,
    sources: HashMap<PathBuf, Source>,
    opening: usize,
    cut: Cut,
    past: Vec<Cut>,
    future: Vec<Cut>,
    sel: Option<usize>,
    /// Onde a prévia está, em segundos do vídeo pronto.
    t: f64,
    /// A prévia já mostra o vídeo como ele está.
    ready: bool,
    seeking: bool,
    want: Option<f64>,
    /// Pontos por segundo, e o segundo que está na borda esquerda.
    zoom: f64,
    left: f64,
    /// Tudo cabe na janela; se a pessoa aproximar, deixa de seguir.
    whole: bool,
    hold: Option<Hold>,
    work: Option<Arc<Work>>,
    made: Option<PathBuf>,
    old: Option<Cut>,
    leaving: bool,
}

fn stage(d: &Desk<Clip>) -> Result<Stage> {
    let c = &d.gfx.compositor;
    let (k, a) = (d.k, d.theme.pal.accent);
    let none = Color::WHITE.alpha(0.0);
    let s = Stage {
        black: c.CreateSpriteVisual()?,
        video: c.CreateSpriteVisual()?,
        clip: c.CreateRectangleClip()?,
        needle: Halo::new(&d.gfx, 1.0 * k, d.theme.pal.text, none)?,
        knob: Halo::new(&d.gfx, 5.0 * k, d.theme.pal.text, none)?,
        mark: Halo::new(&d.gfx, 2.0 * k, a, none)?,
        ghost: Halo::new(&d.gfx, 10.0 * k, a.alpha(0.35), a)?,
    };
    s.black.SetBrush(&c.CreateColorBrushWithColor(ui_color(Color::BLACK))?)?;
    s.black.SetClip(&s.clip)?;
    s.black.Children()?.InsertAtTop(&s.video)?;
    d.back.Children()?.InsertAtTop(&s.black)?;
    for h in [&s.ghost, &s.mark, &s.needle, &s.knob] {
        d.front.Children()?.InsertAtTop(&h.visual)?;
    }
    Ok(s)
}
fn project() -> Option<PathBuf> {
    Some(shell::folder(Clip::ABOUT.folder)?.join("projeto.txt"))
}
fn name(p: &Path) -> String {
    p.file_stem().unwrap_or_default().to_string_lossy().into()
}
/// Uma thread que fala com o Windows sem travar a janela.
fn work(f: impl FnOnce() + Send + 'static) {
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        f();
    });
}
/// As miniaturas: as pedidas por último saem primeiro, porque são as que estão à vista.
fn painter(rx: Receiver<(PathBuf, i64)>, tx: Sender<Msg>, bell: impl Fn(), tall: u32) {
    eye::start();
    let mut open: HashMap<PathBuf, Option<Eye>> = HashMap::new();
    let mut todo = vec![];
    loop {
        let mut new = vec![];
        if todo.is_empty() {
            match rx.recv() {
                Ok(j) => new.push(j),
                Err(_) => return,
            }
        }
        // Dentro de um pedido, da esquerda para a direita.
        new.extend(rx.try_iter());
        new.reverse();
        todo.extend(new);
        let Some((p, ms)) = todo.pop() else { continue };
        let e = open.entry(p.clone()).or_insert_with(|| Eye::open(&p, tall).ok());
        let i = e.as_ref().and_then(|e| e.frame(ms as f64 / 1000.0, tall).ok());
        if tx.send(Msg::Thumb(p, ms, i)).is_err() {
            return;
        }
        bell();
    }
}

impl Clip {
    fn playing(&self) -> bool {
        matches!(self.session.PlaybackState(), Ok(MediaPlaybackState::Playing | MediaPlaybackState::Buffering))
    }
    fn screen(&self, (w, h): (f32, f32)) -> Rect {
        rect(PAD, BAR, w - PAD * 2.0, (h - BAR - TOOLS - LINE - PAD).max(40.0))
    }
    fn tools(&self, (w, h): (f32, f32)) -> Rect {
        rect(PAD, h - PAD - LINE - TOOLS, w - PAD * 2.0, TOOLS)
    }
    fn line(&self, (w, h): (f32, f32)) -> Rect {
        rect(PAD, h - PAD - LINE, w - PAD * 2.0, LINE)
    }
    /// Onde os pedaços aparecem, com uma folga nas pontas.
    fn track(&self, size: (f32, f32)) -> Rect {
        let l = self.line(size);
        rect(l.x + 14.0, l.y + RULER + 4.0, l.w - 28.0, TALL)
    }
    fn x(&self, size: (f32, f32), t: f64) -> f32 {
        self.track(size).x + ((t - self.left) * self.zoom) as f32
    }
    fn time_at(&self, size: (f32, f32), x: f32) -> f64 {
        (self.left + ((x - self.track(size).x) as f64) / self.zoom).clamp(0.0, self.cut.total())
    }
    fn snug(&self, size: (f32, f32)) -> f64 {
        (self.track(size).w as f64 * 0.97 / self.cut.total().max(1.0)).min(400.0)
    }
    /// Aproxima ou afasta em volta de um momento, que não sai do lugar.
    fn zoom_to(&mut self, d: &mut Desk<Self>, z: f64, around: f64) {
        let least = self.snug(d.size);
        let x = (around - self.left) * self.zoom;
        self.zoom = z.clamp(least, 400.0f64.max(least));
        self.whole = self.zoom <= least * 1.001;
        self.left = around - x / self.zoom;
        self.pan(d, 0.0);
    }
    fn pan(&mut self, d: &mut Desk<Self>, by: f64) {
        let seen = self.track(d.size).w as f64 / self.zoom;
        self.left = (self.left + by).min(self.cut.total() - seen * 0.97).max(0.0);
        d.paint();
    }
    fn settle(&mut self, d: &mut Desk<Self>) {
        if self.whole || self.zoom < self.snug(d.size) {
            (self.zoom, self.left, self.whole) = (self.snug(d.size), 0.0, true);
        }
        self.pan(d, 0.0);
    }

    // ---- mudanças ------------------------------------------------------------------------------

    /// Muda o corte, guardando como estava. `f` diz se mudou mesmo.
    fn change(&mut self, d: &mut Desk<Self>, f: impl FnOnce(&mut Cut) -> bool) -> Result<()> {
        let was = self.cut.clone();
        if f(&mut self.cut) && was != self.cut {
            self.past.push(was);
            self.future.clear();
            return self.changed(d);
        }
        d.paint();
        Ok(())
    }
    fn changed(&mut self, d: &mut Desk<Self>) -> Result<()> {
        self.sel = self.sel.filter(|i| *i < self.cut.pieces.len());
        self.t = self.t.min(self.cut.total());
        self.settle(d);
        d.sub = match self.cut.pieces.len() {
            0 => String::new(),
            _ => format!("{}  ·  {}", clock(self.cut.total(), false), if self.cut.pieces.len() == 1 { tr!("1 pedaço").into() } else { tr!("{} pedaços", self.cut.pieces.len()) }),
        };
        if let Some(p) = project() {
            let _ = p.parent().map(std::fs::create_dir_all);
            let _ = std::fs::write(p, self.cut.save());
        }
        self.rebuild(d)
    }
    /// Refaz a prévia com o corte de agora.
    fn rebuild(&mut self, d: &mut Desk<Self>) -> Result<()> {
        let _ = self.player.Pause();
        (self.ready, self.seeking, self.want) = (false, false, None);
        if self.cut.pieces.is_empty() {
            self.player.SetSource(None)?;
        } else {
            let (size, _) = reel::shape(&self.cut, &self.sources);
            let made = reel::build(&self.cut, &self.sources).and_then(|m| reel::preview(&m, size));
            match made {
                Ok(s) => self.player.SetSource(&s)?,
                Err(_) => d.say(tr!("O Windows não conseguiu montar a prévia")),
            }
        }
        self.show(d)
    }
    fn step(&mut self, d: &mut Desk<Self>, back: bool) -> Result<()> {
        let Some(c) = (if back { self.past.pop() } else { self.future.pop() }) else {
            d.say(if back { tr!("Não há o que desfazer") } else { tr!("Não há o que refazer") });
            return Ok(());
        };
        let now = std::mem::replace(&mut self.cut, c);
        if back { self.future.push(now) } else { self.past.push(now) }
        self.changed(d)
    }
    fn add(&mut self, d: &mut Desk<Self>, v: Vec<PathBuf>) {
        let good: Vec<PathBuf> = v.iter().filter(|p| is(p, &VIDEO) || is(p, &PHOTO) || is(p, &SOUND)).map(|p| std::path::absolute(p).unwrap_or(p.clone())).collect();
        if good.is_empty() && !v.is_empty() {
            d.say(tr!("Só vídeos, fotos e músicas"));
        }
        for p in good {
            self.opening += 1;
            let _ = self.asks.send((p, true));
        }
        d.paint();
    }
    fn opened(&mut self, d: &mut Desk<Self>, p: PathBuf, r: Result<Source>, place: bool) -> Result<()> {
        self.opening = self.opening.saturating_sub(1);
        let whole = match r {
            Ok(s) => {
                let n = s.secs();
                self.sources.insert(p.clone(), s);
                n
            }
            Err(_) => {
                d.say(tr!("O Windows não sabe abrir \"{}\"", name(&p)));
                // Sem ele, um trabalho antigo não fecha a conta: sai o que dependia dele.
                self.cut.pieces.retain(|x| x.path != p);
                self.cut.music = self.cut.music.take().filter(|m| m.path != p);
                return if self.opening == 0 { self.changed(d) } else { Ok(()) };
            }
        };
        if !place {
            // Um trabalho antigo voltando: a prévia espera o último arquivo.
            return if self.opening == 0 { self.changed(d) } else { Ok(()) };
        }
        let at = self.sel.map_or(self.cut.pieces.len(), |i| i + 1).min(self.cut.pieces.len());
        let song = is(&p, &SOUND);
        let long = if is(&p, &PHOTO) { 4.0 } else { whole };
        if !song && long < LEAST {
            d.say(tr!("Esse vídeo não tem duração"));
            return Ok(());
        }
        self.change(d, |c| {
            if song {
                c.music = Some(Music { path: p, whole, volume: 0.6 });
            } else {
                c.pieces.insert(at, Piece { path: p, from: 0.0, to: long, whole, volume: 1.0 });
            }
            true
        })?;
        // O próximo que chegar entra depois deste.
        if !song && self.sel.is_some() {
            self.sel = Some(at);
        }
        if song && self.cut.pieces.is_empty() {
            d.say(tr!("A música toca junto quando houver um vídeo"));
        }
        Ok(())
    }

    // ---- prévia --------------------------------------------------------------------------------

    fn seek(&mut self, d: &Desk<Self>, t: f64) -> Result<()> {
        self.t = t.clamp(0.0, self.cut.total());
        self.point(d)?;
        if !self.ready {
            return Ok(());
        }
        // Um pedido por vez; enquanto um anda, só o último interessa.
        if self.seeking {
            self.want = Some(self.t);
            return Ok(());
        }
        self.seeking = true;
        // No fim exato não há quadro.
        self.session.SetPosition(ticks(self.t.min(self.cut.total() - 0.04)))
    }
    /// Põe o ponteiro do tempo no lugar.
    fn point(&self, d: &Desk<Self>) -> Result<()> {
        let (l, r) = (self.line(d.size), self.track(d.size));
        let x = self.x(d.size, self.t);
        if self.cut.pieces.is_empty() || x < r.x - 8.0 || x > r.right() + 8.0 {
            self.stage.needle.hide(Duration::ZERO)?;
            return self.stage.knob.hide(Duration::ZERO);
        }
        self.stage.needle.go(rect(x - 1.0, l.y + 14.0, 2.0, r.bottom() + 5.0 - l.y - 14.0).scale(d.k), None, Duration::ZERO)?;
        self.stage.knob.go(rect(x - 5.0, l.y + 6.0, 10.0, 14.0).scale(d.k), None, Duration::ZERO)
    }
    fn show(&mut self, d: &mut Desk<Self>) -> Result<()> {
        let on = !self.cut.pieces.is_empty();
        self.stage.black.SetIsVisible(on)?;
        if on {
            let a = self.screen(d.size).scale(d.k);
            let ((w, h), _) = reel::shape(&self.cut, &self.sources);
            let z = (a.w / w as f32).min(a.h / h as f32);
            let (w, h) = ((w as f32 * z).round().max(1.0), (h as f32 * z).round().max(1.0));
            self.stage.black.SetOffset(Vector3 { X: (a.x + (a.w - w) / 2.0).round(), Y: (a.y + (a.h - h) / 2.0).round(), Z: 0.0 })?;
            self.stage.black.SetSize(Vector2 { X: w, Y: h })?;
            // Um ponto a mais de cada lado: o arredondamento da medida deixava um fio preto na borda.
            self.stage.video.SetSize(Vector2 { X: w + 2.0, Y: h + 2.0 })?;
            self.stage.video.SetOffset(Vector3 { X: -1.0, Y: -1.0, Z: 0.0 })?;
            self.stage.clip.SetRight(w)?;
            self.stage.clip.SetBottom(h)?;
            let q = Vector2 { X: 12.0 * d.k, Y: 12.0 * d.k };
            self.stage.clip.SetTopLeftRadius(q)?;
            self.stage.clip.SetTopRightRadius(q)?;
            self.stage.clip.SetBottomLeftRadius(q)?;
            self.stage.clip.SetBottomRightRadius(q)?;
            self.player.SetSurfaceSize(Size { Width: w, Height: h })?;
        }
        self.point(d)?;
        d.paint();
        Ok(())
    }
    fn toggle(&mut self, d: &mut Desk<Self>) -> Result<()> {
        if self.cut.pieces.is_empty() {
            return self.act(d, Act::Add);
        }
        if self.playing() {
            return self.player.Pause();
        }
        if self.t > self.cut.total() - 0.1 {
            self.seek(d, 0.0)?;
        }
        self.player.Play()
    }
    /// Um quadro para o lado.
    fn nudge(&mut self, d: &mut Desk<Self>, by: f64) -> Result<()> {
        self.player.Pause()?;
        d.paint();
        self.seek(d, self.t + by)?;
        self.follow(d)
    }
    /// Não deixa o ponteiro do tempo sair da vista.
    fn follow(&mut self, d: &mut Desk<Self>) -> Result<()> {
        let seen = self.track(d.size).w as f64 / self.zoom;
        if self.t < self.left || self.t > self.left + seen {
            self.left = self.t - seen * 0.1;
            self.pan(d, 0.0);
        }
        self.point(d)
    }

    // ---- desenho -------------------------------------------------------------------------------

    fn ruler(&self, p: &Painter, ui: &Ui<Act>, r: Rect, y: f32) {
        const STEPS: [f64; 15] = [0.1, 0.5, 1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0, 1200.0, 1800.0, 3600.0];
        let s = STEPS.into_iter().find(|s| s * self.zoom >= 64.0).unwrap_or(3600.0);
        let mut n = (self.left / s).floor();
        loop {
            let x = r.x + ((n * s - self.left) * self.zoom) as f32;
            if x > r.right() {
                break;
            }
            for i in 0..5 {
                let x = x + (s * self.zoom / 5.0) as f32 * i as f32;
                if x >= r.x - 1.0 && x <= r.right() {
                    p.fill(rect(x, y + if i == 0 { 12.0 } else { 16.0 }, 1.0, if i == 0 { 8.0 } else { 4.0 }), 0.0, ui.pal.line);
                }
            }
            if x >= r.x - 1.0 {
                p.text(&if s < 1.0 { clock(n * s, true) } else { clock(n * s, false) }, rect(x + 4.0, y + 3.0, 70.0, 14.0), style(10.5, 450, ui.pal.faint, Align::Left));
            }
            n += 1.0;
        }
    }
    /// De quanto em quanto tempo há uma miniatura: só alguns valores, para as mesmas servirem ao
    /// aproximar e afastar.
    fn beat(&self, wide: f32) -> f64 {
        let mut s = 0.25;
        while s * self.zoom < wide as f64 * 0.75 {
            s *= 2.0;
        }
        s
    }
    fn piece(&mut self, p: &mut Painter, ui: &mut Ui<Act>, i: usize, r: Rect, view: Rect) {
        let pal = ui.pal;
        let c = self.cut.pieces[i].clone();
        let on = self.sel == Some(i);
        let inner = r.inset(1.0, 0.0);
        if inner.right() < view.x || inner.x > view.right() {
            return;
        }
        p.fill(inner, 4.0, pal.raised);
        let size = match self.sources.get(&c.path) {
            Some(Source::Film { size, .. }) => *size,
            _ => (16, 9),
        };
        // Muito estreitas ou muito largas, as miniaturas atrapalham em vez de ajudar.
        let wide = (TALL * size.0 as f32 / size.1.max(1) as f32).clamp(28.0, 160.0);
        let photo = is(&c.path, &PHOTO);
        let s = self.beat(wide);
        let mut n = (c.from / s).floor();
        p.clip(inner);
        loop {
            let t = n * s;
            let x = r.x + ((t - c.from) * self.zoom) as f32;
            if t >= c.to || x > view.right() {
                break;
            }
            let w = (s * self.zoom) as f32;
            if x + w > view.x {
                let key = (c.path.clone(), if photo { 0 } else { (t * 1000.0) as i64 });
                match self.pictures.get(&key) {
                    Some(Some(b)) => {
                        let bw = TALL * b.w as f32 / b.h.max(1) as f32;
                        let mut at = x;
                        while at < x + w {
                            p.image(b, rect(at, r.y, bw, TALL), 0.0, 1.0);
                            at += bw;
                        }
                    }
                    Some(None) => {}
                    None => {
                        self.pictures.insert(key.clone(), None);
                        let _ = self.thumbs.send(key);
                    }
                }
            }
            n += 1.0;
        }
        p.unclip();
        // O nome sobre as imagens, legível em qualquer uma.
        if inner.w > 46.0 {
            let x = inner.x.max(view.x);
            let w = inner.right().min(view.right()) - x;
            let s = item::middle(p, &name(&c.path), w - 34.0, 10.5, 600);
            let tw = p.measure(&s, 10.5, 600) + 14.0 + if c.volume == 0.0 { 16.0 } else { 0.0 };
            if w > 40.0 {
                let b = rect(x + 6.0, r.y + 6.0, tw, 18.0);
                p.fill(b, 6.0, Color::BLACK.alpha(0.62));
                if c.volume == 0.0 {
                    p.icon('\u{E74F}', rect(b.right() - 20.0, b.y, 16.0, 18.0), 10.0, Color::WHITE);
                }
                p.text(&s, rect(b.x + 7.0, b.y, tw, 18.0), style(10.5, 600, Color::WHITE, Align::Left));
            }
        }
        p.stroke(inner, 4.0, if on { 2.0 } else { 1.0 }, if on { pal.accent } else { pal.line });
        ui.drag(rect(r.x.max(view.x), r.y, r.right().min(view.right()) - r.x.max(view.x), r.h), Act::Piece(i));
        if on {
            for end in [false, true] {
                let w = (inner.w * 0.3).min(11.0);
                let h = rect(if end { inner.right() - w } else { inner.x }, r.y, w, r.h);
                if h.x >= view.x - 12.0 && h.x <= view.right() {
                    p.fill(h, 3.0, pal.accent);
                    if w > 8.0 {
                        p.fill(h.center(2.0, 20.0), 1.0, pal.on_accent);
                    }
                    ui.drag(h.inset(-3.0, 0.0), Act::Edge(i, end));
                }
            }
        }
    }
    fn draw_line(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        let (l, r) = (self.line(ui.size), self.track(ui.size));
        ui.card(p, l);
        ui.drag(rect(l.x, l.y, l.w, RULER + 2.0), Act::Ruler);
        let view = rect(l.x + 6.0, r.y, l.w - 12.0, r.h);
        self.ruler(p, ui, rect(r.x, l.y, r.w + 8.0, RULER), l.y);
        // Puxando o começo de um pedaço, o que vem depois não se mexe até soltar.
        let slip = match &self.hold {
            Some(Hold::Edge { was, .. }) => was.total() - self.cut.total(),
            _ => 0.0,
        };
        let head = matches!((&self.hold, self.sel), (Some(Hold::Edge { was, .. }), Some(i)) if was.pieces[i].from != self.cut.pieces[i].from);
        p.clip(view);
        let mut t = 0.0;
        let mut last = None;
        for i in 0..self.cut.pieces.len() {
            let n = self.cut.pieces[i].long();
            let off = if head && self.sel.is_some_and(|s| i >= s) { slip } else { 0.0 };
            let q = rect(self.x(ui.size, t + off), r.y, (n * self.zoom) as f32, TALL);
            if self.sel == Some(i) {
                last = Some(q);
            } else {
                self.piece(p, ui, i, q, view);
            }
            t += n;
        }
        // O escolhido por cima, com as pontas dele.
        if let (Some(q), Some(i)) = (last, self.sel) {
            self.piece(p, ui, i, q, view);
        }
        p.unclip();
        let s = rect(r.x, r.bottom() + 9.0, r.w, SONG);
        match self.cut.music.clone() {
            Some(m) => {
                let w = ((self.cut.total() - self.left) * self.zoom) as f32;
                let q = rect(s.x, s.y, w.clamp(320.0f32.min(s.w), s.w), SONG);
                p.fill(q, 9.0, pal.accent.alpha(0.16));
                p.stroke(q, 9.0, 1.0, pal.accent.alpha(0.4));
                p.icon('\u{E8D6}', rect(q.x + 6.0, q.y, 22.0, q.h), 12.0, pal.accent);
                p.text(&item::middle(p, &name(&m.path), q.w - 210.0, 12.0, 550), rect(q.x + 32.0, q.y, q.w - 210.0, q.h), style(12.0, 550, pal.text, Align::Left));
                ui.slider(p, rect(q.right() - 150.0, q.y, 104.0, q.h), m.volume, Act::SongVolume);
                ui.icon(p, rect(q.right() - 32.0, q.y + 2.0, 26.0, 26.0), '\u{E711}', false, tr!("Tirar a música"), Act::NoSong);
            }
            None => {
                let q = rect(s.x, s.y, 158.0, SONG);
                p.icon('\u{E8D6}', rect(q.x + 6.0, q.y, 22.0, q.h), 12.0, pal.dim);
                p.text(tr!("Pôr uma música"), rect(q.x + 32.0, q.y, 124.0, q.h), style(12.0, 500, pal.dim, Align::Left));
                ui.hit(q, Act::Song);
            }
        }
    }
    fn draw_tools(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        let r = self.tools(ui.size);
        let y = r.y + 4.0;
        let c = r.cx();
        if let Some(w) = &self.work {
            let v = w.done.load(Ordering::Relaxed) as f32 / 1000.0;
            p.text(&tr!("Exportando  {}%", (v * 100.0) as u32), rect(r.x + 8.0, y, 140.0, 44.0), style(13.0, 600, pal.text, Align::Left));
            let b = rect(r.x + 152.0, y + 19.0, r.w - 152.0 - 110.0, 6.0);
            p.fill(b, 3.0, pal.track);
            p.fill(rect(b.x, b.y, (b.w * v).max(6.0), b.h), 3.0, pal.accent);
            ui.button(p, rect(r.right() - 98.0, y + 5.0, 98.0, 34.0), tr!("Parar"), Tone::Plain, Act::Stop);
            return;
        }
        let on = self.playing();
        p.circle(c, y + 22.0, 21.0, pal.accent);
        p.icon(if on { '\u{E769}' } else { '\u{E768}' }, rect(c - 21.0 + if on { 0.0 } else { 1.5 }, y + 1.0, 42.0, 42.0), 16.0, pal.on_accent);
        ui.round(rect(c - 21.0, y + 1.0, 42.0, 42.0), 21.0, Act::Play);
        p.text(&clock(self.t, true), rect(c - 116.0, y, 84.0, 44.0), style(12.5, 600, pal.text, Align::Right));
        p.text(&clock(self.cut.total(), true), rect(c + 32.0, y, 84.0, 44.0), style(12.5, 450, pal.dim, Align::Left));
        let mut x = r.x;
        for (g, tip, a) in [
            ('\u{E8C6}', tr!("Cortar aqui (S)"), Act::Cut),
            ('\u{E74D}', tr!("Tirar o pedaço escolhido (Del)"), Act::Delete),
            ('\u{E7A7}', tr!("Desfazer (Ctrl+Z)"), Act::Undo),
            ('\u{E7A6}', tr!("Refazer (Ctrl+Y)"), Act::Redo),
        ] {
            ui.icon(p, rect(x, y + 5.0, 34.0, 34.0), g, false, tip, a);
            x += 36.0;
        }
        let mut x = r.right() - 34.0;
        ui.icon(p, rect(x, y + 5.0, 34.0, 34.0), '\u{E8A3}', false, tr!("Aproximar (Ctrl+roda)"), Act::Closer);
        x -= 36.0;
        ui.icon(p, rect(x, y + 5.0, 34.0, 34.0), '\u{E71F}', false, tr!("Afastar"), Act::Wider);
        if let (Some(q), true) = (self.sel.and_then(|i| self.cut.pieces.get(i)), r.w > 700.0) {
            x -= 116.0;
            let v = q.volume;
            ui.slider(p, rect(x, y + 10.0, 96.0, 24.0), v, Act::Volume);
            ui.icon(p, rect(x - 44.0, y + 5.0, 34.0, 34.0), if v == 0.0 { '\u{E74F}' } else { '\u{E995}' }, false, tr!("Som deste pedaço"), Act::Hush);
        }
    }
    fn export(&mut self, d: &mut Desk<Self>, kind: Kind, to: PathBuf) -> Result<()> {
        if self.sources.keys().any(|p| p.as_os_str().eq_ignore_ascii_case(to.as_os_str())) {
            d.say(tr!("Esse arquivo está sendo usado no vídeo; escolha outro nome"));
            return Ok(());
        }
        let w = Arc::new(Work::default());
        let (c, all, tx, bell, w2) = (self.cut.clone(), self.sources.clone(), self.tx.clone(), d.bell(), w.clone());
        self.work = Some(w);
        work(move || {
            // O computador não dorme no meio.
            unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) };
            let r = reel::render(&c, &all, kind, &to, &w2);
            let _ = tx.send(Msg::Made(to, r));
            bell();
        });
        d.paint();
        Ok(())
    }
    fn made(&mut self, d: &mut Desk<Self>, to: PathBuf, r: Result<bool>) -> Result<()> {
        self.work = None;
        d.paint();
        if self.leaving {
            d.quit();
            return Ok(());
        }
        match r {
            Ok(true) => {
                let mb = std::fs::metadata(&to).map_or(0, |m| m.len()) as f64 / 1048576.0;
                let size = if mb < 10.0 { format!("{mb:.1}").replace('.', smooth_base::lang::comma()) } else { format!("{mb:.0}") };
                let s = format!("{}  ·  {}  ·  {size} MB", to.file_name().unwrap_or_default().to_string_lossy(), clock(self.cut.total(), false));
                self.made = Some(to);
                d.ask(tr!("Pronto"), s, vec![Reply { text: tr!("Assistir"), tone: Tone::Accent, act: Some(Act::Watch) }, Reply { text: tr!("Mostrar na pasta"), tone: Tone::Plain, act: Some(Act::Show) }, Reply { text: tr!("Fechar"), tone: Tone::Plain, act: None }])
            }
            Ok(false) => {
                d.say(tr!("Parou; nada foi gravado"));
                Ok(())
            }
            Err(e) => d.ask(tr!("Não deu para exportar"), tr!("O Windows respondeu: {}", if e.message().is_empty() { tr!("erro sem explicação").into() } else { e.message() }), vec![Reply { text: tr!("Entendi"), tone: Tone::Plain, act: None }]),
        }
    }
    /// Põe em segundos do arquivo a ponta que o ponteiro segura.
    fn pull(&mut self, d: &mut Desk<Self>, i: usize, end: bool, at: (f32, f32)) -> Result<()> {
        let Some(Hold::Edge { was, off }) = &self.hold else { return Ok(()) };
        let old = &was.pieces[i];
        let t = self.left + ((at.0 - off - self.track(d.size).x) as f64) / self.zoom - was.start(i);
        let to = old.from + t;
        // Perto do ponteiro do tempo, gruda nele.
        let needle = old.from + self.t - was.start(i);
        let to = if (to - needle).abs() * self.zoom < 7.0 { needle } else { to };
        let (base, was_from) = (was.start(i), old.from);
        self.cut.trim(i, end, to);
        // Mostra o quadro da ponta, enquanto a prévia antiga ainda o tiver.
        let p = &self.cut.pieces[i];
        let see = base + if end { p.to - 0.04 } else { p.from } - was_from;
        let keep = self.t;
        self.seek(d, see)?;
        self.t = keep;
        self.point(d)
    }
}

impl Program for Clip {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothClip", name: "Cortar vídeo", folder: "Smooth Clip", icon: '\u{E8C6}', size: (1080.0, 720.0), min: (640.0, 500.0) };

    fn new(d: &mut Desk<Self>) -> Result<Self> {
        let player = MediaPlayer::new()?;
        player.CommandManager()?.SetIsEnabled(false)?;
        player.SetIsMuted(cfg!(debug_assertions))?;
        let session = player.PlaybackSession()?;
        let (tx, rx) = channel::<Msg>();
        let say = |m: fn() -> Msg| {
            let (tx, bell) = (tx.clone(), d.bell());
            move || {
                let _ = tx.send(m());
                bell();
                Ok::<(), Error>(())
            }
        };
        let f = say(|| Msg::Ready);
        player.MediaOpened(&TypedEventHandler::new(move |_, _| f()))?;
        let f = say(|| Msg::Ended);
        player.MediaEnded(&TypedEventHandler::new(move |_, _| f()))?;
        let f = say(|| Msg::Failed);
        player.MediaFailed(&TypedEventHandler::new(move |_, _| f()))?;
        let f = say(|| Msg::Sought);
        session.SeekCompleted(&TypedEventHandler::new(move |_, _| f()))?;
        let f = say(|| Msg::State);
        session.PlaybackStateChanged(&TypedEventHandler::new(move |_, _| f()))?;

        let (asks, todo) = channel::<(PathBuf, bool)>();
        let (t, bell) = (tx.clone(), d.bell());
        work(move || {
            for (p, place) in todo {
                let r = reel::open(&p);
                if t.send(Msg::Opened(p, r, place)).is_err() {
                    return;
                }
                bell();
            }
        });
        let (thumbs, todo) = channel();
        let (t, bell, tall) = (tx.clone(), d.bell(), (TALL * d.k) as u32);
        work(move || painter(todo, t, bell, tall));

        let stage = stage(d)?;
        let surface = player.GetSurface(&d.gfx.compositor)?;
        stage.video.SetBrush(&d.gfx.compositor.CreateSurfaceBrushWithSurface(&surface.CompositionSurface()?)?)?;
        let old = project().and_then(|p| std::fs::read_to_string(p).ok()).map(|s| Cut::load(&s, |p| p.is_file()).0).filter(|c| !c.pieces.is_empty());
        let mut s = Clip { player, session, _surface: Some(surface), stage, tx, rx, asks, thumbs, pictures: HashMap::new(), sources: HashMap::new(), opening: 0, cut: Cut::default(), past: vec![], future: vec![], sel: None, t: 0.0, ready: false, seeking: false, want: None, zoom: 60.0, left: 0.0, whole: true, hold: None, work: None, made: None, old, leaving: false };
        d.free = 240.0;
        win::accept(d.hwnd);
        s.add(d, std::env::args_os().skip(1).map(PathBuf::from).collect());
        d.timer(TICK, 33);
        Ok(s)
    }
    fn closing(&mut self, d: &mut Desk<Self>) -> bool {
        if self.work.is_none() || win::leaving() {
            let _ = self.player.Pause();
            return true;
        }
        let _ = d.ask(tr!("Parar de exportar?"), tr!("O vídeo ainda não ficou pronto. O seu trabalho fica guardado."), vec![Reply { text: tr!("Continuar"), tone: Tone::Accent, act: None }, Reply { text: tr!("Parar e sair"), tone: Tone::Red, act: Some(Act::LeaveYes) }]);
        false
    }
    fn placed(&mut self, d: &mut Desk<Self>, fresh: bool) -> Result<()> {
        if fresh {
            self.stage = stage(d)?;
            let s = self.player.GetSurface(&d.gfx.compositor)?;
            self.stage.video.SetBrush(&d.gfx.compositor.CreateSurfaceBrushWithSurface(&s.CompositionSurface()?)?)?;
            self._surface = Some(s);
        }
        self.settle(d);
        self.show(d)
    }
    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        let (w, h) = ui.size;
        if self.cut.pieces.is_empty() {
            let y = h / 2.0 - 110.0;
            if self.opening > 0 {
                return p.text(tr!("Abrindo…"), rect(0.0, y + 70.0, w, 28.0), style(16.0, 600, pal.dim, Align::Center));
            }
            p.icon('\u{E8B2}', rect(0.0, y, w, 60.0), 42.0, pal.faint);
            p.text(tr!("Escolha um vídeo"), rect(0.0, y + 70.0, w, 28.0), style(17.0, 600, pal.text, Align::Center));
            p.text(tr!("Ou solte aqui vídeos, fotos e uma música. Os originais nunca mudam."), rect(PAD, y + 98.0, w - PAD * 2.0, 22.0), style(13.0, 450, pal.dim, Align::Center));
            let two = self.old.is_some();
            ui.button(p, rect(w / 2.0 - if two { 185.0 } else { 80.0 }, y + 140.0, if two { 180.0 } else { 160.0 }, 40.0), tr!("Escolher vídeos"), Tone::Accent, Act::Add);
            if two {
                ui.button(p, rect(w / 2.0 + 5.0, y + 140.0, 180.0, 40.0), tr!("Continuar o último"), Tone::Plain, Act::Again);
            }
            return;
        }
        let x = ui.bar.right() - 100.0;
        if self.work.is_none() {
            ui.button(p, rect(x, 11.0, 100.0, 34.0), tr!("Exportar"), Tone::Accent, Act::Export);
        }
        ui.icon(p, rect(x - 42.0, 11.0, 34.0, 34.0), '\u{E710}', false, tr!("Pôr mais vídeos ou fotos (Ctrl+O)"), Act::Add);
        ui.icon(p, rect(x - 78.0, 11.0, 34.0, 34.0), '\u{E8A5}', false, tr!("Começar outro (Ctrl+N)"), Act::New);
        self.draw_tools(p, ui);
        self.draw_line(p, ui);
    }
    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        let i = |icon, text, keys, on, act| Row::Item(Item { icon, text, keys, on, red: false, act });
        match a {
            Act::Add | Act::Song => {
                let list = |v: &[&str]| v.iter().map(|e| format!("*.{e}")).collect::<Vec<_>>().join(";");
                let film = [&VIDEO[..], &PHOTO[..]].concat();
                let (names, all) = if a == Act::Song { (tr!("Músicas"), list(&SOUND)) } else { (tr!("Vídeos e fotos"), list(&film)) };
                d.modal(move |h| pick::open(h, &[(names, &all)]), |s, d, v| {
                    s.add(d, v);
                    Ok(())
                });
            }
            Act::Again => {
                if let Some(c) = self.old.take() {
                    let mut v: Vec<PathBuf> = c.pieces.iter().map(|p| p.path.clone()).chain(c.music.iter().map(|m| m.path.clone())).collect();
                    v.sort();
                    v.dedup();
                    self.cut = c;
                    self.opening += v.len();
                    for p in v {
                        let _ = self.asks.send((p, false));
                    }
                }
            }
            Act::New => {
                if !self.cut.pieces.is_empty() {
                    return d.ask(tr!("Começar outro vídeo?"), tr!("O corte de agora sai da janela. Os arquivos continuam onde estão."), vec![Reply { text: tr!("Começar outro"), tone: Tone::Accent, act: Some(Act::NewYes) }, Reply { text: tr!("Cancelar"), tone: Tone::Plain, act: None }]);
                }
            }
            Act::NewYes => {
                (self.sel, self.t) = (None, 0.0);
                return self.change(d, |c| {
                    *c = Cut::default();
                    true
                });
            }
            Act::Play => return self.toggle(d),
            Act::Cut => {
                let t = self.t;
                let n = self.cut.pieces.len();
                self.change(d, |c| c.split(t))?;
                if self.cut.pieces.len() == n {
                    d.say(tr!("Aqui já é a ponta de um pedaço"));
                } else {
                    self.sel = self.cut.at(t).map(|x| x.0);
                }
            }
            // Tira o que vem antes, ou depois, do ponteiro do tempo.
            Act::Head | Act::Tail => {
                let Some((n, x)) = self.cut.at(self.t) else { return Ok(()) };
                let to = self.cut.pieces[n].from + x;
                if a == Act::Head {
                    self.t = self.cut.start(n);
                }
                return self.change(d, |c| {
                    c.trim(n, a == Act::Tail, to);
                    true
                });
            }
            Act::Double => {
                let Some(n) = self.sel else { return Ok(()) };
                return self.change(d, |c| {
                    c.pieces.insert(n + 1, c.pieces[n].clone());
                    true
                });
            }
            Act::Delete => {
                let Some(n) = self.sel.or_else(|| self.cut.at(self.t).filter(|_| self.cut.pieces.len() == 1).map(|x| x.0)) else {
                    d.say(tr!("Clique no pedaço que quer tirar"));
                    return Ok(());
                };
                self.t = self.t.min(self.cut.start(n));
                self.sel = None;
                return self.change(d, |c| {
                    c.pieces.remove(n);
                    true
                });
            }
            Act::Undo => return self.step(d, true),
            Act::Redo => return self.step(d, false),
            Act::Closer | Act::Wider => {
                self.zoom_to(d, self.zoom * if a == Act::Closer { 1.6 } else { 1.0 / 1.6 }, self.t);
                return self.point(d);
            }
            Act::Hush => {
                let Some(n) = self.sel else { return Ok(()) };
                return self.change(d, |c| {
                    c.pieces[n].volume = if c.pieces[n].volume == 0.0 { 1.0 } else { 0.0 };
                    true
                });
            }
            Act::NoSong => {
                return self.change(d, |c| {
                    c.music = None;
                    true
                })
            }
            Act::Export => {
                let v = [
                    i('\u{E8B2}', tr!("Do tamanho original"), "", true, Act::Save(Kind::Same)),
                    i('\u{E7F4}', tr!("Full HD (1080p)"), "", true, Act::Save(Kind::High)),
                    i('\u{E7F4}', tr!("HD (720p)"), "", true, Act::Save(Kind::Medium)),
                    i('\u{E8EA}', tr!("Leve, para mandar no celular"), "", true, Act::Save(Kind::Small)),
                    Row::Line,
                    i('\u{E8D6}', tr!("Só o som (M4A)"), "", true, Act::Save(Kind::Sound)),
                ];
                return d.menu((d.size.0 - 420.0, 50.0), &v);
            }
            Act::Save(kind) => {
                let _ = self.player.Pause();
                let (ext, types) = if kind == Kind::Sound { ("m4a", (tr!("Som"), "*.m4a")) } else { ("mp4", (tr!("Vídeo"), "*.mp4")) };
                let n = tr!("{} editado.{}", self.cut.pieces.first().map_or(String::new(), |p| name(&p.path)), ext);
                d.modal(
                    move |h| match std::env::var_os("SMOOTH_CLIP_SAIDA") {
                        Some(p) if cfg!(debug_assertions) => Some(PathBuf::from(p).join(n)),
                        _ => pick::save(h, &[types], ext, &n),
                    },
                    move |s, d, p| match p {
                        Some(p) => s.export(d, kind, p),
                        None => Ok(()),
                    },
                );
            }
            Act::Stop | Act::LeaveYes => {
                self.leaving = a == Act::LeaveYes;
                match &self.work {
                    Some(w) => w.stop.store(true, Ordering::Relaxed),
                    None if self.leaving => d.quit(),
                    None => {}
                }
            }
            Act::Watch => {
                if let Some(p) = &self.made {
                    ops::open_in("Play", p);
                }
            }
            Act::Show => {
                if let Some(p) = &self.made {
                    ops::reveal(p);
                }
            }
            Act::Ruler | Act::Piece(_) | Act::Edge(..) | Act::Volume | Act::SongVolume => {}
        }
        Ok(())
    }
    fn drag(&mut self, d: &mut Desk<Self>, a: Act, at: (f32, f32), end: bool) -> Result<()> {
        let size = d.size;
        match a {
            Act::Ruler => {
                self.player.Pause()?;
                let t = self.time_at(size, at.0);
                self.seek(d, t)
            }
            Act::Piece(i) => {
                let r = self.track(size);
                let Some(Hold::Piece { from, off }) = &self.hold else {
                    if end {
                        return Ok(());
                    }
                    self.sel = Some(i);
                    self.hold = Some(Hold::Piece { from: at, off: false });
                    let t = self.time_at(size, at.0);
                    self.player.Pause()?;
                    return self.seek(d, t);
                };
                let from = *from;
                let off = *off || (at.0 - from.0).abs() > 7.0;
                let mids: Vec<f32> = (0..self.cut.pieces.len()).map(|n| self.x(size, self.cut.start(n) + self.cut.pieces[n].long() / 2.0)).collect();
                let to = mids.iter().filter(|x| **x < at.0).count();
                if end {
                    self.hold = None;
                    self.stage.ghost.hide(d.theme.motion.content_in())?;
                    self.stage.mark.hide(d.theme.motion.content_in())?;
                    if off && to != i && to != i + 1 {
                        self.sel = Some(if to > i { to - 1 } else { to });
                        return self.change(d, |c| {
                            c.shift(i, to);
                            true
                        });
                    }
                    return Ok(());
                }
                if off {
                    let w = ((self.cut.pieces[i].long() * self.zoom) as f32).clamp(24.0, r.w * 0.5);
                    self.stage.ghost.go(rect(at.0 - w / 2.0, r.y - 6.0, w, r.h).scale(d.k), None, Duration::ZERO)?;
                    let x = self.x(size, self.cut.start(to)).clamp(r.x, r.right());
                    if to != i && to != i + 1 {
                        self.stage.mark.go(rect(x - 2.0, r.y - 4.0, 4.0, r.h + 8.0).scale(d.k), d.theme.motion.follow(), d.theme.motion.content_in())?;
                    } else {
                        self.stage.mark.hide(d.theme.motion.content_in())?;
                    }
                }
                self.hold = Some(Hold::Piece { from, off });
                Ok(())
            }
            Act::Edge(i, tail) => {
                if self.hold.is_none() {
                    self.player.Pause()?;
                    let edge = self.x(size, self.cut.start(i) + if tail { self.cut.pieces[i].long() } else { 0.0 });
                    self.hold = Some(Hold::Edge { was: self.cut.clone(), off: at.0 - edge });
                    return Ok(());
                }
                self.pull(d, i, tail, at)?;
                if end {
                    if let Some(Hold::Edge { was, .. }) = self.hold.take() {
                        let now = std::mem::replace(&mut self.cut, was);
                        self.t = now.start(i) + if tail { now.pieces[i].long() } else { 0.0 };
                        return self.change(d, |c| {
                            *c = now;
                            true
                        });
                    }
                }
                Ok(())
            }
            Act::Volume | Act::SongVolume => {
                let (t, l) = (self.tools(size), self.track(size));
                let r = match a {
                    Act::Volume => rect(t.right() - 34.0 - 36.0 - 116.0, 0.0, 96.0, 0.0),
                    _ => {
                        let w = ((self.cut.total() - self.left) * self.zoom) as f32;
                        rect(l.x + w.clamp(320.0f32.min(l.w), l.w) - 150.0, 0.0, 104.0, 0.0)
                    }
                };
                let v = ((at.0 - r.x) / r.w).clamp(0.0, 1.0);
                if self.hold.is_none() {
                    self.hold = Some(Hold::Volume(self.cut.clone()));
                }
                match (a, self.sel) {
                    (Act::Volume, Some(i)) => self.cut.pieces[i].volume = v,
                    (Act::SongVolume, _) => self.cut.music.iter_mut().for_each(|m| m.volume = v),
                    _ => {}
                }
                if end {
                    if let Some(Hold::Volume(was)) = self.hold.take() {
                        let now = std::mem::replace(&mut self.cut, was);
                        return self.change(d, |c| {
                            *c = now;
                            true
                        });
                    }
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }
    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        match e {
            Ev::Timer(TICK) => {
                if self.playing() && !self.seeking && win::seen(d.hwnd) {
                    let t = secs(self.session.Position()?);
                    if (t * 10.0) as i64 != (self.t * 10.0) as i64 {
                        d.paint();
                    }
                    self.t = t.min(self.cut.total());
                    self.follow(d)?;
                }
                if self.work.is_some() {
                    d.paint();
                }
                Ok(())
            }
            Ev::Wake => {
                let mut fresh = false;
                while let Ok(m) = self.rx.try_recv() {
                    match m {
                        Msg::Opened(p, r, place) => self.opened(d, p, r, place)?,
                        Msg::Thumb(p, ms, i) => {
                            if self.pictures.len() > 3000 {
                                self.pictures.clear();
                            }
                            self.pictures.insert((p, ms), i.map(|i| i.bitmap()));
                            fresh = true;
                        }
                        Msg::Made(to, r) => self.made(d, to, r)?,
                        Msg::Ready => {
                            self.ready = true;
                            self.seek(d, self.t)?;
                        }
                        Msg::Ended => {
                            self.player.Pause()?;
                            self.t = self.cut.total();
                            self.point(d)?;
                            d.paint();
                        }
                        Msg::Failed if !self.cut.pieces.is_empty() => {
                            self.ready = false;
                            d.say(tr!("O Windows não conseguiu mostrar este vídeo"));
                        }
                        Msg::Sought => {
                            self.seeking = false;
                            if let Some(t) = self.want.take() {
                                let keep = self.t;
                                self.seek(d, t)?;
                                if self.hold.is_some() {
                                    self.t = keep;
                                    self.point(d)?;
                                }
                            }
                        }
                        Msg::State => d.paint(),
                        Msg::Failed => {}
                    }
                }
                if fresh {
                    d.paint();
                }
                Ok(())
            }
            Ev::Drop => {
                let v = win::dropped();
                win::show(d.hwnd);
                self.add(d, v);
                Ok(())
            }
            Ev::Down(..) => {
                self.sel = None;
                d.paint();
                Ok(())
            }
            Ev::Menu(x, y) if !self.cut.pieces.is_empty() => {
                let at = (x as f32 / d.k, y as f32 / d.k);
                if !self.track(d.size).inset(-8.0, 0.0).contains(at.0, at.1) {
                    return Ok(());
                }
                let t = self.time_at(d.size, at.0);
                let i = |icon, text, keys, act| Row::Item(Item { icon, text, keys, on: true, red: act == Act::Delete, act });
                self.sel = self.cut.at(t).map(|x| x.0);
                self.player.Pause()?;
                self.seek(d, t)?;
                d.paint();
                let quiet = self.sel.is_some_and(|n| self.cut.pieces[n].volume == 0.0);
                d.menu(
                    at,
                    &[
                        i('\u{E8C6}', tr!("Cortar aqui"), "S", Act::Cut),
                        i('\u{E892}', tr!("Tirar o que vem antes"), "I", Act::Head),
                        i('\u{E893}', tr!("Tirar o que vem depois"), "O", Act::Tail),
                        Row::Line,
                        i('\u{E8C8}', tr!("Repetir este pedaço"), "Ctrl+D", Act::Double),
                        i(if quiet { '\u{E995}' } else { '\u{E74F}' }, if quiet { tr!("Com som") } else { tr!("Sem som") }, "M", Act::Hush),
                        Row::Line,
                        i('\u{E74D}', tr!("Tirar o pedaço"), "Del", Act::Delete),
                    ],
                )
            }
            Ev::Wheel(n, x, y) if self.line(d.size).contains(x as f32 / d.k, y as f32 / d.k) => {
                let n = n as f64 / 120.0;
                if win::held(VK_CONTROL) {
                    let t = self.time_at(d.size, x as f32 / d.k);
                    self.zoom_to(d, self.zoom * 1.25f64.powf(n), t);
                } else {
                    self.pan(d, -n * 90.0 / self.zoom);
                }
                self.point(d)
            }
            Ev::Key(k) => {
                let (ctrl, shift) = (win::held(VK_CONTROL), win::held(VK_SHIFT));
                let fps = reel::shape(&self.cut, &self.sources).1;
                let by = if shift { 1.0 } else { 1.0 / fps };
                match VIRTUAL_KEY(k) {
                    VK_O if ctrl => self.act(d, Act::Add),
                    VK_N if ctrl => self.act(d, Act::New),
                    VK_Z if ctrl => self.step(d, true),
                    VK_Y if ctrl => self.step(d, false),
                    VK_D if ctrl => self.act(d, Act::Double),
                    VK_S if ctrl && !self.cut.pieces.is_empty() && self.work.is_none() => self.act(d, Act::Export),
                    VK_SPACE | VK_K => self.toggle(d),
                    _ if self.cut.pieces.is_empty() => Ok(()),
                    VK_S => self.act(d, Act::Cut),
                    VK_I => self.act(d, Act::Head),
                    VK_O => self.act(d, Act::Tail),
                    VK_M => self.act(d, Act::Hush),
                    VK_DELETE | VK_BACK => self.act(d, Act::Delete),
                    VK_LEFT => self.nudge(d, -by),
                    VK_RIGHT => self.nudge(d, by),
                    VK_HOME => self.nudge(d, f64::MIN),
                    VK_END => self.nudge(d, f64::MAX),
                    VK_ADD | VK_OEM_PLUS => self.act(d, Act::Closer),
                    VK_SUBTRACT | VK_OEM_MINUS => self.act(d, Act::Wider),
                    VK_ESCAPE => {
                        self.sel = None;
                        d.paint();
                        Ok(())
                    }
                    _ => Ok(()),
                }
            }
            _ => Ok(()),
        }
    }
}

fn main() {
    // Com um já aberto, os vídeos entram nele.
    let v: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    if !v.is_empty() && v.iter().all(|p| win::hand_over(Clip::ABOUT.class, Some(p))) {
        return;
    }
    shell::run::<Clip>();
}
