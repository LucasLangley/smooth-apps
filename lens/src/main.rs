//! Lupa: aumenta a tela inteira ou só em volta do ponteiro, e muda as cores para ler melhor.
#![windows_subsystem = "windows"]
mod eye;

use eye::{Eye, Tint, Want, MOST};
use smooth_base::shell::{self, About, Desk, Program, Ui, BAR};
use smooth_base::win::{self, Ev};
use smooth_base::{style, tr};
use smooth_compose::{Align, Painter};
use smooth_shapes::rect;
use std::path::PathBuf;
use windows::core::Result;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{SetWindowPos, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE};

#[derive(Clone, Copy, PartialEq)]
enum Act {
    Less,
    More,
    Zoom,
    Normal,
    Lens(bool),
    Size(usize),
    Tint(Tint),
    Caret,
}
struct App {
    eye: Eye,
    zoom: f32,
    lens: bool,
    size: usize,
    tint: Tint,
    caret: bool,
    /// Atalhos que outro programa já usa.
    taken: usize,
}
const SIZES: [(f32, f32); 3] = [(320.0, 200.0), (480.0, 300.0), (720.0, 440.0)];
const HOT: [(usize, VIRTUAL_KEY); 7] = [(1, VK_OEM_PLUS), (2, VK_ADD), (3, VK_OEM_MINUS), (4, VK_SUBTRACT), (5, VK_0), (6, VK_L), (7, VK_I)];

/// O próximo degrau: de 25 em 25 no começo, e maior conforme cresce.
fn step(z: f32, up: bool) -> f32 {
    let by = |z: f32| if z < 2.0 { 0.25 } else if z < 4.0 { 0.5 } else if z < 8.0 { 1.0 } else { 2.0 };
    let s = by(if up { z + 0.001 } else { z - 0.001 });
    let n = z / s;
    (if up { (n + 0.01).floor() + 1.0 } else { (n - 0.01).ceil() - 1.0 } * s).clamp(1.0, MOST)
}
impl App {
    fn want(&self, d: &Desk<Self>) -> Want {
        let s = SIZES[self.size];
        Want { zoom: self.zoom, lens: self.lens, size: ((s.0 * d.k) as i32, (s.1 * d.k) as i32), tint: self.tint, caret: self.caret, motion: d.theme.motion, end: false }
    }
    fn go(&self, d: &mut Desk<Self>) {
        self.eye.set(self.want(d));
        d.store();
        d.paint();
    }
    /// O que outra cópia pediu pela linha de comando.
    fn told(&mut self, d: &mut Desk<Self>, v: Vec<PathBuf>) -> Result<()> {
        for p in v {
            let s = p.to_string_lossy();
            if s.ends_with("--mais") {
                self.act(d, Act::More)?;
            } else if s.ends_with("--menos") {
                self.act(d, Act::Less)?;
            } else if s.ends_with("--sair") {
                d.quit();
            }
        }
        Ok(())
    }
}
impl Program for App {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothLens", name: "Lupa", folder: "Smooth Lens", icon: '\u{E71E}', size: (430.0, 492.0), min: (400.0, 492.0) };
    fn new(d: &mut Desk<Self>) -> Result<Self> {
        let n = |k: &str| d.saved(k).and_then(|v| v.parse::<f32>().ok());
        let mut a = App {
            eye: Eye::new(Want { zoom: 1.0, lens: false, size: (480, 300), tint: Tint::Plain, caret: false, motion: d.theme.motion, end: false }),
            zoom: n("aumento").filter(|z| *z > 1.0).unwrap_or(2.0).min(MOST),
            lens: n("lente") == Some(1.0),
            size: n("tamanho").map_or(1, |x| x as usize).min(2),
            tint: Tint::ALL[n("cores").map_or(0, |x| x as usize).min(Tint::ALL.len() - 1)],
            caret: n("escrita") != Some(0.0),
            taken: 0,
        };
        // Pedida com um valor que não deixaria achar a janela, volta a um que se controla.
        a.zoom = a.zoom.min(4.0);
        if !cfg!(debug_assertions) {
            unsafe {
                let _ = SetWindowPos(d.hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                let bad = |ids: &[usize]| ids.iter().filter(|i| HOT.iter().any(|(id, k)| id == *i && RegisterHotKey(Some(d.hwnd), *id as i32, MOD_CONTROL | MOD_ALT, k.0 as u32).is_err())).count();
                // O mais e o menos têm duas teclas cada: basta uma.
                a.taken = (bad(&[1, 2]) == 2) as usize + (bad(&[3, 4]) == 2) as usize + bad(&[5, 6, 7]);
            }
        }
        a.eye.set(a.want(d));
        Ok(a)
    }
    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (w, pal) = (ui.size.0, ui.pal);
        let (x, wide) = (16.0, w - 32.0);
        let label = |p: &Painter, s: &str, y: f32| p.text(s, rect(x + 14.0, y, wide, 34.0), style(13.0, 500, pal.text, Align::Left));
        // O aumento.
        let c = rect(x, BAR, wide, 118.0);
        ui.card(p, c);
        ui.icon(p, rect(c.x + 12.0, c.y + 14.0, 44.0, 44.0), '\u{E738}', false, tr!("Diminuir"), Act::Less);
        ui.icon(p, rect(c.right() - 56.0, c.y + 14.0, 44.0, 44.0), '\u{E710}', false, tr!("Aumentar"), Act::More);
        let mid = rect(c.cx() - 80.0, c.y + 10.0, 160.0, 52.0);
        p.text(&format!("{:.0}%", self.zoom * 100.0), mid, style(30.0, 650, pal.text, Align::Center));
        ui.push_tip(mid, Act::Normal, tr!("Voltar ao normal"));
        ui.slider(p, rect(c.x + 24.0, c.y + 80.0, c.w - 48.0, 20.0), self.zoom.ln() / MOST.ln(), Act::Zoom);
        // O jeito.
        let y = c.bottom() + 12.0;
        ui.choice(p, rect(x, y, wide, 36.0), &[(tr!("Tela inteira"), Act::Lens(false)), (tr!("Lente"), Act::Lens(true))], self.lens as usize);
        let y = y + 48.0;
        if self.lens {
            label(p, tr!("Tamanho da lente"), y);
            let all = [tr!("Pequena"), tr!("Média"), tr!("Grande")];
            let all: Vec<_> = all.into_iter().enumerate().map(|(i, s)| (s, Act::Size(i))).collect();
            ui.choice(p, rect(w - 16.0 - 236.0, y, 236.0, 34.0), &all, self.size);
        } else {
            label(p, tr!("Seguir também onde se escreve"), y);
            ui.switch(p, w - 16.0 - 58.0, y + 5.0, self.caret, Act::Caret);
        }
        label(p, tr!("Cores"), y + 40.0);
        let names = [tr!("Normais"), tr!("Trocadas"), tr!("Cinza"), tr!("Cinza trocado")];
        let all: Vec<_> = names.into_iter().zip(Tint::ALL.map(Act::Tint)).collect();
        let at = Tint::ALL.iter().position(|t| *t == self.tint).unwrap_or(0);
        ui.choice(p, rect(x, y + 74.0, wide, 34.0), &all, at);
        let y = y + 68.0;
        label(p, tr!("Daltonismo"), y + 50.0);
        let names = [tr!("Vermelho"), tr!("Verde"), tr!("Azul")];
        let all: Vec<_> = names.into_iter().zip(Tint::ALL[4..].iter().map(|t| Act::Tint(if *t == self.tint { Tint::Plain } else { *t }))).collect();
        let long = 250.0;
        ui.choice(p, rect(w - 16.0 - long, y + 50.0, long, 34.0), &all, at.wrapping_sub(4));
        let y = y - 16.0;
        // Os atalhos.
        let y = y + 120.0;
        for (i, (keys, what)) in [("+  −", tr!("aumentar e diminuir")), ("0", tr!("voltar ao normal")), ("L", tr!("tela inteira ou lente")), ("I", tr!("trocar as cores"))].into_iter().enumerate() {
            let r = rect(x + 14.0 + (i % 2) as f32 * (wide / 2.0 - 4.0), y + (i / 2) as f32 * 20.0, wide / 2.0, 18.0);
            let long = p.measure(keys, 12.0, 650);
            p.text(keys, r, style(12.0, 650, pal.dim, Align::Left));
            p.text(what, rect(r.x + long + 8.0, r.y, r.w - long - 8.0, r.h), style(12.0, 450, pal.faint, Align::Left));
        }
        let foot = if self.taken > 0 { tr!("Alguns destes atalhos já são de outro programa.") } else { tr!("Com Ctrl e Alt, de qualquer lugar.") };
        p.text(foot, rect(x + 14.0, y + 40.0, wide - 14.0, 18.0), style(12.0, 450, if self.taken > 0 { pal.warn } else { pal.faint }, Align::Left));
    }
    fn drag(&mut self, d: &mut Desk<Self>, a: Act, at: (f32, f32), _: bool) -> Result<()> {
        if a == Act::Zoom {
            let v = ((at.0 - 40.0) / (d.size.0 - 80.0)).clamp(0.0, 1.0);
            self.zoom = ((v * MOST.ln()).exp() * 20.0).round() / 20.0;
            self.go(d);
        }
        Ok(())
    }
    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        match a {
            Act::Less => self.zoom = step(self.zoom, false),
            Act::More => self.zoom = step(self.zoom, true),
            Act::Normal => self.zoom = 1.0,
            Act::Lens(on) => self.lens = on,
            Act::Size(i) => self.size = i,
            Act::Tint(t) => self.tint = t,
            Act::Caret => self.caret ^= true,
            Act::Zoom => {}
        }
        self.go(d);
        Ok(())
    }
    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        let turned = |t: Tint| match t {
            Tint::Plain | Tint::Red | Tint::Green | Tint::Blue => Tint::Turned,
            Tint::Turned => Tint::Plain,
            Tint::Gray => Tint::GrayTurned,
            Tint::GrayTurned => Tint::Gray,
        };
        match e {
            Ev::Hot(1 | 2) => self.act(d, Act::More),
            Ev::Hot(3 | 4) => self.act(d, Act::Less),
            Ev::Hot(5) => self.act(d, Act::Normal),
            Ev::Hot(6) => self.act(d, Act::Lens(!self.lens)),
            Ev::Hot(7) => self.act(d, Act::Tint(turned(self.tint))),
            Ev::Wheel(n, ..) => self.act(d, if n > 0 { Act::More } else { Act::Less }),
            Ev::Dpi(_) | Ev::Settings => {
                self.eye.set(self.want(d));
                Ok(())
            }
            Ev::Drop => {
                let v = win::dropped();
                self.told(d, v)
            }
            Ev::Key(k) => match VIRTUAL_KEY(k) {
                VK_OEM_PLUS | VK_ADD | VK_UP | VK_RIGHT => self.act(d, Act::More),
                VK_OEM_MINUS | VK_SUBTRACT | VK_DOWN | VK_LEFT => self.act(d, Act::Less),
                VK_0 | VK_NUMPAD0 => self.act(d, Act::Normal),
                VK_L => self.act(d, Act::Lens(!self.lens)),
                VK_I => self.act(d, Act::Tint(turned(self.tint))),
                VK_ESCAPE => {
                    d.quit();
                    Ok(())
                }
                _ => Ok(()),
            },
            _ => Ok(()),
        }
    }
    fn keep(&self) -> Vec<(&'static str, String)> {
        let tint = Tint::ALL.iter().position(|t| *t == self.tint).unwrap_or(0);
        vec![("aumento", self.zoom.to_string()), ("lente", (self.lens as u8).to_string()), ("tamanho", self.size.to_string()), ("cores", tint.to_string()), ("escrita", (self.caret as u8).to_string())]
    }
}
fn main() {
    let v: Vec<_> = std::env::args_os().skip(1).collect();
    let sent = if v.is_empty() { win::hand_text(App::ABOUT.class, "--abrir".into()) } else { v.iter().all(|t| win::hand_text(App::ABOUT.class, t.clone())) };
    // Sair ou diminuir sem uma lupa aberta não tem o que fazer.
    if sent || v.iter().any(|t| t == "--sair" || t == "--menos") {
        return;
    }
    shell::run::<App>();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn degraus() {
        let mut z = 1.0;
        let mut up = vec![z];
        while z < MOST {
            z = step(z, true);
            up.push(z);
        }
        assert_eq!(up, [1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 3.5, 4.0, 5.0, 6.0, 7.0, 8.0, 10.0, 12.0, 14.0, 16.0]);
        // Descer passa pelos mesmos lugares.
        let mut down = vec![z];
        while z > 1.0 {
            z = step(z, false);
            down.push(z);
        }
        down.reverse();
        assert_eq!(up, down);
        assert_eq!((step(1.6, true), step(1.6, false), step(4.2, false)), (1.75, 1.5, 4.0));
    }
}
