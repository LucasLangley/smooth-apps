#![windows_subsystem = "windows"]
//! Smooth Play: música e vídeo.
mod list;

use smooth_base::lang::t;
use smooth_base::tr;
use list::{Found, Line, Track};
use smooth_base::menu::{Item, Row};
use smooth_base::pic::Image;
use smooth_base::shell::{self, About, Desk, Program, Tone, Ui, BAR, MINE, PAD};
use smooth_base::win::{self, Ev};
use smooth_base::{pick, style};
use smooth_compose::glass::{fade, scale, ui_color};
use smooth_compose::{Align, Layer, Painter};
use smooth_shapes::color::Color;
use smooth_shapes::{rect, Rect};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Foundation::{Size, TimeSpan, TypedEventHandler};
use windows::Media::Core::MediaSource;
use windows::Media::Playback::*;
use windows::Media::MediaPlaybackType;
use windows::Storage::StorageFile;
use windows::Win32::System::Power::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::UI::Composition::*;
use windows_numerics::{Vector2, Vector3};

const TICK: usize = MINE;
const IDLE: usize = MINE + 1;
const FOOT: f32 = 104.0;
const SIDE: f32 = 300.0;
const ROW: f32 = 52.0;
const SPEEDS: [(f64, &str); 6] = [(0.5, "0,5×"), (0.75, "0,75×"), (1.0, "1×"), (1.25, "1,25×"), (1.5, "1,5×"), (2.0, "2×")];

#[derive(Clone, Copy, PartialEq, Debug)]
enum Act {
    Open,
    Folder,
    Play,
    Next,
    Back,
    Seek,
    Volume,
    Mute,
    Shuffle,
    Repeat,
    Speed,
    SetSpeed(usize),
    List,
    Full,
    Pin,
    Words,
    Track(usize),
    Remove(usize),
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum Repeat {
    No,
    All,
    One,
}
enum News {
    Opened,
    Ended,
    Failed,
    State,
    Key(i32),
}
struct Stage {
    /// A cor da capa, borrada, atrás de tudo.
    mood: Layer,
    cover: Layer,
    black: SpriteVisual,
    video: SpriteVisual,
    clip: RectangleClip,
    words: Layer,
}
struct Play {
    player: MediaPlayer,
    session: MediaPlaybackSession,
    _surface: Option<MediaPlayerSurface>,
    stage: Stage,
    news: Receiver<News>,
    tx: Sender<Found>,
    found: Receiver<Found>,
    live: Arc<AtomicU32>,
    tracks: Vec<Track>,
    order: Vec<usize>,
    /// Posição em `order`.
    at: usize,
    has: bool,
    video: bool,
    cover: Option<Image>,
    list: bool,
    volume: f32,
    mute: bool,
    shuffle: bool,
    repeat: Repeat,
    speed: usize,
    pin: bool,
    seek: Option<f32>,
    /// De onde continuar assim que abrir.
    resume: f64,
    kept: Vec<(PathBuf, f64)>,
    lines: Vec<Line>,
    words: bool,
    said: String,
    /// Altura da legenda, e onde ela está.
    said_at: (f32, f32),
    fails: usize,
    awake: bool,
    moved: Instant,
}

fn stage(d: &Desk<Play>) -> Result<Stage> {
    let c = &d.gfx.compositor;
    let s = Stage { mood: d.gfx.layer()?, cover: d.gfx.layer()?, black: c.CreateSpriteVisual()?, video: c.CreateSpriteVisual()?, clip: c.CreateRectangleClip()?, words: d.gfx.layer()? };
    s.black.SetBrush(&c.CreateColorBrushWithColor(ui_color(Color::BLACK))?)?;
    s.black.SetClip(&s.clip)?;
    s.black.Children()?.InsertAtTop(&s.video)?;
    s.black.Children()?.InsertAtTop(&s.words.visual)?;
    s.mood.visual.SetOpacity(0.0)?;
    for v in [&s.mood.visual, &s.cover.visual, &s.black] {
        d.back.Children()?.InsertAtTop(v)?;
    }
    Ok(s)
}
fn time(s: f64) -> String {
    let s = s.max(0.0) as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}
fn ticks(s: f64) -> TimeSpan {
    TimeSpan { Duration: (s.max(0.0) * 1e7) as i64 }
}

impl Play {
    fn now(&self) -> Option<&Track> {
        self.tracks.get(*self.order.get(self.at)?)
    }
    fn position(&self) -> f64 {
        self.session.Position().map_or(0.0, |t| t.Duration as f64 / 1e7)
    }
    fn length(&self) -> f64 {
        let n = self.session.NaturalDuration().map_or(0.0, |t| t.Duration as f64 / 1e7);
        if n > 0.0 && n < 1e8 { n } else { 0.0 }
    }
    fn playing(&self) -> bool {
        matches!(self.session.PlaybackState(), Ok(MediaPlaybackState::Playing | MediaPlaybackState::Opening | MediaPlaybackState::Buffering))
    }
    fn full(&self) -> bool {
        win::is_full()
    }
    fn listed(&self, size: (f32, f32)) -> bool {
        self.list && !self.full() && !self.tracks.is_empty() && size.0 > 560.0
    }
    /// Onde fica o vídeo ou a capa.
    fn area(&self, size: (f32, f32)) -> Rect {
        if self.full() {
            return rect(0.0, 0.0, size.0, size.1);
        }
        let side = if self.listed(size) { SIDE + PAD } else { 0.0 };
        rect(PAD, BAR, size.0 - PAD * 2.0 - side, (size.1 - BAR - FOOT).max(10.0))
    }
    /// A capa, e onde começa o nome.
    fn art(&self, size: (f32, f32)) -> (Rect, f32) {
        let a = self.area(size);
        let n = (a.h - 104.0).min(a.w - 40.0).clamp(60.0, 420.0);
        let y = a.y + ((a.h - n - 84.0) / 2.0).max(8.0);
        (rect(a.cx() - n / 2.0, y, n, n), y + n + 22.0)
    }
    fn foot(&self, size: (f32, f32)) -> Rect {
        if self.full() {
            let w = (size.0 - 48.0).min(900.0);
            return rect((size.0 - w) / 2.0, size.1 - FOOT - 24.0, w, FOOT);
        }
        rect(PAD, size.1 - FOOT, size.0 - PAD * 2.0, FOOT)
    }

    fn enter(&mut self, d: &mut Desk<Self>, all: &[PathBuf]) -> Result<()> {
        // O tocador do Windows só aceita o caminho inteiro, com as barras dele.
        let all: Vec<PathBuf> = all.iter().map(|p| std::path::absolute(p).unwrap_or_else(|_| p.clone())).collect();
        let all = &all[..];
        let (v, at) = list::gather(all);
        if v.is_empty() {
            if !all.is_empty() {
                d.say(tr!("Não achei música nem vídeo aí"));
            }
            return Ok(());
        }
        self.remember();
        self.tracks = v;
        self.order = (0..self.tracks.len()).collect();
        self.at = at;
        self.fails = 0;
        if self.shuffle {
            self.mix();
        }
        self.study(d);
        self.start(d, true)
    }
    fn study(&mut self, d: &Desk<Self>) {
        let id = self.live.fetch_add(1, Ordering::Relaxed) + 1;
        list::study(self.tracks.iter().map(|t| t.path.clone()).collect(), id, self.live.clone(), self.tx.clone(), d.bell());
    }
    fn mix(&mut self) {
        let first = self.order.get(self.at).copied().unwrap_or(0);
        if self.shuffle {
            let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(7, |t| t.as_nanos() as u64);
            self.order = list::shuffled(self.tracks.len(), first, seed);
            self.at = 0;
        } else {
            self.order = (0..self.tracks.len()).collect();
            self.at = first;
        }
    }
    /// Guarda onde parou, só em vídeos compridos.
    fn remember(&mut self) {
        let Some(p) = self.now().map(|t| t.path.clone()).filter(|_| self.has && self.video) else { return };
        let (at, all) = (self.position(), self.length());
        self.kept.retain(|k| k.0 != p);
        if all > 600.0 && at > 30.0 && at < all - 60.0 {
            self.kept.insert(0, (p, at));
            self.kept.truncate(30);
        }
    }
    fn start(&mut self, d: &mut Desk<Self>, play: bool) -> Result<()> {
        let Some(t) = self.now().cloned() else { return Ok(()) };
        self.video = list::is_video(&t.path);
        self.lines = if self.video { list::subtitles(&t.path) } else { vec![] };
        self.said.clear();
        self.seek = None;
        self.resume = self.kept.iter().find(|k| self.video && k.0 == t.path).map_or(0.0, |k| k.1);
        self.cover = None;
        self.has = true;
        d.title = t.title.clone();
        d.sub = t.artist.clone();
        let open = || -> Result<()> {
            let f = StorageFile::GetFileFromPathAsync(&HSTRING::from(t.path.as_path()))?.join()?;
            let item = MediaPlaybackItem::Create(&MediaSource::CreateFromStorageFile(&f)?)?;
            let p = item.GetDisplayProperties()?;
            if self.video {
                p.SetType(MediaPlaybackType::Video)?;
                p.VideoProperties()?.SetTitle(&HSTRING::from(&t.title))?;
            } else {
                p.SetType(MediaPlaybackType::Music)?;
                p.MusicProperties()?.SetTitle(&HSTRING::from(&t.title))?;
                p.MusicProperties()?.SetArtist(&HSTRING::from(&t.artist))?;
            }
            item.ApplyDisplayProperties(&p)?;
            self.player.SetSource(&item)?;
            if play { self.player.Play() } else { self.player.Pause() }
        };
        if open().is_err() {
            return self.failed(d);
        }
        if !self.video {
            list::cover(t.path, self.tx.clone(), d.bell());
        }
        self.show(d, true)?;
        d.paint();
        self.reveal(d)
    }
    /// Deixa à vista, na lista, o que está tocando.
    fn reveal(&self, d: &mut Desk<Self>) -> Result<()> {
        let Some(i) = self.order.get(self.at).filter(|_| self.listed(d.size)) else { return Ok(()) };
        let (y, h) = (*i as f32 * ROW, d.size.1 - BAR - FOOT);
        let s = d.unrolled();
        if y < s || y + ROW > s + h {
            d.scroll_to(y - h / 2.0, d.theme.motion.sink())?;
        }
        Ok(())
    }
    fn failed(&mut self, d: &mut Desk<Self>) -> Result<()> {
        let name = self.now().map(|t| t.title.clone()).unwrap_or_default();
        d.say(tr!("O Windows não sabe tocar \"{}\"", name));
        self.fails += 1;
        // Numa lista, segue para o próximo; se nenhum toca, para.
        if self.fails < self.tracks.len().min(5) && self.at + 1 < self.order.len() {
            self.at += 1;
            return self.start(d, true);
        }
        self.has = false;
        self.video = false;
        self.show(d, true)?;
        d.paint();
        Ok(())
    }
    fn step(&mut self, d: &mut Desk<Self>, by: i32, ended: bool) -> Result<()> {
        if self.tracks.is_empty() {
            return Ok(());
        }
        if by < 0 && self.position() > 4.0 {
            return self.session.SetPosition(ticks(0.0));
        }
        if !ended {
            self.remember();
        }
        if ended && self.repeat == Repeat::One {
            self.session.SetPosition(ticks(0.0))?;
            return self.player.Play();
        }
        let n = self.order.len() as i32;
        let to = self.at as i32 + by;
        if to < 0 || to >= n {
            if self.repeat == Repeat::All {
                self.at = to.rem_euclid(n) as usize;
                return self.start(d, true);
            }
            if ended {
                // Acabou tudo: volta ao começo, parado.
                self.player.Pause()?;
                self.session.SetPosition(ticks(0.0))?;
            }
            return Ok(());
        }
        self.at = to as usize;
        self.start(d, true)
    }

    // ---- o que se move ---------------------------------------------------------------------

    /// Põe no lugar o vídeo ou a capa. `fresh`: mudou o que aparece.
    fn show(&mut self, d: &mut Desk<Self>, fresh: bool) -> Result<()> {
        let (k, m) = (d.k, d.theme.motion);
        let film = self.has && self.video;
        self.stage.black.SetIsVisible(film)?;
        let music = self.has && !film;
        self.stage.cover.visual.SetIsVisible(music)?;
        self.stage.mood.visual.SetIsVisible(music && self.cover.is_some())?;
        if film {
            let a = self.area(d.size).scale(k);
            self.stage.black.SetOffset(Vector3 { X: a.x, Y: a.y, Z: 0.0 })?;
            self.stage.black.SetSize(Vector2 { X: a.w, Y: a.h })?;
            self.stage.clip.SetRight(a.w)?;
            self.stage.clip.SetBottom(a.h)?;
            let q = if self.full() { 0.0 } else { 14.0 * k };
            let q = Vector2 { X: q, Y: q };
            self.stage.clip.SetTopLeftRadius(q)?;
            self.stage.clip.SetTopRightRadius(q)?;
            self.stage.clip.SetBottomLeftRadius(q)?;
            self.stage.clip.SetBottomRightRadius(q)?;
            let (w, h) = (self.session.NaturalVideoWidth().unwrap_or(0) as f32, self.session.NaturalVideoHeight().unwrap_or(0) as f32);
            if w > 0.0 && h > 0.0 {
                let z = (a.w / w).min(a.h / h);
                let (w, h) = ((w * z).round().max(1.0), (h * z).round().max(1.0));
                self.stage.video.SetOffset(Vector3 { X: ((a.w - w) / 2.0).round(), Y: ((a.h - h) / 2.0).round(), Z: 0.0 })?;
                self.stage.video.SetSize(Vector2 { X: w, Y: h })?;
                self.player.SetSurfaceSize(Size { Width: w, Height: h })?;
            }
            self.said = "\0".into();
            self.subtitle(d)?;
        }
        if music {
            let (r, _) = self.art(d.size);
            let pal = d.theme.pal;
            let pic = self.cover.as_ref().map(|c| c.bitmap());
            self.stage.cover.paint(r.w, r.h, k, |p| match &pic {
                Some(b) => {
                    p.clip(p.area());
                    p.fill(p.area(), 22.0, Color::BLACK);
                    p.image(b, p.area(), 22.0, 1.0);
                    p.unclip();
                    p.stroke(p.area(), 22.0, 1.0, Color::WHITE.alpha(0.12));
                }
                None => {
                    p.fill_gradient(p.area(), 22.0, &[(0.0, pal.accent.alpha(0.55)), (1.0, pal.accent.alpha(0.18))], false);
                    p.stroke(p.area(), 22.0, 1.0, pal.line);
                    p.icon('\u{E8D6}', p.area(), r.w * 0.3, pal.text.alpha(0.85));
                }
            })?;
            let v = &self.stage.cover.visual;
            v.SetCenterPoint(Vector3 { X: r.w * k / 2.0, Y: r.h * k / 2.0, Z: 0.0 })?;
            v.SetOffset(Vector3 { X: (r.x * k).round(), Y: (r.y * k).round(), Z: 0.0 })?;
            if fresh {
                fade(v, Some(0.0), 1.0, m.content_in(), Duration::ZERO)?;
                scale(v, Some(0.9), if self.playing() { 1.0 } else { 0.94 }, m.bounce(), Duration::ZERO)?;
            }
            if let Some(b) = &pic {
                // Poucos pontos esticados já são um borrão.
                self.stage.mood.paint(10.0, 10.0, 1.0, |p| p.image_fit(b, p.area(), 1.0))?;
                self.stage.mood.stretch()?;
                let v = &self.stage.mood.visual;
                v.SetSize(Vector2 { X: d.size.0 * k, Y: d.size.1 * k })?;
                if fresh {
                    fade(v, Some(0.0), if d.theme.pal.dark { 0.34 } else { 0.42 }, m.content_in(), Duration::ZERO)?;
                }
            }
        }
        Ok(())
    }
    fn subtitle(&mut self, d: &Desk<Self>) -> Result<()> {
        let t = self.position();
        let s = if self.words { self.lines.iter().rev().find(|l| l.from <= t && t < l.to).map(|l| l.text.clone()).unwrap_or_default() } else { String::new() };
        let a = self.area(d.size);
        // Com os controles por cima do vídeo, a legenda sobe.
        let lift = if self.full() && !d.hidden { FOOT + 24.0 } else { 0.0 };
        let place = |h: f32| ((a.h - h - (a.h * 0.05).max(lift)) * d.k).round();
        if s == self.said {
            let y = place(self.said_at.0);
            if !s.is_empty() && y != self.said_at.1 {
                self.said_at.1 = y;
                return smooth_compose::parts::glide(&self.stage.words.visual, 0.0, y, d.theme.motion.follow());
            }
            return Ok(());
        }
        self.stage.words.visual.SetIsVisible(!s.is_empty())?;
        if !s.is_empty() {
            let big = (a.h * 0.055).clamp(15.0, 44.0);
            let rows: Vec<&str> = s.lines().collect();
            let h = rows.len() as f32 * big * 1.35 + 8.0;
            self.stage.words.paint(a.w, h, d.k, |p| {
                for (i, l) in rows.iter().enumerate() {
                    let r = rect(0.0, 4.0 + i as f32 * big * 1.35, a.w, big * 1.35);
                    let o = big * 0.055;
                    for (x, y) in [(-o, 0.0), (o, 0.0), (0.0, -o), (0.0, o), (-o, -o), (o, o), (-o, o), (o, -o), (0.0, o * 2.2)] {
                        p.text(l, r.offset(x, y), style(big, 600, Color::BLACK.alpha(0.75), Align::Center));
                    }
                    p.text(l, r, style(big, 600, Color::WHITE, Align::Center));
                }
            })?;
            self.said_at = (h, place(h));
            smooth_compose::parts::glide(&self.stage.words.visual, 0.0, self.said_at.1, None)?;
        }
        self.said = s;
        Ok(())
    }
    fn breathe(&self, d: &Desk<Self>) -> Result<()> {
        scale(&self.stage.cover.visual, None, if self.playing() { 1.0 } else { 0.94 }, d.theme.motion.bounce(), Duration::ZERO)
    }
    fn toggle(&mut self, d: &mut Desk<Self>) -> Result<()> {
        if self.tracks.is_empty() {
            return self.act(d, Act::Open);
        }
        if !self.has {
            self.fails = 0;
            return self.start(d, true);
        }
        if self.playing() { self.player.Pause() } else { self.player.Play() }
    }
    fn go_full(&mut self, d: &mut Desk<Self>, on: bool) {
        win::full(d.hwnd, on);
        self.moved = Instant::now();
        let _ = d.conceal(false);
        d.timer(IDLE, 600);
        d.paint();
        let _ = self.show(d, false);
    }
    fn set_volume(&mut self, d: &mut Desk<Self>, v: f32) -> Result<()> {
        self.volume = v.clamp(0.0, 1.0);
        self.mute = false;
        d.paint();
        self.sound()
    }
    fn sound(&self) -> Result<()> {
        // O ouvido não é linear: a metade do botão deve soar como metade.
        self.player.SetVolume((self.volume * self.volume) as f64)?;
        self.player.SetIsMuted(self.mute || cfg!(debug_assertions))
    }
    fn jump(&mut self, d: &mut Desk<Self>, by: f64) -> Result<()> {
        if self.has {
            let t = (self.position() + by).clamp(0.0, (self.length() - 0.5).max(0.0));
            self.session.SetPosition(ticks(t))?;
            d.paint();
        }
        Ok(())
    }
    /// Vídeo tocando não deixa a tela apagar.
    fn wake(&mut self) {
        let on = self.has && self.video && self.playing();
        if on != self.awake {
            self.awake = on;
            unsafe { SetThreadExecutionState(if on { ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED } else { ES_CONTINUOUS }) };
        }
    }
}

impl Program for Play {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothPlay", name: "Player", folder: "Smooth Play", icon: '\u{E768}', size: (940.0, 620.0), min: (420.0, 400.0) };

    fn new(d: &mut Desk<Self>) -> Result<Self> {
        let player = MediaPlayer::new()?;
        player.SetAudioCategory(MediaPlayerAudioCategory::Media)?;
        let session = player.PlaybackSession()?;
        let (tell, news) = channel::<News>();
        let bell = d.bell();
        let send = move |n: News| {
            let _ = tell.send(n);
            bell();
        };
        let s = send.clone();
        player.MediaOpened(&TypedEventHandler::new(move |_, _| { s(News::Opened); Ok(()) }))?;
        let s = send.clone();
        player.MediaEnded(&TypedEventHandler::new(move |_, _| { s(News::Ended); Ok(()) }))?;
        let s = send.clone();
        player.MediaFailed(&TypedEventHandler::new(move |_, _| { s(News::Failed); Ok(()) }))?;
        let s = send.clone();
        session.PlaybackStateChanged(&TypedEventHandler::new(move |_, _| { s(News::State); Ok(()) }))?;
        let s = send.clone();
        session.NaturalVideoSizeChanged(&TypedEventHandler::new(move |_, _| { s(News::Opened); Ok(()) }))?;
        // As teclas de música do teclado e o painel do Windows.
        let keys = player.CommandManager()?;
        keys.SetIsEnabled(!cfg!(debug_assertions))?;
        for (b, by) in [(keys.NextBehavior()?, 1), (keys.PreviousBehavior()?, -1)] {
            b.SetEnablingRule(MediaCommandEnablingRule::Always)?;
            let s = send.clone();
            if by > 0 {
                keys.NextReceived(&TypedEventHandler::new(move |_, _| { s(News::Key(1)); Ok(()) }))?;
            } else {
                keys.PreviousReceived(&TypedEventHandler::new(move |_, _| { s(News::Key(-1)); Ok(()) }))?;
            }
        }
        let stage = stage(d)?;
        let surface = player.GetSurface(&d.gfx.compositor)?;
        stage.video.SetBrush(&d.gfx.compositor.CreateSurfaceBrushWithSurface(&surface.CompositionSurface()?)?)?;
        let (tx, found) = channel();
        let on = |k: &str, v: bool| d.saved(k).map_or(v, |s| s == "1");
        let kept = d.saved("retomar").unwrap_or("").split('?').filter_map(|s| s.split_once('|')).filter_map(|(p, t)| Some((p.into(), t.parse().ok()?))).collect();
        let mut s = Play {
            player,
            session,
            _surface: Some(surface),
            stage,
            news,
            tx,
            found,
            live: Arc::new(AtomicU32::new(0)),
            tracks: vec![],
            order: vec![],
            at: 0,
            has: false,
            video: false,
            cover: None,
            list: on("lista", true),
            volume: d.saved("volume").and_then(|v| v.parse().ok()).unwrap_or(0.7f32).clamp(0.0, 1.0),
            mute: false,
            shuffle: on("aleatorio", false),
            repeat: match d.saved("repetir") { Some("1") => Repeat::All, Some("2") => Repeat::One, _ => Repeat::No },
            speed: 2,
            pin: false,
            seek: None,
            resume: 0.0,
            kept,
            lines: vec![],
            words: on("legendas", true),
            said: String::new(),
            said_at: (0.0, 0.0),
            fails: 0,
            awake: false,
            moved: Instant::now(),
        };
        s.sound()?;
        d.free = 74.0;
        win::accept(d.hwnd);
        let all: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
        s.enter(d, &all)?;
        d.timer(TICK, 200);
        Ok(s)
    }
    fn keep(&self) -> Vec<(&'static str, String)> {
        let b = |v: bool| (v as u8).to_string();
        vec![
            ("volume", format!("{:.2}", self.volume)),
            ("lista", b(self.list)),
            ("aleatorio", b(self.shuffle)),
            ("repetir", (self.repeat as u8).to_string()),
            ("legendas", b(self.words)),
            ("retomar", self.kept.iter().map(|k| format!("{}|{:.1}", k.0.display(), k.1)).collect::<Vec<_>>().join("?")),
        ]
    }
    fn closing(&mut self, _d: &mut Desk<Self>) -> bool {
        self.remember();
        let _ = self.player.Pause();
        true
    }
    fn placed(&mut self, d: &mut Desk<Self>, fresh: bool) -> Result<()> {
        if fresh {
            self.stage = stage(d)?;
            let s = self.player.GetSurface(&d.gfx.compositor)?;
            self.stage.video.SetBrush(&d.gfx.compositor.CreateSurfaceBrushWithSurface(&s.CompositionSurface()?)?)?;
            self._surface = Some(s);
        }
        self.show(d, fresh)
    }

    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        let (w, _) = ui.size;
        let full = self.full();
        if !full {
            let x = ui.bar.right() - 34.0;
            ui.icon(p, rect(x, 11.0, 34.0, 34.0), '\u{E8B7}', false, tr!("Abrir uma pasta (Ctrl+Shift+O)"), Act::Folder);
            ui.icon(p, rect(x - 36.0, 11.0, 34.0, 34.0), '\u{E8E5}', false, tr!("Abrir arquivos (Ctrl+O)"), Act::Open);
        }
        if self.tracks.is_empty() {
            let y = ui.size.1 / 2.0 - 100.0;
            p.icon('\u{E8D6}', rect(0.0, y, w, 60.0), 42.0, pal.faint);
            p.text(tr!("Nada tocando"), rect(0.0, y + 70.0, w, 28.0), style(17.0, 600, pal.text, Align::Center));
            p.text(tr!("Abra ou solte aqui músicas, vídeos ou uma pasta"), rect(PAD, y + 98.0, w - PAD * 2.0, 22.0), style(13.0, 450, pal.dim, Align::Center));
            ui.button(p, rect(w / 2.0 - 165.0, y + 140.0, 160.0, 40.0), tr!("Abrir arquivos"), Tone::Accent, Act::Open);
            ui.button(p, rect(w / 2.0 + 5.0, y + 140.0, 160.0, 40.0), tr!("Abrir pasta"), Tone::Plain, Act::Folder);
            return;
        }
        if self.has && !self.video {
            let a = self.area(ui.size);
            let (_, y) = self.art(ui.size);
            if let Some(t) = self.now() {
                p.text(&t.title, rect(a.x + 10.0, y, a.w - 20.0, 32.0), style(21.0, 650, pal.text, Align::Center));
                let s = match (t.artist.as_str(), t.album.as_str()) {
                    ("", s) | (s, "") => s.to_string(),
                    (a, b) => format!("{a}  ·  {b}"),
                };
                p.text(&s, rect(a.x + 10.0, y + 32.0, a.w - 20.0, 22.0), style(13.5, 450, pal.dim, Align::Center));
            }
        }
        if !self.has {
            let a = self.area(ui.size);
            p.icon('\u{E7BA}', rect(a.x, a.cy() - 50.0, a.w, 44.0), 32.0, pal.faint);
            p.text(tr!("Não deu para tocar"), rect(a.x, a.cy(), a.w, 26.0), style(16.0, 600, pal.text, Align::Center));
            p.text(tr!("Falta o decodificador no Windows, ou o arquivo está estragado"), rect(a.x, a.cy() + 26.0, a.w, 22.0), style(12.5, 450, pal.dim, Align::Center));
        }
        if self.listed(ui.size) {
            let r = rect(w - PAD - SIDE, BAR, SIDE, ui.size.1 - BAR - FOOT);
            p.fill(r, 16.0, pal.card.alpha(pal.card.a * 0.7));
            p.stroke(r, 16.0, 1.0, pal.line);
        }

        // Os controles.
        let f = self.foot(ui.size);
        if full {
            let r = f.inset(-12.0, 0.0);
            p.fill(r, 20.0, pal.solid.alpha(0.9));
            p.stroke(r, 20.0, 1.0, pal.line);
        }
        let (now, all) = (self.position(), self.length());
        let v = self.seek.unwrap_or(if all > 0.0 { (now / all) as f32 } else { 0.0 });
        let now = if self.seek.is_some() { v as f64 * all } else { now };
        let y = f.y + 10.0;
        p.text(&time(now), rect(f.x + 8.0, y, 58.0, 24.0), style(12.0, 500, pal.dim, Align::Left));
        p.text(&if all > 0.0 { time(all) } else { "–".into() }, rect(f.right() - 66.0, y, 58.0, 24.0), style(12.0, 500, pal.dim, Align::Right));
        ui.slider(p, rect(f.x + 74.0, y, f.w - 148.0, 24.0), v, Act::Seek);

        let y = f.y + 46.0;
        let c = f.cx();
        p.circle(c, y + 22.0, 22.0, pal.accent);
        let on = self.playing();
        p.icon(if on { '\u{E769}' } else { '\u{E768}' }, rect(c - 22.0 + if on { 0.0 } else { 1.5 }, y, 44.0, 44.0), 17.0, pal.on_accent);
        ui.round(rect(c - 22.0, y, 44.0, 44.0), 22.0, Act::Play);
        let mut b = |p: &Painter, x: f32, g: char, on: bool, tip, a| ui.icon(p, rect(x, y + 5.0, 34.0, 34.0), g, on, tip, a);
        b(p, c - 70.0, '\u{E892}', false, tr!("Anterior (Ctrl+←)"), Act::Back);
        b(p, c + 36.0, '\u{E893}', false, tr!("Próxima (Ctrl+→)"), Act::Next);
        let wide = f.w > 600.0;
        if wide {
            b(p, c - 110.0, '\u{E8B1}', self.shuffle, tr!("Ordem aleatória"), Act::Shuffle);
            b(p, c + 76.0, if self.repeat == Repeat::One { '\u{E8ED}' } else { '\u{E8EE}' }, self.repeat != Repeat::No, tr!("Repetir: não, tudo, só esta"), Act::Repeat);
        }
        b(p, f.x + 4.0, if self.mute || self.volume == 0.0 { '\u{E74F}' } else if self.volume < 0.34 { '\u{E993}' } else if self.volume < 0.67 { '\u{E994}' } else { '\u{E995}' }, false, tr!("Sem som (M)"), Act::Mute);
        let mut x = f.right() - 38.0;
        b(p, x, if full { '\u{E73F}' } else { '\u{E740}' }, false, tr!("Tela cheia (F)"), Act::Full);
        x -= 36.0;
        if !full && w > 560.0 {
            b(p, x, '\u{EA37}', self.list, tr!("Lista (L)"), Act::List);
            x -= 36.0;
        }
        if !self.lines.is_empty() {
            b(p, x, '\u{E7F0}', self.words, tr!("Legendas (C)"), Act::Words);
            x -= 36.0;
        }
        if wide && !full {
            b(p, x, if self.pin { '\u{E77A}' } else { '\u{E718}' }, self.pin, tr!("Deixar por cima das outras janelas"), Act::Pin);
            x -= 36.0;
        }
        if wide {
            let r = rect(x - 14.0, y + 5.0, 48.0, 34.0);
            p.text(t(SPEEDS[self.speed].1), r, style(12.5, 600, if self.speed == 2 { pal.text } else { pal.accent }, Align::Center));
            ui.hit(r, Act::Speed);
        }
        let vw = (c - 122.0 - f.x - 50.0).min(110.0);
        if vw > 50.0 {
            ui.slider(p, rect(f.x + 50.0, y + 10.0, vw, 24.0), if self.mute { 0.0 } else { self.volume }, Act::Volume);
        }
    }
    fn body(&mut self, size: (f32, f32)) -> Option<(Rect, f32)> {
        let r = rect(size.0 - PAD - SIDE + 6.0, BAR + 6.0, SIDE - 12.0, size.1 - BAR - FOOT - 12.0);
        (self.listed(size) && r.h > 40.0).then_some((r, self.tracks.len() as f32 * ROW))
    }
    fn draw_body(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        let w = ui.size.0 - 10.0;
        let now = self.order.get(self.at).copied();
        for (i, t) in self.tracks.iter().enumerate() {
            let r = rect(0.0, i as f32 * ROW, w, ROW - 2.0);
            let on = now == Some(i);
            if on {
                p.fill(r, 11.0, pal.accent.alpha(0.18));
            }
            let len = if t.secs > 0.0 { time(t.secs) } else { String::new() };
            let c = if on { pal.accent } else { pal.text };
            let two = !t.artist.is_empty();
            p.text(&t.title, rect(12.0, r.y + if two { 7.0 } else { 0.0 }, w - 76.0, if two { 20.0 } else { r.h }), style(13.0, if on { 650 } else { 500 }, c, Align::Left));
            p.text(&t.artist, rect(12.0, r.y + 26.0, w - 76.0, 17.0), style(11.5, 400, pal.dim, Align::Left));
            p.text(&len, rect(w - 62.0, r.y, 52.0, r.h), style(11.5, 450, pal.dim, Align::Right));
            ui.round(r, 11.0, Act::Track(i));
        }
    }

    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        match a {
            Act::Open => {
                let all = list::MUSIC.iter().chain(&list::VIDEO).map(|e| format!("*.{e}")).collect::<Vec<_>>().join(";");
                d.modal(move |h| pick::open(h, &[(tr!("Música e vídeo"), &all)]), |app, d, v| app.enter(d, &v));
            }
            Act::Folder => d.modal(pick::dir, |app, d, v| app.enter(d, &v.into_iter().collect::<Vec<_>>())),
            Act::Play => return self.toggle(d),
            Act::Next => return self.step(d, 1, false),
            Act::Back => return self.step(d, -1, false),
            Act::Seek | Act::Volume => {}
            Act::Mute => {
                self.mute ^= true;
                return self.sound();
            }
            Act::Shuffle => {
                self.shuffle ^= true;
                self.mix();
            }
            Act::Repeat => self.repeat = match self.repeat { Repeat::No => Repeat::All, Repeat::All => Repeat::One, Repeat::One => Repeat::No },
            Act::Speed => {
                let v: Vec<_> = SPEEDS.iter().enumerate().map(|(i, s)| Row::Item(Item { icon: if i == self.speed { '\u{E73E}' } else { ' ' }, text: t(s.1), keys: "", on: true, red: false, act: Act::SetSpeed(i) })).collect();
                let at = d.mouse.unwrap_or((d.size.0 - 220.0, d.size.1 - 60.0));
                return d.menu((at.0 - 60.0, at.1 - 250.0), &v);
            }
            Act::SetSpeed(i) => {
                self.speed = i;
                return self.session.SetPlaybackRate(SPEEDS[i].0);
            }
            Act::List => {
                self.list ^= true;
                self.show(d, false)?;
            }
            Act::Full => {
                let on = !self.full();
                self.go_full(d, on);
            }
            Act::Pin => {
                self.pin ^= true;
                if !cfg!(debug_assertions) {
                    let _ = unsafe { SetWindowPos(d.hwnd, Some(if self.pin { HWND_TOPMOST } else { HWND_NOTOPMOST }), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
                }
            }
            Act::Words => {
                self.words ^= true;
                return self.subtitle(d);
            }
            Act::Track(i) => {
                self.remember();
                self.fails = 0;
                self.at = self.order.iter().position(|o| *o == i).unwrap_or(0);
                return self.start(d, true);
            }
            Act::Remove(i) => {
                // Tira só da lista; o arquivo fica onde está.
                let now = self.order.get(self.at) == Some(&i);
                self.tracks.remove(i);
                let p = self.order.iter().position(|o| *o == i).unwrap_or(0);
                self.order.remove(p);
                self.order.iter_mut().filter(|o| **o > i).for_each(|o| *o -= 1);
                if p < self.at || self.at >= self.order.len() {
                    self.at = self.at.saturating_sub(1);
                }
                self.study(d);
                if self.tracks.is_empty() {
                    let _ = self.player.SetSource(None);
                    (self.has, self.video) = (false, false);
                    (d.title, d.sub) = (t(Self::ABOUT.name).into(), String::new());
                    return self.show(d, true);
                }
                if now {
                    let on = self.playing();
                    return self.start(d, on);
                }
            }
        }
        Ok(())
    }
    fn drag(&mut self, d: &mut Desk<Self>, a: Act, at: (f32, f32), end: bool) -> Result<()> {
        let f = self.foot(d.size);
        match a {
            Act::Seek => {
                let v = ((at.0 - f.x - 74.0) / (f.w - 148.0)).clamp(0.0, 1.0);
                if !self.has {
                    return Ok(());
                }
                self.seek = (!end).then_some(v);
                if end || self.video {
                    self.session.SetPosition(ticks(v as f64 * self.length()))?;
                }
                Ok(())
            }
            Act::Volume => {
                let vw = (f.cx() - 122.0 - f.x - 50.0).min(110.0);
                self.set_volume(d, (at.0 - f.x - 50.0) / vw)
            }
            _ => Ok(()),
        }
    }
    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        match e {
            Ev::Timer(TICK) => {
                if self.has && win::seen(d.hwnd) {
                    if self.video {
                        self.subtitle(d)?;
                    }
                    // Escondido ou parado, não há o que redesenhar.
                    if self.playing() && !(self.full() && self.moved.elapsed().as_millis() > 2600) {
                        d.paint();
                    }
                }
                Ok(())
            }
            Ev::Timer(IDLE) => {
                if !self.full() {
                    d.stop(IDLE);
                    return d.conceal(false);
                }
                let over = d.mouse.is_some_and(|m| self.foot(d.size).contains(m.0, m.1));
                if self.moved.elapsed().as_millis() > 2500 && self.playing() && !over && !d.busy() {
                    return d.conceal(true);
                }
                Ok(())
            }
            Ev::Move(..) => {
                self.moved = Instant::now();
                if self.full() { d.conceal(false) } else { Ok(()) }
            }
            Ev::Wake => {
                while let Ok(n) = self.news.try_recv() {
                    match n {
                        News::Opened => {
                            self.fails = 0;
                            self.session.SetPlaybackRate(SPEEDS[self.speed].0)?;
                            if self.resume > 0.0 {
                                self.session.SetPosition(ticks(self.resume))?;
                                d.say(tr!("Continuando de {}", time(self.resume)));
                                self.resume = 0.0;
                            }
                            self.show(d, false)?;
                        }
                        News::Ended => self.step(d, 1, true)?,
                        News::Failed => self.failed(d)?,
                        News::State => {
                            self.wake();
                            self.breathe(d)?;
                        }
                        News::Key(by) => self.step(d, by, false)?,
                    }
                    d.paint();
                }
                while let Ok(f) = self.found.try_recv() {
                    match f {
                        Found::Info(id, i, t) if id == self.live.load(Ordering::Relaxed) && i < self.tracks.len() => {
                            self.tracks[i] = t;
                            if self.order.get(self.at) == Some(&i) {
                                d.title = self.tracks[i].title.clone();
                                d.sub = self.tracks[i].artist.clone();
                            }
                        }
                        Found::Cover(p, c) if self.now().is_some_and(|t| t.path == p) && c.is_some() => {
                            self.cover = c;
                            self.show(d, true)?;
                        }
                        _ => {}
                    }
                    d.paint();
                }
                Ok(())
            }
            Ev::Drop => {
                let v = win::dropped();
                win::show(d.hwnd);
                self.enter(d, &v)
            }
            Ev::Double(x, y) if self.has && self.area(d.size).contains(x as f32 / d.k, y as f32 / d.k) => {
                let on = !self.full();
                self.go_full(d, on);
                Ok(())
            }
            Ev::Menu(x, y) => {
                let at = (x as f32 / d.k, y as f32 / d.k);
                let r = rect(d.size.0 - PAD - SIDE, BAR, SIDE, d.size.1 - BAR - FOOT);
                let i = ((at.1 - r.y - 6.0 + d.unrolled()) / ROW) as usize;
                if self.listed(d.size) && r.contains(at.0, at.1) && i < self.tracks.len() {
                    return d.menu(at, &[Row::Item(Item { icon: '\u{E768}', text: tr!("Tocar"), keys: "", on: true, red: false, act: Act::Track(i) }), Row::Item(Item { icon: '\u{E711}', text: tr!("Tirar da lista"), keys: "", on: true, red: false, act: Act::Remove(i) })]);
                }
                Ok(())
            }
            Ev::Wheel(n, ..) => {
                let v = self.volume + n as f32 / 120.0 * 0.05;
                self.moved = Instant::now();
                d.conceal(false)?;
                self.set_volume(d, v)
            }
            Ev::Key(c) => {
                let (ctrl, shift) = (win::held(VK_CONTROL), win::held(VK_SHIFT));
                self.moved = Instant::now();
                d.conceal(false)?;
                d.paint();
                match VIRTUAL_KEY(c) {
                    VK_O if ctrl => self.act(d, if shift { Act::Folder } else { Act::Open }),
                    VK_SPACE | VK_K => self.toggle(d),
                    VK_LEFT if ctrl => self.step(d, -1, false),
                    VK_RIGHT if ctrl => self.step(d, 1, false),
                    VK_LEFT => self.jump(d, -5.0),
                    VK_RIGHT => self.jump(d, 5.0),
                    VK_UP => self.set_volume(d, self.volume + 0.05),
                    VK_DOWN => self.set_volume(d, self.volume - 0.05),
                    VK_M => self.act(d, Act::Mute),
                    VK_L => self.act(d, Act::List),
                    VK_C if !self.lines.is_empty() => self.act(d, Act::Words),
                    VK_F | VK_F11 => self.act(d, Act::Full),
                    VK_ESCAPE if self.full() => {
                        self.go_full(d, false);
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
    // A segunda cópia passa a música para a que já está aberta.
    let f = std::env::args_os().nth(1).map(PathBuf::from);
    if f.is_some() && win::hand_over(Play::ABOUT.class, f.as_deref()) {
        return;
    }
    shell::run::<Play>();
}
