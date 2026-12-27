//! O volume de cada programa, da saída e do microfone.
#![windows_subsystem = "windows"]
#[path = "../../info/src/apps.rs"]
#[allow(dead_code)]
mod apps;
mod sound;

use smooth_base::menu::{Item, Row};
use smooth_base::shell::{self, About, Desk, Program, Ui, BAR, MINE, PAD};
use smooth_base::win::{self, Ev};
use smooth_base::{style, tr};
use smooth_compose::{Align, Bitmap, Painter};
use smooth_shapes::{rect, Rect};
use sound::{Order, Shared, Side, State, Who, SYSTEM};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::Sender;
use std::sync::Arc;
use windows::core::{w, Result};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{IsIconic, SW_SHOWNORMAL};

/// As linhas com volume: 0 é a saída, 1 o microfone, e depois os programas.
#[derive(Clone, Copy, PartialEq)]
enum Act {
    Slide(usize),
    Mute(usize),
    Use(bool, usize),
    Full(usize),
    Alone(usize),
    AllOn,
    Settings,
}
struct App {
    s: State,
    shared: Arc<Shared>,
    tx: Sender<Order>,
    icons: HashMap<String, Rc<Bitmap>>,
    /// Arrastando: vale o que a mão diz, e não o que o Windows ainda vai responder.
    held: Option<(usize, f32)>,
    at: usize,
    keys: bool,
    /// Onde ficou cada linha, para o botão direito.
    rows: Vec<(usize, Rect)>,
}
const LOOK: usize = MINE;
const ROW: f32 = 58.0;
const DEV: f32 = 36.0;
const HEAD: f32 = 34.0;

impl App {
    fn who(&self, i: usize) -> Who {
        match i {
            0 => Who::Out,
            1 => Who::Mic,
            _ => Who::App(self.s.apps.get(i - 2).map(|a| a.key.clone()).unwrap_or_default()),
        }
    }
    fn now(&self, i: usize) -> (f32, bool, f32) {
        let side = |s: &Side| (s.level, s.mute, s.peak);
        match i {
            0 => side(&self.s.out),
            1 => side(&self.s.mic),
            _ => self.s.apps.get(i - 2).map_or((0.0, false, 0.0), |a| (a.level, a.mute, a.peak)),
        }
    }
    fn send(&mut self, o: Order) {
        sound::apply(&mut self.s, &o);
        let _ = self.tx.send(o);
    }
    fn level(&mut self, i: usize, v: f32) {
        let (v, w) = (v.clamp(0.0, 1.0), self.who(i));
        self.send(Order::Level(w.clone(), v));
        // Mexer no volume de quem está mudo é querer ouvir.
        if self.now(i).1 && v > 0.0 {
            self.send(Order::Mute(w, false));
        }
    }
    /// A ordem em que as linhas aparecem.
    fn order(&self) -> Vec<usize> {
        let mut v = vec![];
        if !self.s.out.all.is_empty() {
            v.push(0);
        }
        v.extend((0..self.s.apps.len()).map(|i| i + 2));
        if !self.s.mic.all.is_empty() {
            v.push(1);
        }
        v
    }
    fn side(s: &Side) -> f32 {
        ROW + 12.0 + if s.all.len() > 1 { s.all.len() as f32 * DEV + 6.0 } else { 0.0 }
    }
    fn tall(&self) -> f32 {
        let (o, m) = (&self.s.out, &self.s.mic);
        let end = |s: &Side| HEAD + if s.all.is_empty() { 60.0 } else { Self::side(s) } + 10.0;
        end(o) + HEAD + (self.s.apps.len().max(1) as f32 * ROW + 12.0) + 10.0 + end(m) + 52.0
    }
    fn row(&mut self, p: &mut Painter, ui: &mut Ui<Act>, i: usize, r: Rect) {
        let pal = ui.pal;
        let (mut level, mute, peak) = self.now(i);
        if let Some((h, v)) = self.held {
            if h == i {
                level = v;
            }
        }
        self.rows.push((i, r));
        if self.keys && self.at == i {
            p.fill(r.inset(4.0, 2.0), 12.0, pal.accent.alpha(0.16));
        }
        let ic = rect(r.x + 14.0, r.cy() - 15.0, 30.0, 30.0);
        let glyph = match i {
            0 => '\u{E767}',
            1 => '\u{E720}',
            _ => '\u{ECAA}',
        };
        let app = i.checked_sub(2).and_then(|n| self.s.apps.get(n));
        match app.and_then(|a| self.icons.get(&a.key)) {
            Some(b) => p.image_fit(b, ic, if mute { 0.45 } else { 1.0 }),
            None => {
                p.fill(ic, 9.0, pal.accent.alpha(0.16));
                p.icon(if app.is_some_and(|a| a.key == SYSTEM) { '\u{E770}' } else { glyph }, ic, 15.0, pal.accent);
            }
        }
        let name = match i {
            0 | 1 => {
                let s = if i == 0 { &self.s.out } else { &self.s.mic };
                s.all.get(s.at).map_or("", |d| d.1.as_str())
            }
            _ => app.map_or("", |a| a.name.as_str()),
        };
        let x = r.x + 58.0;
        let right = r.right() - 52.0;
        p.text(name, rect(x, r.y + 7.0, right - x - 56.0, 20.0), style(13.0, 600, if mute { pal.dim } else { pal.text }, Align::Left));
        let say = if mute { tr!("Mudo").to_string() } else { format!("{}%", (level * 100.0).round()) };
        p.text(&say, rect(right - 56.0, r.y + 7.0, 56.0, 20.0), style(12.5, 550, pal.dim, Align::Right));
        let bar = rect(x, r.y + 28.0, right - x, 20.0);
        ui.slider(p, bar, level, Act::Slide(i));
        // O som de agora corre por baixo do volume, até onde o volume deixa.
        if !mute && peak > 0.0 {
            p.fill(rect(bar.x, bar.cy() + 6.0, bar.w * (peak.powf(0.6) * level).min(1.0), 2.5), 1.2, pal.accent.alpha(0.55));
        }
        ui.icon(p, rect(r.right() - 42.0, r.cy() - 16.0, 32.0, 32.0), if mute { if i == 1 { '\u{F781}' } else { '\u{E74F}' } } else if i == 1 { '\u{E720}' } else { '\u{E767}' }, mute, if mute { tr!("Ligar o som") } else { tr!("Deixar mudo") }, Act::Mute(i));
    }
    fn end(&mut self, p: &mut Painter, ui: &mut Ui<Act>, mic: bool, y: f32, w: f32) -> f32 {
        let pal = ui.pal;
        let s = if mic { self.s.mic.clone() } else { self.s.out.clone() };
        p.text(if mic { tr!("Microfone") } else { tr!("Saída") }, rect(6.0, y, w, HEAD - 6.0), style(12.0, 600, pal.dim, Align::Left));
        let y = y + HEAD;
        if s.all.is_empty() {
            let r = rect(0.0, y, w, 60.0);
            ui.card(p, r);
            p.text(if mic { tr!("Nenhum microfone ligado.") } else { tr!("Nenhuma caixa ou fone ligado.") }, r, style(13.0, 450, pal.dim, Align::Center));
            return y + 70.0;
        }
        let r = rect(0.0, y, w, Self::side(&s));
        ui.card(p, r);
        self.row(p, ui, mic as usize, rect(0.0, y + 6.0, w, ROW));
        if s.all.len() > 1 {
            p.fill(rect(14.0, y + ROW + 8.0, w - 28.0, 1.0), 0.0, pal.line);
            for (i, d) in s.all.iter().enumerate() {
                let r = rect(6.0, y + ROW + 12.0 + i as f32 * DEV, w - 12.0, DEV - 2.0);
                let on = i == s.at;
                if on {
                    p.icon('\u{E73E}', rect(r.x + 10.0, r.y, 26.0, r.h), 13.0, pal.accent);
                }
                p.text(&d.1, rect(r.x + 52.0, r.y, r.w - 64.0, r.h), style(12.5, if on { 600 } else { 450 }, if on { pal.text } else { pal.dim }, Align::Left));
                ui.hit(r, Act::Use(mic, i));
            }
        }
        r.bottom() + 10.0
    }
}
impl Program for App {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothMixer", name: "Volume", folder: if cfg!(debug_assertions) { "Smooth Mixer Teste" } else { "Smooth Mixer" }, icon: '\u{E767}', size: (460.0, 700.0), min: (360.0, 360.0) };
    fn new(d: &mut Desk<Self>) -> Result<Self> {
        d.timer(LOOK, 500);
        let (shared, tx) = sound::start(d.bell());
        let s = shared.state.lock().unwrap().clone();
        Ok(App { s, shared, tx, icons: HashMap::new(), held: None, at: 0, keys: false, rows: vec![] })
    }
    fn draw(&mut self, _: &mut Painter, _: &mut Ui<Act>) {}
    fn body(&mut self, (w, h): (f32, f32)) -> Option<(Rect, f32)> {
        Some((rect(PAD + 4.0, BAR, w - 2.0 * PAD - 8.0, h - BAR - 8.0), self.tall()))
    }
    fn draw_body(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        self.rows.clear();
        let (pal, w) = (ui.pal, ui.size.0 - 10.0);
        let mut y = self.end(p, ui, false, 0.0, w);
        p.text(tr!("Programas"), rect(6.0, y, w, HEAD - 6.0), style(12.0, 600, pal.dim, Align::Left));
        y += HEAD;
        let n = self.s.apps.len();
        let r = rect(0.0, y, w, n.max(1) as f32 * ROW + 12.0);
        ui.card(p, r);
        if n == 0 {
            p.text(tr!("Quando um programa tocar algo, ele aparece aqui."), r, style(13.0, 450, pal.dim, Align::Center));
        }
        for i in 0..n {
            self.row(p, ui, i + 2, rect(0.0, y + 6.0 + i as f32 * ROW, w, ROW));
        }
        y = self.end(p, ui, true, r.bottom() + 10.0, w);
        let r = rect(0.0, y + 2.0, w, 38.0);
        ui.button(p, r, tr!("Escolher por onde cada programa toca"), shell::Tone::Plain, Act::Settings);
    }
    fn drag(&mut self, d: &mut Desk<Self>, a: Act, at: (f32, f32), end: bool) -> Result<()> {
        if let Act::Slide(i) = a {
            let w = d.size.0 - 2.0 * PAD - 18.0;
            let v = ((at.0 - (PAD + 4.0) - 58.0) / (w - 58.0 - 52.0)).clamp(0.0, 1.0);
            self.keys = false;
            self.level(i, v);
            self.held = (!end).then_some((i, v));
            d.paint();
        }
        Ok(())
    }
    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        match a {
            Act::Slide(_) => {}
            Act::Mute(i) => {
                let (w, m) = (self.who(i), self.now(i).1);
                self.send(Order::Mute(w, !m));
            }
            Act::Use(mic, i) => {
                let s = if mic { &self.s.mic } else { &self.s.out };
                if let Some((id, name)) = s.all.get(i).cloned() {
                    self.send(Order::Use(mic, id));
                    d.say(if mic { tr!("Agora ouve por: {}", name) } else { tr!("Agora sai por: {}", name) });
                }
            }
            Act::Full(i) => self.level(i, 1.0),
            Act::Alone(i) => {
                for n in 2..self.s.apps.len() + 2 {
                    let w = self.who(n);
                    self.send(Order::Mute(w, n != i));
                }
            }
            Act::AllOn => {
                for n in 2..self.s.apps.len() + 2 {
                    let w = self.who(n);
                    self.send(Order::Mute(w, false));
                }
            }
            Act::Settings if cfg!(debug_assertions) => d.say(tr!("Abre a tela do Windows")),
            Act::Settings => unsafe {
                ShellExecuteW(None, w!("open"), w!("ms-settings:apps-volume"), None, None, SW_SHOWNORMAL);
            },
        }
        d.paint();
        Ok(())
    }
    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        match e {
            Ev::Wake => {
                self.s = self.shared.state.lock().unwrap().clone();
                for (k, i) in self.shared.icons.lock().unwrap().iter() {
                    self.icons.entry(k.clone()).or_insert_with(|| i.bitmap());
                }
                if self.at > 1 && self.at - 2 >= self.s.apps.len() {
                    self.at = 0;
                }
            }
            // Escondida, a janela não precisa medir nada.
            Ev::Timer(LOOK) => {
                self.shared.watched.store(!unsafe { IsIconic(d.hwnd) }.as_bool(), Ordering::Relaxed);
                return Ok(());
            }
            Ev::Menu(x, y) => {
                let (x, y) = (x as f32 / d.k, y as f32 / d.k);
                let at = (x - PAD - 4.0, y - BAR + d.unrolled());
                let Some(&(i, _)) = self.rows.iter().find(|r| r.1.contains(at.0, at.1)) else { return Ok(()) };
                let (_, mute, _) = self.now(i);
                let item = |icon, text, on, act| Row::Item(Item { icon, text, keys: "", on, red: false, act });
                let mut v = vec![item(if mute { '\u{E767}' } else { '\u{E74F}' }, if mute { tr!("Ligar o som") } else { tr!("Deixar mudo") }, true, Act::Mute(i)), item('\u{E995}', tr!("Volume inteiro"), true, Act::Full(i))];
                if i > 1 {
                    v.extend([Row::Line, item('\u{E7F6}', tr!("Ouvir só este"), self.s.apps.len() > 1, Act::Alone(i)), item('\u{E8B3}', tr!("Ligar o som de todos"), self.s.apps.iter().any(|a| a.mute), Act::AllOn)]);
                }
                return d.menu((x, y), &v);
            }
            Ev::Key(k) => {
                let (all, k) = (self.order(), VIRTUAL_KEY(k));
                let n = all.iter().position(|i| *i == self.at).unwrap_or(0);
                let step = if win::held(VK_SHIFT) { 0.1 } else { 0.02 };
                match k {
                    VK_ESCAPE => d.quit(),
                    VK_DOWN | VK_UP if !all.is_empty() => {
                        if self.keys {
                            self.at = all[if k == VK_DOWN { (n + 1).min(all.len() - 1) } else { n.saturating_sub(1) }];
                        }
                        self.keys = true;
                        if let Some((_, r)) = self.rows.iter().find(|r| r.0 == self.at) {
                            let (top, seen) = (d.unrolled(), d.size.1 - BAR - 8.0);
                            if r.y < top || r.bottom() > top + seen {
                                d.scroll_to(r.cy() - seen / 2.0, None)?;
                            }
                        }
                    }
                    VK_LEFT | VK_RIGHT => {
                        self.keys = true;
                        let v = ((self.now(self.at).0 + if k == VK_RIGHT { step } else { -step }) * 100.0).round() / 100.0;
                        self.level(self.at, v);
                    }
                    VK_M | VK_SPACE => return self.act(d, Act::Mute(self.at)),
                    _ => return Ok(()),
                }
            }
            _ => return Ok(()),
        }
        d.paint();
        Ok(())
    }
}
fn main() {
    shell::run::<App>();
}
