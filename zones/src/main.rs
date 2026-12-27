//! Arruma as janelas em zonas, com o vidro e as molas do Smooth. Segure Shift ao arrastar uma
//! janela e solte-a numa zona; ou mande a janela da frente por atalho.
#![windows_subsystem = "windows"]
mod plan;
mod veil;
mod wins;

use smooth_base::tr;
use plan::{beside, closest, under, Plan, MOST};
use smooth_base::menu::{Item, Row};
use smooth_base::shell::{self, About, Desk, Program, Reply, Tone, Ui, BAR, MINE, PAD};
use smooth_base::win::{self, Ev};
use smooth_base::{boot, style};
use smooth_compose::{Align, Painter};
use smooth_shapes::color::Palette;
use smooth_shapes::{rect, Rect};
use std::collections::HashMap;
use veil::Veil;
use windows::core::Result;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{IsWindow, PostQuitMessage};
use wins::{Ears, Room, Screen};

/// Acompanha a janela que está sendo arrastada.
const FOLLOW: usize = MINE;
const SIDE: f32 = 254.0;
const ROOM: f32 = 74.0;
/// O começo dos números de cada tipo de atalho.
const ARROWS: usize = 20;
const ROOMS: usize = 30;

#[derive(Clone, Copy, PartialEq)]
enum Act {
    Edge(usize),
    Split(usize, bool),
    Join(usize),
    Model(usize),
    New,
    Drop(usize),
    Screen(usize),
    Gap,
    Shift,
    Boot,
    Keep,
    Restore(usize),
    Forget(usize),
    ForgetYes(usize),
    More(usize),
    Update(usize),
}
struct Drag {
    h: HWND,
    /// O tamanho no começo: se mudar, a pessoa está esticando a janela, não levando.
    size: (f32, f32),
    veil: Option<Veil>,
    zones: Vec<Rect>,
    /// A primeira zona, quando se junta várias com Ctrl.
    from: Option<usize>,
    to: Option<Rect>,
}
struct Zones {
    models: Vec<(String, Plan)>,
    /// O modelo de cada tela, pelo nome dela.
    chosen: HashMap<String, usize>,
    screens: Vec<Screen>,
    screen: usize,
    gap: f32,
    shift: bool,
    boot: bool,
    rooms: Vec<Room>,
    drag: Option<Drag>,
    /// De que tamanho eram as janelas antes de entrar numa zona.
    was: HashMap<isize, (Rect, (f32, f32))>,
    ears: Option<Ears>,
    tray: bool,
    /// Atalhos que outro programa já usa.
    taken: usize,
}

fn models() -> Vec<(String, Plan)> {
    use Plan::Whole as W;
    let c = Plan::cut;
    let third = 1.0 / 3.0;
    vec![
        (tr!("Metades").into(), c(true, 0.5, W, W)),
        (tr!("Três colunas").into(), c(true, third, W, c(true, 0.5, W, W))),
        (tr!("Principal e duas").into(), c(true, 0.6, W, c(false, 0.5, W, W))),
        (tr!("Quatro").into(), c(true, 0.5, c(false, 0.5, W, W), c(false, 0.5, W, W))),
        (tr!("Centro largo").into(), c(true, 0.22, W, c(true, 0.7179, W, W))),
        (tr!("Em cima e embaixo").into(), c(false, 0.5, W, W)),
    ]
}
/// O desenho pequeno de um modelo.
fn small(p: &Painter, plan: &Plan, r: Rect, pal: &Palette, on: bool) {
    for z in plan.spaced(r, 3.0) {
        p.fill(z, 3.0, if on { pal.accent.alpha(0.75) } else { pal.dim.alpha(0.4) });
    }
}

impl Zones {
    fn model(&self, s: &Screen) -> usize {
        self.chosen.get(&s.name).copied().unwrap_or(0).min(self.models.len() - 1)
    }
    fn here(&self) -> usize {
        self.screens.get(self.screen).map_or(0, |s| self.model(s))
    }
    /// As zonas de uma tela, em pixels.
    fn zones(&self, s: &Screen) -> Vec<Rect> {
        self.models[self.model(s)].1.spaced(s.work, self.gap * s.k)
    }
    /// A tela de mentira onde se edita.
    fn board(&self, size: (f32, f32)) -> Rect {
        let a = rect(PAD, BAR + 6.0, size.0 - SIDE - PAD * 2.0, size.1 - BAR - 6.0 - 248.0);
        let s = self.screens.get(self.screen).map_or((16.0, 9.0), |s| (s.work.w, s.work.h));
        let a = if self.screens.len() > 1 { rect(a.x, a.y + 40.0, a.w, a.h - 40.0) } else { a };
        let k = (a.w / s.0).min(a.h / s.1);
        rect(a.x + (a.w - s.0 * k) / 2.0, a.y, s.0 * k, s.1 * k)
    }
    fn refresh(&mut self) {
        self.screens = wins::screens();
        self.screen = self.screen.min(self.screens.len().saturating_sub(1));
    }
    fn send(&mut self, h: HWND, to: Rect) {
        if let Some(v) = wins::seen(h) {
            let old = self.was.get(&(h.0 as isize)).filter(|w| w.0 == v).map_or((v.w, v.h), |w| w.1);
            wins::place(h, to);
            if self.was.len() > 200 {
                self.was.retain(|h, _| unsafe { IsWindow(Some(HWND(*h as _))).as_bool() });
            }
            if let Some(v) = wins::seen(h) {
                self.was.insert(h.0 as isize, (v, old));
            }
        }
    }
    /// Atalhos: a zona de um número, ou a vizinha.
    fn hot(&mut self, d: &mut Desk<Self>, id: usize) {
        if id >= ROOMS {
            return self.bring(d, id - ROOMS);
        }
        let Some((h, r)) = wins::front().and_then(|h| Some((h, wins::seen(h)?))) else { return };
        self.refresh();
        let Some(at) = under(&self.screens.iter().map(|s| s.work).collect::<Vec<_>>(), r.cx(), r.cy()) else { return };
        let to = if id < ARROWS {
            self.zones(&self.screens[at]).get(id - 1).copied()
        } else {
            let all: Vec<Rect> = self.screens.iter().flat_map(|s| self.zones(s)).collect();
            let way = [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)][id - ARROWS];
            closest(&all, r).map(|i| {
                // Fora de qualquer zona, a primeira vez só encaixa.
                let (z, off) = (all[i], |z: Rect| (z.x - r.x).abs() + (z.y - r.y).abs() + (z.right() - r.right()).abs() + (z.bottom() - r.bottom()).abs());
                if off(z) > 24.0 { z } else { beside(&all, i, way).map_or(z, |j| all[j]) }
            })
        };
        if let Some(z) = to {
            self.send(h, z);
        }
    }
    fn bring(&mut self, d: &mut Desk<Self>, i: usize) {
        let Some(r) = self.rooms.get(i) else { return };
        let (n, of) = (if cfg!(debug_assertions) { r.all.len() } else { wins::restore(d.hwnd, r) }, r.all.len());
        d.say(if n == of { tr!("{}: tudo no lugar", r.name) } else { tr!("{}: {} de {} janelas estavam abertas", r.name, n, of) });
    }
    fn follow(&mut self, d: &mut Desk<Self>) -> Result<()> {
        let Some(mut g) = self.drag.take() else {
            d.stop(FOLLOW);
            return Ok(());
        };
        let (x, y) = wins::mouse();
        let size = wins::seen(g.h).map_or(g.size, |r| (r.w, r.h));
        let near = |a: f32, b: f32| (a - b).abs() < 3.0;
        // Ao mudar de tela o tamanho também muda; aí o véu já está aberto.
        if g.veil.is_none() && !(near(size.0, g.size.0) && near(size.1, g.size.1)) && !wins::down(VK_SHIFT) {
            d.stop(FOLLOW);
            return Ok(());
        }
        if !wins::down(VK_SHIFT) {
            (g.veil, g.to, g.from) = (None, None, None);
        } else if let Some(s) = under(&self.screens.iter().map(|s| s.work).collect::<Vec<_>>(), x, y).map(|i| self.screens[i].clone()) {
            if g.veil.as_ref().is_none_or(|v| v.screen() != s.work) {
                g.zones = self.zones(&s);
                g.veil = Some(Veil::new(&d.gfx, &d.theme, s.work, s.k, &g.zones)?);
                g.from = None;
            }
            if let (Some(i), Some(v)) = (under(&g.zones, x, y), &g.veil) {
                let first = if wins::down(VK_CONTROL) { *g.from.get_or_insert(i) } else { *g.from.insert(i) };
                let (a, b) = (g.zones[first], g.zones[i]);
                let (l, t) = (a.x.min(b.x), a.y.min(b.y));
                let r = rect(l, t, a.right().max(b.right()) - l, a.bottom().max(b.bottom()) - t);
                v.mark(r, &d.theme)?;
                g.to = Some(r);
            }
        }
        self.drag = Some(g);
        Ok(())
    }
    fn heard(&mut self, d: &mut Desk<Self>) -> Result<()> {
        for (began, h) in wins::moves() {
            let h = HWND(h as _);
            if began {
                if let Some(r) = wins::seen(h).filter(|_| self.shift && wins::plain(h)) {
                    self.refresh();
                    self.drag = Some(Drag { h, size: (r.w, r.h), veil: None, zones: vec![], from: None, to: None });
                    d.timer(FOLLOW, 15);
                }
            } else if let Some(g) = self.drag.take().filter(|g| g.h == h) {
                d.stop(FOLLOW);
                match g.to {
                    Some(z) => self.send(h, z),
                    None => {
                        // Saiu da zona: volta ao tamanho que tinha, embaixo do ponteiro.
                        if let (Some((z, old)), Some(v)) = (self.was.remove(&(h.0 as isize)), wins::seen(h)) {
                            let moved = (v.x - z.x).hypot(v.y - z.y) > 30.0 && (v.w - z.w).abs() < 3.0 && (v.h - z.h).abs() < 3.0;
                            if moved {
                                let x = wins::mouse().0;
                                let part = ((x - v.x) / v.w).clamp(0.0, 1.0);
                                wins::place(h, rect(x - part * old.0, v.y, old.0, old.1));
                            } else if (v.x, v.y) == (z.x, z.y) {
                                self.was.insert(h.0 as isize, (z, old));
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }
    /// Liga os atalhos e o ouvido. Nos testes nada disso mexe no Windows da pessoa.
    fn wire(&mut self, d: &Desk<Self>) {
        if cfg!(debug_assertions) {
            return;
        }
        self.ears = Some(Ears::new(d.hwnd));
        let m = MOD_WIN | MOD_CONTROL | MOD_ALT;
        let arrows = [VK_LEFT, VK_RIGHT, VK_UP, VK_DOWN];
        let keys = (1..=9usize).map(|i| (i, VK_0.0 + i as u16)).chain(arrows.iter().enumerate().map(|(i, k)| (ARROWS + i, k.0))).chain((0..9usize).map(|i| (ROOMS + i, VK_F1.0 + i as u16)));
        self.taken = keys.filter(|(id, k)| unsafe { RegisterHotKey(Some(d.hwnd), *id as i32, m, *k as u32) }.is_err()).count();
    }
    fn show(&mut self, d: &mut Desk<Self>) {
        win::show(d.hwnd);
        if std::mem::take(&mut self.tray) {
            win::tray(d.hwnd, None);
        }
        self.refresh();
        d.paint();
    }
}

impl Program for Zones {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothZones", name: "Zonas", folder: "Smooth Zones", icon: '\u{F0E2}', size: (900.0, 660.0), min: (760.0, 580.0) };

    fn new(d: &mut Desk<Self>) -> Result<Self> {
        let mut all: Vec<(String, Plan)> = d.saved("modelos").unwrap_or("").split('\t').filter_map(|s| s.split_once('|')).filter_map(|(n, p)| Some((n.to_string(), Plan::read(p)?))).collect();
        if all.is_empty() {
            all = models();
        }
        let chosen = d.saved("telas").unwrap_or("").split(';').filter_map(|s| s.rsplit_once(',')).filter_map(|(n, i)| Some((n.to_string(), i.parse().ok()?))).collect();
        let quiet = std::env::args().any(|a| a == boot::QUIET);
        d.late = quiet;
        let mut z = Zones {
            models: all,
            chosen,
            screens: vec![],
            screen: 0,
            gap: d.saved("espaco").and_then(|s| s.parse().ok()).filter(|g| (0.0..=32.0).contains(g)).unwrap_or(8.0),
            shift: d.saved("shift") != Some("0"),
            boot: boot::on(Self::ABOUT.folder),
            rooms: d.saved("arrumacoes").unwrap_or("").split('\t').filter_map(Room::read).collect(),
            drag: None,
            was: HashMap::new(),
            ears: None,
            tray: quiet,
            taken: 0,
        };
        z.refresh();
        // Para ver o véu sem cobrir a tela de ninguém.
        #[cfg(debug_assertions)]
        if std::env::args().any(|a| a == "--veu") {
            let s = Screen { name: "teste".into(), work: rect(-6000.0, 0.0, 1600.0, 900.0), k: 1.0, main: false };
            z.chosen.insert("teste".into(), 2);
            let v = Veil::new(&d.gfx, &d.theme, s.work, s.k, &z.zones(&s))?;
            v.mark(z.zones(&s)[1], &d.theme)?;
            std::mem::forget(v);
        }
        z.wire(d);
        if quiet {
            win::tray(d.hwnd, Some(tr!("Zonas: segure Shift ao arrastar uma janela")));
        }
        Ok(z)
    }
    fn closing(&mut self, d: &mut Desk<Self>) -> bool {
        // Fechar a janela só a esconde: os atalhos continuam valendo.
        if cfg!(debug_assertions) || win::leaving() || self.ears.is_none() {
            return true;
        }
        win::hide(d.hwnd);
        self.tray = true;
        win::tray(d.hwnd, Some(tr!("Zonas: segure Shift ao arrastar uma janela")));
        false
    }
    fn keep(&self) -> Vec<(&'static str, String)> {
        let on = |b: bool| (b as u8).to_string();
        vec![
            ("modelos", self.models.iter().map(|(n, p)| format!("{n}|{}", p.text())).collect::<Vec<_>>().join("\t")),
            ("telas", self.chosen.iter().map(|(n, i)| format!("{n},{i}")).collect::<Vec<_>>().join(";")),
            ("espaco", self.gap.to_string()),
            ("shift", on(self.shift)),
            ("arrumacoes", self.rooms.iter().map(Room::text).collect::<Vec<_>>().join("\t")),
        ]
    }
    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (pal, (w, h)) = (ui.pal, ui.size);
        if self.screens.len() > 1 {
            for i in 0..self.screens.len() {
                let r = rect(PAD + i as f32 * 98.0, BAR + 4.0, 92.0, 30.0);
                let on = i == self.screen;
                p.fill(r, 15.0, if on { pal.accent } else { pal.track });
                p.text(&tr!("Tela {}", i + 1), r, style(12.5, 550, if on { pal.on_accent } else { pal.dim }, Align::Center));
                ui.round(r, 15.0, Act::Screen(i));
            }
        }
        // A tela que se edita.
        let b = self.board(ui.size);
        let plan = &self.models[self.here()].1;
        p.fill(b, 16.0, pal.well);
        p.stroke(b, 16.0, 1.0, pal.line);
        let inside = b.inset(4.0, 4.0);
        for (i, z) in plan.spaced(inside, 6.0).into_iter().enumerate() {
            p.fill(z, 10.0, pal.raised);
            p.stroke(z, 10.0, 1.0, pal.line);
            let tools = z.w >= 104.0 && z.h >= 84.0;
            let c = if tools { z.offset(0.0, -16.0) } else { z };
            p.text(&(i + 1).to_string(), c, style(24.0, 650, pal.text, Align::Center));
            if tools {
                let (x, y) = (z.cx() - 48.0, z.cy() + 8.0);
                let icons = [('\u{E89F}', tr!("Dividir em colunas"), Act::Split(i, true)), ('\u{E90E}', tr!("Dividir em linhas"), Act::Split(i, false)), ('\u{E711}', tr!("Juntar com a vizinha"), Act::Join(i))];
                for (n, (icon, tip, a)) in icons.into_iter().enumerate() {
                    let r = rect(x + n as f32 * 33.0, y, 30.0, 28.0);
                    match a {
                        // Duas metades dizem melhor o que cada corte faz.
                        Act::Split(_, side) => small(p, &Plan::cut(side, 0.5, Plan::Whole, Plan::Whole), r.center(18.0, 15.0), &pal, false),
                        _ => p.icon(icon, r, 11.0, pal.dim),
                    }
                    ui.push_tip(r, a, tip);
                }
            }
        }
        for e in plan.edges(inside) {
            let r = if e.side { rect(e.all.x + e.all.w * e.at - 5.0, e.all.y, 10.0, e.all.h) } else { rect(e.all.x, e.all.y + e.all.h * e.at - 5.0, e.all.w, 10.0) };
            let g = if e.side { r.center(3.0, 34.0) } else { r.center(34.0, 3.0) };
            p.fill(g, 1.5, pal.accent.alpha(0.9));
            ui.drag(r, Act::Edge(e.cut));
        }
        // Os modelos.
        let x = w - SIDE - 2.0;
        let (cw, ch) = ((SIDE - PAD - 8.0) / 2.0, 82.0);
        for (i, (name, plan)) in self.models.iter().enumerate() {
            let r = rect(x + (i % 2) as f32 * (cw + 8.0), BAR + 6.0 + (i / 2) as f32 * (ch + 8.0), cw, ch);
            let on = i == self.here();
            p.fill(r, 12.0, if on { pal.accent.alpha(0.16) } else { pal.card.alpha(pal.card.a * 0.62) });
            p.stroke(r, 12.0, if on { 1.6 } else { 1.0 }, if on { pal.accent } else { pal.line });
            small(p, plan, rect(r.x + 14.0, r.y + 11.0, r.w - 28.0, 42.0), &pal, on);
            p.text(name, rect(r.x + 6.0, r.y + 57.0, r.w - 12.0, 18.0), style(11.0, 550, if on { pal.text } else { pal.dim }, Align::Center));
            ui.round(r, 12.0, Act::Model(i));
        }
        let n = self.models.len();
        if n < 12 {
            let r = rect(x + (n % 2) as f32 * (cw + 8.0), BAR + 6.0 + (n / 2) as f32 * (ch + 8.0), cw, ch);
            if r.bottom() < h - 6.0 {
                p.stroke(r, 12.0, 1.0, pal.line);
                p.icon('\u{E710}', rect(r.x, r.y + 14.0, r.w, 30.0), 15.0, pal.dim);
                p.text(tr!("Novo modelo"), rect(r.x, r.y + 52.0, r.w, 18.0), style(11.0, 550, pal.dim, Align::Center));
                ui.round(r, 12.0, Act::New);
            }
        }
        // Os atalhos, onde sobra lugar.
        let y = h - 116.0;
        if y > BAR + 6.0 + (n.min(11) / 2 + 1) as f32 * (ch + 8.0) {
            p.text(tr!("Win + Ctrl + Alt com"), rect(x + 4.0, y, SIDE, 20.0), style(12.0, 600, pal.dim, Align::Left));
            for (i, (k, what)) in [(tr!("1 a 9"), tr!("leva a janela para a zona")), (tr!("setas"), tr!("leva para a zona ao lado")), (tr!("F1 a F9"), tr!("traz uma arrumação"))].into_iter().enumerate() {
                let y = y + 24.0 + i as f32 * 21.0;
                p.text(k, rect(x + 4.0, y, 54.0, 18.0), style(12.0, 600, pal.text, Align::Left));
                p.text(what, rect(x + 60.0, y, SIDE - 70.0, 18.0), style(12.0, 400, pal.dim, Align::Left));
            }
        }
        // As opções.
        let lw = w - SIDE - PAD * 2.0;
        let y = h - 232.0;
        let t = |s: &str, x: f32, y: f32| p.text(s, rect(x, y, lw, 24.0), style(13.0, 500, pal.text, Align::Left));
        t(tr!("Segurar Shift ao arrastar uma janela mostra as zonas"), PAD + 4.0, y);
        ui.switch(p, PAD + lw - 44.0, y, self.shift, Act::Shift);
        t(tr!("Abrir junto com o Windows, escondido"), PAD + 4.0, y + 32.0);
        ui.switch(p, PAD + lw - 44.0, y + 32.0, self.boot, Act::Boot);
        t(tr!("Espaço entre as janelas"), PAD + 4.0, y + 64.0);
        ui.slider(p, rect(PAD + lw - 196.0, y + 64.0, 150.0, 24.0), self.gap / 32.0, Act::Gap);
        p.text(&format!("{:.0}", self.gap), rect(PAD + lw - 40.0, y + 64.0, 36.0, 24.0), style(12.5, 550, pal.dim, Align::Right));
        // As arrumações.
        let y = h - ROOM - 50.0;
        p.text(tr!("Arrumações guardadas"), rect(PAD + 4.0, y, 300.0, 30.0), style(13.0, 650, pal.text, Align::Left));
        ui.button(p, rect(PAD + lw - 176.0, y, 176.0, 30.0), tr!("Guardar a de agora"), Tone::Plain, Act::Keep);
        let y = h - ROOM - 12.0;
        if self.rooms.is_empty() {
            let r = rect(PAD, y, lw, ROOM);
            p.stroke(r, 12.0, 1.0, pal.line);
            p.text(tr!("Guarde onde estão as janelas agora e traga tudo de volta com um clique"), r, style(12.5, 400, pal.dim, Align::Center));
        }
        let each = 184.0;
        for (i, r) in self.rooms.iter().enumerate() {
            let c = rect(PAD + i as f32 * (each + 8.0), y, each, ROOM);
            if c.right() > PAD + lw + 1.0 {
                break;
            }
            ui.card(p, c);
            ui.round(c, 16.0, Act::Restore(i));
            p.text(&r.name, rect(c.x + 14.0, c.y + 10.0, each - 54.0, 20.0), style(13.0, 600, pal.text, Align::Left));
            let who: Vec<String> = r.programs().into_iter().map(|(n, k)| if k > 1 { format!("{n} ({k})") } else { n }).collect();
            p.text(&who.join(", "), rect(c.x + 14.0, c.y + 30.0, each - 28.0, 16.0), style(11.0, 400, pal.dim, Align::Left));
            p.text(&format!("Win+Ctrl+Alt+F{}", i + 1), rect(c.x + 14.0, c.y + 49.0, each - 28.0, 16.0), style(11.0, 400, pal.faint, Align::Left));
            ui.icon(p, rect(c.right() - 36.0, c.y + 6.0, 28.0, 28.0), '\u{E712}', false, "", Act::More(i));
        }
    }
    fn drag(&mut self, d: &mut Desk<Self>, a: Act, at: (f32, f32), end: bool) -> Result<()> {
        match a {
            Act::Edge(i) => {
                let inside = self.board(d.size).inset(4.0, 4.0);
                let m = self.here();
                let plan = &mut self.models[m].1;
                if let Some(e) = plan.edges(inside).into_iter().find(|e| e.cut == i) {
                    plan.slide(i, if e.side { (at.0 - e.all.x) / e.all.w } else { (at.1 - e.all.y) / e.all.h });
                }
            }
            Act::Gap => {
                let lw = d.size.0 - SIDE - PAD * 2.0;
                self.gap = ((at.0 - (PAD + lw - 196.0)) / 150.0 * 32.0).clamp(0.0, 32.0).round();
            }
            _ => {}
        }
        if end {
            d.store();
        }
        d.paint();
        Ok(())
    }
    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        let m = self.here();
        match a {
            Act::Split(i, side) => {
                if !self.models[m].1.split(i, side) {
                    d.say(tr!("Até {} zonas por tela", MOST));
                }
            }
            Act::Join(i) => self.models[m].1.join(i),
            Act::Model(i) => {
                if let Some(s) = self.screens.get(self.screen) {
                    self.chosen.insert(s.name.clone(), i);
                }
            }
            Act::New => {
                let n = (1..).find(|n| !self.models.iter().any(|m| m.0 == tr!("Meu {}", n))).unwrap_or(1);
                self.models.push((tr!("Meu {}", n), self.models[m].1.clone()));
                return self.act(d, Act::Model(self.models.len() - 1));
            }
            Act::Drop(i) => {
                if self.models.len() > 1 {
                    self.models.remove(i);
                    for c in self.chosen.values_mut().filter(|c| **c >= i) {
                        *c = c.saturating_sub(1);
                    }
                }
            }
            Act::Screen(i) => self.screen = i,
            Act::Shift => self.shift = !self.shift,
            Act::Boot => {
                if boot::set(Self::ABOUT.folder, !self.boot) {
                    self.boot = !self.boot;
                } else {
                    d.say(tr!("O Windows não deixou mudar isto"));
                }
            }
            Act::Keep => {
                let n = (1..).find(|n| !self.rooms.iter().any(|r| r.name == tr!("Arrumação {}", n))).unwrap_or(1);
                if self.rooms.len() >= 9 {
                    d.say(tr!("Cabem 9 arrumações; apague uma antes"));
                    return Ok(());
                }
                self.rooms.push(now(d, tr!("Arrumação {}", n)));
                d.say(tr!("Guardada"));
            }
            Act::Update(i) => {
                let name = self.rooms[i].name.clone();
                self.rooms[i] = now(d, name);
                d.say(tr!("Guardada de novo"));
            }
            Act::Restore(i) => self.bring(d, i),
            Act::More(i) => {
                let item = |icon, text, red, act| Row::Item(Item { icon, text, keys: "", on: true, red, act });
                let at = d.mouse.unwrap_or_default();
                return d.menu(at, &[item('\u{E7C4}', tr!("Trazer de volta"), false, Act::Restore(i)), item('\u{E74E}', tr!("Trocar pela de agora"), false, Act::Update(i)), Row::Line, item('\u{E74D}', tr!("Apagar"), true, Act::Forget(i))]);
            }
            Act::Forget(i) => {
                let r = vec![Reply { text: tr!("Apagar"), tone: Tone::Red, act: Some(Act::ForgetYes(i)) }, Reply { text: tr!("Cancelar"), tone: Tone::Plain, act: None }];
                return d.ask(tr!("Apagar “{}”?", self.rooms[i].name), tr!("As janelas não mudam de lugar."), r);
            }
            Act::ForgetYes(i) => {
                self.rooms.remove(i);
            }
            Act::Edge(_) | Act::Gap => {}
        }
        d.store();
        d.paint();
        Ok(())
    }
    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        match e {
            Ev::Wake => self.heard(d)?,
            Ev::Timer(FOLLOW) => self.follow(d)?,
            Ev::Hot(id) => self.hot(d, id),
            Ev::Display | Ev::Settings => {
                self.refresh();
                d.paint();
            }
            Ev::Tray(false) | Ev::Drop => {
                win::dropped();
                self.show(d);
            }
            Ev::Tray(true) => d.modal(|h| win::tray_menu(h, &[tr!("Abrir as zonas"), tr!("Sair")]), |app, d, i| {
                match i {
                    Some(0) => app.show(d),
                    Some(_) => {
                        win::tray(d.hwnd, None);
                        unsafe { PostQuitMessage(0) };
                    }
                    None => {}
                }
                Ok(())
            }),
            Ev::Menu(x, y) => {
                let at = (x as f32 / d.k, y as f32 / d.k);
                let (cw, ch) = ((SIDE - PAD - 8.0) / 2.0 + 8.0, 90.0);
                let (c, l) = ((at.0 - (d.size.0 - SIDE - 2.0)) / cw, (at.1 - BAR - 6.0) / ch);
                if c >= 0.0 && l >= 0.0 && c < 2.0 {
                    let i = l as usize * 2 + c as usize;
                    if i < self.models.len() && self.models.len() > 1 {
                        return d.menu(at, &[Row::Item(Item { icon: '\u{E74D}', text: tr!("Apagar o modelo"), keys: "", on: true, red: true, act: Act::Drop(i) })]);
                    }
                }
            }
            Ev::Active(true) if self.taken > 0 => {
                d.say(tr!("{} atalhos já são de outro programa", self.taken));
                self.taken = 0;
            }
            _ => {}
        }
        Ok(())
    }
}
/// Nos testes, janelas de mentira: as da pessoa não são lidas.
fn now(d: &Desk<Zones>, name: String) -> Room {
    if cfg!(debug_assertions) {
        return Room::read(&format!("{name}|Smooth Files,A,1,T,0,0,0.5,1,0;Smooth Notes,B,2,T,0.5,0,0.5,0.5,0;Smooth Notes,B,3,T,0.5,0.5,0.5,0.5,0")).unwrap();
    }
    wins::now(d.hwnd, name)
}

fn main() {
    if win::hand_over(Zones::ABOUT.class, None) {
        return;
    }
    shell::run::<Zones>();
}
