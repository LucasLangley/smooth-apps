#![windows_subsystem = "windows"]
//! Smooth Music: o YouTube Music da pessoa, com as telas do Smooth.
mod data;
mod fake;
mod keys;
mod lyrics;
mod pics;
mod web;

use data::{list_of, quote, Item, Page, Say};
use keys::{Keys, Press};
use lyrics::Words;
use pics::Pics;
use smooth_base::field::{Did, Field};
use smooth_base::menu::{Item as Entry, Row};
use smooth_base::shell::{self, About, Desk, Program, Reply, Tone, Ui, BAR, MINE, PAD};
use smooth_base::win::{self, Ev};
use smooth_base::{ops, style, tr};
use smooth_compose::glass::{fade, scale, ui_color};
use smooth_compose::{Align, Gfx, Layer, Painter, TextStyle};
use smooth_shapes::color::Color;
use smooth_shapes::{rect, Rect};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};
use web::{Do, Spot, Web};
use windows::core::*;
use windows::UI::Composition::{RectangleClip, SpriteVisual};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows_numerics::{Vector2, Vector3};

const TICK: usize = MINE;
const CHECK: usize = MINE + 1;
const TYPED: usize = MINE + 2;
const REST: usize = MINE + 3;
const PICS: usize = MINE + 4;
const TIDY: usize = MINE + 5;
/// A hora do próximo verso, a de mostrar o vídeo e a de esconder os botões na tela cheia.
const LINE: usize = MINE + 6;
const FILM: usize = MINE + 7;
const IDLE: usize = MINE + 8;
const FOOT: f32 = 96.0;
const SIDE: f32 = 220.0;
const ROW: f32 = 56.0;
const HEAD: f32 = 200.0;
const GAP: f32 = 14.0;
/// A lista de playlists ao lado; as telas usam os números seguintes.
const MY_LISTS: u32 = 2;
const PLACES: [(&str, char); 5] = [("FEmusic_home", '\u{E80F}'), ("VLLM", '\u{EB51}'), ("FEmusic_liked_playlists", '\u{E90B}'), ("FEmusic_liked_albums", '\u{E93C}'), ("FEmusic_library_corpus_track_artists", '\u{E77B}')];

#[derive(Clone, Copy, PartialEq, Debug)]
enum Act {
    Go(usize),
    Mine(usize),
    Back,
    Field,
    Wipe,
    Hint(usize),
    Chip(usize),
    Item(usize, usize),
    Start(usize, usize),
    All(usize),
    PlayAll,
    MixAll,
    Radio,
    Play,
    Next,
    Prev,
    Seek,
    Volume,
    Mute,
    Mix,
    Repeat,
    Like,
    Stage,
    /// A fila ou a letra: pelo rodapé, e pelas abas da tela.
    Side(bool),
    Tab(bool),
    /// Clipe ou só a música.
    Clip(bool),
    Full,
    Verse(usize),
    Track(usize),
    Singer,
    More,
    Login,
    Again,
    Leave,
    LeaveNow,
    // Do menu do botão direito, sobre `picked`.
    Now,
    Soon,
    Later,
    Similar,
    Love,
    Album,
    Artist,
    Drop,
}
#[derive(Clone, PartialEq, Debug)]
enum What {
    Browse(String, String),
    Search(String, String),
    Stage,
}
struct View {
    what: What,
    id: u32,
    page: Option<Page>,
    why: Option<String>,
    roll: f32,
    /// Pediu a continuação e ela ainda não chegou.
    asked: bool,
    open: HashSet<usize>,
}
enum Cell {
    Head,
    Chip(usize),
    Title(usize),
    Row(usize, usize),
    Card(usize, usize),
    Hint(usize),
    Track(usize),
    Verse(usize),
    /// Um recado antes da letra, e de quem ela é, no fim.
    Note,
    From,
}
/// Os lugares da tela do que está tocando.
struct Spots {
    /// A capa, ou o vídeo.
    art: Option<Rect>,
    /// Música ou vídeo.
    pick: Rect,
    /// A seguir ou letra.
    tabs: Rect,
    list: Rect,
}
#[derive(Default)]
enum Lyric {
    #[default]
    None,
    Wait,
    Got(Words),
    Nothing,
}
#[derive(PartialEq)]
enum Net {
    Opening(Instant),
    Ready(bool),
    Dead(String),
}
struct Stage {
    mood: Layer,
    cover: Layer,
    /// O fundo preto do vídeo; por cima dele vai a janela da página.
    black: SpriteVisual,
    clip: RectangleClip,
    /// De que capa são, para não refazer à toa.
    shown: (String, bool),
}
struct Music {
    web: Web,
    news: Receiver<Say>,
    keys: Option<Keys>,
    presses: Receiver<Press>,
    pics: Pics,
    stage: Stage,
    net: Net,
    falls: u32,
    views: Vec<View>,
    ids: u32,
    field: Field,
    focus: bool,
    from: f32,
    /// De onde a pessoa começou a arrastar para marcar o texto.
    grip: Option<usize>,
    gfx: Rc<Gfx>,
    hints: Vec<String>,
    mine: Vec<Item>,
    queue: Vec<Item>,
    at: Option<usize>,
    video: String,
    on: bool,
    wait: bool,
    ad: bool,
    /// O que toca agora tem imagem de vídeo.
    film: bool,
    /// A pessoa prefere os clipes.
    clip: bool,
    /// Desde quando o vídeo está pedido: até a página se arrumar, fica o fundo preto.
    since: Option<Instant>,
    /// Ao lado, a letra em vez da fila.
    wordy: bool,
    /// A letra, e de que música.
    words: (String, Lyric),
    verse: Option<usize>,
    /// As alturas dos versos, para esta música e esta largura.
    highs: RefCell<(String, f32, Vec<f32>)>,
    /// Quando a pessoa rolou a letra, e quando fomos nós.
    hand: Option<Instant>,
    led: Instant,
    seek_words: Box<dyn Fn(String, String, Vec<String>, f64)>,
    moved: Instant,
    spot: (f64, Instant),
    len: f64,
    repeat: u8,
    mix: bool,
    loved: HashMap<String, bool>,
    volume: f32,
    mute: bool,
    seek: Option<f32>,
    picked: Option<(Item, Option<usize>)>,
    told: String,
    /// Há capas novas esperando o próximo desenho.
    fresh: bool,
}

fn stage(d: &Desk<Music>) -> Result<Stage> {
    let c = &d.gfx.compositor;
    let s = Stage { mood: d.gfx.layer()?, cover: d.gfx.layer()?, black: c.CreateSpriteVisual()?, clip: c.CreateRectangleClip()?, shown: Default::default() };
    s.black.SetBrush(&c.CreateColorBrushWithColor(ui_color(Color::BLACK))?)?;
    s.black.SetClip(&s.clip)?;
    s.black.SetIsVisible(false)?;
    s.mood.visual.SetOpacity(0.0)?;
    s.cover.visual.SetIsVisible(false)?;
    for l in [&s.mood, &s.cover] {
        d.back.Children()?.InsertAtTop(&l.visual)?;
    }
    d.back.Children()?.InsertAtTop(&s.black)?;
    Ok(s)
}
fn time(s: f64) -> String {
    let s = s.max(0.0) as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}
fn view(what: What) -> View {
    View { what, id: 0, page: None, why: None, roll: 0.0, asked: false, open: HashSet::new() }
}
fn place(i: usize) -> &'static str {
    match i {
        0 => tr!("Início"),
        1 => tr!("Músicas curtidas"),
        2 => tr!("Playlists"),
        3 => tr!("Álbuns"),
        _ => tr!("Artistas"),
    }
}

impl Music {
    fn view(&self) -> &View {
        self.views.last().expect("sempre há uma tela")
    }
    fn now(&self) -> Option<&Item> {
        self.queue.get(self.at?).filter(|i| !i.title.is_empty())
    }
    fn position(&self) -> f64 {
        let t = self.spot.0 + if self.on && !self.wait { self.spot.1.elapsed().as_secs_f64() } else { 0.0 };
        if self.len > 0.0 { t.min(self.len) } else { t }
    }
    fn is_loved(&self, i: &Item) -> bool {
        self.loved.get(&i.video).copied().unwrap_or(i.liked)
    }
    /// Se é esta que está tocando. A música e o clipe dela têm códigos diferentes.
    fn is_now(&self, i: &Item) -> bool {
        !i.video.is_empty() && (i.video == self.video || self.now().is_some_and(|n| n.video == i.video))
    }
    fn signed(&self) -> bool {
        matches!(self.net, Net::Ready(true))
    }

    // ---- os lugares ------------------------------------------------------------------------

    fn side(&self, size: (f32, f32)) -> Option<Rect> {
        (size.0 >= 760.0).then(|| rect(PAD, BAR, SIDE, size.1 - BAR - FOOT - PAD))
    }
    fn main(&self, size: (f32, f32)) -> Rect {
        let x = self.side(size).map_or(PAD, |s| s.right() + PAD);
        rect(x, BAR, size.0 - PAD - x, (size.1 - BAR - FOOT - PAD).max(10.0))
    }
    /// Se é o vídeo que aparece no lugar da capa.
    fn filming(&self) -> bool {
        self.clip && self.film && self.now().is_some()
    }
    fn staged(&self) -> bool {
        self.view().what == What::Stage
    }
    /// Os lugares da tela do que está tocando.
    fn spots(&self, size: (f32, f32)) -> Spots {
        let film = self.filming();
        if win::is_full() {
            let none = rect(0.0, 0.0, 0.0, 0.0);
            return Spots { art: Some(rect(0.0, 0.0, size.0, size.1)), pick: none, tabs: none, list: none };
        }
        let m = self.main(size);
        if m.w < 560.0 {
            let half = (m.w - 8.0) / 2.0;
            let art = film.then(|| rect(m.x, m.y + 44.0, m.w, (m.w * 9.0 / 16.0).min(m.h * 0.5)));
            let y = art.map_or(m.y + 42.0, |a| a.bottom() + 8.0);
            return Spots { art, pick: rect(m.x, m.y, half, 34.0), tabs: rect(m.x + half + 8.0, m.y, half, 34.0), list: rect(m.x, y, m.w, m.bottom() - y) };
        }
        let list = (m.w * 0.44).clamp(280.0, 420.0);
        let left = rect(m.x, m.y, m.w - list - PAD, m.h);
        let room = left.h - 34.0 - 16.0 - 76.0;
        let (w, h) = if film {
            let w = (left.w - 24.0).min((room - 8.0) * 16.0 / 9.0).clamp(140.0, 1280.0);
            (w, w * 9.0 / 16.0)
        } else {
            let n = (left.w - 60.0).min(room - 8.0).clamp(80.0, 460.0);
            (n, n)
        };
        // O seletor fica parado, na altura das abas; quem muda de tamanho embaixo é a imagem.
        let y = left.y + 50.0 + ((room - h) / 2.0).max(0.0);
        let x = m.right() - list;
        Spots { art: Some(rect(left.cx() - w / 2.0, y, w, h)), pick: rect(left.cx() - 110.0, left.y, 220.0, 34.0), tabs: rect(x, m.y, list - 12.0, 34.0), list: rect(x, m.y + 42.0, list, m.h - 42.0) }
    }
    fn foot(&self, size: (f32, f32)) -> Rect {
        rect(PAD, size.1 - FOOT - PAD * 0.4, size.0 - PAD * 2.0, FOOT)
    }
    /// A faixa do andamento.
    fn track(&self, size: (f32, f32)) -> Rect {
        let f = self.foot(size);
        let w = (f.w * 0.42).clamp(200.0, 620.0);
        rect(f.cx() - w / 2.0, f.y + 58.0, w, 22.0)
    }
    fn loud(&self, size: (f32, f32)) -> Rect {
        let f = self.foot(size);
        rect(f.right() - 206.0, f.y + 36.0, 104.0, 24.0)
    }
    /// Os espaços da tela aberta, de cima para baixo, e a altura toda.
    fn lay(&self, w: f32, measure: impl Fn(&str) -> f32) -> (Vec<(Rect, Cell)>, f32) {
        let v = self.view();
        let w = w - 12.0;
        let mut out = vec![];
        let mut y = 4.0;
        if v.what == What::Stage && self.wordy {
            let Lyric::Got(l) = &self.words.1 else { return (out, y) };
            if l.timed && !self.follows(l) && self.len > 0.0 && !self.ad {
                out.push((rect(0.0, y, w, 44.0), Cell::Note));
                y += 50.0;
            }
            let mut high = self.highs.borrow_mut();
            if (high.0.as_str(), high.1, high.2.len()) != (self.words.0.as_str(), w, l.lines.len()) {
                let (size, weight, gap) = if l.timed { (20.0, 700, 14.0) } else { (15.5, 500, 5.0) };
                let all = l.lines.iter().map(|s| if s.1.is_empty() { if l.timed { 40.0 } else { 16.0 } } else { self.gfx.shared.measure(&s.1, size, weight, Some(w - 24.0)).1.ceil() + gap }).collect();
                *high = (self.words.0.clone(), w, all);
            }
            for (i, h) in high.2.iter().enumerate() {
                out.push((rect(0.0, y, w, *h), Cell::Verse(i)));
                y += h;
            }
            out.push((rect(0.0, y + 10.0, w, 24.0), Cell::From));
            // Espaço para o último verso também ficar no meio.
            return (out, y + if l.timed { 160.0 } else { 44.0 });
        }
        if v.what == What::Stage {
            for i in 0..self.queue.len() {
                out.push((rect(0.0, y, w, ROW - 2.0), Cell::Track(i)));
                y += ROW;
            }
            return (out, y + 4.0);
        }
        let Some(page) = &v.page else {
            if matches!(v.what, What::Search(..)) {
                for i in 0..self.hints.len() {
                    out.push((rect(0.0, y, w, 42.0), Cell::Hint(i)));
                    y += 44.0;
                }
            }
            return (out, y);
        };
        if page.head.is_some() {
            out.push((rect(0.0, y, w, HEAD), Cell::Head));
            y += HEAD + 14.0;
        }
        if !page.chips.is_empty() {
            let mut x = 0.0;
            for (i, c) in page.chips.iter().enumerate() {
                let cw = measure(&c.name) + 28.0;
                if x > 0.0 && x + cw > w {
                    x = 0.0;
                    y += 40.0;
                }
                out.push((rect(x, y, cw, 32.0), Cell::Chip(i)));
                x += cw + 8.0;
            }
            y += 48.0;
        }
        for (n, p) in page.parts.iter().enumerate() {
            if !p.title.is_empty() {
                out.push((rect(0.0, y, w, 34.0), Cell::Title(n)));
                y += 42.0;
            }
            let cards = p.items.first().is_some_and(|i| i.card);
            if cards {
                let cols = ((w + GAP) / (158.0 + GAP)).floor().max(2.0);
                let cw = (w - GAP * (cols - 1.0)) / cols;
                let show = if self.folds(n) && !v.open.contains(&n) { cols as usize } else { p.items.len() };
                for i in 0..show.min(p.items.len()) {
                    let (c, l) = ((i % cols as usize) as f32, (i / cols as usize) as f32);
                    out.push((rect(c * (cw + GAP), y + l * (cw + 62.0), cw, cw + 50.0), Cell::Card(n, i)));
                }
                y += (show.min(p.items.len()) as f32 / cols).ceil() * (cw + 62.0);
            } else {
                for i in 0..p.items.len() {
                    out.push((rect(0.0, y, w, ROW - 2.0), Cell::Row(n, i)));
                    y += ROW;
                }
            }
            y += 14.0;
        }
        (out, y)
    }
    /// Numa página de várias partes, cada uma mostra só a primeira fileira.
    fn folds(&self, n: usize) -> bool {
        self.view().page.as_ref().is_some_and(|p| p.parts.len() > 1 && !p.parts[n].title.is_empty())
    }

    // ---- ir e vir --------------------------------------------------------------------------

    fn ask(&mut self) {
        self.ids += 1;
        let id = self.ids + MY_LISTS;
        let v = self.views.last_mut().expect("sempre há uma tela");
        (v.id, v.why, v.asked) = (id, None, false);
        match &v.what {
            What::Browse(b, p) => self.web.send(Do::Browse(id, b.clone(), p.clone())),
            What::Search(q, p) if !q.is_empty() => self.web.send(Do::Search(id, q.clone(), p.clone())),
            _ => {}
        }
    }
    fn enter(&mut self, d: &mut Desk<Self>, what: What) -> Result<()> {
        if self.view().what == what && self.view().page.is_some() {
            return d.scroll_to(0.0, d.theme.motion.sink());
        }
        let roll = d.unrolled();
        if let Some(v) = self.views.last_mut() {
            v.roll = roll;
        }
        // Escolher outro filtro ou outra busca troca a tela, e não empilha.
        if matches!((&self.view().what, &what), (What::Search(..), What::Search(..))) || (matches!((&self.view().what, &what), (What::Browse(a, _), What::Browse(b, _)) if a == b)) {
            self.views.pop();
        }
        self.views.push(view(what));
        if self.views.len() > 12 {
            self.views.remove(1);
        }
        self.pics.forget();
        if self.web.ready() {
            self.ask();
        }
        d.jump(0.0);
        self.show(d, false)
    }
    fn back(&mut self, d: &mut Desk<Self>) -> Result<()> {
        if win::is_full() {
            return self.go_full(d, false);
        }
        if self.views.len() < 2 {
            return Ok(());
        }
        self.views.pop();
        self.pics.forget();
        let v = self.view();
        let (roll, empty) = (v.roll, v.page.is_none() && v.what != What::Stage);
        if empty {
            self.ask();
        }
        d.jump(roll);
        self.show(d, false)
    }
    fn open_item(&mut self, d: &mut Desk<Self>, i: &Item) -> Result<()> {
        self.enter(d, What::Browse(i.open.clone(), i.open_with.clone()))
    }
    fn typed(&mut self, d: &mut Desk<Self>) {
        if !matches!(self.view().what, What::Search(..)) || self.view().page.is_some() {
            let _ = self.enter(d, What::Search(String::new(), String::new()));
        }
        // Só as sugestões, enquanto digita: a busca de verdade fica no histórico da conta.
        d.timer(TYPED, 220);
        d.paint();
    }
    fn search(&mut self, d: &mut Desk<Self>, q: String) -> Result<()> {
        let q = q.trim().to_string();
        if q.is_empty() {
            return Ok(());
        }
        d.stop(TYPED);
        self.field = Field::new(&q);
        self.hints.clear();
        self.focus = false;
        self.enter(d, What::Search(q, String::new()))
    }

    // ---- tocar -----------------------------------------------------------------------------

    fn go(&mut self, d: &mut Desk<Self>, play: &str) {
        if !play.is_empty() {
            d.stop(REST);
            self.wait = true;
            self.web.send(Do::Go(play.into()));
        }
    }
    /// O pedido de tocar a lista desta tela.
    fn whole(&self) -> Option<String> {
        let p = self.view().page.as_ref()?;
        let first = p.parts.iter().flat_map(|p| &p.items).find(|i| !i.play.is_empty() && !i.off);
        p.head.as_ref().map(|h| h.play.clone()).filter(|s| !s.is_empty()).or_else(|| first.map(|i| i.play.clone()))
    }
    fn toggle(&mut self) {
        if self.at.is_some() || !self.video.is_empty() {
            self.web.send(Do::Play(!self.on));
        }
    }
    fn send_volume(&self) {
        win::dial(self.volume, self.mute);
        // O ouvido não é linear: a metade do botão deve soar como metade.
        self.web.send(Do::Volume((self.volume * self.volume * 100.0).round() as u32, self.mute));
    }
    fn jump(&mut self, to: f64) {
        if self.len > 0.0 {
            let to = to.clamp(0.0, self.len - 0.5);
            self.spot = (to, Instant::now());
            self.web.send(Do::Seek(to));
        }
    }
    // ---- a letra ---------------------------------------------------------------------------

    fn follows(&self, l: &Words) -> bool {
        !self.ad && l.follows(self.len)
    }
    /// Pede a letra desta música, só quando ela vai aparecer.
    fn want_words(&mut self, d: &mut Desk<Self>) {
        if !self.wordy || !self.staged() {
            return d.stop(LINE);
        }
        let Some(i) = self.now().cloned() else { return };
        if self.words.0 != i.video {
            self.words = (i.video.clone(), Lyric::Wait);
            (self.verse, self.hand) = (None, None);
            self.led = Instant::now();
            d.jump(0.0);
            if cfg!(debug_assertions) {
                let _ = self.heard(d, Say::Found(i.video.clone(), fake::words(&i.video)));
            } else {
                (self.seek_words)(i.video.clone(), i.title.clone(), i.who.clone(), i.secs());
            }
        }
        self.sing(d);
    }
    /// Acende o verso da vez, leva a lista até ele e marca a hora do próximo.
    fn sing(&mut self, d: &mut Desk<Self>) {
        d.stop(LINE);
        let t = self.position() + 0.15;
        let (at, wait) = match &self.words.1 {
            Lyric::Got(l) if self.wordy && self.staged() && self.follows(l) => (l.at(t), l.wait(t)),
            _ => (None, None),
        };
        if let (Some(s), true, true) = (wait, self.on && !self.wait, win::seen(d.hwnd)) {
            d.timer(LINE, (s * 1000.0) as u32 + 15);
        }
        if at != std::mem::replace(&mut self.verse, at) {
            d.paint();
            if self.hand.is_none_or(|h| h.elapsed().as_secs() >= 4) {
                self.lead(d, false);
            }
        }
    }
    fn lead(&mut self, d: &mut Desk<Self>, now: bool) {
        let (Some(n), Some((r, _))) = (self.verse, self.body(d.size)) else { return };
        let Some(c) = self.lay(r.w, |_| 0.0).0.into_iter().find(|c| matches!(c.1, Cell::Verse(i) if i == n)) else { return };
        let y = (c.0.y - r.h * 0.36).max(0.0);
        (self.led, self.hand) = (Instant::now(), None);
        if now {
            d.jump(y);
        } else {
            let _ = d.scroll_to(y, d.theme.motion.sink());
        }
    }
    /// Mudou o que está ao lado: a fila começa na música da vez, a letra no verso da vez.
    fn turn(&mut self, d: &mut Desk<Self>) {
        self.led = Instant::now();
        if self.wordy {
            self.want_words(d);
            self.lead(d, true);
        } else if let Some(i) = self.at {
            d.jump((i as f32 * ROW - 120.0).max(0.0));
        }
        d.paint();
    }
    fn go_full(&mut self, d: &mut Desk<Self>, on: bool) -> Result<()> {
        if on == win::is_full() || (on && !(self.staged() && self.filming())) {
            return Ok(());
        }
        win::full(d.hwnd, on);
        self.moved = Instant::now();
        d.conceal(false)?;
        if on { d.timer(IDLE, 600) } else { d.stop(IDLE) }
        self.show(d, false)
    }
    /// Conta ao Windows o que toca, quando muda.
    fn tell(&mut self) {
        let Some(k) = &self.keys else { return };
        if let Some(i) = self.now() {
            let s = format!("{}\n{}", i.title, i.sub);
            if s != self.told && k.song(i).is_ok() {
                self.told = s;
            }
        }
        // Num anúncio, a duração continua sendo a da música: é por ela que a barra acha a letra.
        let (at, len) = match self.now() {
            Some(i) if self.ad && i.secs() > 0.0 => (0.0, i.secs()),
            _ => (self.position(), self.len),
        };
        let _ = k.state(self.on, at, len);
    }

    // ---- o que se move ---------------------------------------------------------------------

    fn show(&mut self, d: &mut Desk<Self>, fresh: bool) -> Result<()> {
        let (k, m) = (d.k, d.theme.motion);
        d.paint();
        let art = if self.staged() { self.spots(d.size).art } else { None };
        let film = art.filter(|_| self.filming());
        if film.is_none() && win::is_full() {
            // Acabou o vídeo: não há o que ver na tela toda.
            return self.go_full(d, false);
        }
        let big = art.filter(|_| film.is_none());
        let s = &self.stage;
        s.black.SetIsVisible(film.is_some())?;
        if let Some(a) = film {
            let a = a.scale(k);
            s.black.SetOffset(Vector3 { X: a.x.round(), Y: a.y.round(), Z: 0.0 })?;
            s.black.SetSize(Vector2 { X: a.w, Y: a.h })?;
            s.clip.SetRight(a.w)?;
            s.clip.SetBottom(a.h)?;
            let q = if win::is_full() { 0.0 } else { 16.0 * k };
            let q = Vector2 { X: q, Y: q };
            s.clip.SetTopLeftRadius(q)?;
            s.clip.SetTopRightRadius(q)?;
            s.clip.SetBottomLeftRadius(q)?;
            s.clip.SetBottomRightRadius(q)?;
        }
        self.watch(d);
        let v = &self.stage.cover.visual;
        v.SetIsVisible(big.is_some())?;
        let Some(url) = self.now().map(|i| i.pic.clone()) else {
            v.SetIsVisible(false)?;
            return self.stage.mood.visual.SetOpacity(0.0);
        };
        let pic = self.pics.get(&url, 480);
        let changed = fresh || self.stage.shown != (url.clone(), pic.is_some());
        if let Some(r) = big {
            let pal = d.theme.pal;
            self.stage.cover.paint(r.w, r.h, k, |p| match &pic {
                Some(b) => {
                    p.image(b, p.area(), 22.0, 1.0);
                    p.stroke(p.area(), 22.0, 1.0, Color::WHITE.alpha(0.12));
                }
                None => blank(p, p.area(), 22.0, pal.accent, pal.text),
            })?;
            v.SetCenterPoint(Vector3 { X: r.w * k / 2.0, Y: r.h * k / 2.0, Z: 0.0 })?;
            v.SetOffset(Vector3 { X: (r.x * k).round(), Y: (r.y * k).round(), Z: 0.0 })?;
            if changed {
                scale(v, Some(0.94), if self.on { 1.0 } else { 0.95 }, m.bounce(), Duration::ZERO)?;
            }
        }
        let v = &self.stage.mood.visual;
        v.SetSize(Vector2 { X: d.size.0 * k, Y: d.size.1 * k })?;
        if changed {
            if let Some(b) = &pic {
                // Poucos pontos esticados já são um borrão.
                self.stage.mood.paint(10.0, 10.0, 1.0, |p| p.image(b, p.area(), 0.0, 1.0))?;
                self.stage.mood.stretch()?;
                self.stage.mood.visual.SetSize(Vector2 { X: d.size.0 * k, Y: d.size.1 * k })?;
                fade(v, None, if d.theme.pal.dark { 0.30 } else { 0.38 }, m.content_in(), Duration::ZERO)?;
            }
        }
        self.stage.shown = (url, pic.is_some());
        Ok(())
    }

    /// Pede a imagem do vídeo à página só enquanto alguém a vê.
    fn watch(&mut self, d: &Desk<Self>) {
        let a = self.spots(d.size).art.filter(|_| self.staged() && self.filming() && win::seen(d.hwnd)).map(|a| a.scale(d.k));
        let Some(a) = a else {
            self.since = None;
            self.web.film(None);
            return;
        };
        if self.since.is_none() {
            self.since = Some(Instant::now());
            d.timer(FILM, 500);
        }
        let full = win::is_full();
        let cut = match d.over() {
            Some(r) => Some((r, 14.0)),
            None if full && !d.hidden => Some((self.foot(d.size), 18.0)),
            None => None,
        };
        let px = |v: f32| (v * d.k).round() as i32;
        self.web.film(Some(Spot {
            x: a.x.round() as i32,
            y: a.y.round() as i32,
            w: a.w.round() as i32,
            h: a.h.round() as i32,
            round: if full { 0 } else { px(16.0) },
            cut: cut.map(|(r, q)| (px(r.x), px(r.y), px(r.right()), px(r.bottom()), px(q))),
            up: self.since.is_some_and(|t| t.elapsed().as_millis() >= 450),
        }));
    }

    // ---- o que a página conta --------------------------------------------------------------

    fn heard(&mut self, d: &mut Desk<Self>, s: Say) -> Result<()> {
        d.paint();
        match s {
            Say::Ready(on) => {
                d.stop(CHECK);
                if self.web.is_login() {
                    // Entrou: a janela à vista fecha e a página volta a ser só o motor.
                    self.begin(d, false);
                    return Ok(());
                }
                self.net = Net::Ready(on);
                self.falls = 0;
                self.send_volume();
                self.web.send(Do::Film(self.clip));
                if on {
                    self.web.send(Do::Browse(MY_LISTS, PLACES[2].0.into(), String::new()));
                }
                self.ask();
                d.timer(REST, 8000);
            }
            Say::Left => self.begin(d, false),
            Say::Dead(why) => {
                self.falls += 1;
                (self.on, self.wait) = (false, false);
                if self.falls < 3 {
                    self.begin(d, false);
                } else {
                    d.stop(CHECK);
                    self.web.close();
                    self.net = Net::Dead(why);
                }
            }
            Say::Page(MY_LISTS, p) => self.mine = p.parts.into_iter().flat_map(|p| p.items).filter(|i| !i.open.is_empty() && i.open != PLACES[1].0).collect(),
            Say::Page(id, p) => {
                let Some(v) = self.views.iter_mut().find(|v| v.id == id) else { return Ok(()) };
                if let (true, Some(old)) = (std::mem::take(&mut v.asked), &mut v.page) {
                    old.more = p.more;
                    for p in p.parts {
                        match old.parts.last_mut().filter(|l| p.title.is_empty() && l.items.first().map(|i| i.card) == p.items.first().map(|i| i.card)) {
                            Some(l) => l.items.extend(p.items),
                            None => old.parts.push(p),
                        }
                    }
                } else {
                    v.page = Some(p);
                }
            }
            Say::Hint(id, h) => {
                if id == self.view().id && self.view().page.is_none() {
                    self.hints = h;
                }
            }
            Say::Fail(id, why) => match self.views.iter_mut().find(|v| v.id == id && id != 0) {
                Some(v) => {
                    if !std::mem::take(&mut v.asked) {
                        v.why = Some(why);
                    }
                }
                None if id != MY_LISTS => d.say(tr!("O YouTube Music não aceitou agora")),
                None => {}
            },
            Say::Queue(q) => {
                self.queue = q;
                self.show(d, false)?;
            }
            Say::At { at, repeat, mix } => {
                let was = self.now().map(|i| i.video.clone());
                (self.at, self.repeat, self.mix) = (at, repeat, mix);
                if let Some(s) = self.now().filter(|i| Some(&i.video) != was.as_ref()).map(|i| i.secs()) {
                    // Outra música: até a página contar, vale o que a fila diz dela.
                    if s > 0.0 {
                        (self.len, self.spot, self.film) = (s, (0.0, Instant::now()), false);
                    }
                }
                self.show(d, false)?;
                self.want_words(d);
                self.tell();
            }
            Say::Like(v, on) => {
                self.loved.insert(v, on);
            }
            Say::State { on, wait, at, len, video, film, ad } => {
                let (was, seen) = (self.on, self.filming());
                self.film = film;
                (self.on, self.wait, self.len, self.ad) = (on, wait, len, ad);
                self.spot = (at, Instant::now());
                self.video = video;
                if was != on {
                    let v = &self.stage.cover.visual;
                    scale(v, None, if on { 1.0 } else { 0.95 }, d.theme.motion.bounce(), Duration::ZERO)?;
                }
                if seen != self.filming() {
                    self.show(d, false)?;
                }
                self.tell();
                self.sing(d);
            }
            Say::Found(v, w) if v == self.words.0 => match w {
                Some(w) => {
                    self.words.1 = Lyric::Got(w);
                    self.verse = None;
                    d.jump(0.0);
                    self.sing(d);
                    self.lead(d, true);
                }
                None => self.web.send(Do::Words(v)),
            },
            Say::Words(v, w, from) if v == self.words.0 => {
                self.words.1 = Words::plain(&w, &from).map_or(Lyric::Nothing, Lyric::Got);
                d.jump(0.0);
            }
            Say::Found(..) | Say::Words(..) => {}
            Say::Run => self.wait = false,
            Say::Added(soon) => d.say(if soon { tr!("Vai tocar a seguir") } else { tr!("No fim da fila") }),
        }
        Ok(())
    }
    fn begin(&mut self, d: &mut Desk<Self>, login: bool) {
        self.net = Net::Opening(Instant::now());
        (self.on, self.wait) = (false, false);
        d.timer(CHECK, 250);
        self.web.open(login);
    }

    // ---- pedaços do desenho ----------------------------------------------------------------

    fn cover(&self, p: &Painter, r: Rect, radius: f32, i: &str, k: f32, pal: &smooth_shapes::color::Palette) {
        if !p.sees(r) {
            return;
        }
        // Em degraus, para mudar o tamanho da janela não baixar tudo de novo.
        let want = r.w * k;
        let n = [48, 64, 96, 128, 192, 256, 360, 480].into_iter().find(|n| *n as f32 >= want).unwrap_or(480);
        match self.pics.get(i, n) {
            Some(b) => p.image(&b, r, radius, 1.0),
            None => blank(p, r, radius, pal.accent, pal.text),
        }
    }
    fn draw_row(&self, p: &mut Painter, ui: &mut Ui<Act>, r: Rect, i: &Item, n: usize, act: Act, k: f32) {
        let pal = ui.pal;
        let on = self.is_now(i) && matches!(act, Act::Item(..)) || matches!(act, Act::Track(t) if Some(t) == self.at);
        if on {
            p.fill(r, 12.0, pal.accent.alpha(0.16));
        }
        let dim = if i.off { 0.45 } else { 1.0 };
        let c = rect(r.x + 8.0, r.y + 7.0, 40.0, 40.0);
        if i.pic.is_empty() {
            p.text(&(n + 1).to_string(), c, style(13.0, 500, pal.dim, Align::Center));
        } else {
            self.cover(p, c, if i.round() { 20.0 } else { 8.0 }, &i.pic, k, &pal);
        }
        if on {
            if !i.pic.is_empty() {
                p.fill(c, 8.0, Color::BLACK.alpha(0.5));
            }
            p.icon(if self.on { '\u{E767}' } else { '\u{E769}' }, c, 14.0, if i.pic.is_empty() { pal.accent } else { Color::WHITE });
        }
        let x = c.right() + 12.0;
        let end = r.right() - if i.len.is_empty() { 12.0 } else { 62.0 };
        let heart = !i.video.is_empty() && self.is_loved(i);
        // Com ou sem coração, as colunas ficam no mesmo lugar.
        let all = end - 26.0 - x;
        let end = if heart { end - 26.0 } else { end };
        let wide = all > 460.0 && !i.more.is_empty();
        let w = if wide { all * 0.58 } else { end - x };
        let c = if on { pal.accent } else { pal.text };
        let two = !i.sub.is_empty();
        p.text(&i.title, rect(x, r.y + if two { 8.0 } else { 0.0 }, w - 10.0, if two { 20.0 } else { r.h }), style(13.5, if on { 650 } else { 550 }, c.alpha(c.a * dim), Align::Left));
        p.text(&i.sub, rect(x, r.y + 28.0, w - 10.0, 18.0), style(12.0, 400, pal.dim.alpha(pal.dim.a * dim), Align::Left));
        if wide {
            p.text(&i.more, rect(x + w, r.y, end - x - w - 6.0, r.h), style(12.0, 400, pal.dim, Align::Left));
        }
        if heart {
            p.icon('\u{EB52}', rect(end, r.y, 26.0, r.h), 11.0, pal.accent);
        }
        p.text(&i.len, rect(r.right() - 58.0, r.y, 46.0, r.h), style(12.0, 450, pal.dim, Align::Right));
        ui.round(r, 14.0, act);
    }
    fn draw_card(&self, p: &mut Painter, ui: &mut Ui<Act>, r: Rect, i: &Item, at: (usize, usize), k: f32) {
        let pal = ui.pal;
        let c = rect(r.x, r.y, r.w, r.w);
        let on = self.is_now(i);
        self.cover(p, c, if i.round() { c.w / 2.0 } else { 14.0 }, &i.pic, k, &pal);
        let a = if i.round() { Align::Center } else { Align::Left };
        p.text(&i.title, rect(r.x + 2.0, c.bottom() + 8.0, r.w - 4.0, 20.0), style(13.5, 600, if on { pal.accent } else { pal.text }, a));
        p.text(&i.sub, rect(r.x + 2.0, c.bottom() + 28.0, r.w - 4.0, 18.0), style(12.0, 400, pal.dim, a));
        ui.round(r, 14.0, Act::Item(at.0, at.1));
        if !i.play.is_empty() && !i.open.is_empty() && !i.round() {
            let b = rect(c.right() - 46.0, c.bottom() - 46.0, 36.0, 36.0);
            p.circle(b.cx(), b.cy(), 18.0, pal.accent);
            p.icon('\u{E768}', b.offset(1.0, 0.0), 13.0, pal.on_accent);
            ui.round(b, 18.0, Act::Start(at.0, at.1));
        }
    }
    fn draw_head(&self, p: &mut Painter, ui: &mut Ui<Act>, r: Rect, k: f32) {
        let pal = ui.pal;
        let Some(page) = &self.view().page else { return };
        let Some(h) = &page.head else { return };
        let n = r.h.min(r.w * 0.34);
        let c = rect(r.x, r.y, n, n);
        self.cover(p, c, if h.artist { n / 2.0 } else { 18.0 }, &h.pic, k, &pal);
        let (x, w) = (c.right() + 22.0, r.w - n - 22.0);
        let lines: Vec<&str> = h.sub.lines().collect();
        let big = if w > 380.0 { 30.0 } else { 21.0 };
        let mut y = r.y + ((n - big * 1.3 - lines.len() as f32 * 20.0 - 60.0) / 2.0).max(0.0);
        p.text(&h.title, rect(x, y, w, big * 1.3), style(big, 700, pal.text, Align::Left));
        y += big * 1.3 + 4.0;
        for (i, l) in lines.iter().enumerate() {
            p.text(l, rect(x, y, w, 19.0), style(13.0, if i == 0 { 550 } else { 400 }, if i == 0 { pal.text } else { pal.dim }, Align::Left));
            y += 20.0;
        }
        y += 14.0;
        let whole = self.whole();
        let mut bx = x;
        let mut b = |ui: &mut Ui<Act>, g: char, s: &str, tone: bool, a: Act| {
            let bw = p.measure(s, 13.0, 600) + 52.0;
            if bx > x && bx + bw > r.right() {
                return;
            }
            let q = rect(bx, y, bw, 38.0);
            let ink = if tone { pal.on_accent } else { pal.text };
            p.fill(q, 19.0, if tone { pal.accent } else { pal.track });
            p.icon(g, rect(q.x + 12.0, q.y, 20.0, q.h), 13.0, ink);
            p.text(s, rect(q.x + 36.0, q.y, bw - 40.0, q.h), style(13.0, 600, ink, Align::Left));
            ui.round(q, 20.0, a);
            bx += bw + 8.0;
        };
        if let Some(s) = whole {
            b(ui, '\u{E768}', tr!("Tocar"), true, Act::PlayAll);
            if list_of(&s).is_some() {
                b(ui, '\u{E8B1}', tr!("Aleatório"), false, Act::MixAll);
            }
        }
        if !h.radio.is_empty() {
            b(ui, '\u{E93E}', tr!("Rádio"), false, Act::Radio);
        }
    }
    fn draw_side(&self, p: &mut Painter, ui: &mut Ui<Act>, r: Rect, k: f32) {
        let pal = ui.pal;
        ui.card(p, r);
        let on = |b: &str| matches!(&self.view().what, What::Browse(x, _) if x == b);
        let mut y = r.y + 8.0;
        for (i, (b, g)) in PLACES.iter().enumerate() {
            let q = rect(r.x + 8.0, y, r.w - 16.0, 38.0);
            let s = on(b);
            if s {
                p.fill(q, 11.0, pal.accent.alpha(0.18));
            }
            let c = if s { pal.accent } else { pal.text };
            p.icon(*g, rect(q.x + 8.0, q.y, 22.0, q.h), 15.0, c);
            p.text(place(i), rect(q.x + 40.0, q.y, q.w - 46.0, q.h), style(13.0, if s { 650 } else { 550 }, c, Align::Left));
            ui.hit(q, Act::Go(i));
            y += 40.0;
        }
        y += 6.0;
        p.fill(rect(r.x + 16.0, y, r.w - 32.0, 1.0), 0.0, pal.line);
        y += 8.0;
        if self.net == Net::Ready(false) {
            let s = tr!("Entre para ver as suas playlists e curtidas");
            p.text(s, rect(r.x + 16.0, y + 4.0, r.w - 32.0, 40.0), smooth_compose::TextStyle { wrap: true, ..style(12.5, 400, pal.dim, Align::Left) });
            ui.button(p, rect(r.x + 12.0, y + 52.0, r.w - 24.0, 38.0), tr!("Entrar com o Google"), Tone::Accent, Act::Login);
            return;
        }
        for (i, m) in self.mine.iter().enumerate() {
            let q = rect(r.x + 8.0, y, r.w - 16.0, 42.0);
            // As que não cabem estão em "Playlists".
            if q.bottom() > r.bottom() - 6.0 {
                break;
            }
            let s = on(&m.open);
            if s {
                p.fill(q, 11.0, pal.accent.alpha(0.18));
            }
            self.cover(p, rect(q.x + 6.0, q.y + 5.0, 32.0, 32.0), 7.0, &m.pic, k, &pal);
            p.text(&m.title, rect(q.x + 48.0, q.y, q.w - 54.0, q.h), style(12.5, if s { 650 } else { 500 }, if s { pal.accent } else { pal.text }, Align::Left));
            ui.hit(q, Act::Mine(i));
            y += 44.0;
        }
    }
    fn draw_foot(&self, p: &mut Painter, ui: &mut Ui<Act>, k: f32) {
        let pal = ui.pal;
        let f = self.foot(ui.size);
        if win::is_full() {
            p.fill(f, 18.0, pal.solid.alpha(0.9));
            p.stroke(f, 18.0, 1.0, pal.line);
        } else {
            ui.card(p, f);
        }
        let t = self.track(ui.size);
        let song = self.now();
        // O que toca.
        let left = rect(f.x + 14.0, f.y + 16.0, (t.x - f.x - 30.0).max(0.0), 64.0);
        if let Some(i) = song {
            let c = rect(left.x, left.y, 64.0, 64.0);
            self.cover(p, c, 12.0, &i.pic, k, &pal);
            ui.push_tip(c, Act::Stage, tr!("Tocando agora e a fila"));
            let heart = !self.ad && self.signed();
            let w = left.w - 78.0 - if heart { 38.0 } else { 0.0 };
            if w > 40.0 {
                let x = c.right() + 14.0;
                p.text(if self.ad { tr!("Anúncio") } else { &i.title }, rect(x, left.y + 12.0, w, 21.0), style(13.5, 650, pal.text, Align::Left));
                let sw = p.measure(&i.sub, 12.0, 400).min(w);
                p.text(&i.sub, rect(x, left.y + 33.0, w, 18.0), style(12.0, 400, pal.dim, Align::Left));
                if !i.artist.is_empty() {
                    ui.round(rect(x - 6.0, left.y + 32.0, sw + 12.0, 21.0), 8.0, Act::Singer);
                }
                if heart {
                    let on = self.is_loved(i);
                    let tw = p.measure(&i.title, 13.5, 650).max(sw).min(w);
                    ui.icon(p, rect(x + tw + 8.0, left.y + 15.0, 34.0, 34.0), if on { '\u{EB52}' } else { '\u{EB51}' }, false, if on { tr!("Tirar das curtidas") } else { tr!("Curtir") }, Act::Like);
                }
            }
        }
        if song.is_none() && left.w > 150.0 {
            blank(p, rect(left.x, left.y, 64.0, 64.0), 12.0, pal.accent, pal.dim);
            p.text(tr!("Nada tocando"), rect(left.x + 78.0, left.y, left.w - 78.0, 64.0), style(13.0, 500, pal.dim, Align::Left));
        }
        // Os botões.
        let (c, y) = (t.cx(), f.y + 10.0);
        let live = song.is_some();
        p.circle(c, y + 22.0, 21.0, if live { pal.accent } else { pal.track });
        let g = if self.on { '\u{E769}' } else { '\u{E768}' };
        p.icon(g, rect(c - 22.0 + if self.on { 0.0 } else { 1.5 }, y, 44.0, 44.0), 16.0, if live { pal.on_accent } else { pal.dim });
        ui.round(rect(c - 22.0, y, 44.0, 44.0), 22.0, Act::Play);
        let mut b = |x: f32, g: char, on: bool, tip, a| ui.icon(p, rect(c + x, y + 5.0, 34.0, 34.0), g, on, tip, a);
        b(-70.0, '\u{E892}', false, tr!("Anterior (Ctrl+←)"), Act::Prev);
        b(36.0, '\u{E893}', false, tr!("Próxima (Ctrl+→)"), Act::Next);
        b(-110.0, '\u{E8B1}', self.mix, tr!("Ordem aleatória"), Act::Mix);
        b(76.0, if self.repeat == 2 { '\u{E8ED}' } else { '\u{E8EE}' }, self.repeat > 0, tr!("Repetir: não, tudo, só esta"), Act::Repeat);
        // O andamento.
        let now = self.seek.map_or(self.position(), |s| s as f64 * self.len);
        let v = if self.len > 0.0 { (now / self.len) as f32 } else { 0.0 };
        p.text(&time(now), rect(t.x, t.y, 44.0, t.h), style(11.5, 500, pal.dim, Align::Left));
        p.text(&if self.len > 0.0 { time(self.len) } else { String::new() }, rect(t.right() - 44.0, t.y, 44.0, t.h), style(11.5, 500, pal.dim, Align::Right));
        ui.slider(p, rect(t.x + 50.0, t.y, t.w - 100.0, t.h), v, Act::Seek);
        // O som.
        let l = self.loud(ui.size);
        let room = l.x - 40.0 > t.right();
        if room {
            let g = if self.mute || self.volume == 0.0 { '\u{E74F}' } else if self.volume < 0.34 { '\u{E993}' } else if self.volume < 0.67 { '\u{E994}' } else { '\u{E995}' };
            ui.icon(p, rect(l.x - 44.0, l.y - 5.0, 34.0, 34.0), g, false, tr!("Sem som (M)"), Act::Mute);
            ui.slider(p, l, if self.mute { 0.0 } else { self.volume }, Act::Volume);
        }
        if win::is_full() {
            return ui.icon(p, rect(f.right() - 48.0, l.y - 5.0, 34.0, 34.0), '\u{E73F}', false, tr!("Sair da tela cheia (Esc)"), Act::Full);
        }
        let on = self.staged();
        ui.icon(p, rect(f.right() - 84.0, l.y - 5.0, 34.0, 34.0), '\u{ED1E}', on && self.wordy, tr!("Letra (L)"), Act::Side(true));
        ui.icon(p, rect(f.right() - 48.0, l.y - 5.0, 34.0, 34.0), '\u{EA37}', on && !self.wordy, tr!("Tocando agora e a fila"), Act::Side(false));
    }
    /// O recado no meio da tela, quando não há o que listar.
    fn word(&self) -> Option<(char, String, String, bool)> {
        let v = self.view();
        let none = || String::new();
        match &self.net {
            Net::Dead(why) => return Some(('\u{E7BA}', tr!("O YouTube Music não abriu").into(), if why.is_empty() { tr!("Veja se a internet está funcionando").into() } else { why.clone() }, true)),
            Net::Opening(t) if v.page.is_none() => {
                let s = if self.web.is_login() { tr!("Entre na janela do Google que abriu") } else { tr!("Abrindo o YouTube Music…") };
                return Some(('\u{E8D6}', s.into(), if t.elapsed().as_secs() > 15 && !self.web.is_login() { tr!("Está demorando mais que o normal").into() } else { none() }, false));
            }
            _ => {}
        }
        if let Some(w) = &v.why {
            return Some(('\u{E7BA}', tr!("Não deu para abrir esta página").into(), w.clone(), true));
        }
        match (&v.what, &v.page) {
            (What::Stage, _) if self.queue.is_empty() => Some(('\u{E8D6}', tr!("Nada tocando").into(), tr!("Escolha uma música para começar").into(), false)),
            (What::Stage, _) => None,
            (What::Search(q, _), None) if q.is_empty() => self.hints.is_empty().then(|| ('\u{E721}', tr!("Procure músicas, artistas e álbuns").into(), tr!("Escreva e aperte Enter").into(), false)),
            (_, None) => Some(('\u{E8D6}', tr!("Carregando…").into(), none(), false)),
            (What::Search(..), Some(p)) if p.parts.is_empty() => Some(('\u{E721}', tr!("Nada encontrado").into(), none(), false)),
            (_, Some(p)) if p.parts.is_empty() && p.head.is_none() => Some(('\u{E8D6}', tr!("Nada por aqui ainda").into(), none(), false)),
            _ => None,
        }
    }
    fn menu_for(&mut self, d: &mut Desk<Self>, i: Item, at: Option<usize>) -> Result<()> {
        let e = |icon, text, act| Row::Item(Entry { icon, text, keys: "", on: true, red: false, act });
        let mut v = vec![];
        if !i.play.is_empty() || at.is_some() {
            v.push(e('\u{E768}', tr!("Tocar"), Act::Now));
        }
        if !i.video.is_empty() {
            if at.is_none() {
                v.push(e('\u{E893}', tr!("Tocar a seguir"), Act::Soon));
                v.push(e('\u{E710}', tr!("Pôr no fim da fila"), Act::Later));
            }
            v.push(e('\u{E93E}', tr!("Começar uma rádio com esta"), Act::Similar));
            if self.signed() {
                let on = self.is_loved(&i);
                v.push(e(if on { '\u{EB52}' } else { '\u{EB51}' }, if on { tr!("Tirar das curtidas") } else { tr!("Curtir") }, Act::Love));
            }
        }
        if !i.album.is_empty() || !i.artist.is_empty() || (!i.open.is_empty() && !v.is_empty()) {
            v.push(Row::Line);
        }
        if !i.open.is_empty() || !i.album.is_empty() {
            v.push(e('\u{E93C}', if i.open.is_empty() { tr!("Abrir o álbum") } else { tr!("Abrir") }, Act::Album));
        }
        if !i.artist.is_empty() {
            v.push(e('\u{E77B}', tr!("Abrir o artista"), Act::Artist));
        }
        if at.is_some() {
            v.push(Row::Line);
            v.push(e('\u{E711}', tr!("Tirar da fila"), Act::Drop));
        }
        if matches!(v.first(), Some(Row::Line)) {
            v.remove(0);
        }
        self.picked = Some((i, at));
        let at = d.mouse.unwrap_or((200.0, 200.0));
        if v.is_empty() { Ok(()) } else { d.menu(at, &v) }
    }
    /// Perto do fim da lista, pede a continuação.
    fn more(&mut self, d: &Desk<Self>) {
        let Some((r, tall)) = self.body(d.size) else { return };
        let near = d.unrolled() + r.h * 2.5 > tall;
        let v = self.views.last_mut().expect("sempre há uma tela");
        if let (true, false, Some(p)) = (near, v.asked, &v.page) {
            if !p.more.is_empty() && !p.parts.is_empty() {
                v.asked = true;
                self.web.send(Do::More(v.id, p.more.clone()));
            }
        }
    }
}
/// Onde a capa ainda não chegou.
fn blank(p: &Painter, r: Rect, radius: f32, a: Color, ink: Color) {
    p.fill_gradient(r, radius, &[(0.0, a.alpha(0.34)), (1.0, a.alpha(0.12))], false);
    p.icon('\u{E8D6}', r, r.w * 0.32, ink.alpha(0.55));
}

impl Program for Music {
    type Act = Act;
    const ABOUT: About = About { class: if cfg!(feature = "teste") { "SmoothMusicTeste" } else { "SmoothMusic" }, name: "Música", folder: "Smooth Music", icon: '\u{E8D6}', size: (1120.0, 740.0), min: (560.0, 440.0) };

    fn new(d: &mut Desk<Self>) -> Result<Self> {
        let (tx, news) = channel();
        let (press, presses) = channel();
        let bell = d.bell();
        let b = bell.clone();
        let keys = Keys::new(d.hwnd, move |p| {
            let _ = press.send(p);
            b();
        })
        .ok();
        let dir = shell::folder(Self::ABOUT.folder).unwrap_or_default().join("pagina");
        let mut s = Music {
            web: Web::new(d.hwnd, tx.clone(), bell.clone(), dir),
            news,
            keys,
            presses,
            pics: Pics::new(bell.clone()),
            seek_words: Box::new(move |v, title, who, len| {
                let (tx, bell) = (tx.clone(), bell.clone());
                std::thread::spawn(move || {
                    let _ = tx.send(Say::Found(v, lyrics::ask(&title, &who, len)));
                    bell();
                });
            }),
            stage: stage(d)?,
            net: Net::Opening(Instant::now()),
            falls: 0,
            views: vec![view(What::Browse(PLACES[0].0.into(), String::new()))],
            ids: 0,
            field: Field::new(""),
            focus: false,
            from: 0.0,
            grip: None,
            gfx: d.gfx.clone(),
            hints: vec![],
            mine: vec![],
            queue: vec![],
            at: None,
            video: String::new(),
            on: false,
            wait: false,
            ad: false,
            film: false,
            clip: d.saved("video") == Some("1"),
            since: None,
            wordy: d.saved("letra") == Some("1"),
            words: Default::default(),
            verse: None,
            highs: Default::default(),
            hand: None,
            led: Instant::now(),
            moved: Instant::now(),
            spot: (0.0, Instant::now()),
            len: 0.0,
            repeat: 0,
            mix: false,
            loved: HashMap::new(),
            volume: d.saved("volume").and_then(|v| v.parse().ok()).unwrap_or(0.8f32).clamp(0.0, 1.0),
            mute: d.saved("mudo") == Some("1"),
            seek: None,
            picked: None,
            told: String::new(),
            fresh: false,
        };
        d.free = 300.0;
        d.timer(TICK, 1000);
        win::dial(s.volume, s.mute);
        s.begin(d, false);
        Ok(s)
    }
    fn keep(&self) -> Vec<(&'static str, String)> {
        vec![("volume", format!("{:.2}", self.volume)), ("mudo", (self.mute as u8).to_string()), ("video", (self.clip as u8).to_string()), ("letra", (self.wordy as u8).to_string())]
    }
    fn closing(&mut self, _d: &mut Desk<Self>) -> bool {
        self.web.close();
        true
    }
    fn placed(&mut self, d: &mut Desk<Self>, fresh: bool) -> Result<()> {
        if fresh {
            self.stage = stage(d)?;
        }
        self.show(d, fresh)
    }

    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        let k = p.scale;
        let m = self.main(ui.size);
        if win::is_full() {
            return self.draw_foot(p, ui, k);
        }
        // A barra: voltar, a busca e as opções.
        let x = ui.bar.right() - 34.0;
        ui.icon(p, rect(x, 11.0, 34.0, 34.0), '\u{E712}', false, tr!("Mais opções"), Act::More);
        let left = if self.side(ui.size).is_some() { m.x } else { ui.bar.x };
        if self.views.len() > 1 {
            ui.icon(p, rect(left, 11.0, 34.0, 34.0), '\u{E72B}', false, tr!("Voltar"), Act::Back);
        } else {
            p.icon('\u{E72B}', rect(left, 11.0, 34.0, 34.0), 14.0, pal.faint);
        }
        let mut fx = left + 40.0;
        if self.side(ui.size).is_none() {
            for (i, g) in [(0, '\u{E80F}'), (1, '\u{EB51}'), (2, '\u{E90B}')] {
                ui.icon(p, rect(fx, 11.0, 34.0, 34.0), g, matches!(&self.view().what, What::Browse(b, _) if b == PLACES[i].0), place(i), Act::Go(i));
                fx += 36.0;
            }
            fx += 4.0;
        }
        let r = rect(fx, 10.0, (x - 12.0 - fx).min(460.0), 36.0);
        if r.w > 90.0 {
            self.from = ui.field(p, r, '\u{E721}', tr!("O que você quer ouvir?"), &self.field, self.focus, Act::Field);
            if !self.field.is_empty() {
                ui.icon(p, rect(r.right() - 32.0, r.y + 3.0, 30.0, 30.0), '\u{E711}', false, tr!("Limpar"), Act::Wipe);
            }
        }
        if let Some(r) = self.side(ui.size) {
            self.draw_side(p, ui, r, k);
        }
        if let Some((g, a, b, again)) = self.word() {
            let y = m.cy() - 70.0;
            p.icon(g, rect(m.x, y, m.w, 52.0), 36.0, pal.faint);
            p.text(&a, rect(m.x + 10.0, y + 60.0, m.w - 20.0, 26.0), style(16.0, 600, pal.text, Align::Center));
            p.text(&b, rect(m.x + 10.0, y + 86.0, m.w - 20.0, 22.0), style(12.5, 450, pal.dim, Align::Center));
            if again {
                ui.button(p, rect(m.cx() - 80.0, y + 120.0, 160.0, 38.0), tr!("Tentar de novo"), Tone::Accent, Act::Again);
            }
        } else if self.view().what == What::Stage {
            let s = self.spots(ui.size);
            ui.choice(p, s.tabs, &[(tr!("A seguir"), Act::Tab(false)), (tr!("Letra"), Act::Tab(true))], self.wordy as usize);
            if let Some(i) = self.now() {
                let film = self.filming();
                let b = rect(s.pick.x, s.pick.y, s.pick.w - if film && m.w < 560.0 { 42.0 } else { 0.0 }, s.pick.h);
                if i.films > 0 {
                    ui.choice(p, b, &[(tr!("Só música"), Act::Clip(false)), (tr!("Vídeo"), Act::Clip(true))], self.clip as usize);
                } else {
                    p.fill(b, 11.0, pal.well.alpha(pal.well.a * 0.6));
                    p.text(tr!("Sem vídeo para esta música"), b, style(12.5, 500, pal.faint, Align::Center));
                }
                if film {
                    ui.icon(p, rect(b.right() + 8.0, b.y, 34.0, 34.0), '\u{E740}', false, tr!("Tela cheia (F11)"), Act::Full);
                }
            }
            if self.wordy && !matches!(self.words.1, Lyric::Got(_)) {
                let l = s.list;
                let t = if matches!(self.words.1, Lyric::Nothing) { tr!("Ninguém escreveu a letra desta música ainda") } else { tr!("Procurando a letra…") };
                p.icon('\u{ED1E}', rect(l.x, l.cy() - 60.0, l.w, 40.0), 28.0, pal.faint);
                p.text(t, rect(l.x + 20.0, l.cy() - 10.0, l.w - 40.0, 44.0), TextStyle { wrap: true, ..style(13.5, 500, pal.dim, Align::Center) });
            }
            if let (Some(c), Some(i), true) = (s.art, self.now(), m.w >= 560.0) {
                let w = c.w.clamp(240.0, 520.0) + 40.0;
                let q = rect(c.cx() - w / 2.0, c.bottom() + 18.0, w, 30.0);
                p.text(&i.title, q, style(20.0, 700, pal.text, Align::Center));
                p.text(&i.sub, rect(q.x, q.y + 31.0, w, 20.0), style(13.5, 450, pal.dim, Align::Center));
            }
        }
        self.draw_foot(p, ui, k);
    }
    fn body(&mut self, size: (f32, f32)) -> Option<(Rect, f32)> {
        if win::is_full() || self.word().is_some() || (self.staged() && self.wordy && !matches!(self.words.1, Lyric::Got(_))) {
            return None;
        }
        let r = if self.staged() { self.spots(size).list } else { self.main(size) };
        let tall = self.lay(r.w, |s| self.gfx.shared.measure(s, 12.5, 550, None).0).1;
        (r.h > 30.0).then_some((r, tall))
    }
    fn draw_body(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        let k = p.scale;
        let cells = self.lay(ui.size.0, |s| p.measure(s, 12.5, 550)).0;
        let v = self.view();
        let none = Page::default();
        let page = v.page.as_ref().unwrap_or(&none);
        for (r, c) in cells {
            if !p.sees(r) {
                continue;
            }
            match c {
                Cell::Head => self.draw_head(p, ui, r, k),
                Cell::Chip(i) => {
                    let c = &page.chips[i];
                    let on = match &v.what {
                        What::Browse(_, q) | What::Search(_, q) => !q.is_empty() && *q == c.params,
                        _ => c.on,
                    };
                    p.fill(r, 16.0, if on { pal.accent } else { pal.track });
                    p.text(&c.name, r, style(12.5, 550, if on { pal.on_accent } else { pal.text }, Align::Center));
                    ui.round(r, 16.0, Act::Chip(i));
                }
                Cell::Title(n) => {
                    let q = &page.parts[n];
                    let s = if q.title == "top" { tr!("Melhor resultado") } else { &q.title };
                    p.text(s, rect(r.x + 2.0, r.y, r.w - 150.0, r.h), style(18.0, 700, pal.text, Align::Left));
                    let cols = ((r.w + GAP) / (158.0 + GAP)).floor().max(2.0) as usize;
                    let folds = self.folds(n) && q.items.first().is_some_and(|i| i.card) && q.items.len() > cols;
                    if !q.open.is_empty() || folds {
                        let s = if q.open.is_empty() && v.open.contains(&n) { tr!("Mostrar menos") } else { tr!("Mostrar tudo") };
                        let w = p.measure(s, 12.5, 600) + 20.0;
                        let b = rect(r.right() - w, r.y + 2.0, w, 30.0);
                        p.text(s, b, style(12.5, 600, pal.dim, Align::Center));
                        ui.hit(b, Act::All(n));
                    }
                }
                Cell::Row(n, i) => self.draw_row(p, ui, r, &page.parts[n].items[i], i, Act::Item(n, i), k),
                Cell::Card(n, i) => self.draw_card(p, ui, r, &page.parts[n].items[i], (n, i), k),
                Cell::Track(i) => self.draw_row(p, ui, r, &self.queue[i], i, Act::Track(i), k),
                Cell::Verse(i) => {
                    let Lyric::Got(l) = &self.words.1 else { continue };
                    let q = rect(r.x + 12.0, r.y, r.w - 24.0, r.h);
                    if !l.timed {
                        p.text(&l.lines[i].1, q, TextStyle { wrap: true, ..style(15.5, 500, pal.text, Align::Left) });
                        continue;
                    }
                    let follows = self.follows(l);
                    let c = if self.verse == Some(i) || !follows { pal.text } else { pal.text.alpha(pal.text.a * 0.38) };
                    if l.lines[i].1.is_empty() {
                        p.text("♪", q, style(18.0, 600, c, Align::Left));
                    } else {
                        p.text(&l.lines[i].1, rect(q.x, r.y + 6.0, q.w, r.h - 8.0), TextStyle { wrap: true, ..style(20.0, 700, c, Align::Left) });
                    }
                    if follows {
                        ui.round(r, 12.0, Act::Verse(i));
                    }
                }
                Cell::Note => p.text(tr!("O vídeo tem outra duração, então a letra não acompanha."), rect(r.x + 12.0, r.y + 4.0, r.w - 24.0, r.h), TextStyle { wrap: true, ..style(12.5, 450, pal.dim, Align::Left) }),
                Cell::From => {
                    if let Lyric::Got(l) = &self.words.1 {
                        let s = if l.from == "LRCLIB" { tr!("Letra do LRCLIB").to_string() } else { l.from.clone() };
                        p.text(&s, rect(r.x + 12.0, r.y, r.w - 24.0, r.h), style(11.5, 450, pal.dim, Align::Left));
                    }
                }
                Cell::Hint(i) => {
                    p.icon('\u{E721}', rect(r.x + 10.0, r.y, 24.0, r.h), 13.0, pal.dim);
                    p.text(&self.hints[i], rect(r.x + 46.0, r.y, r.w - 56.0, r.h), style(14.0, 500, pal.text, Align::Left));
                    ui.hit(r, Act::Hint(i));
                }
            }
        }
    }

    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        if !matches!(a, Act::Field | Act::Wipe) {
            self.focus = false;
        }
        let item = |s: &Self, n: usize, i: usize| s.view().page.as_ref().and_then(|p| p.parts.get(n)?.items.get(i).cloned());
        match a {
            Act::Go(i) => return self.enter(d, What::Browse(PLACES[i].0.into(), String::new())),
            Act::Mine(i) => {
                if let Some(m) = self.mine.get(i).cloned() {
                    return self.open_item(d, &m);
                }
            }
            Act::Back => return self.back(d),
            Act::Field => {}
            Act::Wipe => {
                self.field.wipe();
                self.hints.clear();
                self.focus = true;
            }
            Act::Hint(i) => {
                if let Some(h) = self.hints.get(i).cloned() {
                    return self.search(d, h);
                }
            }
            Act::Chip(i) => {
                let Some(c) = self.view().page.as_ref().and_then(|p| p.chips.get(i).cloned()) else { return Ok(()) };
                let what = match &self.view().what {
                    // Clicar de novo no filtro ligado volta para tudo.
                    What::Search(q, p) => What::Search(q.clone(), if *p == c.params { String::new() } else { c.params }),
                    What::Browse(b, p) => What::Browse(if c.open.is_empty() { b.clone() } else { c.open }, if *p == c.params { String::new() } else { c.params }),
                    What::Stage => return Ok(()),
                };
                return self.enter(d, what);
            }
            Act::Item(n, i) | Act::Start(n, i) => {
                let Some(x) = item(self, n, i) else { return Ok(()) };
                if x.off {
                    d.say(tr!("Esta música não está disponível"));
                } else if x.play.is_empty() || (matches!(a, Act::Item(..)) && !x.open.is_empty()) {
                    return self.open_item(d, &x);
                } else if self.is_now(&x) {
                    self.toggle();
                } else {
                    self.go(d, &x.play);
                }
            }
            Act::All(n) => {
                let Some(p) = self.view().page.as_ref().and_then(|p| p.parts.get(n)) else { return Ok(()) };
                if !p.open.is_empty() {
                    let w = What::Browse(p.open.clone(), p.open_with.clone());
                    return self.enter(d, w);
                }
                let o = &mut self.views.last_mut().expect("sempre há uma tela").open;
                if !o.remove(&n) {
                    o.insert(n);
                }
            }
            Act::PlayAll => {
                if let Some(s) = self.whole() {
                    self.go(d, &s);
                }
            }
            Act::MixAll => {
                if let Some(l) = self.whole().and_then(|s| list_of(&s)) {
                    self.go(d, &format!("{{\"watchPlaylistEndpoint\":{{\"playlistId\":{},\"params\":\"wAEB8gECKAE%3D\"}}}}", quote(&l)));
                }
            }
            Act::Radio => {
                if let Some(s) = self.view().page.as_ref().and_then(|p| Some(p.head.as_ref()?.radio.clone())) {
                    self.go(d, &s);
                }
            }
            Act::Play => self.toggle(),
            Act::Next | Act::Prev if self.at.is_none() => {}
            Act::Next => self.web.send(Do::Next),
            Act::Prev => self.web.send(Do::Back),
            Act::Seek | Act::Volume => {}
            Act::Mute => {
                self.mute ^= true;
                self.send_volume();
            }
            Act::Mix => self.web.send(Do::Mix),
            Act::Repeat => self.web.send(Do::Repeat),
            Act::Like => {
                if let Some(i) = self.now().cloned() {
                    let on = !self.is_loved(&i);
                    self.web.send(Do::Like(i.video, on));
                }
            }
            Act::Stage => {
                if self.view().what == What::Stage {
                    return self.back(d);
                }
                self.enter(d, What::Stage)?;
                self.turn(d);
            }
            Act::Side(w) => {
                if self.staged() && self.wordy == w {
                    return self.back(d);
                }
                self.wordy = w;
                if !self.staged() {
                    return self.act(d, Act::Stage);
                }
                self.turn(d);
            }
            Act::Tab(w) => {
                if self.wordy != w {
                    self.wordy = w;
                    self.turn(d);
                }
            }
            Act::Clip(on) => {
                if self.clip != on {
                    self.clip = on;
                    self.web.send(Do::Film(on));
                    d.timer(REST, 8000);
                    return self.show(d, false);
                }
            }
            Act::Full => return self.go_full(d, !win::is_full()),
            Act::Verse(i) => {
                let Lyric::Got(l) = &self.words.1 else { return Ok(()) };
                let t = l.lines.get(i).map_or(0.0, |l| l.0);
                self.hand = None;
                self.jump(t);
                self.sing(d);
            }
            Act::Track(i) => {
                if Some(i) == self.at { self.toggle() } else { self.web.send(Do::Pick(i)) }
            }
            Act::Singer => {
                if let Some(b) = self.now().map(|i| i.artist.clone()) {
                    return self.enter(d, What::Browse(b, String::new()));
                }
            }
            Act::More => {
                let on = self.signed();
                let e = |icon, text, red, act| Row::Item(Entry { icon, text, keys: "", on: true, red, act });
                let mut r = vec![];
                // Na janela estreita, o que não coube na barra.
                if self.side(d.size).is_none() {
                    r.extend([3, 4].map(|i| e(PLACES[i].1, place(i), false, Act::Go(i))));
                }
                r.extend([e('\u{E72C}', tr!("Atualizar"), false, Act::Again), Row::Line, if on { e('\u{F3B1}', tr!("Sair da conta"), true, Act::Leave) } else { e('\u{E77B}', tr!("Entrar com o Google"), false, Act::Login) }]);
                return d.menu((d.size.0 - 260.0, 50.0), &r);
            }
            Act::Login => {
                self.falls = 0;
                self.begin(d, true);
            }
            Act::Again => {
                self.falls = 0;
                if !matches!(self.net, Net::Ready(_)) {
                    self.begin(d, false);
                } else {
                    let v = self.views.last_mut().expect("sempre há uma tela");
                    v.page = None;
                    self.ask();
                }
            }
            Act::Leave => return d.ask(tr!("Sair da conta do Google?"), tr!("A música para e este computador esquece a entrada. As suas playlists continuam no YouTube Music."), vec![Reply { text: tr!("Sair"), tone: Tone::Accent, act: Some(Act::LeaveNow) }, Reply { text: tr!("Cancelar"), tone: Tone::Plain, act: None }]),
            Act::LeaveNow => {
                self.mine.clear();
                self.queue.clear();
                self.loved.clear();
                (self.at, self.falls) = (None, 0);
                self.video.clear();
                self.views = vec![view(What::Browse(PLACES[0].0.into(), String::new()))];
                let _ = self.web.forget();
                return self.show(d, true);
            }
            Act::Now | Act::Soon | Act::Later | Act::Similar | Act::Love | Act::Album | Act::Artist | Act::Drop => {
                let Some((i, at)) = self.picked.take() else { return Ok(()) };
                match a {
                    Act::Now => match at {
                        Some(at) => self.web.send(Do::Pick(at)),
                        None => self.go(d, &i.play),
                    },
                    // Com nada na fila, a seguir é agora.
                    Act::Soon | Act::Later if self.queue.is_empty() => self.go(d, &i.play),
                    Act::Soon => self.web.send(Do::Add(i.video, true)),
                    Act::Later => self.web.send(Do::Add(i.video, false)),
                    Act::Similar => {
                        let e = format!("{{\"watchEndpoint\":{{\"videoId\":{},\"playlistId\":{}}}}}", quote(&i.video), quote(&format!("RDAMVM{}", i.video)));
                        self.go(d, &e);
                    }
                    Act::Love => {
                        let on = !self.is_loved(&i);
                        self.web.send(Do::Like(i.video, on));
                    }
                    Act::Album if i.open.is_empty() => return self.enter(d, What::Browse(i.album, String::new())),
                    Act::Album => return self.open_item(d, &i),
                    Act::Artist => return self.enter(d, What::Browse(i.artist, String::new())),
                    _ => {
                        if let Some(at) = at {
                            self.web.send(Do::Drop(at));
                        }
                    }
                }
            }
        }
        Ok(())
    }
    fn drag(&mut self, d: &mut Desk<Self>, a: Act, at: (f32, f32), end: bool) -> Result<()> {
        match a {
            Act::Seek if self.len > 0.0 && !self.ad => {
                let t = self.track(d.size);
                let v = ((at.0 - t.x - 50.0) / (t.w - 100.0)).clamp(0.0, 1.0);
                self.seek = (!end).then_some(v);
                if end {
                    self.jump(v as f64 * self.len);
                }
            }
            Act::Volume => {
                let l = self.loud(d.size);
                self.volume = ((at.0 - l.x) / l.w).clamp(0.0, 1.0);
                self.mute = false;
                self.send_volume();
            }
            Act::Field => {
                let i = d.gfx.shared.char_at(&self.field.string(), 13.0, 400, at.0 - self.from);
                let start = self.grip.unwrap_or(i);
                (self.focus, self.grip) = (true, (!end).then_some(start));
                self.field.mark(start, i);
            }
            _ => {}
        }
        d.paint();
        Ok(())
    }
    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        match e {
            Ev::Timer(TICK) => {
                // Escondido ou parado, não há o que redesenhar.
                let bare = win::is_full() && self.moved.elapsed().as_millis() > 2600;
                if win::seen(d.hwnd) && !bare && (self.on || matches!(self.net, Net::Opening(_))) {
                    d.paint();
                }
                // Minimizada, a janela não precisa da imagem; de volta, precisa.
                self.watch(d);
                if self.wordy && self.staged() {
                    self.sing(d);
                }
                Ok(())
            }
            Ev::Timer(CHECK) => {
                self.web.check();
                if let Net::Opening(t) = self.net {
                    if t.elapsed().as_secs() > 45 && !self.web.is_login() {
                        d.stop(CHECK);
                        self.web.close();
                        self.net = Net::Dead(String::new());
                        d.paint();
                    }
                }
                Ok(())
            }
            Ev::Timer(TYPED) => {
                d.stop(TYPED);
                let q = self.field.string().trim().to_string();
                if q.is_empty() {
                    self.hints.clear();
                    d.paint();
                } else if self.view().page.is_none() && self.web.ready() {
                    self.ids += 1;
                    let id = self.ids + MY_LISTS;
                    self.views.last_mut().expect("sempre há uma tela").id = id;
                    self.web.send(Do::Hint(id, q));
                }
                Ok(())
            }
            Ev::Timer(PICS) => {
                d.stop(PICS);
                self.fresh = false;
                self.show(d, false)
            }
            Ev::Timer(TIDY) => {
                // Tudo no lugar: a placa de vídeo devolve o que guardou para desenhar.
                d.stop(TIDY);
                self.gfx.trim();
                Ok(())
            }
            Ev::Timer(LINE) => {
                self.sing(d);
                Ok(())
            }
            Ev::Timer(FILM) => {
                d.stop(FILM);
                self.watch(d);
                Ok(())
            }
            Ev::Timer(IDLE) => {
                if !win::is_full() {
                    d.stop(IDLE);
                    return d.conceal(false);
                }
                let over = d.mouse.is_some_and(|m| self.foot(d.size).contains(m.0, m.1));
                if self.moved.elapsed().as_millis() > 2500 && self.on && !over && !d.busy() {
                    d.conceal(true)?;
                    self.watch(d);
                }
                Ok(())
            }
            Ev::Move(..) => {
                self.moved = Instant::now();
                if win::is_full() && d.hidden {
                    d.conceal(false)?;
                    self.watch(d);
                }
                Ok(())
            }
            Ev::Timer(REST) => {
                d.stop(REST);
                if !self.wait {
                    self.web.rest();
                }
                Ok(())
            }
            Ev::Wake => {
                d.timer(TIDY, 1500);
                while let Ok(s) = self.news.try_recv() {
                    self.heard(d, s)?;
                }
                while let Ok(p) = self.presses.try_recv() {
                    match p {
                        Press::Play(on) => self.web.send(Do::Play(on)),
                        Press::Next => self.web.send(Do::Next),
                        Press::Back => self.web.send(Do::Back),
                        Press::Seek(t) => self.jump(t),
                    }
                }
                // As capas chegam aos punhados: um desenho só para cada punhado.
                if self.pics.take() && !std::mem::replace(&mut self.fresh, true) {
                    d.timer(PICS, 90);
                }
                self.more(d);
                Ok(())
            }
            Ev::Covered => {
                self.watch(d);
                Ok(())
            }
            Ev::Scrolled => {
                if self.led.elapsed().as_millis() > 60 {
                    self.hand = Some(Instant::now());
                }
                self.more(d);
                Ok(())
            }
            Ev::Side(on) => if on { Ok(()) } else { self.back(d) },
            Ev::Down(..) | Ev::Away => {
                if std::mem::take(&mut self.focus) {
                    d.paint();
                }
                Ok(())
            }
            Ev::Double(..) if self.focus => {
                self.field.mark_all();
                d.paint();
                Ok(())
            }
            Ev::Double(x, y) if self.staged() && self.filming() && self.spots(d.size).art.is_some_and(|a| a.contains(x as f32 / d.k, y as f32 / d.k)) => {
                let on = !win::is_full();
                self.go_full(d, on)
            }
            Ev::Menu(x, y) => {
                let at = (x as f32 / d.k, y as f32 / d.k);
                let Some((r, _)) = self.body(d.size).filter(|b| b.0.contains(at.0, at.1)) else {
                    if let (Some(i), true) = (self.now().cloned(), self.foot(d.size).contains(at.0, at.1)) {
                        let n = self.at;
                        return self.menu_for(d, i, n);
                    }
                    return Ok(());
                };
                let q = (at.0 - r.x, at.1 - r.y + d.unrolled());
                let found = self.lay(r.w, |s| self.gfx.shared.measure(s, 12.5, 550, None).0).0.into_iter().find(|c| c.0.contains(q.0, q.1)).map(|c| c.1);
                let page = self.view().page.as_ref();
                let i = match found {
                    Some(Cell::Row(n, i) | Cell::Card(n, i)) => page.and_then(|p| p.parts.get(n)?.items.get(i).cloned()).map(|i| (i, None)),
                    Some(Cell::Track(i)) => self.queue.get(i).cloned().map(|x| (x, Some(i))),
                    _ => None,
                };
                i.map_or(Ok(()), |(i, at)| self.menu_for(d, i, at))
            }
            Ev::Wheel(n, x, y) => {
                if self.foot(d.size).contains(x as f32 / d.k, y as f32 / d.k) {
                    self.volume = (self.volume + n as f32 / 120.0 * 0.05).clamp(0.0, 1.0);
                    self.mute = false;
                    self.send_volume();
                    d.paint();
                }
                Ok(())
            }
            Ev::Dial(v, mute) => {
                (self.volume, self.mute) = (v, mute);
                self.send_volume();
                d.paint();
                Ok(())
            }
            Ev::Char(c) if self.focus && !c.is_control() && !(win::held(VK_CONTROL) && !win::held(VK_MENU)) => {
                self.field.insert(&c.to_string());
                self.typed(d);
                Ok(())
            }
            Ev::Key(c) => {
                let (ctrl, shift, alt) = (win::held(VK_CONTROL), win::held(VK_SHIFT), win::held(VK_MENU));
                let k = VIRTUAL_KEY(c);
                d.paint();
                if self.focus {
                    match k {
                        VK_ESCAPE => self.focus = false,
                        VK_RETURN => {
                            let q = self.field.string();
                            return self.search(d, q);
                        }
                        VK_V if ctrl => {
                            let t: String = ops::text().unwrap_or_default().chars().filter(|c| !c.is_control()).take(120).collect();
                            self.field.insert(&t);
                            self.typed(d);
                        }
                        VK_C if ctrl => {
                            let t = self.field.marked();
                            if !t.is_empty() {
                                let _ = ops::put_text(d.hwnd, &t);
                            }
                        }
                        _ => {
                            if self.field.key(k, ctrl, shift) == Did::Changed {
                                self.typed(d);
                            }
                        }
                    }
                    return Ok(());
                }
                match k {
                    VK_F | VK_L | VK_K if ctrl => {
                        self.focus = true;
                        self.field.mark_all();
                    }
                    VK_LEFT if alt => return self.back(d),
                    VK_SPACE => self.toggle(),
                    VK_LEFT if ctrl => return self.act(d, Act::Prev),
                    VK_RIGHT if ctrl => return self.act(d, Act::Next),
                    VK_LEFT => {
                        let t = self.position() - 5.0;
                        self.jump(t);
                    }
                    VK_RIGHT => {
                        let t = self.position() + 5.0;
                        self.jump(t);
                    }
                    VK_M => return self.act(d, Act::Mute),
                    VK_L => return self.act(d, Act::Side(true)),
                    VK_F11 | VK_F => return self.act(d, Act::Full),
                    VK_ESCAPE if win::is_full() => return self.go_full(d, false),
                    VK_F5 => return self.act(d, Act::Again),
                    VK_ESCAPE | VK_BACK => return self.back(d),
                    VK_DOWN | VK_UP | VK_NEXT | VK_PRIOR | VK_HOME | VK_END => {
                        let h = self.main(d.size).h;
                        let y = d.unrolled();
                        let to = match k {
                            VK_DOWN => y + 110.0,
                            VK_UP => y - 110.0,
                            VK_NEXT => y + h * 0.9,
                            VK_PRIOR => y - h * 0.9,
                            VK_HOME => 0.0,
                            _ => f32::MAX,
                        };
                        return d.scroll_to(to, d.theme.motion.sink());
                    }
                    _ => {}
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }
}

fn main() {
    // Uma cópia só: duas tocariam ao mesmo tempo.
    if win::hand_over(Music::ABOUT.class, None) {
        return;
    }
    shell::run::<Music>();
}
