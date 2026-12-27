//! Luz noturna: deixa a tela mais quente à noite, sempre, num horário ou junto com o sol.
#![windows_subsystem = "windows"]
mod sun;
mod warm;

use smooth_base::menu::{Item, Row};
use smooth_base::shell::{self, About, Desk, Program, Tone, Ui, BAR};
use smooth_base::win::{self, Ev};
use smooth_base::{boot, ops, style, tr};
use smooth_compose::{Align, Painter};
use smooth_shapes::color::Color;
use smooth_shapes::{rect, Rect};
use std::path::Path;
use sun::Sun;
use warm::{ink, Got, Screen};
use windows::core::Result;
use windows::Win32::System::SystemInformation::{GetLocalTime, GetSystemTime};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::PostQuitMessage;

/// Confere a hora e a cor; anima a passagem; espera a tela se ajeitar.
const TICK: usize = shell::MINE;
const MOVE: usize = shell::MINE + 1;
const CALM: usize = shell::MINE + 2;
/// Quantos minutos a cor leva para entrar e para sair.
const FADE: u32 = 30;
const DAY: u32 = 1440;

#[derive(Clone, Copy, PartialEq, Debug)]
enum How {
    Always,
    Hours,
    Sun,
}
const HOWS: [How; 3] = [How::Always, How::Hours, How::Sun];
#[derive(Clone, Copy, PartialEq)]
enum Act {
    On,
    How(How),
    Heat,
    /// O começo ou o fim, mais ou menos meia hora.
    Turn(bool, bool),
    Towns,
    Town(usize),
    Weather,
    Boot,
}
#[derive(Clone, PartialEq, Debug)]
struct Town {
    name: String,
    lat: f64,
    lon: f64,
}
struct App {
    on: bool,
    how: How,
    heat: f32,
    hours: (u32, u32),
    towns: Vec<Town>,
    town: usize,
    boot: bool,
    tray: bool,
    taken: bool,
    screen: Screen,
    got: Got,
    /// Quanto a tela está pintada, e quanto deve ficar.
    now: f32,
    goal: f32,
}

/// As cidades que a pessoa escolheu no Smooth Weather, no formato em que ele guarda.
fn towns(s: &str) -> Vec<Town> {
    let one = |l: &str| {
        let v: Vec<&str> = l.split('|').collect();
        let [name, _, lat, lon] = v[..] else { return None };
        let (lat, lon) = (lat.parse::<f64>().ok()?, lon.parse::<f64>().ok()?);
        ((-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon) && !name.is_empty()).then(|| Town { name: name.into(), lat, lon })
    };
    s.split(';').filter_map(one).collect()
}
fn known() -> Vec<Town> {
    if cfg!(debug_assertions) {
        return if std::env::args().any(|a| a == "--sem-cidade") { vec![] } else { towns("São Paulo||-23.55|-46.63;Lisboa||38.72|-9.14") };
    }
    let s = shell::folder("Smooth Weather").and_then(|f| std::fs::read_to_string(f.join("estado.txt")).ok()).unwrap_or_default();
    s.lines().find_map(|l| l.strip_prefix("cidades=")).map(towns).unwrap_or_default()
}
/// O minuto do dia, os dias desde 1970 e a diferença para Greenwich.
fn clock() -> (u32, i64, i64) {
    let (l, u) = unsafe { (GetLocalTime(), GetSystemTime()) };
    let days = |t: &windows::Win32::Foundation::SYSTEMTIME| sun::day(t.wYear.into(), t.wMonth.into(), t.wDay.into());
    let at = |t: &windows::Win32::Foundation::SYSTEMTIME| t.wHour as i64 * 60 + t.wMinute as i64;
    ((at(&l)) as u32, days(&l), (days(&l) - days(&u)) * DAY as i64 + at(&l) - at(&u))
}
/// Quanto de cor neste minuto, com a entrada e a saída aos poucos.
fn part(now: u32, from: u32, till: u32) -> f32 {
    let long = (till + DAY - from) % DAY;
    let gone = (now + DAY - from) % DAY;
    if gone >= long {
        return 0.0;
    }
    let fade = FADE.min(long / 2).max(1) as f32;
    ((gone as f32 + 1.0) / fade).min((long - gone) as f32 / fade).min(1.0)
}
fn oclock(m: u32) -> String {
    let (h, m) = (m / 60 % 24, m % 60);
    if smooth_base::lang::english() { format!("{}:{m:02} {}", (h + 11) % 12 + 1, if h < 12 { "AM" } else { "PM" }) } else { format!("{h}:{m:02}") }
}

impl App {
    /// De quando a quando hoje; `Err` é o dia todo (com ou sem cor).
    fn span(&self) -> std::result::Result<(u32, u32), bool> {
        match self.how {
            How::Always => Err(true),
            How::Hours => Ok(self.hours),
            How::Sun => {
                let Some(t) = self.towns.get(self.town) else { return Err(false) };
                let (_, day, off) = clock();
                match sun::sun(t.lat, t.lon, day, off) {
                    Sun::Turns(rise, set) => Ok((set, rise)),
                    Sun::Up => Err(false),
                    Sun::Down => Err(true),
                }
            }
        }
    }
    fn want(&self) -> f32 {
        let now = clock().0;
        match self.span() {
            _ if !self.on => 0.0,
            Ok((a, b)) => part(now, a, b) * self.heat,
            Err(all) => f32::from(all) * self.heat,
        }
    }
    /// Leva a tela até a cor certa: de uma vez, ou num instante animado.
    fn go(&mut self, d: &mut Desk<Self>, slow: bool) {
        self.goal = self.want();
        if slow && !d.theme.motion.content_out().is_zero() && (self.goal - self.now).abs() > 0.02 {
            d.timer(MOVE, 15);
        } else {
            d.stop(MOVE);
            self.now = self.goal;
            self.got = self.screen.paint(self.now);
        }
        self.tell(d);
        d.paint();
    }
    fn state(&self) -> String {
        let now = clock().0;
        if !self.on {
            return tr!("A tela está com as cores de sempre").into();
        }
        match self.span() {
            Ok((a, b)) if part(now, a, b) > 0.0 => tr!("Mais quente até as {}", oclock(b)),
            Ok((a, _)) => tr!("Começa às {}", oclock(a)),
            Err(true) => tr!("Mais quente o tempo todo").into(),
            Err(false) if self.towns.is_empty() => tr!("Falta escolher a cidade").into(),
            Err(false) => tr!("Hoje o sol não se põe").into(),
        }
    }
    fn tip(&self) -> String {
        tr!("Luz noturna: {}", self.state())
    }
    fn tell(&self, d: &Desk<Self>) {
        if self.tray {
            win::tray(d.hwnd, Some(&self.tip()));
        }
    }
    fn show(&mut self, d: &mut Desk<Self>) {
        win::show(d.hwnd);
        if std::mem::take(&mut self.tray) {
            win::tray(d.hwnd, None);
        }
        self.look();
        self.go(d, true);
    }
    /// Lê de novo as cidades; a escolhida continua a mesma.
    fn look(&mut self) {
        let was = self.towns.get(self.town).map(|t| t.name.clone());
        self.towns = known();
        self.town = self.towns.iter().position(|t| Some(&t.name) == was.as_ref()).unwrap_or(0);
    }
    /// Devolve as cores antes de fechar.
    fn end(&mut self) {
        let _ = self.screen.paint(0.0);
    }
}

fn tone(r: f32, g: f32, b: f32) -> Color {
    Color { r, g, b, a: 1.0 }
}
/// O horizonte com o sol ou a lua, na cor de agora.
fn sky(p: &Painter, r: Rect, v: f32) {
    let mix = |a: [f32; 3], b: [f32; 3], t: f32| tone(a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t);
    let top = mix([0.42, 0.66, 0.98], [0.16, 0.10, 0.26], v);
    let low = mix([0.80, 0.90, 1.0], [0.98, 0.52, 0.24], v);
    p.fill_gradient(r, 14.0, &[(0.0, top), (1.0, low)], false);
    p.circle(r.cx(), r.y + r.h * (0.36 + 0.16 * v), 11.0, mix([1.0, 0.97, 0.86], [1.0, 0.80, 0.50], v));
}

impl Program for App {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothNight", name: "Luz noturna", folder: "Smooth Night", icon: '\u{F08C}', size: (440.0, 486.0), min: (410.0, 486.0) };
    fn new(d: &mut Desk<Self>) -> Result<Self> {
        let n = |k: &str| d.saved(k).and_then(|v| v.parse::<f32>().ok());
        let hour = |k: &str, usual: u32| d.saved(k).and_then(|v| v.parse::<u32>().ok()).filter(|m| *m < DAY).unwrap_or(usual);
        let towns = known();
        let town = d.saved("cidade").and_then(|s| towns.iter().position(|t| t.name == s)).unwrap_or(0);
        let quiet = std::env::args().any(|a| a == boot::QUIET);
        let mut a = App {
            on: d.saved("ligada") == Some("1"),
            how: HOWS[n("quando").map_or(1, |x| x as usize).min(2)],
            heat: n("forca").unwrap_or(0.55).clamp(0.05, 1.0),
            hours: (hour("das", 20 * 60), hour("ate", 7 * 60)),
            towns,
            town,
            boot: boot::on(Self::ABOUT.folder),
            tray: quiet,
            taken: false,
            screen: Screen::default(),
            got: Got::default(),
            now: 0.0,
            goal: 0.0,
        };
        d.late = quiet;
        if !cfg!(debug_assertions) {
            a.taken = unsafe { RegisterHotKey(Some(d.hwnd), 1, MOD_WIN | MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, VK_N.0 as u32) }.is_err();
        }
        a.go(d, false);
        d.timer(TICK, 20_000);
        Ok(a)
    }
    fn keep(&self) -> Vec<(&'static str, String)> {
        let how = HOWS.iter().position(|h| *h == self.how).unwrap_or(1);
        let mut v = vec![("ligada", (self.on as u8).to_string()), ("quando", how.to_string()), ("forca", self.heat.to_string()), ("das", self.hours.0.to_string()), ("ate", self.hours.1.to_string())];
        // Sem as cidades à mão, a escolha de antes continua guardada.
        v.extend(self.towns.get(self.town).map(|t| ("cidade", t.name.clone())));
        v
    }
    fn closing(&mut self, d: &mut Desk<Self>) -> bool {
        // Ligada, fechar a janela só a esconde: sem o programa a cor não se acerta sozinha.
        if cfg!(debug_assertions) || win::leaving() || !self.on {
            self.end();
            return true;
        }
        win::hide(d.hwnd);
        self.tray = true;
        self.tell(d);
        false
    }
    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (w, pal) = (ui.size.0, ui.pal);
        let (x, wide) = (16.0, w - 32.0);
        let label = |p: &Painter, s: &str, y: f32, h: f32| p.text(s, rect(x + 16.0, y, wide - 70.0, h), style(13.5, 500, pal.text, Align::Left));
        let small = |p: &Painter, s: &str, y: f32| p.text(s, rect(x + 16.0, y, wide - 32.0, 18.0), style(12.0, 450, pal.dim, Align::Left));
        // Ligada ou não.
        let c = rect(x, BAR, wide, 88.0);
        ui.card(p, c);
        sky(p, rect(c.x + 14.0, c.y + 14.0, 60.0, 60.0), if self.on { self.heat.max(0.35) } else { 0.0 });
        p.text(if self.on { tr!("Ligada") } else { tr!("Desligada") }, rect(c.x + 90.0, c.y + 20.0, 200.0, 26.0), style(19.0, 650, pal.text, Align::Left));
        p.text(&self.state(), rect(c.x + 90.0, c.y + 47.0, wide - 160.0, 20.0), style(12.5, 450, pal.dim, Align::Left));
        ui.switch(p, c.right() - 60.0, c.cy() - 12.0, self.on, Act::On);
        // A força, com uma folha branca na cor que vai ficar.
        let c = rect(x, c.bottom() + 12.0, wide, 108.0);
        ui.card(p, c);
        let page = rect(c.right() - 92.0, c.y + 14.0, 76.0, 80.0);
        let [r, g, b] = ink(self.heat);
        p.fill(page, 8.0, tone(r, g, b));
        for (i, k) in [0.62, 0.82, 0.74, 0.5].into_iter().enumerate() {
            p.fill(rect(page.x + 10.0, page.y + 14.0 + i as f32 * 14.0, (page.w - 20.0) * k, 5.0), 2.5, tone(r * 0.45, g * 0.45, b * 0.45));
        }
        p.text(tr!("Força"), rect(x + 16.0, c.y + 14.0, 200.0, 24.0), style(13.5, 500, pal.text, Align::Left));
        p.text(&format!("{:.0}%", self.heat * 100.0), rect(page.x - 80.0, c.y + 14.0, 60.0, 24.0), style(13.0, 550, pal.dim, Align::Right));
        let s = Self::track(w);
        ui.slider(p, rect(s.0, c.y + 46.0, s.1, 20.0), self.heat, Act::Heat);
        p.text(tr!("Suave"), rect(s.0, c.y + 72.0, 100.0, 18.0), style(12.0, 450, pal.faint, Align::Left));
        p.text(tr!("Forte"), rect(s.0 + s.1 - 100.0, c.y + 72.0, 100.0, 18.0), style(12.0, 450, pal.faint, Align::Right));
        // Quando.
        let y = c.bottom() + 12.0;
        let at = HOWS.iter().position(|h| *h == self.how).unwrap_or(0);
        ui.choice(p, rect(x, y, wide, 36.0), &[(tr!("Sempre"), Act::How(How::Always)), (tr!("Num horário"), Act::How(How::Hours)), (tr!("Com o sol"), Act::How(How::Sun))], at);
        let c = rect(x, y + 46.0, wide, 62.0);
        ui.card(p, c);
        match self.how {
            How::Always => label(p, tr!("A mesma cor de dia e de noite"), c.y, c.h),
            How::Hours => {
                let half = (wide - 1.0) / 2.0;
                p.fill(rect(c.cx(), c.y + 14.0, 1.0, c.h - 28.0), 0.0, pal.line);
                for (i, (what, m)) in [(tr!("Das"), self.hours.0), (tr!("Até as"), self.hours.1)].into_iter().enumerate() {
                    let r = rect(c.x + i as f32 * (half + 1.0), c.y, half, c.h);
                    p.text(what, rect(r.x + 16.0, r.y, 50.0, r.h), style(12.5, 450, pal.dim, Align::Left));
                    let q = rect(r.right() - 142.0, r.cy() - 16.0, 134.0, 32.0);
                    ui.icon(p, rect(q.x, q.y, 32.0, 32.0), '\u{E738}', false, tr!("Meia hora antes"), Act::Turn(i == 0, false));
                    p.text(&oclock(m), rect(q.x + 30.0, q.y, 74.0, 32.0), style(14.5, 600, pal.text, Align::Center));
                    ui.icon(p, rect(q.right() - 32.0, q.y, 32.0, 32.0), '\u{E710}', false, tr!("Meia hora depois"), Act::Turn(i == 0, true));
                }
            }
            How::Sun => match self.towns.get(self.town) {
                Some(t) => {
                    label(p, &t.name, c.y + 10.0, 22.0);
                    let when = match self.span() {
                        Ok((set, rise)) => tr!("Hoje das {} até as {}", oclock(set), oclock(rise)),
                        Err(true) => tr!("Hoje o sol não nasce").into(),
                        Err(false) => tr!("Hoje o sol não se põe").into(),
                    };
                    small(p, &when, c.y + 32.0);
                    if self.towns.len() > 1 {
                        ui.button(p, rect(c.right() - 100.0, c.cy() - 16.0, 84.0, 32.0), tr!("Trocar"), Tone::Plain, Act::Towns);
                    }
                }
                None => {
                    label(p, tr!("Nenhuma cidade ainda"), c.y + 10.0, 22.0);
                    small(p, tr!("Escolha a sua no Smooth Weather"), c.y + 32.0);
                    ui.button(p, rect(c.right() - 100.0, c.cy() - 16.0, 84.0, 32.0), tr!("Abrir"), Tone::Plain, Act::Weather);
                }
            },
        }
        let y = c.bottom() + 10.0;
        label(p, tr!("Abrir junto com o Windows, escondido"), y, 34.0);
        ui.switch(p, w - 16.0 - 60.0, y + 5.0, self.boot, Act::Boot);
        // O que precisa ser dito, do mais importante para o menos.
        let (foot, warn) = if self.got == Got::No {
            (tr!("O Windows não deixou mudar a cor da tela."), true)
        } else if self.got == Got::Busy {
            (tr!("Há uma lupa aberta: a cor volta quando ela fechar."), true)
        } else if self.taken {
            (tr!("Win+Ctrl+Alt+N já é de outro programa."), true)
        } else {
            (tr!("Win+Ctrl+Alt+N liga e desliga, de qualquer lugar."), false)
        };
        p.text(foot, rect(x + 16.0, y + 42.0, wide - 32.0, 18.0), style(12.0, 450, if warn { pal.warn } else { pal.faint }, Align::Left));
        p.text(tr!("Deixe a luz noturna do Windows desligada: as duas se somam."), rect(x + 16.0, y + 61.0, wide - 32.0, 18.0), style(12.0, 450, pal.faint, Align::Left));
    }
    fn drag(&mut self, d: &mut Desk<Self>, a: Act, at: (f32, f32), end: bool) -> Result<()> {
        if a == Act::Heat {
            let s = Self::track(d.size.0);
            self.heat = (((at.0 - s.0) / s.1) * 20.0).round().clamp(1.0, 20.0) / 20.0;
            self.go(d, false);
            if end {
                d.store();
            }
        }
        Ok(())
    }
    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        match a {
            Act::On => self.on = !self.on,
            Act::How(h) => self.how = h,
            Act::Turn(start, up) => {
                let m = if start { &mut self.hours.0 } else { &mut self.hours.1 };
                *m = (*m + if up { 30 } else { DAY - 30 }) % DAY;
                // Começo e fim iguais não seriam horário nenhum.
                if self.hours.0 == self.hours.1 {
                    return self.act(d, a);
                }
            }
            Act::Towns => {
                let all: Vec<_> = self.towns.iter().enumerate().take(20).map(|(i, t)| Row::Item(Item { icon: if i == self.town { '\u{E73E}' } else { ' ' }, text: Box::leak(t.name.clone().into_boxed_str()), keys: "", on: true, red: false, act: Act::Town(i) })).collect();
                return d.menu(d.mouse.unwrap_or_default(), &all);
            }
            Act::Town(i) => self.town = i,
            Act::Weather => {
                if !cfg!(debug_assertions) {
                    ops::open_in("Weather", Path::new(""));
                }
                return Ok(());
            }
            Act::Boot => {
                if boot::set(Self::ABOUT.folder, !self.boot) {
                    self.boot = !self.boot;
                } else {
                    d.say(tr!("O Windows não deixou mudar isto"));
                }
            }
            Act::Heat => {}
        }
        self.go(d, true);
        d.store();
        Ok(())
    }
    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        match e {
            Ev::Hot(1) => return self.act(d, Act::On),
            // Outro programa, ou a tela ao acordar, pode ter trocado a cor.
            Ev::Timer(TICK) => {
                if self.on || self.now > 0.0 {
                    self.go(d, false);
                }
            }
            Ev::Timer(MOVE) => {
                let left = self.goal - self.now;
                self.now = if left.abs() < 0.02 { self.goal } else { self.now + left * 0.16 };
                self.got = self.screen.paint(self.now);
                if self.now == self.goal {
                    d.stop(MOVE);
                    d.paint();
                }
            }
            Ev::Display | Ev::Devices => d.timer(CALM, 700),
            Ev::Timer(CALM) => {
                d.stop(CALM);
                if self.on {
                    self.go(d, false);
                }
            }
            Ev::Active(true) => {
                self.look();
                d.paint();
            }
            Ev::Tray(false) | Ev::Drop => {
                win::dropped();
                self.show(d);
            }
            Ev::Tray(true) => {
                let turn = if self.on { tr!("Desligar") } else { tr!("Ligar") };
                d.modal(move |h| win::tray_menu(h, &[turn, tr!("Abrir a luz noturna"), tr!("Sair")]), |app, d, i| {
                    match i {
                        Some(0) => return app.act(d, Act::On),
                        Some(1) => app.show(d),
                        Some(_) => {
                            win::tray(d.hwnd, None);
                            app.end();
                            unsafe { PostQuitMessage(0) };
                        }
                        None => {}
                    }
                    Ok(())
                });
            }
            _ => {}
        }
        Ok(())
    }
}
impl App {
    /// Onde começa e quanto mede o trilho da força.
    fn track(w: f32) -> (f32, f32) {
        (40.0, w - 32.0 - 24.0 - 116.0)
    }
}

fn main() {
    if win::hand_over(App::ABOUT.class, None) {
        return;
    }
    shell::run::<App>();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn entra_e_sai_aos_poucos() {
        let h = |h: u32, m: u32| h * 60 + m;
        let p = |now| part(now, h(20, 0), h(7, 0));
        assert_eq!((p(h(19, 59)), p(h(20, 29)), p(h(23, 0)), p(h(3, 0)), p(h(6, 30)), p(h(7, 0)), p(h(12, 0))), (0.0, 1.0, 1.0, 1.0, 1.0, 0.0, 0.0));
        assert!(p(h(20, 0)) > 0.0 && p(h(20, 0)) < 0.05 && (p(h(20, 14)) - 0.5).abs() < 0.01 && (p(h(6, 45)) - 0.5).abs() < 0.01 && p(h(6, 59)) > 0.0);
        // Num intervalo curto, sobe e já desce.
        assert!((0..40).all(|m| part(m, 10, 30) <= 1.0) && part(20, 10, 30) > 0.9 && part(9, 10, 30) == 0.0 && part(30, 10, 30) == 0.0);
    }
    #[test]
    fn cidades_do_tempo() {
        let v = towns("São Paulo|SP|-23.5475|-46.6361;x|y|91|0;Lisboa||38.7|-9.1;quebrada|1|2");
        assert_eq!(v.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["São Paulo", "Lisboa"]);
        assert!(towns("").is_empty());
    }
    #[test]
    fn relogio() {
        let (m, day, off) = clock();
        assert!(m < DAY && day > 20_000 && (-720..=840).contains(&off));
    }
}
