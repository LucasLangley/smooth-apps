//! Grava os passos de uma tarefa: cada clique vira uma imagem com uma frase, para ensinar alguém a fazer igual.
#![windows_subsystem = "windows"]
mod book;
mod fake;
#[path = "../../snip/src/grab.rs"]
mod grab;
mod out;
#[path = "../../scan/src/paper.rs"]
#[allow(dead_code)]
mod paper;
mod pill;
mod tape;

use book::Step;
use smooth_base::area::Area;
use smooth_base::field::{Did, Field};
use smooth_base::menu::{Item, Row};
use smooth_base::shell::{self, About, Desk, Program, Reply, Tone, Ui, BAR, PAD};
use smooth_base::win::{self, Ev};
use smooth_base::{lock, ops, pick, style, tr};
use smooth_compose::{Align, Bitmap, Painter, TextStyle};
use smooth_shapes::color::{rgb, Color};
use smooth_shapes::{rect, Rect};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use windows::core::Result;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_HIDE};

#[derive(Clone, Copy, PartialEq)]
enum Act {
    Record,
    Save,
    Open,
    Title,
    Text,
    Pick(usize),
    Move(bool),
    Delete,
    Cover,
    Marks,
    Stage,
    More,
    Undo,
    Redo,
    Copy,
    Images,
    Reveal,
    Clear,
    Leave,
}
#[derive(Clone, Copy, PartialEq)]
enum Spot {
    None,
    Title,
    Text,
}
struct Past {
    title: String,
    all: Vec<Step>,
    at: usize,
}
/// O que uma linha de trabalho devolve: onde salvou.
type Made = std::result::Result<PathBuf, String>;
type At = (f32, f32);
struct App {
    title: Field,
    all: Vec<Step>,
    at: usize,
    text: Field,
    area: Area,
    focus: Spot,
    /// Já se guardou como era antes desta sequência de letras.
    typing: bool,
    left: f32,
    held: bool,
    marks: bool,
    /// Tampar: o próximo arrasto na imagem esconde um pedaço dela.
    cover: bool,
    pull: Option<(At, At)>,
    /// Onde a imagem está na tela, e quanto ela foi reduzida.
    place: (Rect, f32),
    /// A imagem grande de agora, e as miniaturas.
    big: Option<(usize, Rc<Bitmap>)>,
    thumbs: HashMap<usize, Rc<Bitmap>>,
    past: Vec<Past>,
    next: Vec<Past>,
    dirty: bool,
    leave: bool,
    busy: bool,
    made: Option<PathBuf>,
    tx: Sender<Made>,
    rx: Receiver<Made>,
}
const LIST: f32 = 330.0;
const TOP: f32 = BAR + 48.0;
const ROW: f32 = 78.0;
const NOTE: f32 = 78.0;
const UNDO: usize = 60;

fn key<T>(a: &Arc<T>) -> usize {
    Arc::as_ptr(a) as *const () as usize
}
impl App {
    fn show(&mut self, i: usize) {
        self.at = i.min(self.all.len().saturating_sub(1));
        self.text = Field::new(self.all.get(self.at).map_or("", |s| &s.text));
        self.area = Area::default();
        self.typing = false;
        self.pull = None;
        if self.focus == Spot::Text {
            self.focus = Spot::None;
        }
    }
    fn pack(&self) -> Past {
        Past { title: self.title.string(), all: self.all.clone(), at: self.at }
    }
    /// Antes de mudar alguma coisa.
    fn before(&mut self) {
        let p = self.pack();
        self.past.push(p);
        if self.past.len() > UNDO {
            self.past.remove(0);
        }
        self.next.clear();
        self.dirty = true;
        self.typing = false;
    }
    fn back(&mut self, redo: bool) {
        let Some(p) = (if redo { &mut self.next } else { &mut self.past }).pop() else { return };
        let now = self.pack();
        (if redo { &mut self.past } else { &mut self.next }).push(now);
        self.title = Field::new(&p.title);
        self.all = p.all;
        self.focus = Spot::None;
        self.dirty = true;
        self.show(p.at);
    }
    /// Deixa o passo escolhido à vista na lista.
    fn reach(&self, d: &mut Desk<Self>) {
        let (y, h, at) = (self.at as f32 * ROW, d.size.1 - TOP - PAD - 8.0, d.unrolled());
        if y < at {
            d.jump(y);
        } else if y + ROW > at + h {
            d.jump(y + ROW - h);
        }
    }
    fn record(&mut self, d: &mut Desk<Self>) {
        if self.busy {
            return;
        }
        // Sai da frente: a janela não aparece nas imagens.
        win::unseen(d.hwnd, true);
        if !cfg!(debug_assertions) {
            let _ = unsafe { ShowWindow(d.hwnd, SW_HIDE) };
        }
        let look = pill::Look { pal: d.theme.pal, motion: d.theme.motion, k: d.k };
        let gfx = d.gfx.clone();
        let fake = if cfg!(debug_assertions) { Some(fake::steps(&d.gfx)) } else { None };
        d.modal(move |h| pill::run(&gfx, look, h, fake), |s: &mut Self, d, r| {
            win::unseen(d.hwnd, false);
            win::show(d.hwnd);
            match r {
                Err(e) => d.say(e),
                Ok(v) if v.is_empty() => d.say(tr!("Nenhum clique foi gravado")),
                Ok(v) => {
                    s.before();
                    let first = s.all.len();
                    s.all.extend(book::told(v));
                    s.focus = Spot::None;
                    s.show(first);
                    s.reach(d);
                    if s.all.len() - first >= pill::MANY {
                        d.say(tr!("Parou sozinho em {} passos", pill::MANY));
                    }
                }
            }
            d.paint();
            Ok(())
        });
    }
    fn open(&mut self, d: &mut Desk<Self>, p: &Path) {
        match std::fs::read(p).ok().and_then(|b| book::read(&b)) {
            Some((title, all)) => {
                if !self.all.is_empty() {
                    self.before();
                }
                self.title = Field::new(&title);
                self.all = all;
                self.dirty = false;
                self.made = Some(p.into());
                self.show(0);
                d.jump(0.0);
            }
            None => d.say(tr!("Este arquivo não é do Smooth Steps")),
        }
    }
    fn name(&self) -> String {
        out::name(&self.title.string())
    }
    /// Trabalha fora da linha da janela e volta com o lugar em que salvou.
    fn work(&mut self, d: &mut Desk<Self>, f: impl FnOnce() -> Made + Send + 'static) {
        self.busy = true;
        let (tx, ring) = (self.tx.clone(), d.bell());
        std::thread::spawn(move || {
            let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
            let _ = tx.send(f());
            ring();
        });
    }
    fn save(&mut self, d: &mut Desk<Self>, to: PathBuf) {
        let (title, all, marks) = (self.title.string().trim().to_string(), self.all.clone(), self.marks);
        let kind = to.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        // As letras das folhas se desenham aqui; juntar as imagens fica para a outra linha.
        let leaves = if kind == "pdf" {
            match out::leaves(&d.gfx, &title, &all) {
                Ok(v) => Some(v),
                Err(e) => return d.say(tr!("Não foi possível salvar: {}", e.message())),
            }
        } else {
            None
        };
        self.work(d, move || {
            let b = match (leaves, kind.as_str()) {
                (Some(v), _) => out::pdf(&title, v, marks)?,
                (_, book::EXT) => book::write(&title, &all),
                _ => out::html(&title, &all, marks)?,
            };
            if lock::swap(&to, &b) { Ok(to) } else { Err(tr!("O Windows não deixou salvar aí").into()) }
        });
    }
    fn stage(&self, size: At) -> Rect {
        let x = LIST + 2.0 * PAD;
        rect(x, TOP, size.0 - x - PAD, size.1 - TOP - PAD)
    }
    /// Da tela para a imagem.
    fn to(&self, at: At) -> At {
        let (r, k) = self.place;
        ((at.0 - r.x) / k, (at.1 - r.y) / k)
    }
    fn typed(&mut self) {
        match self.focus {
            Spot::Text => {
                let s = self.text.string();
                if let Some(x) = self.all.get_mut(self.at) {
                    x.text = s;
                }
                self.area.follow = true;
            }
            _ => self.dirty |= !self.all.is_empty(),
        }
    }
    /// Uma mudança num texto: a primeira letra guarda como estava.
    fn edit(&mut self, f: impl FnOnce(&mut Field)) {
        let was = self.pack();
        let x = if self.focus == Spot::Title { &mut self.title } else { &mut self.text };
        let old = x.string();
        f(x);
        if x.string() == old {
            return;
        }
        if !self.typing {
            self.past.push(was);
            self.next.clear();
            self.typing = true;
        }
        self.dirty = true;
        self.typed();
    }
}
impl Program for App {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothSteps", name: "Gravador de passos", folder: "Smooth Steps", icon: '\u{E7C8}', size: (1120.0, 740.0), min: (860.0, 560.0) };
    fn new(d: &mut Desk<Self>) -> Result<Self> {
        let (tx, rx) = channel();
        let marks = d.saved("sinal") != Some("0");
        let mut a = App { title: Field::default(), all: vec![], at: 0, text: Field::default(), area: Area::default(), focus: Spot::None, typing: false, left: 0.0, held: false, marks, cover: false, pull: None, place: (Rect::default(), 1.0), big: None, thumbs: HashMap::new(), past: vec![], next: vec![], dirty: false, leave: false, busy: false, made: None, tx, rx };
        win::accept(d.hwnd);
        match std::env::args_os().nth(1) {
            Some(s) if s == "--agora" => a.record(d),
            Some(s) => a.open(d, Path::new(&s)),
            None => {}
        }
        Ok(a)
    }
    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (pal, size) = (ui.pal, ui.size);
        let wrap = |s, w, c| TextStyle { wrap: true, ..style(s, w, c, Align::Center) };
        if self.all.is_empty() {
            let r = rect(PAD, BAR, size.0 - 2.0 * PAD, size.1 - BAR - PAD);
            ui.card(p, r);
            let y = r.cy() - 150.0;
            p.icon('\u{E7C8}', rect(r.x, y, r.w, 60.0), 44.0, pal.accent);
            p.text(tr!("Grave os passos de uma tarefa"), rect(r.x, y + 72.0, r.w, 30.0), style(20.0, 650, pal.text, Align::Center));
            let w = 480.0;
            p.text(tr!("Cada clique vira uma imagem com uma frase pronta. Depois é só ajustar e salvar como página da web ou PDF."), rect(r.cx() - w / 2.0, y + 108.0, w, 44.0), wrap(14.0, 450, pal.dim));
            ui.button(p, rect(r.cx() - 184.0, y + 172.0, 220.0, 42.0), tr!("Começar a gravar"), Tone::Accent, Act::Record);
            ui.button(p, rect(r.cx() + 44.0, y + 172.0, 140.0, 42.0), tr!("Abrir"), Tone::Plain, Act::Open);
            p.text(tr!("O que você digita não é guardado: só que algo foi digitado. O que está na tela aparece nas imagens, e dá para tampar depois."), rect(r.cx() - w / 2.0, y + 236.0, w, 40.0), wrap(12.5, 450, pal.faint));
            return;
        }
        // A lista.
        self.left = ui.field(p, rect(PAD, BAR + 3.0, LIST, 36.0), '\u{E8D2}', tr!("Título"), &self.title, self.focus == Spot::Title, Act::Title);
        ui.card(p, rect(PAD, TOP, LIST, size.1 - TOP - PAD));
        // Os botões, da direita para a esquerda.
        let r = self.stage(size);
        let y = BAR + 3.0;
        ui.button(p, rect(r.right() - 112.0, y, 112.0, 36.0), if self.busy { tr!("Salvando…") } else { tr!("Salvar") }, Tone::Accent, Act::Save);
        ui.button(p, rect(r.right() - 238.0, y, 118.0, 36.0), tr!("Gravar mais"), Tone::Plain, Act::Record);
        let mut x = r.x;
        let icons = [
            ('\u{E70E}', false, tr!("Subir (Ctrl + seta)"), Act::Move(true)),
            ('\u{E70D}', false, tr!("Descer (Ctrl + seta)"), Act::Move(false)),
            ('\u{E81D}', self.marks, tr!("Marcar onde foi o clique"), Act::Marks),
            ('\u{ED1A}', self.cover, tr!("Tampar um pedaço da imagem"), Act::Cover),
            ('\u{E74D}', false, tr!("Apagar este passo (Delete)"), Act::Delete),
            ('\u{E712}', false, tr!("Mais"), Act::More),
        ];
        for (g, on, tip, a) in icons {
            ui.icon(p, rect(x, y, 36.0, 36.0), g, on, tip, a);
            x += 40.0;
        }
        // A imagem.
        ui.card(p, r);
        let Some(s) = self.all.get(self.at) else { return };
        let room = rect(r.x + 14.0, r.y + 14.0, r.w - 28.0, r.h - NOTE - 42.0);
        let id = key(&s.png);
        if self.big.as_ref().is_none_or(|b| b.0 != id) {
            self.big = s.image().map(|i| (id, i.bitmap()));
        }
        let k = (room.w / s.size.0 as f32).min(room.h / s.size.1 as f32).min(1.0);
        let (w, h) = (s.size.0 as f32 * k, s.size.1 as f32 * k);
        let at = rect(room.cx() - w / 2.0, room.cy() - h / 2.0, w, h);
        self.place = (at, k);
        match &self.big {
            Some((_, b)) => p.image_fit(b, at, 1.0),
            None => p.text(tr!("Esta imagem não abre"), room, style(13.0, 450, pal.faint, Align::Center)),
        }
        p.stroke(at.inset(-1.0, -1.0), 2.0, 1.0, pal.line);
        if let (Some((cx, cy)), true) = (s.at, self.marks) {
            let (cx, cy, q) = (at.x + cx as f32 * k, at.y + cy as f32 * k, (out::radius(s.size.0) * k).max(9.0));
            p.clip(at);
            let ring = |q: f32, w: f32, c| p.oval(rect(cx - q, cy - q, q * 2.0, q * 2.0), w, c);
            ring(q, 0.0, rgb(pill::RED).alpha(0.14));
            ring(q + 1.5, 2.0, Color::WHITE.alpha(0.85));
            ring(q - 1.0, 3.0, rgb(pill::RED));
            p.unclip();
        }
        if self.cover {
            ui.drag(at, Act::Stage);
            if let Some((a, b)) = self.pull {
                let c = rect(a.0.min(b.0), a.1.min(b.1), (a.0 - b.0).abs(), (a.1 - b.1).abs());
                p.clip(at);
                p.fill(c, 2.0, pal.accent.alpha(0.3));
                p.stroke(c, 2.0, 1.5, pal.accent);
                p.unclip();
            } else {
                let t = rect(at.cx() - 190.0, at.bottom() - 44.0, 380.0, 32.0);
                p.fill(t, 10.0, pal.solid.alpha(0.94));
                p.text(tr!("Arraste por cima do que quer esconder"), t, style(12.5, 600, pal.text, Align::Center));
            }
        }
        // A frase.
        let n = rect(r.x + 14.0, r.bottom() - NOTE - 14.0, r.w - 28.0, NOTE);
        let on = self.focus == Spot::Text;
        p.fill(n, 11.0, pal.well);
        p.stroke(n, 11.0, if on { 1.4 } else { 1.0 }, if on { pal.accent.alpha(0.85) } else { pal.line });
        ui.text(n, Act::Text);
        if self.text.is_empty() {
            p.text(tr!("O que fazer neste passo"), rect(n.x + 12.0, n.y + 9.0, n.w - 24.0, 20.0), style(13.0, 400, pal.faint, Align::Left));
        }
        let c = self.area.draw(p, &pal, n.inset(12.0, 9.0), &self.text, on);
        if on {
            ui.caret = c;
        }
    }
    fn body(&mut self, size: At) -> Option<(Rect, f32)> {
        (!self.all.is_empty()).then(|| (rect(PAD + 1.0, TOP + 4.0, LIST - 2.0, size.1 - TOP - PAD - 8.0), self.all.len() as f32 * ROW))
    }
    fn draw_body(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (pal, w) = (ui.pal, ui.size.0);
        for (i, s) in self.all.iter().enumerate() {
            let r = rect(5.0, i as f32 * ROW + 2.0, w - 16.0, ROW - 4.0);
            if !p.sees(r) {
                continue;
            }
            if i == self.at {
                p.fill(r, 11.0, pal.accent.alpha(0.2));
            }
            p.text(&(i + 1).to_string(), rect(r.x + 2.0, r.y, 30.0, r.h), style(13.0, 650, if i == self.at { pal.accent } else { pal.dim }, Align::Center));
            let b = self.thumbs.entry(key(&s.thumb)).or_insert_with(|| s.thumb.bitmap());
            let t = rect(r.x + 34.0, r.y + 9.0, 88.0, 56.0);
            p.image_fit(b, t, 1.0);
            let tw = r.w - 142.0;
            let text = if s.text.trim().is_empty() { tr!("Sem descrição") } else { &s.text };
            let h = p.height(text, 12.5, 500, tw).min(54.0);
            p.clip(rect(r.x + 132.0, r.y + 8.0, tw, r.h - 14.0));
            p.text(text, rect(r.x + 132.0, r.cy() - h / 2.0, tw, 54.0), TextStyle { wrap: true, ..style(12.5, 500, if s.text.trim().is_empty() { pal.faint } else { pal.text }, Align::Left) });
            p.unclip();
            ui.round(r, 11.0, Act::Pick(i));
        }
    }
    fn drag(&mut self, d: &mut Desk<Self>, a: Act, at: At, end: bool) -> Result<()> {
        match a {
            Act::Title | Act::Text => {
                let to = if a == Act::Title { Spot::Title } else { Spot::Text };
                if self.focus != to {
                    (self.focus, self.typing) = (to, false);
                }
                let (f, i) = if a == Act::Title { let i = d.gfx.shared.char_at(&self.title.string(), 13.0, 400, at.0 - self.left); (&mut self.title, i) } else { let i = self.area.at(at, &self.text); (&mut self.text, i) };
                if self.held { f.caret = i } else { f.mark(i, i) }
                self.held = !end;
            }
            Act::Stage => {
                let from = self.pull.map_or(at, |p| p.0);
                self.pull = Some((from, at));
                if end {
                    self.pull = None;
                    let (a, b) = (self.to(from), self.to(at));
                    let (x, y) = (a.0.min(b.0).floor() as i32, a.1.min(b.1).floor() as i32);
                    let (w, h) = ((a.0.max(b.0)).ceil() as i32 - x, (a.1.max(b.1)).ceil() as i32 - y);
                    // Um clique sem arrastar não quer dizer nada.
                    if w > 3 && h > 3 {
                        if let Some(s) = self.all.get(self.at).and_then(|s| s.cover((x, y, w, h))) {
                            self.before();
                            self.all[self.at] = s;
                            self.cover = false;
                        }
                    }
                }
            }
            _ => {}
        }
        d.paint();
        Ok(())
    }
    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        match a {
            Act::Record => self.record(d),
            Act::Save if self.busy || self.all.is_empty() => {}
            Act::Save => {
                let name = self.name();
                d.modal(move |h| pick::save(h, &[(tr!("Página da web"), "*.html"), ("PDF", "*.pdf"), (tr!("Passos para mudar depois"), "*.passos")], "html", &name), |s: &mut Self, d, p| {
                    if let Some(p) = p {
                        s.save(d, p);
                        d.paint();
                    }
                    Ok(())
                });
            }
            Act::Images if self.busy || self.all.is_empty() => {}
            Act::Images => d.modal(pick::dir, |s: &mut Self, d, p| {
                if let Some(p) = p {
                    let (name, all, marks) = (s.name(), s.all.clone(), s.marks);
                    s.work(d, move || out::images(&p, &name, &all, marks));
                    d.paint();
                }
                Ok(())
            }),
            Act::Open => d.modal(|h| pick::open(h, &[("Smooth Steps", "*.passos")]), |s: &mut Self, d, v| {
                if let Some(p) = v.first() {
                    s.open(d, p);
                    d.paint();
                }
                Ok(())
            }),
            Act::Title | Act::Text | Act::Stage => {}
            Act::Pick(i) => {
                self.show(i);
                self.focus = Spot::None;
            }
            Act::Move(up) => {
                let to = if up { self.at.checked_sub(1) } else { Some(self.at + 1).filter(|i| *i < self.all.len()) };
                if let Some(to) = to {
                    self.before();
                    self.all.swap(self.at, to);
                    self.show(to);
                    self.reach(d);
                }
            }
            Act::Delete if self.at < self.all.len() => {
                self.before();
                self.all.remove(self.at);
                self.show(self.at);
                d.say(tr!("Passo apagado. Ctrl + Z traz de volta."));
            }
            Act::Delete => {}
            Act::Cover => (self.cover, self.pull) = (!self.cover, None),
            Act::Marks => {
                self.marks = !self.marks;
                d.store();
            }
            Act::Undo => self.back(false),
            Act::Redo => self.back(true),
            Act::Copy => {
                if let Some(mut i) = self.all.get(self.at).and_then(Step::image) {
                    if let (Some(at), true) = (self.all[self.at].at, self.marks) {
                        out::mark(&mut i, at);
                    }
                    d.say(if i.copy(d.hwnd).is_ok() { tr!("Imagem copiada") } else { tr!("Não deu para copiar") });
                }
            }
            Act::Reveal => {
                if let (Some(p), false) = (&self.made, cfg!(debug_assertions)) {
                    ops::reveal(p);
                }
            }
            Act::Clear => {
                self.before();
                self.all.clear();
                self.title = Field::default();
                self.show(0);
                (self.dirty, self.focus) = (false, Spot::None);
            }
            Act::Leave => {
                self.leave = true;
                d.quit();
            }
            Act::More => {
                let i = |icon, text, keys, on, act| Row::Item(Item { icon, text, keys, on, red: false, act });
                let v = [
                    i('\u{E7A7}', tr!("Desfazer"), "Ctrl+Z", !self.past.is_empty(), Act::Undo),
                    i('\u{E7A6}', tr!("Refazer"), "Ctrl+Y", !self.next.is_empty(), Act::Redo),
                    Row::Line,
                    i('\u{E8C8}', tr!("Copiar esta imagem"), "Ctrl+C", true, Act::Copy),
                    i('\u{E8B9}', tr!("Salvar as imagens numa pasta"), "", !self.busy, Act::Images),
                    i('\u{E838}', tr!("Mostrar o que foi salvo"), "", self.made.is_some(), Act::Reveal),
                    Row::Line,
                    i('\u{E8E5}', tr!("Abrir"), "Ctrl+O", true, Act::Open),
                    Row::Item(Item { icon: '\u{E74D}', text: tr!("Apagar tudo e começar de novo"), keys: "", on: true, red: true, act: Act::Clear }),
                ];
                return d.menu((self.stage(d.size).x + 200.0, BAR + 42.0), &v);
            }
        }
        d.paint();
        Ok(())
    }
    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        let (ctrl, shift) = (win::held(VK_CONTROL), win::held(VK_SHIFT));
        match e {
            Ev::Wake => {
                for r in self.rx.try_iter().collect::<Vec<_>>() {
                    self.busy = false;
                    match r {
                        Ok(p) => {
                            d.say(tr!("Salvo em {}", p.file_name().unwrap_or_default().to_string_lossy()));
                            (self.made, self.dirty) = (Some(p), false);
                        }
                        Err(e) => d.say(e),
                    }
                }
            }
            Ev::Drop => {
                if let Some(p) = win::dropped().first() {
                    self.open(d, p);
                }
            }
            Ev::Menu(x, y) if !self.all.is_empty() => {
                let (x, y) = (x as f32 / d.k, y as f32 / d.k);
                let i = (y - TOP - 4.0 + d.unrolled()) / ROW;
                if x > PAD + LIST || y < TOP || i < 0.0 || i as usize >= self.all.len() {
                    return Ok(());
                }
                self.show(i as usize);
                d.paint();
                let i = |icon, text, keys, on, red, act| Row::Item(Item { icon, text, keys, on, red, act });
                return d.menu((x, y), &[i('\u{E70E}', tr!("Subir"), "Ctrl+↑", self.at > 0, false, Act::Move(true)), i('\u{E70D}', tr!("Descer"), "Ctrl+↓", self.at + 1 < self.all.len(), false, Act::Move(false)), i('\u{E8C8}', tr!("Copiar esta imagem"), "Ctrl+C", true, false, Act::Copy), Row::Line, i('\u{E74D}', tr!("Apagar"), "Delete", true, true, Act::Delete)]);
            }
            Ev::Wheel(n, _, _) if self.focus == Spot::Text => {
                self.area.wheel(n);
            }
            Ev::Double(..) if self.focus == Spot::Title => self.title.mark_all(),
            Ev::Char(c) if self.focus != Spot::None && !(ctrl && !win::held(VK_MENU)) && !c.is_control() => self.edit(|f| f.insert(&c.to_string())),
            Ev::Key(k) => {
                let k = VIRTUAL_KEY(k);
                let words = self.focus != Spot::None;
                match k {
                    VK_S if ctrl => return self.act(d, Act::Save),
                    VK_O if ctrl => return self.act(d, Act::Open),
                    VK_Z if ctrl && shift => self.back(true),
                    VK_Z if ctrl => self.back(false),
                    VK_Y if ctrl => self.back(true),
                    VK_UP | VK_DOWN if ctrl && !self.all.is_empty() => return self.act(d, Act::Move(k == VK_UP)),
                    VK_ESCAPE if self.cover => (self.cover, self.pull) = (false, None),
                    VK_ESCAPE if words => (self.focus, self.typing) = (Spot::None, false),
                    VK_TAB if !self.all.is_empty() => {
                        self.focus = match (self.focus, shift) {
                            (Spot::None, false) | (Spot::Title, true) => Spot::Text,
                            (Spot::Text, false) | (Spot::None, true) => Spot::Title,
                            _ => Spot::None,
                        };
                        self.typing = false;
                        match self.focus {
                            Spot::Title => self.title.mark_all(),
                            Spot::Text => self.text.mark_all(),
                            Spot::None => {}
                        }
                    }
                    VK_RETURN if self.focus == Spot::Text && shift => self.edit(|f| f.insert("\n")),
                    // Enter confirma e vai para o próximo: dá para legendar tudo sem tirar a mão do teclado.
                    VK_RETURN if self.focus == Spot::Text && self.at + 1 < self.all.len() => {
                        self.show(self.at + 1);
                        self.focus = Spot::Text;
                        self.text.mark_all();
                        self.reach(d);
                    }
                    VK_RETURN if words => (self.focus, self.typing) = (Spot::None, false),
                    VK_RETURN if !self.all.is_empty() => {
                        self.focus = Spot::Text;
                        self.text.mark_all();
                    }
                    VK_UP | VK_DOWN | VK_HOME | VK_END if self.focus == Spot::Text => self.area.step(&mut self.text, k, shift),
                    VK_UP | VK_DOWN | VK_HOME | VK_END | VK_PRIOR | VK_NEXT if !words && !self.all.is_empty() => {
                        let last = self.all.len() - 1;
                        let to = match k { VK_UP => self.at.saturating_sub(1), VK_DOWN => self.at + 1, VK_PRIOR => self.at.saturating_sub(6), VK_NEXT => self.at + 6, VK_HOME => 0, _ => last };
                        self.show(to.min(last));
                        self.reach(d);
                    }
                    VK_DELETE if !words => return self.act(d, Act::Delete),
                    VK_C if ctrl && !words => return self.act(d, Act::Copy),
                    VK_C | VK_X if ctrl => {
                        let s = if self.focus == Spot::Title { self.title.marked() } else { self.text.marked() };
                        if !s.is_empty() && ops::put_text(d.hwnd, &s).is_ok() && k == VK_X {
                            self.edit(|f| f.insert(""));
                        }
                    }
                    VK_V if ctrl && words => {
                        let one = self.focus == Spot::Title;
                        let s: String = ops::text().unwrap_or_default().replace("\r\n", "\n").chars().map(|c| if one && c == '\n' { ' ' } else { c }).filter(|c| !c.is_control() || *c == '\n').take(4000).collect();
                        self.edit(|f| f.insert(&s));
                    }
                    k if words => {
                        let mut did = Did::Nothing;
                        self.edit(|f| did = f.key(k, ctrl, shift));
                        if did == Did::Nothing {
                            return Ok(());
                        }
                        self.area.follow = true;
                    }
                    _ => return Ok(()),
                }
            }
            _ => return Ok(()),
        }
        d.paint();
        Ok(())
    }
    fn closing(&mut self, d: &mut Desk<Self>) -> bool {
        if self.leave || !self.dirty || self.all.is_empty() || win::leaving() {
            return true;
        }
        let _ = d.ask(tr!("Fechar sem salvar?"), tr!("Os passos gravados se perdem."), vec![Reply { text: tr!("Voltar"), tone: Tone::Accent, act: None }, Reply { text: tr!("Fechar"), tone: Tone::Red, act: Some(Act::Leave) }]);
        false
    }
    fn keep(&self) -> Vec<(&'static str, String)> {
        vec![("sinal", (self.marks as u8).to_string())]
    }
}
fn main() {
    shell::run::<App>();
}
