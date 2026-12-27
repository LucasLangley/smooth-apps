#![windows_subsystem = "windows"]
//! Smooth Clock: a hora daqui e de outras cidades, alarmes, timers e cronômetro.
mod sound;
mod time;

use smooth_base::lang;
use smooth_base::tr;
use smooth_base::field::{Did, Field};
use smooth_base::files::plain;
use smooth_base::shell::{self, About, Desk, Program, Tone, Ui, BAR, MINE, PAD};
use smooth_base::win::{self, Ev};
use smooth_base::{ops, style};
use smooth_compose::glass::{put, span as ticks, ui_color};
use smooth_compose::{Align, Painter};
use smooth_shapes::{rect, Rect};
use std::time::{Duration, Instant};
use time::*;
use windows::core::*;
use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::UI::Composition::*;
use windows_numerics::{Vector2, Vector3};

const TICK: usize = MINE;
const DAYS: [&str; 7] = ["domingo", "segunda-feira", "terça-feira", "quarta-feira", "quinta-feira", "sexta-feira", "sábado"];
const MONTHS: [&str; 12] = ["janeiro", "fevereiro", "março", "abril", "maio", "junho", "julho", "agosto", "setembro", "outubro", "novembro", "dezembro"];
const QUICK: [u32; 6] = [1, 3, 5, 10, 25, 45];

#[derive(Clone, Copy, PartialEq, Debug)]
enum Tab {
    Clock,
    Alarm,
    Timer,
    Watch,
}
const TABS: [(&str, Tab); 4] = [("Relógio", Tab::Clock), ("Alarme", Tab::Alarm), ("Timer", Tab::Timer), ("Cronômetro", Tab::Watch)];

#[derive(Clone, Copy, PartialEq, Debug)]
enum Act {
    Go(Tab),
    Add,
    City(usize),
    Drop(usize),
    Search,
    Edit(usize),
    Flip(usize),
    Day(u32),
    Name,
    Back,
    Keep,
    Erase,
    Digit(usize),
    Step(usize, i32),
    Quick(u32),
    Begin,
    Toggle(usize),
    Again(usize),
    Remove(usize),
    Run,
    Lap,
    Zero,
    Stop,
    Snooze,
}
/// O que está tocando.
struct Ring {
    alarm: bool,
    title: String,
    text: String,
    since: Instant,
}
/// O ponteiro dos segundos: quem o gira é o compositor, sem redesenhar nada.
struct Hand {
    hold: ContainerVisual,
    long: SpriteVisual,
}

struct Clock {
    tab: Tab,
    zones: Zones,
    cities: Vec<usize>,
    /// Escolhendo uma cidade.
    adding: bool,
    search: Field,
    name: Field,
    focus: bool,
    from: f32,
    selecting: bool,
    alarms: Vec<Alarm>,
    /// O alarme aberto para editar, e o rascunho dele. `None` em `at` é um novo.
    edit: Option<(Option<usize>, Alarm)>,
    /// Horas, minutos e segundos que se escolhem, no alarme e no timer.
    set: [u32; 3],
    part: usize,
    typed: u32,
    timers: Vec<Timer>,
    /// Quando começou, e o que já tinha contado antes.
    run: Option<f64>,
    done: f64,
    laps: Vec<f64>,
    ring: Vec<Ring>,
    snooze: Vec<(u64, String)>,
    last: u64,
    hand: Hand,
    tray: Option<String>,
    tight: bool,
}

fn hand(d: &Desk<Clock>) -> Result<Hand> {
    let c = &d.gfx.compositor;
    let hold = c.CreateContainerVisual()?;
    let (k, pal) = (d.k, d.theme.pal);
    let s = c.CreateSpriteVisual()?;
    s.SetBrush(&c.CreateColorBrushWithColor(ui_color(pal.accent))?)?;
    s.SetSize(Vector2 { X: (2.0 * k).round(), Y: 100.0 })?;
    hold.Children()?.InsertAtTop(&s)?;
    let dot = c.CreateSpriteVisual()?;
    dot.SetBrush(&c.CreateColorBrushWithColor(ui_color(pal.accent))?)?;
    dot.SetSize(Vector2 { X: 10.0 * k, Y: 10.0 * k })?;
    dot.SetOffset(Vector3 { X: -5.0 * k, Y: -5.0 * k, Z: 0.0 })?;
    let clip = c.CreateRectangleClip()?;
    let r = Vector2 { X: 5.0 * k, Y: 5.0 * k };
    clip.SetRight(10.0 * k)?;
    clip.SetBottom(10.0 * k)?;
    clip.SetTopLeftRadius(r)?;
    clip.SetTopRightRadius(r)?;
    clip.SetBottomLeftRadius(r)?;
    clip.SetBottomRightRadius(r)?;
    dot.SetClip(&clip)?;
    hold.Children()?.InsertAtTop(&dot)?;
    hold.SetIsVisible(false)?;
    d.front.Children()?.InsertAtTop(&hold)?;
    Ok(Hand { hold, long: s })
}
/// Onde fica o mostrador: centro e raio.
fn dial(size: (f32, f32)) -> (f32, f32, f32) {
    let r = ((size.1 - BAR) * 0.19).clamp(64.0, 118.0).min(size.0 * 0.3);
    (size.0 / 2.0, BAR + 58.0 + r, r)
}
fn two(t: &SYSTEMTIME) -> String {
    format!("{:02}:{:02}", t.wHour, t.wMinute)
}
fn ahead(min: i64) -> String {
    let (s, a) = (if min < 0 { "−" } else { "+" }, min.abs());
    match (a / 60, a % 60) {
        _ if a < 1 => tr!("mesma hora").into(),
        (h, 0) => format!("{s}{h} h"),
        (0, m) => format!("{s}{m} min"),
        (h, m) => format!("{s}{h} h {m} min"),
    }
}

impl Clock {
    fn counting(&self) -> bool {
        self.timers.iter().any(|t| t.end.is_some())
    }
    /// Há algo que precisa do programa aberto.
    fn needed(&self) -> bool {
        self.counting() || self.run.is_some() || !self.snooze.is_empty() || self.alarms.iter().any(|a| a.on)
    }
    fn next(&self) -> Option<(u64, &Alarm)> {
        let now = minute(&local());
        self.alarms.iter().filter(|a| a.on).filter_map(|a| Some((a.next(now)?, a))).min_by_key(|a| a.0)
    }
    /// De quanto em quanto tempo olhar: sempre no virar do segundo, ou mais quando algo se move.
    fn pace(&self, d: &Desk<Self>) {
        let seen = win::seen(d.hwnd);
        let short = self.tab == Tab::Timer && self.timers.iter().any(|t| t.end.is_some() && t.total <= 180.0);
        let ms = if seen && (!self.ring.is_empty() || self.tab == Tab::Watch && self.run.is_some()) {
            33
        } else if seen && short {
            100
        } else {
            1004 - local().wMilliseconds as u32
        };
        d.timer(TICK, ms);
    }
    fn wind(&self, d: &Desk<Self>) -> Result<()> {
        let v = &self.hand.hold;
        let on = self.tab == Tab::Clock && self.ring.is_empty() && !self.adding;
        v.SetIsVisible(on)?;
        if !on {
            return Ok(());
        }
        let (x, y, r) = dial(d.size);
        let k = d.k;
        v.SetOffset(Vector3 { X: (x * k).round(), Y: (y * k).round(), Z: 0.0 })?;
        // Do rabicho, do outro lado do centro, até perto da borda.
        let s = &self.hand.long;
        s.SetSize(Vector2 { X: (2.0 * k).round(), Y: r * 1.02 * k })?;
        s.SetOffset(Vector3 { X: -(k.round()), Y: -r * 0.84 * k, Z: 0.0 })?;
        let t = local();
        let from = (t.wSecond as f32 + t.wMilliseconds as f32 / 1000.0) * 6.0;
        if d.theme.motion.follow().is_none() {
            return put(v, h!("RotationAngleInDegrees"), (t.wSecond * 6) as f32);
        }
        let c = v.Compositor()?;
        let a = c.CreateScalarKeyFrameAnimation()?;
        let line = c.CreateLinearEasingFunction()?;
        a.InsertKeyFrame(0.0, from)?;
        a.InsertKeyFrameWithEasingFunction(1.0, from + 360.0, &line)?;
        a.SetDuration(ticks(Duration::from_secs(60)))?;
        a.SetIterationBehavior(AnimationIterationBehavior::Forever)?;
        v.StartAnimation(h!("RotationAngleInDegrees"), &a)
    }
    /// Algo mudou de verdade: guarda, avisa na bandeja e acerta o passo.
    fn changed(&mut self, d: &mut Desk<Self>) -> Result<()> {
        d.store();
        self.label(d);
        self.pace(d);
        d.paint();
        self.wind(d)
    }
    fn label(&mut self, d: &mut Desk<Self>) {
        let now = minute(&local());
        d.sub = match self.next() {
            Some((t, a)) => tr!("Próximo alarme {} às {}:{}", if t / 1440 == now / 1440 { tr!("hoje") } else if t / 1440 == now / 1440 + 1 { tr!("amanhã") } else { lang::t(DAYS[weekday(t) as usize]) }, format_args!("{:02}", a.h), format_args!("{:02}", a.m)),
            None => String::new(),
        };
        let tip = self.needed().then(|| {
            let mut s = String::from(tr!("Relógio"));
            if let Some(t) = self.timers.iter().filter(|t| t.end.is_some()).map(|t| t.left(unix())).min_by(f64::total_cmp) {
                s += &tr!("\nTimer: termina às {}", {
                    let m = now + ((local().wSecond as f64 + t) / 60.0) as u64;
                    format!("{:02}:{:02}", m / 60 % 24, m % 60)
                });
            }
            if !d.sub.is_empty() {
                s += &format!("\n{}", d.sub);
            }
            s
        });
        // O desenho na bandeja aparece só com a janela escondida.
        let tip = tip.filter(|_| !win::seen(d.hwnd) && self.tray.is_some());
        if let Some(t) = &tip {
            if self.tray.as_ref() != Some(t) {
                win::tray(d.hwnd, Some(t));
                self.tray = tip;
            }
        }
    }
    fn show(&mut self, d: &mut Desk<Self>) -> Result<()> {
        win::show(d.hwnd);
        if self.tray.take().is_some() {
            win::tray(d.hwnd, None);
        }
        self.pace(d);
        d.paint();
        self.wind(d)
    }
    fn call(&mut self, d: &mut Desk<Self>, alarm: bool, title: String, text: String) -> Result<()> {
        self.ring.push(Ring { alarm, title, text, since: Instant::now() });
        d.unmenu()?;
        self.show(d)?;
        sound::start(alarm);
        if cfg!(debug_assertions) {
            return Ok(());
        }
        unsafe {
            // Fica por cima até alguém responder, e pisca na barra.
            let _ = SetWindowPos(d.hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            let _ = FlashWindowEx(&FLASHWINFO { cbSize: size_of::<FLASHWINFO>() as u32, hwnd: d.hwnd, dwFlags: FLASHW_ALL | FLASHW_TIMERNOFG, uCount: 0, dwTimeout: 0 });
        }
        Ok(())
    }
    fn hush(&mut self, d: &mut Desk<Self>) -> Result<()> {
        if !self.ring.is_empty() {
            self.ring.remove(0);
        }
        match self.ring.first() {
            Some(r) => {
                sound::start(r.alarm);
            }
            None => {
                sound::stop();
                let _ = unsafe { SetWindowPos(d.hwnd, Some(HWND_NOTOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
            }
        }
        self.changed(d)
    }
    /// Olha se algo tem de tocar.
    fn tick(&mut self, d: &mut Desk<Self>) -> Result<()> {
        let now = minute(&local());
        let mut calls = vec![];
        if now != self.last {
            // Depois de dormir, o que passou há pouco ainda toca; com o relógio atrasado, recomeça.
            let from = if now < self.last { now - 1 } else { self.last.max(now.saturating_sub(30)) };
            for a in self.alarms.iter_mut().filter(|a| a.on) {
                if let Some(t) = a.next(from).filter(|t| *t <= now) {
                    a.on = a.days != 0;
                    let late = if t < now { tr!("Era às {}:{}", format_args!("{:02}", a.h), format_args!("{:02}", a.m)) } else { String::new() };
                    calls.push((true, if a.name.trim().is_empty() { tr!("Alarme").into() } else { a.name.clone() }, late));
                }
            }
            let (due, keep): (Vec<_>, Vec<_>) = std::mem::take(&mut self.snooze).into_iter().partition(|s| s.0 <= now);
            self.snooze = keep;
            calls.extend(due.into_iter().map(|s| (true, s.1, tr!("De novo, como você pediu").into())));
            self.last = now;
            self.label(d);
            d.paint();
            self.wind(d)?;
        }
        let t = unix();
        for q in self.timers.iter_mut() {
            if q.end.is_some_and(|e| e <= t) {
                (q.end, q.left) = (None, q.total);
                calls.push((false, tr!("Acabou o tempo").into(), tr!("Timer de {}", span(q.total))));
            }
        }
        let some = !calls.is_empty();
        for (alarm, title, text) in calls {
            self.call(d, alarm, title, text)?;
        }
        // Ninguém respondeu em dez minutos: cala, mas deixa escrito que tocou.
        if let Some(r) = self.ring.first_mut().filter(|r| r.since.elapsed() > Duration::from_secs(600)) {
            if r.text.is_empty() || !r.text.starts_with(tr!("Tocou")) {
                r.text = tr!("Tocou até {}", two(&local()));
                sound::stop();
            }
        }
        if some {
            return self.changed(d);
        }
        if win::seen(d.hwnd) && (!self.ring.is_empty() || matches!(self.tab, Tab::Timer | Tab::Watch)) {
            d.paint();
        }
        if d.theme.motion.follow().is_none() {
            self.wind(d)?;
        }
        self.pace(d);
        Ok(())
    }

    // ---- desenho ---------------------------------------------------------------------------

    fn digits(&self, p: &mut Painter, ui: &mut Ui<Act>, y: f32, n: usize) {
        let pal = ui.pal;
        let w = ((ui.size.0 - PAD * 2.0) / n as f32 - 14.0).min(104.0);
        let all = w * n as f32 + 18.0 * (n - 1) as f32;
        let x = (ui.size.0 - all) / 2.0;
        for i in 0..n {
            let r = rect(x + i as f32 * (w + 18.0), y, w, 122.0);
            let on = self.part == i && !self.focus;
            let c = rect(r.x, r.y + 26.0, r.w, 70.0);
            p.fill(c, 16.0, pal.well);
            p.stroke(c, 16.0, if on { 1.5 } else { 1.0 }, if on { pal.accent.alpha(0.85) } else { pal.line });
            p.text(&format!("{:02}", self.set[i]), c, style(46.0, 600, pal.text, Align::Center));
            ui.still(c, Act::Digit(i));
            for (dy, g, by) in [(0.0, '\u{E70E}', 1), (98.0, '\u{E70D}', -1)] {
                let b = rect(r.x + 8.0, r.y + dy, r.w - 16.0, 24.0);
                p.icon(g, b, 11.0, pal.dim);
                ui.round(b, 10.0, Act::Step(i, by));
            }
            if i + 1 < n {
                p.text(":", rect(r.right(), c.y - 4.0, 18.0, 70.0), style(34.0, 600, pal.dim, Align::Center));
            }
        }
    }
    fn draw_clock(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        let (w, _) = ui.size;
        if self.adding {
            let r = rect(PAD, BAR + 48.0, w - PAD * 2.0 - 42.0, 38.0);
            self.from = ui.field(p, r, '\u{E721}', tr!("Qual cidade?"), &self.search, true, Act::Search);
            ui.icon(p, rect(r.right() + 6.0, r.y + 2.0, 34.0, 34.0), '\u{E8BB}', false, tr!("Voltar (Esc)"), Act::Back);
            return;
        }
        let t = local();
        let (x, y, r) = dial(ui.size);
        p.circle(x, y, r, pal.card.alpha(pal.card.a * 0.8));
        p.stroke(rect(x - r, y - r, r * 2.0, r * 2.0), r, 1.0, pal.line);
        let at = |turn: f32, far: f32| (x + (turn * std::f32::consts::TAU).sin() * far, y - (turn * std::f32::consts::TAU).cos() * far);
        for i in 0..60 {
            let a = i as f32 / 60.0;
            if i % 5 == 0 {
                p.line(&[at(a, r * 0.86), at(a, r * 0.93)], 2.4, if i % 15 == 0 { pal.text } else { pal.dim });
            } else if r > 80.0 {
                p.line(&[at(a, r * 0.91), at(a, r * 0.93)], 1.0, pal.faint);
            }
        }
        let m = (t.wMinute as f32) / 60.0;
        let h = (t.wHour as f32 % 12.0 + m) / 12.0;
        p.line(&[at(h, 0.0), at(h, r * 0.5)], 5.5, pal.text);
        p.line(&[at(m, 0.0), at(m, r * 0.74)], 4.0, pal.text);
        p.circle(x, y, 6.5, pal.text);
        let y = y + r + 10.0;
        p.text(&two(&t), rect(0.0, y, w, 50.0), style(40.0, 650, pal.text, Align::Center));
        let day = tr!("{}, {} de {}", lang::t(DAYS[t.wDayOfWeek as usize % 7]), t.wDay, lang::t(MONTHS[(t.wMonth as usize - 1) % 12]));
        p.text(&day, rect(0.0, y + 48.0, w, 22.0), style(13.5, 450, pal.dim, Align::Center));
        if self.cities.is_empty() && ui.size.1 - y > 130.0 {
            let b = rect(w / 2.0 - 90.0, y + 88.0, 180.0, 36.0);
            ui.button(p, b, tr!("Adicionar cidade"), Tone::Plain, Act::Add);
        }
    }
    fn draw_edit(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        let (w, h) = ui.size;
        let Some((at, a)) = &self.edit else { return };
        let (new, days) = (at.is_none(), a.days);
        self.digits(p, ui, BAR + 56.0, 2);
        let y = BAR + 196.0;
        let each = ((w - PAD * 2.0 - 24.0) / 7.0).min(52.0);
        let x = (w - each * 7.0) / 2.0;
        for (i, s) in ["D", "S", "T", "Q", "Q", "S", "S"].iter().enumerate() {
            let on = days >> i & 1 == 1;
            let c = rect(x + i as f32 * each, y, each, 40.0).center(36.0, 36.0);
            p.circle(c.cx(), c.cy(), 18.0, if on { pal.accent } else { pal.track });
            p.text(s, c, style(13.0, 600, if on { pal.on_accent } else { pal.dim }, Align::Center));
            ui.round(c, 18.0, Act::Day(i as u32));
        }
        let mut b = a.clone();
        (b.h, b.m) = (self.set[0], self.set[1]);
        let now = minute(&local());
        let s = b.next(now).map(|t| tr!("{}  ·  toca em {}", b.when(), away(t - now))).unwrap_or_default();
        p.text(&s, rect(PAD, y + 48.0, w - PAD * 2.0, 22.0), style(12.5, 450, pal.dim, Align::Center));
        let f = rect((w - (w - PAD * 2.0).min(380.0)) / 2.0, y + 84.0, (w - PAD * 2.0).min(380.0), 38.0);
        self.from = ui.field(p, f, '\u{E8EC}', tr!("Nome, se quiser"), &self.name, self.focus, Act::Name);
        let y = (f.bottom() + 20.0).min(h - 48.0);
        let each = if new { (f.w - 8.0) / 2.0 } else { (f.w - 16.0) / 3.0 };
        let mut x = f.x;
        if !new {
            ui.button(p, rect(x, y, each, 38.0), tr!("Apagar"), Tone::Red, Act::Erase);
            x += each + 8.0;
        }
        ui.button(p, rect(x, y, each, 38.0), tr!("Cancelar"), Tone::Plain, Act::Back);
        ui.button(p, rect(x + each + 8.0, y, each, 38.0), if new { tr!("Criar") } else { tr!("Salvar") }, Tone::Accent, Act::Keep);
    }
    fn draw_ring(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        let (w, h) = ui.size;
        let Some(r) = self.ring.first() else { return };
        let s = r.since.elapsed().as_secs_f32();
        let (x, y) = (w / 2.0, (h * 0.36).max(BAR + 90.0));
        let big = (h * 0.14).clamp(48.0, 84.0);
        for i in 0..3 {
            let q = (s * 0.55 + i as f32 / 3.0).fract();
            p.circle(x, y, big * (0.72 + q * 0.95), pal.accent.alpha((1.0 - q) * (1.0 - q) * 0.26));
        }
        p.circle(x, y, big * 0.72, pal.accent);
        let swing = (s * 13.0).sin() * 3.0 * (0.5 + 0.5 * (s * 2.2).sin()).max(0.0);
        p.icon(if r.alarm { '\u{EA8F}' } else { '\u{E916}' }, rect(x - 40.0 + swing, y - 40.0, 80.0, 80.0), big * 0.56, pal.on_accent);
        let y = y + big + 34.0;
        p.text(&r.title, rect(PAD + 6.0, y, w - PAD * 2.0 - 12.0, 36.0), style(25.0, 650, pal.text, Align::Center));
        let t = if r.text.is_empty() { two(&local()) } else { r.text.clone() };
        p.text(&t, rect(PAD, y + 38.0, w - PAD * 2.0, 24.0), style(15.0, 450, pal.dim, Align::Center));
        let (bw, by) = (150.0f32.min((w - 40.0) / 2.0), (y + 88.0).min(h - 58.0));
        if r.alarm {
            ui.button(p, rect(x - bw - 5.0, by, bw, 44.0), tr!("Mais 10 min"), Tone::Plain, Act::Snooze);
            ui.button(p, rect(x + 5.0, by, bw, 44.0), tr!("Parar"), Tone::Accent, Act::Stop);
        } else {
            ui.button(p, rect(x - bw / 2.0, by, bw, 44.0), tr!("Parar"), Tone::Accent, Act::Stop);
        }
    }
    fn found(&self) -> Vec<usize> {
        let q = plain(&self.search.string());
        (0..CITIES.len()).filter(|i| !self.cities.contains(i) && plain(lang::t(CITIES[*i].0)).contains(&q)).collect()
    }
    fn go(&mut self, d: &mut Desk<Self>, t: Tab) -> Result<()> {
        (self.tab, self.edit, self.adding, self.focus, self.typed) = (t, None, false, false, 0);
        if t == Tab::Timer {
            (self.set, self.part) = ([0, 5, 0], 1);
        }
        self.pace(d);
        self.wind(d)?;
        d.paint();
        d.scroll_to(0.0, None)
    }
    fn open(&mut self, d: &mut Desk<Self>, i: Option<usize>) -> Result<()> {
        let a = i.map(|i| self.alarms[i].clone()).unwrap_or_else(|| {
            let t = local();
            Alarm { h: (t.wHour as u32 + 1) % 24, m: 0, days: 0, on: true, name: String::new() }
        });
        self.set = [a.h, a.m, 0];
        self.name = Field::new(&a.name);
        (self.part, self.typed, self.focus) = (0, 0, false);
        self.edit = Some((i, a));
        d.paint();
        Ok(())
    }
    fn begin(&mut self, d: &mut Desk<Self>, s: f64) -> Result<()> {
        if s < 1.0 {
            d.say(tr!("Escolha quanto tempo"));
            return Ok(());
        }
        self.timers.insert(0, Timer { total: s, left: s, end: Some(unix() + s) });
        self.timers.truncate(20);
        self.changed(d)?;
        d.scroll_to(0.0, None)
    }
    fn limit(&self, i: usize) -> u32 {
        if i == 0 { 24 } else { 60 }
    }
    fn watched(&self) -> f64 {
        self.done + self.run.map_or(0.0, |t| (unix() - t).max(0.0))
    }
    /// A altura do que fica parado em cima da lista.
    fn above(&self, size: (f32, f32)) -> f32 {
        match self.tab {
            Tab::Clock if self.adding => BAR + 96.0,
            Tab::Clock => {
                let (_, y, r) = dial(size);
                y + r + 92.0
            }
            Tab::Alarm => BAR + 50.0,
            Tab::Timer => BAR + 222.0,
            Tab::Watch => BAR + 212.0,
        }
    }
}

impl Program for Clock {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothClock", name: "Relógio", folder: "Smooth Clock", icon: '\u{E823}', size: (440.0, 660.0), min: (370.0, 480.0) };

    fn new(d: &mut Desk<Self>) -> Result<Self> {
        let cities = d.saved("cidades").unwrap_or("").split(';').filter_map(|n| CITIES.iter().position(|c| c.0 == n)).collect();
        let tab = d.saved("aba").and_then(|t| t.parse::<usize>().ok()).and_then(|i| TABS.get(i)).map_or(Tab::Clock, |t| t.1);
        let mut c = Clock {
            tab,
            zones: Zones::new(),
            cities,
            adding: false,
            search: Field::default(),
            name: Field::default(),
            focus: false,
            from: 0.0,
            selecting: false,
            alarms: read_alarms(d.saved("alarmes").unwrap_or("")),
            edit: None,
            set: [0, 5, 0],
            part: 1,
            typed: 0,
            timers: read_timers(d.saved("timers").unwrap_or("")),
            run: None,
            done: 0.0,
            laps: vec![],
            ring: vec![],
            snooze: vec![],
            last: minute(&local()),
            hand: hand(d)?,
            tray: None,
            tight: false,
        };
        c.label(d);
        c.pace(d);
        Ok(c)
    }
    fn keep(&self) -> Vec<(&'static str, String)> {
        vec![
            ("aba", TABS.iter().position(|t| t.1 == self.tab).unwrap_or(0).to_string()),
            ("cidades", self.cities.iter().map(|c| CITIES[*c].0).collect::<Vec<_>>().join(";")),
            ("alarmes", write_alarms(&self.alarms)),
            ("timers", write_timers(&self.timers)),
        ]
    }
    fn closing(&mut self, d: &mut Desk<Self>) -> bool {
        if !self.ring.is_empty() {
            while !self.ring.is_empty() {
                let _ = self.hush(d);
            }
        }
        if !self.needed() || win::leaving() {
            win::tray(d.hwnd, None);
            return true;
        }
        // Fechar não pode calar um alarme: fica quieto na bandeja.
        self.tray = Some(String::new());
        let _ = unsafe { ShowWindow(d.hwnd, SW_HIDE) };
        self.label(d);
        d.store();
        self.pace(d);
        false
    }
    fn placed(&mut self, d: &mut Desk<Self>, fresh: bool) -> Result<()> {
        if fresh {
            self.hand = hand(d)?;
        }
        self.wind(d)
    }

    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        if !self.ring.is_empty() {
            return self.draw_ring(p, ui);
        }
        let pal = ui.pal;
        let (w, h) = ui.size;
        let add = match self.tab {
            Tab::Clock if !self.adding => tr!("Adicionar cidade"),
            Tab::Alarm if self.edit.is_none() => tr!("Novo alarme (Ctrl+N)"),
            _ => "",
        };
        if !add.is_empty() {
            ui.icon(p, rect(ui.bar.right() - 34.0, 11.0, 34.0, 34.0), '\u{E710}', false, add, Act::Add);
        }
        let all: Vec<_> = TABS.iter().map(|t| (lang::t(t.0), Act::Go(t.1))).collect();
        ui.choice(p, rect(PAD, BAR, w - PAD * 2.0, 38.0), &all, TABS.iter().position(|t| t.1 == self.tab).unwrap_or(0));
        match self.tab {
            Tab::Clock => self.draw_clock(p, ui),
            Tab::Alarm if self.edit.is_some() => self.draw_edit(p, ui),
            Tab::Alarm => {
                if self.alarms.is_empty() {
                    let y = h * 0.4;
                    p.icon('\u{EA8F}', rect(0.0, y - 30.0, w, 50.0), 34.0, pal.faint);
                    p.text(tr!("Nenhum alarme"), rect(0.0, y + 32.0, w, 26.0), style(15.0, 600, pal.text, Align::Center));
                    ui.button(p, rect(w / 2.0 - 75.0, y + 74.0, 150.0, 38.0), tr!("Criar alarme"), Tone::Accent, Act::Add);
                }
            }
            Tab::Timer => {
                self.digits(p, ui, BAR + 48.0, 3);
                let n = if w < 420.0 { 5 } else { 6 };
                let each = (w - PAD * 2.0 - 6.0 * (n - 1) as f32) / n as f32;
                for (i, m) in QUICK.iter().take(n).enumerate() {
                    let r = rect(PAD + i as f32 * (each + 6.0), BAR + 178.0, each, 30.0);
                    p.fill(r, 10.0, pal.track);
                    p.text(&format!("{m} min"), r, style(12.0, 550, pal.text, Align::Center));
                    ui.hit(r, Act::Quick(*m));
                }
                let r = rect(PAD, h - 54.0, w - PAD * 2.0, 44.0);
                ui.button(p, r, tr!("Iniciar"), Tone::Accent, Act::Begin);
            }
            Tab::Watch => {
                let (big, small) = watch(self.watched());
                let size = if big.len() > 5 { 56.0 } else { 72.0 };
                let (a, b) = (p.measure(&big, size, 650), p.measure(&small, size * 0.5, 600));
                let x = (w - a - b - 8.0) / 2.0;
                p.text(&big, rect(x, BAR + 56.0, a + 6.0, 86.0), style(size, 650, pal.text, Align::Left));
                p.text(&small, rect(x + a + 8.0, BAR + 56.0 + size * 0.17, b + 6.0, 86.0), style(size * 0.5, 600, pal.accent, Align::Left));
                let on = self.run.is_some();
                let zero = self.watched() == 0.0;
                let y = BAR + 156.0;
                if zero {
                    ui.button(p, rect(w / 2.0 - 80.0, y, 160.0, 40.0), tr!("Iniciar"), Tone::Accent, Act::Run);
                } else {
                    ui.button(p, rect(w / 2.0 - 145.0, y, 140.0, 40.0), if on { tr!("Volta") } else { tr!("Zerar") }, Tone::Plain, if on { Act::Lap } else { Act::Zero });
                    ui.button(p, rect(w / 2.0 + 5.0, y, 140.0, 40.0), if on { tr!("Pausar") } else { tr!("Continuar") }, Tone::Accent, Act::Run);
                }
            }
        }
    }
    fn body(&mut self, size: (f32, f32)) -> Option<(Rect, f32)> {
        if !self.ring.is_empty() {
            return None;
        }
        let (n, each) = match self.tab {
            Tab::Clock if self.adding => (self.found().len(), 44.0),
            Tab::Clock => (self.cities.len(), 62.0),
            Tab::Alarm if self.edit.is_some() => return None,
            Tab::Alarm => (self.alarms.len(), 84.0),
            Tab::Timer => (self.timers.len(), 74.0),
            Tab::Watch => (self.laps.len(), 36.0),
        };
        let y = self.above(size);
        let foot = if self.tab == Tab::Timer { 62.0 } else { PAD };
        let v = rect(PAD, y, size.0 - PAD * 2.0, size.1 - y - foot);
        self.tight = n as f32 * each > v.h;
        (n > 0 && v.h > 20.0).then_some((v, n as f32 * each))
    }
    fn draw_body(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        // Com barra de rolagem, dá lugar a ela.
        let w = ui.size.0 - if self.tight { 11.0 } else { 0.0 };
        match self.tab {
            Tab::Clock if self.adding => {
                for (n, i) in self.found().into_iter().enumerate() {
                    let r = rect(0.0, n as f32 * 44.0, w, 42.0);
                    p.text(lang::t(CITIES[i].0), rect(14.0, r.y, w * 0.6, r.h), style(14.0, 500, pal.text, Align::Left));
                    if let Some((t, _)) = self.zones.at(i) {
                        p.text(&two(&t), rect(0.0, r.y, w - 16.0, r.h), style(14.0, 500, pal.dim, Align::Right));
                    }
                    ui.hit(r, Act::City(i));
                }
            }
            Tab::Clock => {
                let here = minute(&local()) / 1440;
                for (n, i) in self.cities.iter().enumerate() {
                    let r = rect(0.0, n as f32 * 62.0, w, 56.0);
                    ui.card(p, r);
                    let Some((t, by)) = self.zones.at(*i) else { continue };
                    let day = minute(&t) / 1440;
                    let day = if day > here { tr!(", amanhã") } else if day < here { tr!(", ontem") } else { "" };
                    p.text(lang::t(CITIES[*i].0), rect(16.0, r.y + 8.0, w - 170.0, 22.0), style(14.5, 600, pal.text, Align::Left));
                    p.text(&format!("{}{day}", ahead(by)), rect(16.0, r.y + 29.0, w - 170.0, 18.0), style(12.0, 450, pal.dim, Align::Left));
                    p.text(&two(&t), rect(w - 150.0, r.y, 104.0, r.h), style(24.0, 600, pal.text, Align::Right));
                    ui.icon(p, rect(w - 40.0, r.y + 12.0, 32.0, 32.0), '\u{E711}', false, tr!("Tirar"), Act::Drop(n));
                }
            }
            Tab::Alarm => {
                let now = minute(&local());
                for (i, a) in self.alarms.iter().enumerate() {
                    let r = rect(0.0, i as f32 * 84.0, w, 78.0);
                    ui.card(p, r);
                    ui.round(r, 16.0, Act::Edit(i));
                    let (big, small) = if a.on { (pal.text, pal.dim) } else { (pal.dim, pal.faint) };
                    let t = format!("{:02}:{:02}", a.h, a.m);
                    p.text(&t, rect(18.0, r.y + 6.0, 140.0, 44.0), style(32.0, 600, big, Align::Left));
                    let mut s = if a.name.trim().is_empty() { a.when() } else { format!("{}  ·  {}", a.name, a.when()) };
                    if a.on {
                        if let Some(t) = a.next(now) {
                            s += &tr!("  ·  em {}", away(t - now));
                        }
                    }
                    p.text(&s, rect(18.0, r.y + 48.0, w - 36.0, 20.0), style(12.5, 450, small, Align::Left));
                    ui.switch(p, w - 62.0, r.y + 18.0, a.on, Act::Flip(i));
                }
            }
            Tab::Timer => {
                let now = unix();
                for (i, t) in self.timers.iter().enumerate() {
                    let r = rect(0.0, i as f32 * 74.0, w, 68.0);
                    ui.card(p, r);
                    let left = t.left(now);
                    let on = t.end.is_some();
                    p.ring(38.0, r.cy(), 21.0, 5.0, (left / t.total) as f32, if on { pal.accent } else { pal.dim }, pal.track);
                    p.text(&span(left), rect(74.0, r.y + 8.0, w - 200.0, 32.0), style(24.0, 600, if on { pal.text } else { pal.dim }, Align::Left));
                    p.text(&tr!("de {}", span(t.total)), rect(74.0, r.y + 39.0, w - 200.0, 18.0), style(12.0, 450, pal.dim, Align::Left));
                    let b = |n: f32| rect(w - 12.0 - 36.0 * n, r.cy() - 17.0, 34.0, 34.0);
                    ui.icon(p, b(3.0), if on { '\u{E769}' } else { '\u{E768}' }, false, if on { tr!("Pausar") } else { tr!("Iniciar") }, Act::Toggle(i));
                    ui.icon(p, b(2.0), '\u{E72C}', false, tr!("Recomeçar"), Act::Again(i));
                    ui.icon(p, b(1.0), '\u{E711}', false, tr!("Tirar"), Act::Remove(i));
                }
            }
            Tab::Watch => {
                // A volta mais rápida e a mais lenta ganham cor.
                let long = |i: usize| self.laps[i] - if i > 0 { self.laps[i - 1] } else { 0.0 };
                let n = self.laps.len();
                let pick = |f: fn(&f64, &f64) -> std::cmp::Ordering| (0..n).min_by(|a, b| f(&long(*a), &long(*b)));
                let (fast, slow) = if n > 2 { (pick(f64::total_cmp), pick(|a, b| b.total_cmp(a))) } else { (None, None) };
                for row in 0..n {
                    let i = n - 1 - row;
                    let y = row as f32 * 36.0;
                    if row > 0 {
                        p.fill(rect(14.0, y, w - 28.0, 1.0), 0.0, pal.line);
                    }
                    let c = if fast == Some(i) { pal.good } else if slow == Some(i) { pal.bad } else { pal.text };
                    let f = |s: f64| { let (a, b) = watch(s); format!("{a}{}{b}", lang::comma()) };
                    p.text(&tr!("Volta {}", i + 1), rect(14.0, y, 120.0, 36.0), style(13.5, 500, pal.dim, Align::Left));
                    p.text(&f(long(i)), rect(0.0, y, w * 0.62, 36.0), style(14.0, 600, c, Align::Right));
                    p.text(&f(self.laps[i]), rect(0.0, y, w - 16.0, 36.0), style(13.5, 450, pal.dim, Align::Right));
                }
            }
        }
    }

    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        match a {
            Act::Go(t) => self.go(d, t),
            Act::Add if self.tab == Tab::Clock => {
                (self.adding, self.search) = (true, Field::default());
                self.wind(d)?;
                d.paint();
                d.scroll_to(0.0, None)
            }
            Act::Add => self.open(d, None),
            Act::City(i) => {
                self.cities.push(i);
                self.adding = false;
                self.changed(d)
            }
            Act::Drop(n) => {
                self.cities.remove(n);
                self.changed(d)
            }
            Act::Search | Act::Name => Ok(()),
            Act::Edit(i) => self.open(d, Some(i)),
            Act::Flip(i) => {
                self.alarms[i].on ^= true;
                if self.alarms[i].on {
                    if let Some(t) = self.alarms[i].next(minute(&local())) {
                        d.say(tr!("Toca em {}", away(t - minute(&local()))));
                    }
                }
                self.changed(d)
            }
            Act::Day(i) => {
                if let Some((_, a)) = &mut self.edit {
                    a.days ^= 1 << i;
                }
                Ok(())
            }
            Act::Back => {
                (self.edit, self.adding, self.focus) = (None, false, false);
                d.paint();
                self.wind(d)
            }
            Act::Keep => {
                let Some((at, mut a)) = self.edit.take() else { return Ok(()) };
                (a.h, a.m, a.on, a.name) = (self.set[0], self.set[1], true, self.name.string().trim().to_string());
                if let Some(t) = a.next(minute(&local())) {
                    d.say(tr!("Toca em {}", away(t - minute(&local()))));
                }
                match at {
                    Some(i) => self.alarms[i] = a,
                    None => self.alarms.push(a),
                }
                self.alarms.sort_by_key(|a| (a.h, a.m));
                self.focus = false;
                self.changed(d)
            }
            Act::Erase => {
                if let Some((Some(i), _)) = self.edit.take() {
                    self.alarms.remove(i);
                }
                self.changed(d)
            }
            Act::Digit(i) => {
                (self.part, self.typed, self.focus) = (i, 0, false);
                Ok(())
            }
            Act::Step(i, by) => {
                let n = self.limit(i) as i32;
                self.set[i] = (self.set[i] as i32 + by).rem_euclid(n) as u32;
                (self.part, self.typed, self.focus) = (i, 0, false);
                d.paint();
                Ok(())
            }
            Act::Quick(m) => self.begin(d, m as f64 * 60.0),
            Act::Begin => self.begin(d, (self.set[0] * 3600 + self.set[1] * 60 + self.set[2]) as f64),
            Act::Toggle(i) => {
                let (t, now) = (&mut self.timers[i], unix());
                match t.end {
                    Some(_) => (t.left, t.end) = (t.left(now), None),
                    None => t.end = Some(now + t.left),
                }
                self.changed(d)
            }
            Act::Again(i) => {
                let t = &mut self.timers[i];
                t.left = t.total;
                t.end = t.end.map(|_| unix() + t.total);
                self.changed(d)
            }
            Act::Remove(i) => {
                self.timers.remove(i);
                self.changed(d)
            }
            Act::Run => {
                match self.run.take() {
                    Some(t) => self.done += (unix() - t).max(0.0),
                    None => self.run = Some(unix()),
                }
                self.changed(d)
            }
            Act::Lap => {
                if self.run.is_some() {
                    self.laps.push(self.watched());
                    d.paint();
                }
                Ok(())
            }
            Act::Zero => {
                (self.run, self.done, self.laps) = (None, 0.0, vec![]);
                self.changed(d)
            }
            Act::Stop => self.hush(d),
            Act::Snooze => {
                let name = self.ring.first().map(|r| r.title.clone()).unwrap_or_default();
                self.snooze.push((minute(&local()) + 10, name));
                self.hush(d)?;
                d.say(tr!("Toca de novo em 10 min"));
                Ok(())
            }
        }
    }
    fn drag(&mut self, d: &mut Desk<Self>, _a: Act, at: (f32, f32), end: bool) -> Result<()> {
        let f = if self.adding { &mut self.search } else { &mut self.name };
        let to = d.gfx.shared.char_at(&f.string(), 13.0, 400, at.0 - self.from);
        let s = f.span();
        let from = if !self.selecting { to } else if f.caret == s.0 { s.1 } else { s.0 };
        f.mark(from, to);
        self.selecting = !end;
        self.focus = !self.adding;
        Ok(())
    }
    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        let writing = self.adding || self.focus;
        match e {
            Ev::Timer(TICK) => self.tick(d),
            Ev::Tray(false) | Ev::Drop => {
                win::dropped();
                self.show(d)
            }
            Ev::Tray(true) => {
                d.modal(|h| win::tray_menu(h, &[tr!("Abrir o relógio"), tr!("Sair e não tocar mais nada")]), |app, d, i| match i {
                    Some(0) => app.show(d),
                    Some(_) => {
                        // Desliga só por agora: na próxima vez que abrir, os alarmes continuam lá.
                        win::tray(d.hwnd, None);
                        unsafe { PostQuitMessage(0) };
                        Ok(())
                    }
                    None => Ok(()),
                });
                Ok(())
            }
            Ev::Size(..) | Ev::Active(true) => {
                self.pace(d);
                self.wind(d)
            }
            Ev::Wheel(n, x, y) => {
                let at = (x as f32 / d.k, y as f32 / d.k);
                let parts = if self.tab == Tab::Timer { 3 } else if self.edit.is_some() { 2 } else { return Ok(()) };
                let w = ((d.size.0 - PAD * 2.0) / parts as f32 - 14.0).min(104.0);
                let left = (d.size.0 - w * parts as f32 - 18.0 * (parts - 1) as f32) / 2.0;
                let i = ((at.0 - left + 9.0) / (w + 18.0)).floor();
                if i >= 0.0 && (i as usize) < parts && at.1 > BAR + 44.0 && at.1 < BAR + 182.0 {
                    return self.act(d, Act::Step(i as usize, n.signum()));
                }
                Ok(())
            }
            Ev::Char(c) if writing && !c.is_control() && !win::held(VK_CONTROL) => {
                let f = if self.adding { &mut self.search } else { &mut self.name };
                f.insert(&c.to_string());
                d.paint();
                if self.adding { d.scroll_to(0.0, None) } else { Ok(()) }
            }
            Ev::Char(c) if c.is_ascii_digit() && self.ring.is_empty() && (self.tab == Tab::Timer || self.edit.is_some()) => {
                // Dois algarismos por casa; na segunda, passa para a próxima.
                let n = c as u32 - '0' as u32;
                let i = self.part;
                let v = if self.typed == 0 { n } else { self.set[i] * 10 + n };
                self.set[i] = if v < self.limit(i) { v } else { n };
                self.typed += 1;
                let last = if self.tab == Tab::Timer { 2 } else { 1 };
                if self.typed >= 2 || n * 10 >= self.limit(i) {
                    (self.part, self.typed) = ((i + 1).min(last), 0);
                }
                d.paint();
                Ok(())
            }
            Ev::Key(c) => {
                let k = VIRTUAL_KEY(c);
                let (ctrl, shift) = (win::held(VK_CONTROL), win::held(VK_SHIFT));
                if !self.ring.is_empty() {
                    return match k {
                        VK_RETURN | VK_ESCAPE | VK_SPACE => self.act(d, Act::Stop),
                        _ => Ok(()),
                    };
                }
                let i = TABS.iter().position(|t| t.1 == self.tab).unwrap_or(0);
                match k {
                    VK_TAB if ctrl => return self.go(d, TABS[(i + if shift { 3 } else { 1 }) % 4].1),
                    VK_1 | VK_2 | VK_3 | VK_4 if ctrl => return self.go(d, TABS[(k.0 - VK_1.0) as usize].1),
                    VK_N if ctrl && matches!(self.tab, Tab::Clock | Tab::Alarm) => return self.act(d, Act::Add),
                    VK_ESCAPE if self.adding || self.edit.is_some() => return self.act(d, Act::Back),
                    VK_RETURN if self.adding => {
                        return match self.found().first() {
                            Some(i) => self.act(d, Act::City(*i)),
                            None => Ok(()),
                        }
                    }
                    VK_RETURN if self.edit.is_some() => return self.act(d, Act::Keep),
                    VK_RETURN if self.tab == Tab::Timer => return self.act(d, Act::Begin),
                    VK_SPACE | VK_RETURN if self.tab == Tab::Watch => return self.act(d, Act::Run),
                    VK_V if self.tab == Tab::Watch => return self.act(d, Act::Lap),
                    _ => {}
                }
                if writing {
                    let f = if self.adding { &mut self.search } else { &mut self.name };
                    let mut did = f.key(k, ctrl, shift);
                    if k == VK_V && ctrl {
                        if let Some(s) = ops::text() {
                            f.insert(s.lines().next().unwrap_or(""));
                            did = Did::Changed;
                        }
                    }
                    if k == VK_TAB {
                        self.focus = false;
                        did = Did::Moved;
                    }
                    if did != Did::Nothing {
                        d.paint();
                    }
                    return Ok(());
                }
                let last = match self.tab {
                    Tab::Timer => 2,
                    _ if self.edit.is_some() => 1,
                    _ => return Ok(()),
                };
                match k {
                    VK_UP => return self.act(d, Act::Step(self.part, 1)),
                    VK_DOWN => return self.act(d, Act::Step(self.part, -1)),
                    VK_LEFT => (self.part, self.typed) = (self.part.saturating_sub(1), 0),
                    VK_RIGHT | VK_TAB if self.part < last => (self.part, self.typed) = (self.part + 1, 0),
                    VK_TAB if self.edit.is_some() => self.focus = true,
                    VK_BACK => (self.set[self.part], self.typed) = (0, 0),
                    _ => return Ok(()),
                }
                d.paint();
                Ok(())
            }
            _ => Ok(()),
        }
    }
}

fn main() {
    // Um relógio só: a segunda cópia chama o que já está aberto, mesmo escondido.
    if win::hand_over(Clock::ABOUT.class, None) {
        return;
    }
    shell::run::<Clock>();
}
