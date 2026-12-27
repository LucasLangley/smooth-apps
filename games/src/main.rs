//! Jogos: Paciência, FreeCell, Spider e Campo minado.
#![windows_subsystem = "windows"]
mod cards;
mod mines;
mod rows;
mod table;

use cards::{rank, red, suit, Card, Deal, Dice, Pile};
use mines::{Field, State};
use smooth_base::shell::{self, About, Desk, Program, Reply, Tone, Ui, BAR, MINE, PAD};
use smooth_base::win::{self, Ev};
use smooth_base::{style, tr};
use smooth_compose::glass::{go, put};
use smooth_compose::{Align, Layer, Painter};
use smooth_shapes::color::{rgb, Color, Palette};
use smooth_shapes::{rect, Rect};
use rows::{Game, Spot};
use std::time::Duration;
use table::Table;
use windows::core::{h, Result};
use windows::Win32::Security::Cryptography::{BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::UI::Composition::ContainerVisual;
use windows_numerics::Vector3;

type At = (f32, f32);
#[derive(Clone, Copy, PartialEq)]
enum Act {
    Page(usize),
    New,
    Fresh,
    Undo,
    Hint,
    Three(bool),
    Suits(u8),
    SuitsNow(u8),
    Finish,
    Table,
    Level(usize),
    Cell(usize),
}
/// A página do Campo minado.
const MINES: usize = 3;
const TICK: usize = MINE;
const CLIMB: usize = MINE + 1;
const TOP: f32 = BAR + 50.0;
/// Folga em volta da carta, para a sombra.
const ROOM: f32 = 6.0;

struct Hand {
    from: Pile,
    at: usize,
    cards: Vec<Card>,
    start: At,
    mouse: At,
    moved: bool,
}
struct Stage {
    hold: ContainerVisual,
    cards: Vec<Layer>,
    /// O que cada camada mostra: virada, e com a luz da dica.
    shown: Vec<Option<(bool, bool)>>,
    spot: Vec<At>,
    cw: f32,
}
struct App {
    /// 0 Paciência, 1 FreeCell, 2 Spider, 3 Campo minado.
    page: usize,
    rows: [Table; 2],
    deal: Deal,
    past: Vec<Deal>,
    secs: u32,
    wins: u32,
    best: u32,
    /// As cartas que a dica acende.
    hint: Vec<Card>,
    hand: Option<Hand>,
    climb: bool,
    stage: Stage,
    field: Field,
    level: usize,
    time: u32,
    bests: [u32; 3],
    at: Option<usize>,
    active: bool,
    demo: bool,
}
fn dice() -> Dice {
    let mut b = [0u8; 8];
    let _ = unsafe { BCryptGenRandom(None, &mut b, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
    Dice(if cfg!(debug_assertions) { std::env::args().skip_while(|a| a != "--semente").nth(1).and_then(|s| s.parse().ok()).unwrap_or(11) } else { u64::from_le_bytes(b) })
}
fn stage(d: &Desk<App>) -> Result<Stage> {
    let hold = d.gfx.compositor.CreateContainerVisual()?;
    let cards = (0..52).map(|_| d.gfx.layer()).collect::<Result<Vec<_>>>()?;
    d.back.Children()?.InsertAtTop(&hold)?;
    Ok(Stage { hold, cards, shown: vec![None; 52], spot: vec![(0.0, 0.0); 52], cw: 0.0 })
}
fn clock(s: u32) -> String {
    format!("{}:{:02}", s / 60, s % 60)
}
const SIGNS: [&str; 4] = ["\u{2660}\u{FE0E}", "\u{2665}\u{FE0E}", "\u{2666}\u{FE0E}", "\u{2663}\u{FE0E}"];
fn sign(c: Card) -> &'static str {
    ["A", "2", "3", "4", "5", "6", "7", "8", "9", "10", "J", "Q", "K"][rank(c) as usize]
}
/// Uma carta de largura `w`, com a folga da sombra em volta.
fn face(p: &Painter, pal: &Palette, c: Card, w: f32, up: bool, lit: bool) {
    let (h, q) = (w * 1.4, w * 0.09);
    let r = rect(ROOM, ROOM, w, h);
    for i in 1..4 {
        let e = i as f32 * 1.2;
        p.fill(rect(r.x - e, r.y - e + 1.5, r.w + 2.0 * e, r.h + 2.0 * e), q + e, Color::BLACK.alpha(0.07));
    }
    if up {
        let ink = if red(c) { rgb(0xd3344a) } else { rgb(0x1d2027) };
        p.fill(r, q, rgb(0xfbfbfd));
        p.stroke(r, q, 1.0, Color::BLACK.alpha(0.14));
        let s = w * 0.245;
        p.text(sign(c), rect(r.x + w * 0.07, r.y + w * 0.025, w * 0.5, s * 1.2), style(s, 700, ink, Align::Left));
        p.text(SIGNS[suit(c)], rect(r.right() - w * 0.40, r.y + w * 0.025, w * 0.33, s * 1.2), style(s * 0.95, 400, ink, Align::Right));
        p.text(SIGNS[suit(c)], rect(r.x, r.y + h * 0.30, w, h * 0.62), style(w * 0.62, 400, ink, Align::Center));
    } else {
        p.fill(r, q, pal.accent.mix(Color::BLACK, 0.18));
        p.stroke(r.inset(w * 0.07, w * 0.07), q * 0.6, 1.4, Color::WHITE.alpha(0.55));
        p.oval(rect(r.cx() - w * 0.17, r.cy() - w * 0.17, w * 0.34, w * 0.34), 1.6, Color::WHITE.alpha(0.55));
        p.oval(rect(r.cx() - w * 0.08, r.cy() - w * 0.08, w * 0.16, w * 0.16), 0.0, Color::WHITE.alpha(0.55));
    }
    if lit {
        p.stroke(r.inset(1.0, 1.0), q, 3.0, pal.accent);
    }
}
/// Largura da carta e onde começa a mesa, para este tamanho de janela.
fn sizes(size: At) -> (f32, f32) {
    let (w, h) = (size.0 - 2.0 * PAD - 24.0, size.1 - TOP - PAD - 8.0);
    let cw = (w / 7.96).min(h / 4.1 / 1.4).clamp(40.0, 124.0).floor();
    (cw, ((size.0 - cw * 7.96) / 2.0).round())
}
impl App {
    /// A mesa do FreeCell ou do Spider, se é uma delas que está à vista.
    fn table(&mut self) -> Option<&mut Table> {
        self.rows.get_mut(self.page.checked_sub(1)?)
    }
    fn place(&self, size: At, p: Pile, i: usize) -> At {
        let (cw, x) = sizes(size);
        let (step, ch) = (cw * 1.16, cw * 1.4);
        match p {
            Pile::Stock => (x, TOP + 6.0),
            Pile::Waste => {
                // As três últimas à vista, em leque.
                let back = self.deal.waste.len().max(1) - 1 - i.min(self.deal.waste.len().max(1) - 1);
                let shown = self.deal.waste.len().clamp(1, 3) - 1;
                (x + step + (shown - back.min(shown)) as f32 * cw * 0.3, TOP + 6.0)
            }
            Pile::Base(b) => (x + step * (3 + b) as f32, TOP + 6.0),
            Pile::Table(t) => {
                let top = TOP + 6.0 + ch + 18.0;
                let v = &self.deal.table[t];
                let (down, up) = (v.iter().filter(|c| !c.1).count() as f32, v.iter().filter(|c| c.1).count() as f32);
                // Numa coluna comprida demais, apertam primeiro as viradas para baixo.
                let (room, open) = (size.1 - PAD - 6.0 - top - ch, (up - 1.0).max(0.0) * ch * 0.25);
                let shut = ((room - open) / down.max(1.0)).clamp(ch * 0.05, ch * 0.12);
                let open = ch * 0.25 * ((room - down * shut) / open.max(1.0)).min(1.0);
                let y: f32 = v[..i.min(v.len())].iter().map(|c| if c.1 { open } else { shut }).sum();
                (x + step * t as f32, top + y)
            }
        }
    }
    /// Todas as cartas, das de baixo para as de cima, com o lugar de cada uma.
    fn spread(&self, size: At) -> Vec<(Card, At, bool)> {
        let d = &self.deal;
        let mut v = vec![];
        v.extend(d.stock.iter().map(|c| (*c, self.place(size, Pile::Stock, 0), false)));
        v.extend(d.waste.iter().enumerate().map(|(i, c)| (*c, self.place(size, Pile::Waste, i), true)));
        for b in 0..4 {
            v.extend(d.base[b].iter().map(|c| (*c, self.place(size, Pile::Base(b), 0), true)));
        }
        for t in 0..7 {
            v.extend(d.table[t].iter().enumerate().map(|(i, c)| (c.0, self.place(size, Pile::Table(t), i), c.1)));
        }
        v
    }
    /// Leva cada carta ao seu lugar. `glide`: deslizando; `dealt`: saindo do monte, uma depois da outra.
    fn settle(&mut self, d: &Desk<Self>, glide: bool, dealt: bool) -> Result<()> {
        self.stage.hold.SetIsVisible(self.page == 0)?;
        for (i, t) in self.rows.iter_mut().enumerate() {
            if self.page == i + 1 { t.settle(d, glide, dealt)? } else { t.hide()? }
        }
        if self.page != 0 {
            return Ok(());
        }
        let (cw, _) = sizes(d.size);
        let (k, pal) = (d.k, d.theme.pal);
        if self.stage.cw != cw {
            self.stage.cw = cw;
            self.stage.shown.fill(None);
        }
        let on = d.theme.motion.sink().filter(|_| glide || dealt);
        let all = self.spread(d.size);
        let from = self.place(d.size, Pile::Stock, 0);
        let px = |v: f32| ((v - ROOM) * k).round();
        let mut late = 0;
        for (c, at, up) in &all {
            let i = *c as usize;
            let (want, was) = ((*up, self.hint.contains(c)), self.stage.shown[i]);
            let l = &self.stage.cards[i];
            if was != Some(want) || l.stale() {
                l.paint(cw + 2.0 * ROOM, cw * 1.4 + 2.0 * ROOM, k, |p| face(p, &pal, *c, cw, want.0, want.1))?;
                l.visual.SetCenterPoint(Vector3 { X: (cw / 2.0 + ROOM) * k, Y: 0.0, Z: 0.0 })?;
                // Virar é abrir de lado, do meio para fora.
                if was.is_some_and(|w| w.0 != want.0) && glide {
                    go(&l.visual, h!("Scale.X"), Some(0.1), 1.0, on, Duration::ZERO)?;
                }
                self.stage.shown[i] = Some(want);
            }
            let table = all.len() - late > 0 && dealt && at.1 > from.1 + 1.0;
            let (x, y) = (px(at.0), px(at.1));
            if table {
                let wait = Duration::from_millis(26 * late as u64);
                late += 1;
                go(&l.visual, h!("Offset.X"), Some(px(from.0)), x, on, wait)?;
                go(&l.visual, h!("Offset.Y"), Some(px(from.1)), y, on, wait)?;
            } else if self.stage.spot[i] != *at || !glide {
                go(&l.visual, h!("Offset.X"), None, x, on, Duration::ZERO)?;
                go(&l.visual, h!("Offset.Y"), None, y, on, Duration::ZERO)?;
            }
        }
        // As que ainda vão andar passam por cima das paradas.
        let mut order: Vec<_> = all.iter().filter(|a| self.stage.spot[a.0 as usize] == a.1).collect();
        order.extend(all.iter().filter(|a| self.stage.spot[a.0 as usize] != a.1));
        self.stack(order.iter().map(|a| a.0))?;
        for (c, at, _) in &all {
            self.stage.spot[*c as usize] = *at;
        }
        Ok(())
    }
    fn stack(&self, order: impl Iterator<Item = Card>) -> Result<()> {
        let v = self.stage.hold.Children()?;
        v.RemoveAll()?;
        order.into_iter().try_for_each(|c| v.InsertAtTop(&self.stage.cards[c as usize].visual))
    }
    /// A carta sob o ponteiro, ou a pilha vazia.
    fn under(&self, size: At, at: At) -> Option<(Pile, usize)> {
        let (cw, _) = sizes(size);
        let on = |p: Pile, i: usize| {
            let o = self.place(size, p, i);
            rect(o.0, o.1, cw, cw * 1.4).contains(at.0, at.1)
        };
        for t in 0..7 {
            if let Some(i) = (0..self.deal.table[t].len()).rev().find(|i| on(Pile::Table(t), *i)) {
                return Some((Pile::Table(t), i));
            }
        }
        if on(Pile::Stock, 0) {
            return Some((Pile::Stock, 0));
        }
        if let Some(i) = self.deal.waste.len().checked_sub(1).filter(|i| on(Pile::Waste, *i)) {
            return Some((Pile::Waste, i));
        }
        (0..4).find(|b| on(Pile::Base(*b), 0)).map(|b| (Pile::Base(b), self.deal.base[b].len().max(1) - 1))
    }
    /// Uma jogada: guarda como estava, faz, e mostra.
    fn play(&mut self, d: &mut Desk<Self>, f: impl FnOnce(&mut Deal) -> bool) -> Result<bool> {
        let was = self.deal.clone();
        let done = f(&mut self.deal);
        if done {
            self.past.push(was);
            self.hint.clear();
            if self.deal.won() {
                self.climb = false;
                d.stop(CLIMB);
                self.wins += 1;
                if self.best == 0 || self.secs < self.best {
                    self.best = self.secs;
                }
                self.past.clear();
            }
        }
        self.settle(d, true, false)?;
        d.paint();
        Ok(done)
    }
    fn deal(&mut self, d: &mut Desk<Self>) -> Result<()> {
        let mut c = Deal::new(&mut dice(), self.deal.three);
        if cfg!(debug_assertions) && !self.past.is_empty() {
            c = Deal::new(&mut Dice(self.past.len() as u64), c.three);
        }
        self.deal = c;
        self.past.clear();
        (self.secs, self.hint, self.hand, self.climb) = (0, vec![], None, false);
        d.stop(CLIMB);
        self.settle(d, true, true)?;
        d.paint();
        Ok(())
    }
    fn grid(&self, size: At) -> (Rect, f32) {
        let (w, h) = (size.0 - 2.0 * PAD, size.1 - TOP - PAD);
        let s = (w / self.field.w as f32).min(h / self.field.h as f32).min(46.0).floor();
        let (a, b) = (s * self.field.w as f32, s * self.field.h as f32);
        (rect(((size.0 - a) / 2.0).round(), (TOP + (h - b) / 2.0).round(), a, b), s)
    }
    fn cell(&self, size: At, at: At) -> Option<usize> {
        let (g, s) = self.grid(size);
        g.contains(at.0, at.1).then(|| (((at.1 - g.y) / s) as usize).min(self.field.h - 1) * self.field.w + (((at.0 - g.x) / s) as usize).min(self.field.w - 1))
    }
    fn open(&mut self, i: usize) {
        self.field.open(i, &mut dice());
        if self.field.state == State::Won {
            let b = &mut self.bests[self.level];
            if *b == 0 || self.time < *b {
                *b = self.time.max(1);
            }
        }
    }
    fn draw_cards(&self, p: &mut Painter, ui: &mut Ui<Act>) {
        let ((w, h), pal) = (ui.size, ui.pal);
        let (cw, _) = sizes(ui.size);
        let won = self.deal.won();
        let s = format!("{}   ·   {}", clock(self.secs), if self.deal.moves == 1 { tr!("1 jogada").to_string() } else { tr!("{} jogadas", self.deal.moves) });
        p.text(&s, rect(PAD + 6.0, BAR, 220.0, 38.0), style(13.0, 600, pal.dim, Align::Left));
        ui.button(p, rect(w - PAD - 90.0, BAR + 1.0, 90.0, 36.0), tr!("Novo"), Tone::Accent, Act::New);
        ui.choice(p, rect(w - PAD - 90.0 - 176.0, BAR, 168.0, 38.0), &[(tr!("Uma carta"), Act::Three(false)), (tr!("Três"), Act::Three(true))], self.deal.three as usize);
        let x = w - PAD - 90.0 - 176.0 - 78.0;
        if !won {
            ui.icon(p, rect(x + 36.0, BAR + 2.0, 34.0, 34.0), '\u{EA80}', false, tr!("Dica (H)"), Act::Hint);
            let r = rect(x, BAR + 2.0, 34.0, 34.0);
            if self.past.is_empty() { p.icon('\u{E7A7}', r, 14.0, pal.faint) } else { ui.icon(p, r, '\u{E7A7}', false, tr!("Desfazer (Ctrl+Z)"), Act::Undo) }
        }
        // Os lugares vazios.
        let slot = |p: &Painter, at: At, s: &str| {
            let r = rect(at.0, at.1, cw, cw * 1.4);
            p.stroke(r, cw * 0.09, 1.4, pal.line);
            p.text(s, r, style(cw * 0.42, 500, pal.faint.alpha(pal.faint.a * 0.5), Align::Center));
        };
        if self.deal.stock.is_empty() {
            let at = self.place(ui.size, Pile::Stock, 0);
            slot(p, at, "");
            if !self.deal.waste.is_empty() {
                p.icon('\u{E72C}', rect(at.0, at.1, cw, cw * 1.4), cw * 0.26, pal.dim);
            }
        }
        for b in (0..4).filter(|b| self.deal.base[*b].is_empty()) {
            slot(p, self.place(ui.size, Pile::Base(b), 0), "A");
        }
        for t in (0..7).filter(|t| self.deal.table[*t].is_empty() && !won) {
            slot(p, self.place(ui.size, Pile::Table(t), 0), "K");
        }
        ui.drag(rect(0.0, TOP, w, h - TOP), Act::Table);
        if won {
            let y = TOP + cw * 1.4 + 60.0;
            p.text(tr!("Você ganhou!"), rect(0.0, y, w, 44.0), style(30.0, 700, pal.text, Align::Center));
            let s = if self.wins == 1 { tr!("Melhor tempo {}  ·  1 vitória", clock(self.best)) } else { tr!("Melhor tempo {}  ·  {} vitórias", clock(self.best), self.wins) };
            p.text(&s, rect(0.0, y + 48.0, w, 24.0), style(14.0, 500, pal.dim, Align::Center));
            ui.button(p, rect(w / 2.0 - 80.0, y + 92.0, 160.0, 42.0), tr!("Jogar de novo"), Tone::Accent, Act::Fresh);
        } else if self.deal.open() && !self.climb {
            ui.button(p, rect(w / 2.0 - 80.0, h - PAD - 46.0, 160.0, 42.0), tr!("Terminar"), Tone::Accent, Act::Finish);
        }
    }
    fn draw_mines(&self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (w, pal, f) = (ui.size.0, ui.pal, &self.field);
        let mut s = tr!("{} minas   ·   {}", f.left(), clock(self.time));
        let c = match f.state {
            State::Won => {
                s = tr!("Você ganhou em {}!   Melhor: {}", clock(self.time), clock(self.bests[self.level]));
                pal.good
            }
            State::Lost(_) => {
                s = tr!("Era uma mina. Tente de novo.").into();
                pal.warn
            }
            _ => pal.dim,
        };
        p.text(&s, rect(PAD + 6.0, BAR, w - 400.0 - 2.0 * PAD, 38.0), style(13.0, 600, c, Align::Left));
        ui.button(p, rect(w - PAD - 90.0, BAR + 1.0, 90.0, 36.0), tr!("Novo"), Tone::Accent, Act::Fresh);
        ui.choice(p, rect(w - PAD - 90.0 - 278.0, BAR, 270.0, 38.0), &[(tr!("Fácil"), Act::Level(0)), (tr!("Médio"), Act::Level(1)), (tr!("Difícil"), Act::Level(2))], self.level);
        let (g, z) = self.grid(ui.size);
        let ink = |n: u8| {
            let c = [0x5b93f5, 0x3fa66b, 0xe5555c, 0x9b6cf0, 0xd98a2e, 0x2fa3a8, 0xc65fa0, 0x8a8f99][(n as usize - 1).min(7)];
            if pal.dark { rgb(c).mix(Color::WHITE, 0.12) } else { rgb(c).mix(Color::BLACK, 0.18) }
        };
        for (i, c) in f.cells.iter().enumerate() {
            let r = rect(g.x + (i % f.w) as f32 * z + 1.0, g.y + (i / f.w) as f32 * z + 1.0, z - 2.0, z - 2.0);
            // Sem frestas para o clique.
            let whole = rect(r.x - 1.0, r.y - 1.0, z, z);
            let q = z * 0.18;
            let lost = matches!(f.state, State::Lost(_));
            if c.open || lost && c.mine && !c.flag {
                p.fill(r, q, if f.state == State::Lost(i) { pal.bad.alpha(0.55) } else { pal.well });
                if c.mine {
                    p.circle(r.cx(), r.cy(), z * 0.19, pal.text);
                    for (a, b) in [(1.0, 0.0), (0.0, 1.0), (0.7, 0.7), (0.7, -0.7)] {
                        let k = z * 0.28;
                        p.line(&[(r.cx() - a * k, r.cy() - b * k), (r.cx() + a * k, r.cy() + b * k)], z * 0.05, pal.text);
                    }
                } else if c.near > 0 {
                    p.text(&c.near.to_string(), r, style(z * 0.5, 700, ink(c.near), Align::Center));
                    if !f.over() {
                        ui.round(whole, q, Act::Cell(i));
                    }
                }
            } else {
                p.fill(r, q, pal.track);
                p.stroke(r, q, 1.0, pal.line);
                if c.flag {
                    let (x, y, k) = (r.cx() - z * 0.10, r.cy(), z * 0.24);
                    p.line(&[(x, y - k), (x, y + k)], z * 0.055, pal.text);
                    p.fill(rect(x, y - k, z * 0.28, z * 0.23), z * 0.05, if lost && !c.mine { pal.faint } else { pal.bad });
                }
                if !f.over() {
                    ui.round(whole, q, Act::Cell(i));
                }
            }
            if self.at == Some(i) {
                p.stroke(r, q, 2.0, pal.accent);
            }
        }
    }
}

impl Program for App {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothGames", name: "Jogos", folder: if cfg!(debug_assertions) { "Smooth Games Teste" } else { "Smooth Games" }, icon: '\u{E7FC}', size: (980.0, 760.0), min: (760.0, 560.0) };
    fn new(d: &mut Desk<Self>) -> Result<Self> {
        let n = |k: &str| d.saved(k).and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
        let arg = |s: &str| std::env::args().any(|a| a == s);
        let demo = cfg!(debug_assertions) && arg("--exemplo");
        let three = d.saved("tres") == Some("1");
        let saved = d.saved("partida").and_then(Deal::read).filter(|c| !demo && !c.won());
        let level = n("nivel").min(2) as usize;
        let table = |k: &str, spider: bool| {
            let g = d.saved(&format!("{k}_partida")).and_then(Game::read).filter(|g| !demo && !g.won() && g.spider == spider);
            let suits = d.saved("naipes").and_then(|s| s.parse().ok()).filter(|n| [1, 2, 4].contains(n)).unwrap_or(1);
            Table::new(d, spider, if spider { suits } else { 4 }, g, n(&format!("{k}_tempo")), n(&format!("{k}_vitorias")), n(&format!("{k}_melhor")))
        };
        let mut a = App {
            page: ["--paciencia", "--freecell", "--spider", "--minas"].iter().position(|s| arg(s)).unwrap_or(match (d.saved("pagina"), n("jogo")) {
                // Até a 1.4 só havia dois jogos, com outra conta.
                (None, 1) => MINES,
                (None, _) => 0,
                (Some(s), _) => s.parse().unwrap_or(0).min(MINES),
            }),
            rows: [table("f", false)?, table("s", true)?],
            secs: if saved.is_some() { n("tempo") } else { 0 },
            deal: saved.unwrap_or_else(|| Deal::new(&mut dice(), three)),
            past: vec![],
            wins: n("vitorias"),
            best: n("melhor"),
            hint: vec![],
            hand: None,
            climb: false,
            stage: stage(d)?,
            field: Field::new(level),
            level,
            time: 0,
            bests: [n("m0"), n("m1"), n("m2")],
            at: None,
            active: true,
            demo,
        };
        if demo {
            // Uma partida pelo meio, para ver a mesa cheia.
            for _ in 0..34 {
                let Some((p, i)) = a.deal.hint() else { break };
                if p == Pile::Stock { a.deal.turn() } else { let to = a.deal.best(p, i).unwrap(); a.deal.shift(p, i, to) };
            }
            a.secs = 154;
            for t in &mut a.rows {
                for _ in 0..if t.game.spider { 46 } else { 17 } {
                    let Some((p, i, to)) = t.game.hint() else { break };
                    if p == Spot::Stock { t.game.deal() } else { t.game.shift(p, i, to) };
                }
                t.secs = 212;
            }
            a.field.open(a.field.cells.len() / 2, &mut dice());
            a.time = 48;
        }
        d.timer(TICK, 1000);
        Ok(a)
    }
    fn keep(&self) -> Vec<(&'static str, String)> {
        if self.demo {
            return vec![];
        }
        let n = |k, v: u32| (k, v.to_string());
        vec![("partida", self.deal.write()), ("tres", (self.deal.three as u8).to_string()), n("tempo", self.secs), n("pagina", self.page as u32), n("vitorias", self.wins), n("melhor", self.best), n("nivel", self.level as u32), n("m0", self.bests[0]), n("m1", self.bests[1]), n("m2", self.bests[2]), ("naipes", self.rows[1].game.suits.to_string()), ("f_partida", self.rows[0].game.write()), n("f_tempo", self.rows[0].secs), n("f_vitorias", self.rows[0].wins), n("f_melhor", self.rows[0].best), ("s_partida", self.rows[1].game.write()), n("s_tempo", self.rows[1].secs), n("s_vitorias", self.rows[1].wins), n("s_melhor", self.rows[1].best)]
    }
    fn placed(&mut self, d: &mut Desk<Self>, fresh: bool) -> Result<()> {
        if fresh {
            self.stage = stage(d)?;
            for t in &mut self.rows {
                t.stage = table::stage(d, if t.game.spider { 104 } else { 52 })?;
            }
        }
        self.hand = None;
        // Outro tema muda a cor do verso.
        self.stage.shown.fill(None);
        for (i, t) in self.rows.iter_mut().enumerate() {
            t.placed(d, self.page == i + 1)?;
        }
        self.settle(d, false, false)
    }
    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let b = ui.bar;
        let r = rect(b.x + 10.0, b.cy() - 18.0, 430.0f32.min(b.w - 10.0), 36.0);
        ui.choice(p, r, &[(tr!("Paciência"), Act::Page(0)), ("FreeCell", Act::Page(1)), ("Spider", Act::Page(2)), (tr!("Campo minado"), Act::Page(3))], self.page);
        match self.page {
            0 => self.draw_cards(p, ui),
            MINES => self.draw_mines(p, ui),
            n => self.rows[n - 1].draw(p, ui),
        }
    }
    fn drag(&mut self, d: &mut Desk<Self>, a: Act, at: At, end: bool) -> Result<()> {
        if a != Act::Table {
            return Ok(());
        }
        if let Some(t) = self.table() {
            return t.drag(d, at, end);
        }
        if self.climb {
            return Ok(());
        }
        let (cw, _) = sizes(d.size);
        let Some(mut hand) = self.hand.take() else {
            if end {
                return Ok(());
            }
            let Some((p, i)) = self.under(d.size, at) else { return Ok(()) };
            let cards = self.deal.grab(p, i).unwrap_or_default();
            let start = self.place(d.size, p, i);
            self.hand = Some(Hand { from: p, at: i, cards, start, mouse: at, moved: false });
            return Ok(());
        };
        let (dx, dy) = (at.0 - hand.mouse.0, at.1 - hand.mouse.1);
        if !hand.moved && dx.hypot(dy) >= 5.0 && !hand.cards.is_empty() {
            hand.moved = true;
            // As que estão na mão passam por cima de tudo.
            let rest: Vec<Card> = self.spread(d.size).iter().map(|c| c.0).filter(|c| !hand.cards.contains(c)).collect();
            self.stack(rest.into_iter().chain(hand.cards.iter().copied()))?;
        }
        if !end {
            if hand.moved {
                for c in &hand.cards {
                    let (v, s) = (&self.stage.cards[*c as usize].visual, self.stage.spot[*c as usize]);
                    put(v, h!("Offset.X"), ((s.0 + dx - ROOM) * d.k).round())?;
                    put(v, h!("Offset.Y"), ((s.1 + dy - ROOM) * d.k).round())?;
                }
            }
            self.hand = Some(hand);
            return Ok(());
        }
        let (from, i) = (hand.from, hand.at);
        if !hand.moved {
            if hand.from == Pile::Stock {
                self.play(d, Deal::turn)?;
            } else if let Some(to) = self.deal.best(from, i) {
                self.play(d, |g| g.shift(from, i, to))?;
            }
            return Ok(());
        }
        // Vai para a pilha em que a carta mais encosta, entre as que a aceitam.
        let r = rect(hand.start.0 + dx, hand.start.1 + dy, cw, cw * 1.4);
        let all = (0..4).map(Pile::Base).chain((0..7).map(Pile::Table));
        let to = all
            .filter(|p| *p != from && self.deal.fits(&hand.cards, *p))
            .map(|p| {
                let n = if let Pile::Table(t) = p { self.deal.table[t].len().max(1) - 1 } else { 0 };
                let o = self.place(d.size, p, n);
                let (w, h) = ((r.right().min(o.0 + cw) - r.x.max(o.0)).max(0.0), (r.bottom().min(o.1 + cw * 1.4) - r.y.max(o.1)).max(0.0));
                (p, w * h)
            })
            .filter(|x| x.1 > cw * cw * 0.12)
            .max_by(|a, b| a.1.total_cmp(&b.1));
        // Fora do lugar de propósito: assim `settle` as leva, para onde forem.
        for c in &hand.cards {
            self.stage.spot[*c as usize] = (-1.0, -1.0);
        }
        self.play(d, |g| to.is_some_and(|t| g.shift(from, i, t.0)))?;
        Ok(())
    }
    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        match a {
            Act::Table => {}
            Act::Page(n) => {
                self.page = n;
                self.settle(d, false, false)?;
            }
            Act::New => {
                let begun = match self.page {
                    0 => self.deal.moves > 4 && !self.deal.won(),
                    MINES => false,
                    n => self.rows[n - 1].game.moves > 4 && !self.rows[n - 1].game.won(),
                };
                if begun {
                    return d.ask(tr!("Começar outra?"), tr!("A partida de agora se perde."), vec![Reply { text: tr!("Começar"), tone: Tone::Accent, act: Some(Act::Fresh) }, Reply { text: tr!("Continuar"), tone: Tone::Plain, act: None }]);
                }
                return self.act(d, Act::Fresh);
            }
            Act::Fresh if self.page == 0 => return self.deal(d),
            Act::Fresh if self.page != MINES => return self.rows[self.page - 1].deal(d),
            Act::Suits(n) | Act::SuitsNow(n) => {
                let t = &mut self.rows[1];
                if t.game.suits == n {
                    return Ok(());
                }
                if matches!(a, Act::Suits(_)) && t.game.moves > 4 && !t.game.won() {
                    return d.ask(tr!("Começar outra?"), tr!("A partida de agora se perde."), vec![Reply { text: tr!("Começar"), tone: Tone::Accent, act: Some(Act::SuitsNow(n)) }, Reply { text: tr!("Continuar"), tone: Tone::Plain, act: None }]);
                }
                t.game.suits = n;
                return t.deal(d);
            }
            Act::Fresh => (self.field, self.time, self.at) = (Field::new(self.level), 0, None),
            Act::Undo if self.page != 0 => {
                if let Some(t) = self.table() {
                    t.undo(d)?;
                }
            }
            Act::Undo => {
                if let Some(mut g) = self.past.pop().filter(|_| !self.climb) {
                    // Voltar também é uma jogada: o número só cresce.
                    (g.moves, g.three) = (self.deal.moves + 1, self.deal.three);
                    self.deal = g;
                    self.hint.clear();
                    self.settle(d, true, false)?;
                }
            }
            Act::Hint if self.page != 0 => {
                if let Some(t) = self.table() {
                    t.show_hint(d)?;
                }
            }
            Act::Hint => {
                let h = self.deal.hint();
                self.hint = match h {
                    Some((Pile::Stock, _)) => self.deal.stock.last().copied().into_iter().collect(),
                    Some((p, i)) => self.deal.grab(p, i).unwrap_or_default(),
                    None => vec![],
                };
                match h {
                    None => d.say(tr!("Não há mais jogadas.")),
                    Some((Pile::Stock, _)) if self.hint.is_empty() => d.say(tr!("Vire o monte de novo.")),
                    _ => {}
                }
                self.settle(d, true, false)?;
            }
            Act::Three(on) => self.deal.three = on,
            Act::Finish => {
                match self.table() {
                    Some(t) => t.climb = true,
                    None => self.climb = true,
                }
                d.timer(CLIMB, 90);
            }
            Act::Level(n) => {
                self.level = n;
                return self.act(d, Act::Fresh);
            }
            Act::Cell(i) => {
                self.at = None;
                self.open(i);
            }
        }
        d.paint();
        Ok(())
    }
    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        match e {
            Ev::Timer(TICK) => {
                // Parado, minimizado ou na outra página, o tempo não corre.
                if !self.active || self.demo {
                    return Ok(());
                }
                let t = match self.page {
                    0 if self.deal.moves > 0 && !self.deal.won() => &mut self.secs,
                    MINES if self.field.state == State::Playing => &mut self.time,
                    n @ 1..MINES if self.rows[n - 1].game.moves > 0 && !self.rows[n - 1].game.won() => &mut self.rows[n - 1].secs,
                    _ => return Ok(()),
                };
                *t += 1;
                d.paint();
            }
            Ev::Timer(CLIMB) => {
                if let Some(t) = self.table().filter(|t| t.climb) {
                    if !t.play(d, Game::finish)? {
                        t.climb = false;
                        d.stop(CLIMB);
                    }
                } else if !self.climb || !self.play(d, Deal::finish)? {
                    self.climb = false;
                    d.stop(CLIMB);
                }
            }
            Ev::Active(on) => self.active = on,
            Ev::Right(x, y) if self.page == MINES => {
                if let Some(i) = self.cell(d.size, (x as f32 / d.k, y as f32 / d.k)) {
                    self.at = None;
                    self.field.flag(i);
                    d.paint();
                }
            }
            Ev::Key(k) => {
                let k = VIRTUAL_KEY(k);
                let ctrl = win::held(VK_CONTROL);
                let lit = self.at.is_some() || !self.hint.is_empty() || self.rows.iter().any(|t| !t.hint.is_empty());
                let to = match k {
                    VK_ESCAPE if lit => {
                        (self.at, self.hint) = (None, vec![]);
                        self.rows.iter_mut().for_each(|t| t.hint.clear());
                        self.settle(d, true, false)?;
                        d.paint();
                        return Ok(());
                    }
                    VK_TAB if ctrl => Act::Page((self.page + if win::held(VK_SHIFT) { 3 } else { 1 }) % 4),
                    VK_F2 => Act::New,
                    VK_N if ctrl => Act::New,
                    VK_Z if ctrl && self.page != MINES => Act::Undo,
                    VK_H if self.page != MINES => Act::Hint,
                    VK_SPACE if self.page == 2 && !self.rows[1].game.won() => {
                        self.rows[1].stock(d)?;
                        return Ok(());
                    }
                    VK_RETURN if self.page == 1 || self.page == 2 => {
                        let t = &mut self.rows[self.page - 1];
                        if t.game.won() {
                            Act::Fresh
                        } else if t.climb {
                            return Ok(());
                        } else if t.game.open() {
                            Act::Finish
                        } else if !cfg!(debug_assertions) {
                            Act::Hint
                        } else {
                            if let Some((p, i, to)) = t.game.hint() {
                                t.play(d, |g| if p == Spot::Stock { g.deal() } else { g.shift(p, i, to) })?;
                            }
                            return Ok(());
                        }
                    }
                    VK_SPACE if self.page == 0 && !self.climb && !self.deal.won() => {
                        self.play(d, Deal::turn)?;
                        return Ok(());
                    }
                    VK_RETURN if self.page == 0 => {
                        if self.deal.won() {
                            Act::Fresh
                        } else if self.deal.open() {
                            Act::Finish
                        } else if !cfg!(debug_assertions) {
                            Act::Hint
                        } else {
                            // Nos testes, faz a jogada da dica.
                            if let Some((p, i)) = self.deal.hint() {
                                self.play(d, |g| if p == Pile::Stock { g.turn() } else { g.best(p, i).is_some_and(|to| g.shift(p, i, to)) })?;
                            }
                            return Ok(());
                        }
                    }
                    VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN if self.page == MINES => {
                        let f = &self.field;
                        self.at = Some(match self.at {
                            None => f.w * (f.h / 2) + f.w / 2,
                            Some(i) => {
                                let (x, y) = (i % f.w, i / f.w);
                                let (x, y) = match k { VK_LEFT => (x.saturating_sub(1), y), VK_RIGHT => ((x + 1).min(f.w - 1), y), VK_UP => (x, y.saturating_sub(1)), _ => (x, (y + 1).min(f.h - 1)) };
                                y * f.w + x
                            }
                        });
                        d.paint();
                        return Ok(());
                    }
                    VK_RETURN | VK_SPACE if self.page == MINES => {
                        match self.at {
                            _ if self.field.over() => return self.act(d, Act::Fresh),
                            Some(i) if k == VK_SPACE => self.field.flag(i),
                            Some(i) => self.open(i),
                            None => {}
                        }
                        d.paint();
                        return Ok(());
                    }
                    _ => return Ok(()),
                };
                return self.act(d, to);
            }
            _ => {}
        }
        Ok(())
    }
}
fn main() {
    if win::hand_over(App::ABOUT.class, None) {
        return;
    }
    shell::run::<App>();
}
