//! Teclado na tela. Escreve na janela da frente sem nunca tomar o lugar dela.
#![windows_subsystem = "windows"]
mod board;
mod hold;
mod out;

use board::{Face, Key, Scan, ALT_R, CAPS, FN, SHIFT, SHIFT_R, SPACE, WIDE};
use hold::{Grip, Hands, Mod, Stroke, MODS};
use out::{Sign, State};
use smooth_base::shell::{self, About, Desk, Program, Ui, BAR, MINE, PAD};
use smooth_base::win::{self, Ev};
use smooth_base::{style, tr};
use smooth_compose::{Align, Painter};
use smooth_shapes::{rect, Rect};
use windows::core::Result;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::HKL;

#[derive(Clone, Copy, PartialEq)]
enum Act {
    Key(Scan),
    Eye,
}
const SHOW: usize = MINE;
/// Olha a janela da frente e as teclas apertadas.
const LOOK: usize = MINE + 1;
/// Repete a tecla que continua apertada.
const HOLD: usize = MINE + 2;
const WAIT: u32 = 420;
const AGAIN: u32 = 34;

/// Uma tecla com o que está escrito nela agora.
struct Cap {
    key: Key,
    vk: u16,
    now: Option<Sign>,
    /// O que ela dá com Shift, quando não é só a maiúscula.
    above: String,
}
struct Keys {
    hwnd: HWND,
    /// Onde se escreve, e o layout de lá.
    last: HWND,
    layout: HKL,
    caps: Vec<Cap>,
    rows: f32,
    /// Com F1 a F12.
    top: bool,
    hands: Hands,
    state: State,
    /// Caps Lock ligado.
    big: bool,
    /// A tecla que o ponteiro aperta, e a que está embaixo dele.
    hit: Option<Scan>,
    over: Option<Scan>,
    /// Acende as teclas do teclado de verdade.
    eye: bool,
    real: Vec<Scan>,
    /// Quantas vezes seguidas uma travada apareceu solta.
    lost: [u8; 5],
    /// Na versão de teste, o que teria sido mandado.
    said: String,
}
impl Keys {
    /// Refaz as teclas para o layout.
    fn build(&mut self, d: &mut Desk<Self>) {
        let (keys, rows) = board::keys(out::shape(self.layout), self.top);
        self.rows = rows;
        self.hands.gr = out::has_gr(self.layout);
        self.caps = keys.into_iter().map(|key| Cap { key, vk: out::vk(key.scan, self.layout), now: None, above: String::new() }).collect();
        d.sub = out::tongue(self.layout);
        self.label();
        d.paint();
    }
    fn state(&self) -> State {
        let real = |s: Scan| self.real.contains(&s);
        State { shift: self.hands.on(Mod::Shift) || real(SHIFT) || real(SHIFT_R), gr: self.hands.gr && (self.hands.on(Mod::AltGr) || real(ALT_R)), caps: self.big }
    }
    fn label(&mut self) {
        self.state = self.state();
        let (l, st) = (self.layout, self.state);
        for c in self.caps.iter_mut().filter(|c| board::face(c.key.scan).is_none()) {
            c.now = out::sign(c.key.scan, l, st);
            let up = out::sign(c.key.scan, l, State { shift: true, ..Default::default() }).map(|s| s.text).unwrap_or_default();
            let low = out::sign(c.key.scan, l, State::default()).map(|s| s.text).unwrap_or_default();
            c.above = if st.shift || st.gr || low.to_uppercase() == up { String::new() } else { up };
        }
    }
    fn send(&mut self, d: &mut Desk<Self>, v: Vec<Stroke>) {
        out::send(self.hwnd, self.last, &v);
        if out::TEST && !v.is_empty() {
            for k in &v {
                let sign = out::sign(k.scan, self.layout, State::default()).map(|s| s.text);
                self.said += &format!(" {}{}", board::name(k.scan, sign.as_deref()), if k.up { '▲' } else { '▼' });
            }
            // Só o fim interessa quando se escreve muito.
            let n = self.said.chars().count().saturating_sub(70);
            self.said = self.said.chars().skip(n).skip_while(|c| *c != ' ').collect();
            d.say(tr!("Mandaria:{}", self.said));
        }
    }
    fn down(&mut self, d: &mut Desk<Self>, s: Scan) {
        self.hit = Some(s);
        if self.hands.idle() {
            self.said.clear();
        }
        let v = match self.hands.role(s) {
            _ if s == FN => {
                self.top = !self.top;
                self.build(d);
                d.store();
                return;
            }
            Some(m) => {
                self.lost[m as usize] = 0;
                self.hands.tap(m)
            }
            None => {
                if board::repeats(s) {
                    d.timer(HOLD, WAIT);
                }
                self.hands.press(s)
            }
        };
        self.send(d, v);
        // Sem ler o teclado, o teste faz de conta que o Caps Lock mudou.
        if out::TEST && s == CAPS {
            self.big = !self.big;
        }
        self.label();
    }
    fn up(&mut self, d: &mut Desk<Self>) {
        d.stop(HOLD);
        self.hit = None;
        let v = self.hands.release();
        self.send(d, v);
        self.label();
    }
    fn look(&mut self, d: &mut Desk<Self>) {
        if let Some(h) = out::front(self.hwnd) {
            self.last = h;
        }
        if let Some(l) = out::layout(Some(self.last)).filter(|l| *l != self.layout) {
            self.layout = l;
            self.build(d);
        }
        let real: Vec<Scan> = if self.eye { self.caps.iter().filter(|c| c.key.scan != FN && out::held(c.vk)).map(|c| c.key.scan).collect() } else { vec![] };
        let big = out::caps();
        let mut new = real != self.real || big != self.big;
        (self.real, self.big) = (real, big);
        for m in MODS {
            if self.hands.grip(m) != Grip::Lock {
                continue;
            }
            let there = Hands::scans(m).iter().all(|s| out::held(out::vk(*s, self.layout)));
            let n = &mut self.lost[m as usize];
            *n = if there { 0 } else { *n + 1 };
            if *n > 3 {
                self.hands.lost(m);
                new = true;
            }
        }
        if new {
            self.label();
            d.paint();
        }
    }
    fn area(&self, (w, h): (f32, f32)) -> Rect {
        rect(PAD, BAR + 2.0, w - PAD * 2.0, h - BAR - 2.0 - PAD)
    }
    fn place(&self, size: (f32, f32), k: Rect) -> Rect {
        let a = self.area(size);
        let (u, v) = (a.w / WIDE, a.h / self.rows);
        let gap = (u.min(v) * 0.05).clamp(1.5, 4.0);
        rect(a.x + k.x * u, a.y + k.y * v, k.w * u, k.h * v).inset(gap, gap)
    }
    fn draw_key(&self, p: &Painter, ui: &Ui<Act>, c: &Cap, r: Rect) {
        let (pal, s) = (ui.pal, c.key.scan);
        let grip = self.hands.role(s).map_or(Grip::Off, |m| self.hands.grip(m));
        let lit = grip == Grip::Lock || self.hit == Some(s) || self.real.contains(&s);
        let half = grip == Grip::Once || s == CAPS && self.big || s == FN && self.top;
        let radius = (r.h.min(r.w) * 0.2).clamp(5.0, 12.0);
        let own = board::face(s);
        p.fill(r, radius, match () {
            _ if lit => pal.accent,
            _ if half => pal.accent.alpha(0.24),
            _ if own.is_some() && s != SPACE => pal.track.alpha(pal.track.a * 0.55),
            _ => pal.track,
        });
        if half && !lit {
            p.stroke(r, radius, 1.4, pal.accent.alpha(0.85));
        }
        if self.over == Some(s) && !lit {
            p.fill(r, radius, pal.glow);
        }
        let ink = if lit { pal.on_accent } else if half { pal.accent } else { pal.text };
        let size = (r.h.min(self.unit(ui.size)) * 0.4).clamp(11.0, 26.0);
        match own {
            Some(Face::Icon(g)) => p.icon(g, r, (size * 0.92).min(20.0), ink),
            Some(Face::Word(w)) => {
                let w = if s == ALT_R && !self.hands.gr { "Alt" } else { w };
                // A palavra encolhe para caber, em vez de terminar em reticências.
                let long = p.measure(w, 10.0, 550).max(1.0);
                let n = (size * 0.72).clamp(9.0, 15.0).min(10.0 * (r.w - 8.0) / long);
                p.text(w, r, style(n, 550, ink, Align::Center));
            }
            None => {
                let Some(n) = &c.now else { return };
                let small = !c.above.is_empty() && r.h >= 30.0;
                if small {
                    let t = rect(r.x + r.w.min(r.h) * 0.16, r.y + r.h * 0.08, r.w * 0.5, r.h * 0.4);
                    p.text(&c.above, t, style((size * 0.62).max(10.0), 500, if lit { pal.on_accent } else { pal.dim }, Align::Left));
                }
                let t = if small { rect(r.x + r.w * 0.1, r.y + r.h * 0.26, r.w * 0.86, r.h * 0.72) } else { r };
                // Um acento sozinho é miúdo e fica no alto da linha.
                let (t, size) = if n.dead { (t.offset(0.0, size * 0.22), size * 1.45) } else { (t, size) };
                p.text(&n.text, t, style(size, 500, if n.dead && !lit { pal.accent } else { ink }, Align::Center));
                if n.dead {
                    // Espera a próxima letra.
                    let m = (r.h * 0.045).clamp(1.4, 2.6);
                    p.circle(r.right() - m * 4.0, r.y + m * 4.0, m, if lit { pal.on_accent } else { pal.accent });
                }
            }
        }
        if grip == Grip::Lock {
            let m = (r.h * 0.2).clamp(8.0, 12.0);
            p.icon('\u{E72E}', rect(r.right() - m - 5.0, r.y + 5.0, m, m), m, pal.on_accent);
        }
    }
    fn unit(&self, size: (f32, f32)) -> f32 {
        self.area(size).w / WIDE
    }
}
impl Program for Keys {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothKeys", name: "Teclado", folder: "Smooth Keys", icon: '\u{E92E}', size: (980.0, 360.0), min: (640.0, 240.0) };
    fn new(d: &mut Desk<Self>) -> Result<Self> {
        let last = out::front(d.hwnd).unwrap_or_default();
        let on = |k: &str, usual: bool| d.saved(k).map_or(usual, |v| v == "1");
        let mut k = Keys {
            hwnd: d.hwnd,
            last,
            layout: out::layout(Some(last)).or_else(|| out::layout(None)).unwrap_or_default(),
            caps: vec![],
            rows: 5.0,
            top: on("fs", false),
            hands: Hands::default(),
            state: State::default(),
            big: out::caps(),
            hit: None,
            over: None,
            eye: on("acende", true),
            real: vec![],
            lost: [0; 5],
            said: String::new(),
        };
        d.free = 44.0;
        k.build(d);
        out::quiet(d.hwnd);
        // Quem mostra a janela é o programa, para ela não tomar o foco ao abrir.
        d.late = true;
        d.timer(SHOW, if out::TEST { 200 } else { 1 });
        if !out::TEST {
            d.timer(LOOK, 40);
        }
        Ok(k)
    }
    fn keep(&self) -> Vec<(&'static str, String)> {
        let n = |b: bool| if b { "1" } else { "0" }.to_string();
        let mut v = vec![("fs", n(self.top)), ("acende", n(self.eye))];
        if let Some((x, y)) = out::corner(self.hwnd) {
            v.extend([("x", x.to_string()), ("y", y.to_string())]);
        }
        v
    }
    fn closing(&mut self, d: &mut Desk<Self>) -> bool {
        let v = self.hands.free();
        self.send(d, v);
        true
    }
    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let b = ui.bar;
        ui.icon(p, rect(b.right() - 36.0, b.y, 34.0, 34.0), '\u{E7B3}', self.eye, tr!("Acender as teclas do teclado de verdade"), Act::Eye);
        for c in &self.caps {
            let r = self.place(ui.size, c.key.r);
            self.draw_key(p, ui, c, r);
            ui.drag(r, Act::Key(c.key.scan));
        }
    }
    fn drag(&mut self, d: &mut Desk<Self>, a: Act, _: (f32, f32), end: bool) -> Result<()> {
        if let Act::Key(s) = a {
            match end {
                true => self.up(d),
                false if self.hit.is_none() => self.down(d, s),
                false => {}
            }
        }
        Ok(())
    }
    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        if a == Act::Eye {
            self.eye = !self.eye;
            self.real.clear();
            self.label();
            d.store();
        }
        Ok(())
    }
    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        match e {
            Ev::Timer(SHOW) => {
                d.stop(SHOW);
                let n = |k: &str| d.saved(k).and_then(|s| s.parse().ok());
                out::appear(d.hwnd, n("x").zip(n("y")));
            }
            Ev::Timer(LOOK) => self.look(d),
            Ev::Timer(HOLD) => {
                let v = self.hands.again();
                self.send(d, v);
                d.timer(HOLD, AGAIN);
            }
            // Veio para a frente pela barra de tarefas: devolve o foco a quem o tinha.
            Ev::Active(true) if win::seen(d.hwnd) => {
                out::back(self.last);
            }
            Ev::Move(x, y) => {
                let (x, y) = (x as f32 / d.k, y as f32 / d.k);
                let over = self.caps.iter().find(|c| self.place(d.size, c.key.r).contains(x, y)).map(|c| c.key.scan);
                if std::mem::replace(&mut self.over, over) != over {
                    d.paint();
                }
            }
            Ev::Leave if self.over.take().is_some() => d.paint(),
            _ => {}
        }
        Ok(())
    }
}
fn main() {
    if win::hand_over(Keys::ABOUT.class, None) {
        return;
    }
    shell::run::<Keys>();
}
