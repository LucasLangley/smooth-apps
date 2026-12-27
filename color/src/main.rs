//! Conta-gotas: pega a cor de qualquer ponto da tela e a escreve de todos os jeitos.
#![windows_subsystem = "windows"]
#[path = "../../snip/src/grab.rs"]
#[allow(dead_code)]
mod grab;
#[path = "../../snip/src/over.rs"]
#[allow(dead_code)]
mod over;
mod tone;

use over::{How, Look, Picked};
use smooth_base::field::{Did, Field};
use smooth_base::menu::{Item, Row};
use smooth_base::pic::Image;
use smooth_base::shell::{self, About, Desk, Program, Ui, BAR, MINE, PAD};
use smooth_base::win::{self, Ev};
use smooth_base::{ops, style, tr};
use smooth_compose::{Align, Painter};
use smooth_shapes::color::{rgb, Color};
use smooth_shapes::{rect, Rect};
use tone::{Tone, FORMS};
use windows::core::Result;
use windows::Win32::Foundation::RECT;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_HIDE};

#[derive(Clone, Copy, PartialEq)]
enum Act {
    Field,
    Pick,
    /// O quadro grande: quanto de cor e quanto de brilho.
    Square,
    Hue,
    Copy(usize),
    Shade(usize),
    Past(usize),
    Forget(usize),
    ForgetAll,
}
struct App {
    /// Volta, cor e brilho: assim o cinza não perde o tom em que se estava.
    hsv: [f64; 3],
    now: Tone,
    past: Vec<Tone>,
    field: Field,
    left: f32,
    held: bool,
    cols: usize,
}
const SHOOT: usize = MINE;
const MOST: usize = 36;
const TOP: f32 = BAR + 54.0;
/// As alturas do que rola.
const SWATCH: f32 = 84.0;
const SQUARE: f32 = 150.0;
const LINE: f32 = 34.0;
const HUE_Y: f32 = SWATCH + 12.0 + SQUARE + 12.0;
const FORMS_Y: f32 = HUE_Y + 34.0;
const SHADES_Y: f32 = FORMS_Y + 6.0 * LINE + 14.0;
const CONTRAST_Y: f32 = SHADES_Y + 74.0;
const PAST_Y: f32 = CONTRAST_Y + 88.0;

fn col(t: Tone) -> Color {
    let [r, g, b] = t.0;
    rgb((r as u32) << 16 | (g as u32) << 8 | b as u32)
}
/// A letra que se lê por cima desta cor.
fn ink(t: Tone) -> Color {
    let (w, b) = (Tone([255; 3]), Tone([16, 16, 20]));
    if t.contrast(w) > t.contrast(b) { col(w) } else { col(b) }
}
impl App {
    fn set(&mut self, t: Tone) {
        let old = self.hsv;
        self.now = t;
        self.hsv = t.hsv();
        if self.hsv[1] == 0.0 {
            self.hsv[0] = old[0];
        }
    }
    fn note(&mut self) {
        let t = self.now;
        self.past.retain(|p| *p != t);
        self.past.insert(0, t);
        self.past.truncate(MOST);
    }
    fn shoot(&mut self, d: &mut Desk<Self>) {
        let shot = if cfg!(debug_assertions) { fake(d) } else { grab::screen() };
        win::unseen(d.hwnd, false);
        let shot = match shot {
            Ok(s) => s,
            Err(e) => {
                win::show(d.hwnd);
                d.say(tr!("O Windows não deixou ler a tela: {}", e.message()));
                return;
            }
        };
        let (gfx, look) = (d.gfx.clone(), Look { pal: d.theme.pal, motion: d.theme.motion, k: d.k });
        d.modal(move |_| over::pick(&gfx, &shot, look, How::Color), |s: &mut Self, d, r| {
            win::show(d.hwnd);
            if let Some(Picked::Color(c)) = r {
                if let Some(t) = Tone::read(&c) {
                    s.set(t);
                    s.note();
                    d.store();
                    if ops::put_text(d.hwnd, &c).is_ok() {
                        d.say(tr!("Copiado: {}", c));
                    }
                }
            }
            d.paint();
            Ok(())
        });
    }
    fn pick(&mut self, d: &mut Desk<Self>) {
        // Sai da frente e dá tempo de a tela se refazer sem a janela.
        win::unseen(d.hwnd, true);
        if !cfg!(debug_assertions) {
            let _ = unsafe { ShowWindow(d.hwnd, SW_HIDE) };
        }
        d.timer(SHOOT, 200);
    }
    fn wide(&self, size: (f32, f32)) -> f32 {
        size.0 - 2.0 * PAD - 12.0
    }
    fn count(w: f32) -> usize {
        ((w + 8.0) / 40.0) as usize
    }
}
fn fake(d: &Desk<App>) -> Result<grab::Shot> {
    let (w, h) = (1200u32, 700u32);
    let px = d.gfx.offscreen(w, h, 1.0, |p| {
        p.fill_gradient(p.area(), 0.0, &[(0.0, rgb(0x274060)), (1.0, rgb(0xb56576))], false);
        p.fill(rect(560.0, 320.0, 80.0, 60.0), 6.0, rgb(0x2ec4b6));
        p.fill(rect(603.0, 340.0, 60.0, 60.0), 6.0, rgb(0xff9f1c));
    })?;
    Ok(grab::Shot { x: -6000, y: -5000, img: Image { w, h, px }, windows: vec![], screens: vec![RECT { left: 0, top: 0, right: 1200, bottom: 700 }] })
}
impl Program for App {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothColor", name: "Conta-gotas", folder: "Smooth Color", icon: '\u{EF3C}', size: (440.0, 820.0), min: (360.0, 420.0) };
    fn new(d: &mut Desk<Self>) -> Result<Self> {
        let mut past: Vec<Tone> = d.saved("cores").unwrap_or_default().split(' ').filter_map(Tone::read).collect();
        if cfg!(debug_assertions) {
            past = ["#2EC4B6", "#FF9F1C", "#E71D36", "#5B8DEF", "#9B5DE5", "#F15BB5", "#FEE440", "#00BBF9", "#101820", "#F2EFE9"].iter().filter_map(|s| Tone::read(s)).collect();
        }
        let mut a = App { hsv: [0.0; 3], now: Tone([0; 3]), past, field: Field::default(), left: 0.0, held: false, cols: 9 };
        a.set(a.past.first().copied().unwrap_or(Tone([91, 141, 239])));
        if std::env::args().any(|s| s == "--agora") {
            a.pick(d);
        }
        Ok(a)
    }
    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let w = ui.size.0;
        let s = tr!("Pegar da tela");
        let bw = p.measure(s, 13.0, 600) + 54.0;
        let b = rect(w - 16.0 - bw, BAR + 4.0, bw, 38.0);
        self.left = ui.field(p, rect(16.0, BAR + 4.0, w - 42.0 - bw, 38.0), '\0', tr!("Escreva ou cole uma cor"), &self.field, true, Act::Field);
        p.fill(b, 12.0, ui.pal.accent);
        p.icon('\u{EF3C}', rect(b.x + 14.0, b.y, 18.0, b.h), 15.0, ui.pal.on_accent);
        p.text(s, rect(b.x + 40.0, b.y, b.w - 44.0, b.h), style(13.0, 600, ui.pal.on_accent, Align::Left));
        ui.round(b, 12.0, Act::Pick);
    }
    fn body(&mut self, (w, h): (f32, f32)) -> Option<(Rect, f32)> {
        self.cols = Self::count(self.wide((w, h))).max(1);
        let rows = self.past.len().div_ceil(self.cols) as f32;
        Some((rect(PAD, TOP, w - 2.0 * PAD, h - TOP - 8.0), PAST_Y + if self.past.is_empty() { 0.0 } else { 28.0 + rows * 40.0 }))
    }
    fn draw_body(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (pal, w) = (ui.pal, ui.size.0 - 12.0);
        let x = 6.0;
        let title = |p: &Painter, s: &str, y: f32| p.text(s, rect(x, y, w, 20.0), style(12.0, 600, pal.dim, Align::Left));
        // A cor.
        let r = rect(x, 0.0, w, SWATCH);
        p.fill(r, 14.0, col(self.now));
        p.stroke(r, 14.0, 1.0, pal.line);
        p.text(&self.now.write(0), r, style(24.0, 650, ink(self.now), Align::Center));
        ui.still(r, Act::Copy(0));
        // O quadro: para a direita mais cor, para cima mais brilho.
        let r = rect(x, SWATCH + 12.0, w, SQUARE);
        let hue = col(Tone::from_hsv([self.hsv[0], 1.0, 1.0]));
        p.fill(r, 12.0, hue);
        p.fill_gradient(r, 12.0, &[(0.0, Color::WHITE), (1.0, Color::WHITE.alpha(0.0))], true);
        p.fill_gradient(r, 12.0, &[(0.0, Color::BLACK.alpha(0.0)), (1.0, Color::BLACK)], false);
        let (cx, cy) = (r.x + r.w * self.hsv[1] as f32, r.y + r.h * (1.0 - self.hsv[2] as f32));
        p.circle(cx, cy, 9.5, Color::BLACK.alpha(0.35));
        p.circle(cx, cy, 8.5, Color::WHITE);
        p.circle(cx, cy, 6.0, col(self.now));
        ui.drag(r, Act::Square);
        // A volta das cores.
        let r = rect(x, HUE_Y + 4.0, w, 14.0);
        let stops: Vec<(f32, Color)> = (0..=6).map(|i| (i as f32 / 6.0, col(Tone::from_hsv([i as f64 * 60.0, 1.0, 1.0])))).collect();
        p.fill_gradient(r, 7.0, &stops, true);
        let hx = r.x + r.w * (self.hsv[0] / 360.0) as f32;
        p.circle(hx, r.cy(), 10.0, Color::BLACK.alpha(0.35));
        p.circle(hx, r.cy(), 9.0, Color::WHITE);
        p.circle(hx, r.cy(), 6.5, hue);
        ui.drag(r.inset(-6.0, -6.0), Act::Hue);
        // Cada jeito de escrever.
        for (i, f) in FORMS.iter().enumerate() {
            let r = rect(x, FORMS_Y + i as f32 * LINE, w, LINE - 2.0);
            p.text(f, rect(r.x + 10.0, r.y, 70.0, r.h), style(12.0, 600, pal.faint, Align::Left));
            p.text(&self.now.write(i), rect(r.x + 82.0, r.y, r.w - 124.0, r.h), style(13.5, 550, pal.text, Align::Left));
            p.icon('\u{E8C8}', rect(r.right() - 34.0, r.y, 24.0, r.h), 14.0, pal.dim);
            ui.push_tip(r, Act::Copy(i), tr!("Copiar"));
        }
        title(p, tr!("Do claro ao escuro"), SHADES_Y);
        let all = self.now.shades();
        let cw = w / all.len() as f32;
        for (i, t) in all.into_iter().enumerate() {
            let r = rect(x + i as f32 * cw, SHADES_Y + 24.0, cw - 5.0, 34.0);
            p.fill(r, 9.0, col(t));
            p.stroke(r, 9.0, 1.0, pal.line);
            ui.round(r, 9.0, Act::Shade(i));
        }
        title(p, tr!("Dá para ler?"), CONTRAST_Y);
        for (i, back) in [Tone([255; 3]), Tone([16, 16, 20])].into_iter().enumerate() {
            let r = rect(x + i as f32 * (w + 10.0) / 2.0, CONTRAST_Y + 24.0, (w - 10.0) / 2.0, 50.0);
            p.fill(r, 11.0, col(back));
            p.stroke(r, 11.0, 1.0, pal.line);
            let c = self.now.contrast(back);
            p.text("Aa", rect(r.x + 14.0, r.y, 40.0, r.h), style(20.0, 650, col(self.now), Align::Left));
            let word = if c >= 7.0 { tr!("Muito bem") } else if c >= 4.5 { tr!("Bem") } else if c >= 3.0 { tr!("Só letra grande") } else { tr!("Mal") };
            let soft = ink(back);
            p.text(word, rect(r.x + 56.0, r.y + 7.0, r.w - 66.0, 20.0), style(12.5, 600, soft, Align::Right));
            p.text(&format!("{:.1}", c).replace('.', smooth_base::lang::comma()), rect(r.x + 56.0, r.y + 25.0, r.w - 66.0, 18.0), style(11.5, 500, soft.alpha(0.7), Align::Right));
        }
        if !self.past.is_empty() {
            title(p, tr!("Usadas"), PAST_Y);
        }
        for (i, t) in self.past.iter().enumerate() {
            let r = rect(x + (i % self.cols) as f32 * 40.0, PAST_Y + 26.0 + (i / self.cols) as f32 * 40.0, 32.0, 32.0);
            p.fill(r, 9.0, col(*t));
            p.stroke(r, 9.0, 1.0, pal.line);
            if *t == self.now {
                p.stroke(r.inset(-3.0, -3.0), 12.0, 2.0, pal.accent);
            }
            ui.round(r, 9.0, Act::Past(i));
        }
    }
    fn drag(&mut self, d: &mut Desk<Self>, a: Act, at: (f32, f32), end: bool) -> Result<()> {
        let (x, w) = (PAD + 6.0, self.wide(d.size));
        let part = ((at.0 - x) / w).clamp(0.0, 1.0) as f64;
        match a {
            Act::Field => {
                let i = d.gfx.shared.char_at(&self.field.string(), 13.0, 400, at.0 - self.left);
                if self.held {
                    self.field.caret = i;
                } else {
                    self.field.mark(i, i);
                }
                self.held = !end;
            }
            Act::Square => {
                let y = at.1 - TOP + d.unrolled() - SWATCH - 12.0;
                self.hsv = [self.hsv[0], part, 1.0 - (y / SQUARE).clamp(0.0, 1.0) as f64];
                self.now = Tone::from_hsv(self.hsv);
            }
            Act::Hue => {
                self.hsv[0] = part * 360.0;
                self.now = Tone::from_hsv(self.hsv);
            }
            _ => {}
        }
        d.paint();
        Ok(())
    }
    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        match a {
            Act::Pick => self.pick(d),
            Act::Copy(i) => {
                let s = self.now.write(i);
                if ops::put_text(d.hwnd, &s).is_ok() {
                    self.note();
                    d.store();
                    d.say(tr!("Copiado: {}", s));
                }
            }
            Act::Shade(i) => {
                let t = self.now.shades()[i];
                self.set(t);
            }
            Act::Past(i) => {
                if let Some(t) = self.past.get(i) {
                    self.set(*t);
                }
            }
            Act::Forget(i) => {
                if i < self.past.len() {
                    self.past.remove(i);
                    d.store();
                }
            }
            Act::ForgetAll => {
                self.past.clear();
                d.store();
            }
            Act::Field | Act::Square | Act::Hue => {}
        }
        d.paint();
        Ok(())
    }
    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        let (ctrl, shift) = (win::held(VK_CONTROL), win::held(VK_SHIFT));
        let was = self.field.string();
        match e {
            Ev::Timer(SHOOT) => {
                d.stop(SHOOT);
                self.shoot(d);
                return Ok(());
            }
            Ev::Char(c) if !c.is_control() && !(ctrl && !win::held(VK_MENU)) => self.field.insert(&c.to_string()),
            Ev::Menu(x, y) => {
                let at = (x as f32 / d.k, y as f32 / d.k);
                let (bx, by) = (at.0 - PAD - 6.0, at.1 - TOP + d.unrolled() - PAST_Y - 26.0);
                if self.past.is_empty() || by < -26.0 {
                    return Ok(());
                }
                let i = (by.max(0.0) / 40.0) as usize * self.cols + (bx.max(0.0) / 40.0) as usize;
                let item = |icon, text, red, on, act| Row::Item(Item { icon, text, keys: "", on, red, act });
                return d.menu(at, &[item('\u{E711}', tr!("Esquecer esta"), false, by >= 0.0 && i < self.past.len(), Act::Forget(i)), item('\u{E74D}', tr!("Esquecer todas"), true, true, Act::ForgetAll)]);
            }
            Ev::Key(k) => {
                let k = VIRTUAL_KEY(k);
                match k {
                    VK_ESCAPE if !self.field.is_empty() => self.field.wipe(),
                    VK_ESCAPE => {
                        d.quit();
                        return Ok(());
                    }
                    VK_RETURN if self.field.is_empty() => self.pick(d),
                    VK_RETURN => {
                        if Tone::read(&self.field.string()).is_some() {
                            self.note();
                            d.store();
                            self.field.wipe();
                        } else {
                            d.say(tr!("Não entendi essa cor. Tente como #1E90FF."));
                        }
                    }
                    VK_V if ctrl => {
                        let t: String = ops::text().unwrap_or_default().chars().filter(|c| !c.is_control()).take(80).collect();
                        self.field.insert(&t);
                    }
                    VK_C if ctrl => {
                        let t = self.field.marked();
                        if t.is_empty() {
                            return self.act(d, Act::Copy(0));
                        }
                        let _ = ops::put_text(d.hwnd, &t);
                    }
                    _ => {
                        if matches!(self.field.key(k, ctrl, shift), Did::Nothing) {
                            return Ok(());
                        }
                    }
                }
            }
            _ => return Ok(()),
        }
        let s = self.field.string();
        if s != was {
            if let Some(t) = Tone::read(&s) {
                self.set(t);
            }
        }
        d.paint();
        Ok(())
    }
    fn keep(&self) -> Vec<(&'static str, String)> {
        vec![("cores", self.past.iter().map(|t| t.write(0)).collect::<Vec<_>>().join(" "))]
    }
}
fn main() {
    shell::run::<App>();
}
