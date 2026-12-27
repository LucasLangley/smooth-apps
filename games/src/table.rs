//! A mesa do FreeCell e a do Spider: onde cada carta fica, e como se leva uma à outra.
use crate::cards::{Card, Dice};
use crate::rows::{Game, Spot};
use crate::{clock, dice, face, Act, App, At, ROOM, TOP};
use smooth_base::shell::{Desk, Tone, Ui, BAR, PAD};
use smooth_base::{style, tr};
use smooth_compose::glass::{go, put};
use smooth_compose::{Align, Layer, Painter};
use smooth_shapes::rect;
use std::time::Duration;
use windows::core::{h, Result};
use windows::UI::Composition::ContainerVisual;
use windows_numerics::Vector3;

struct Hand {
    from: Spot,
    at: usize,
    cards: Vec<Card>,
    start: At,
    mouse: At,
    moved: bool,
}
pub struct Stage {
    hold: ContainerVisual,
    cards: Vec<Layer>,
    shown: Vec<Option<(bool, bool)>>,
    spot: Vec<At>,
    cw: f32,
}
pub fn stage(d: &Desk<App>, n: usize) -> Result<Stage> {
    let hold = d.gfx.compositor.CreateContainerVisual()?;
    let cards = (0..n).map(|_| d.gfx.layer()).collect::<Result<Vec<_>>>()?;
    hold.SetIsVisible(false)?;
    d.back.Children()?.InsertAtTop(&hold)?;
    Ok(Stage { hold, cards, shown: vec![None; n], spot: vec![(0.0, 0.0); n], cw: 0.0 })
}
pub struct Table {
    pub game: Game,
    pub past: Vec<Game>,
    pub secs: u32,
    pub wins: u32,
    pub best: u32,
    pub hint: Vec<Card>,
    hand: Option<Hand>,
    pub climb: bool,
    pub stage: Stage,
}
impl Table {
    pub fn new(d: &Desk<App>, spider: bool, suits: u8, saved: Option<Game>, secs: u32, wins: u32, best: u32) -> Result<Table> {
        let kept = saved.is_some();
        let game = saved.unwrap_or_else(|| Game::new(&mut dice(), spider, suits));
        Ok(Table { game, past: vec![], secs: if kept { secs } else { 0 }, wins, best, hint: vec![], hand: None, climb: false, stage: stage(d, if spider { 104 } else { 52 })? })
    }
    /// Largura da carta, passo entre colunas e onde começa a mesa.
    fn sizes(&self, size: At) -> (f32, f32, f32) {
        let n = self.game.cols.len() as f32;
        let (w, h) = (size.0 - 2.0 * PAD - 24.0, size.1 - TOP - PAD - 8.0);
        let gap = if self.game.spider { 1.1 } else { 1.14 };
        let cw = (w / (n * gap)).min(h / 4.1 / 1.4).clamp(40.0, 124.0).floor();
        (cw, cw * gap, ((size.0 - cw * (gap * (n - 1.0) + 1.0)) / 2.0).round())
    }
    fn place(&self, size: At, p: Spot, i: usize) -> At {
        let (cw, step, x) = self.sizes(size);
        let ch = cw * 1.4;
        match p {
            Spot::Cell(c) => (x + step * c as f32, TOP + 6.0),
            Spot::Base(b) => (x + step * (4 + b) as f32, TOP + 6.0),
            // As distribuições que restam, uma ao lado da outra.
            Spot::Stock => (x + step * 9.0 - (i / 10) as f32 * cw * 0.2, TOP + 6.0),
            Spot::Done(n) => (x + n as f32 * cw * 0.42, TOP + 6.0),
            Spot::Col(t) => {
                let top = TOP + 6.0 + ch + 18.0;
                let v = &self.game.cols[t];
                let (down, up) = (v.iter().filter(|c| !c.1).count() as f32, v.iter().filter(|c| c.1).count() as f32);
                let (room, open) = (size.1 - PAD - 6.0 - top - ch, (up - 1.0).max(0.0) * ch * 0.25);
                let shut = ((room - open) / down.max(1.0)).clamp(ch * 0.04, ch * 0.11);
                let open = ch * 0.25 * ((room - down * shut) / open.max(1.0)).min(1.0);
                (x + step * t as f32, top + v[..i.min(v.len())].iter().map(|c| if c.1 { open } else { shut }).sum::<f32>())
            }
        }
    }
    fn spread(&self, size: At) -> Vec<(Card, At, bool)> {
        let g = &self.game;
        let mut v = vec![];
        v.extend(g.stock.iter().enumerate().map(|(i, c)| (*c, self.place(size, Spot::Stock, i), false)));
        for (n, r) in g.done.iter().enumerate() {
            v.extend(r.iter().map(|c| (*c, self.place(size, Spot::Done(n), 0), true)));
        }
        v.extend((0..4).filter_map(|c| Some((g.cells[c]?, self.place(size, Spot::Cell(c), 0), true))));
        for b in 0..4 {
            v.extend(g.base[b].iter().map(|c| (*c, self.place(size, Spot::Base(b), 0), true)));
        }
        for t in 0..g.cols.len() {
            v.extend(g.cols[t].iter().enumerate().map(|(i, c)| (c.0, self.place(size, Spot::Col(t), i), c.1)));
        }
        v
    }
    pub fn hide(&self) -> Result<()> {
        self.stage.hold.SetIsVisible(false)
    }
    /// Leva cada carta ao seu lugar. `dealt`: saindo do monte, uma depois da outra.
    pub fn settle(&mut self, d: &Desk<App>, glide: bool, dealt: bool) -> Result<()> {
        self.stage.hold.SetIsVisible(true)?;
        let (cw, ..) = self.sizes(d.size);
        let (k, pal) = (d.k, d.theme.pal);
        if self.stage.cw != cw {
            self.stage.cw = cw;
            self.stage.shown.fill(None);
        }
        let on = d.theme.motion.sink().filter(|_| glide || dealt);
        let all = self.spread(d.size);
        let from = if self.game.spider { self.place(d.size, Spot::Stock, 0) } else { ((d.size.0 - cw) / 2.0, TOP + 6.0) };
        let px = |v: f32| ((v - ROOM) * k).round();
        let mut late = 0;
        for (c, at, up) in &all {
            let i = *c as usize;
            let (want, was) = ((*up, self.hint.contains(c)), self.stage.shown[i]);
            let l = &self.stage.cards[i];
            if was != Some(want) || l.stale() {
                let f = self.game.face(*c);
                l.paint(cw + 2.0 * ROOM, cw * 1.4 + 2.0 * ROOM, k, |p| face(p, &pal, f, cw, want.0, want.1))?;
                l.visual.SetCenterPoint(Vector3 { X: (cw / 2.0 + ROOM) * k, Y: 0.0, Z: 0.0 })?;
                if was.is_some_and(|w| w.0 != want.0) && glide {
                    go(&l.visual, h!("Scale.X"), Some(0.1), 1.0, on, Duration::ZERO)?;
                }
                self.stage.shown[i] = Some(want);
            }
            let (x, y) = (px(at.0), px(at.1));
            if dealt && at.1 > from.1 + 1.0 {
                let wait = Duration::from_millis(if self.game.spider { 14 } else { 18 } * late as u64);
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
    fn under(&self, size: At, at: At) -> Option<(Spot, usize)> {
        let cw = self.sizes(size).0;
        let on = |p: Spot, i: usize| {
            let o = self.place(size, p, i);
            rect(o.0, o.1, cw, cw * 1.4).contains(at.0, at.1)
        };
        for t in 0..self.game.cols.len() {
            if let Some(i) = (0..self.game.cols[t].len()).rev().find(|i| on(Spot::Col(t), *i)) {
                return Some((Spot::Col(t), i));
            }
        }
        if self.game.spider {
            return (0..self.game.stock.len()).step_by(10).any(|i| on(Spot::Stock, i)).then_some((Spot::Stock, 0));
        }
        (0..4).flat_map(|n| [Spot::Cell(n), Spot::Base(n)]).find(|p| on(*p, 0)).map(|p| (p, 0))
    }
    pub fn play(&mut self, d: &mut Desk<App>, f: impl FnOnce(&mut Game) -> bool) -> Result<bool> {
        let was = self.game.clone();
        let done = f(&mut self.game);
        if done {
            self.past.push(was);
            self.hint.clear();
            if self.game.won() {
                self.climb = false;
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
    pub fn stock(&mut self, d: &mut Desk<App>) -> Result<()> {
        if self.game.stock.is_empty() {
            return Ok(());
        }
        if !self.play(d, Game::deal)? {
            d.say(tr!("Há uma coluna vazia"));
        }
        Ok(())
    }
    pub fn deal(&mut self, d: &mut Desk<App>) -> Result<()> {
        let mut c = dice();
        if cfg!(debug_assertions) && !self.past.is_empty() {
            c = Dice(self.past.len() as u64);
        }
        self.game = Game::new(&mut c, self.game.spider, self.game.suits);
        self.past.clear();
        (self.secs, self.hint, self.hand, self.climb) = (0, vec![], None, false);
        self.settle(d, true, true)?;
        d.paint();
        Ok(())
    }
    pub fn undo(&mut self, d: &mut Desk<App>) -> Result<()> {
        if let Some(mut g) = self.past.pop().filter(|_| !self.climb) {
            g.moves = self.game.moves + 1;
            self.game = g;
            self.hint.clear();
            self.settle(d, true, false)?;
        }
        Ok(())
    }
    pub fn show_hint(&mut self, d: &mut Desk<App>) -> Result<()> {
        let h = self.game.hint();
        self.hint = match h {
            Some((Spot::Stock, ..)) => self.game.stock.last().copied().into_iter().collect(),
            Some((p, i, to)) => {
                let mut v = self.game.grab(p, i).unwrap_or_default();
                // E a carta que as recebe.
                if let Spot::Col(t) = to {
                    v.extend(self.game.cols[t].last().map(|c| c.0));
                }
                v
            }
            None => vec![],
        };
        if h.is_none() {
            d.say(tr!("Não há mais jogadas."));
        }
        self.settle(d, true, false)
    }
    pub fn placed(&mut self, d: &Desk<App>, on: bool) -> Result<()> {
        self.hand = None;
        self.stage.shown.fill(None);
        if on { self.settle(d, false, false) } else { self.hide() }
    }
    pub fn draw(&self, p: &mut Painter, ui: &mut Ui<Act>) {
        let ((w, h), pal, g) = (ui.size, ui.pal, &self.game);
        let (cw, ..) = self.sizes(ui.size);
        let won = g.won();
        let s = format!("{}   ·   {}", clock(self.secs), if g.moves == 1 { tr!("1 jogada").to_string() } else { tr!("{} jogadas", g.moves) });
        p.text(&s, rect(PAD + 6.0, BAR, 220.0, 38.0), style(13.0, 600, pal.dim, Align::Left));
        ui.button(p, rect(w - PAD - 90.0, BAR + 1.0, 90.0, 36.0), tr!("Novo"), Tone::Accent, Act::New);
        let mut x = w - PAD - 90.0 - 8.0;
        if g.spider {
            x -= 264.0;
            ui.choice(p, rect(x, BAR, 264.0, 38.0), &[(tr!("1 naipe"), Act::Suits(1)), (tr!("2 naipes"), Act::Suits(2)), (tr!("4 naipes"), Act::Suits(4))], [1, 2, 4].iter().position(|n| *n == g.suits).unwrap_or(0));
        }
        x -= 78.0;
        if !won {
            ui.icon(p, rect(x + 36.0, BAR + 2.0, 34.0, 34.0), '\u{EA80}', false, tr!("Dica (H)"), Act::Hint);
            let r = rect(x, BAR + 2.0, 34.0, 34.0);
            if self.past.is_empty() { p.icon('\u{E7A7}', r, 14.0, pal.faint) } else { ui.icon(p, r, '\u{E7A7}', false, tr!("Desfazer (Ctrl+Z)"), Act::Undo) }
        }
        let slot = |p: &Painter, at: At, s: &str| {
            let r = rect(at.0, at.1, cw, cw * 1.4);
            p.stroke(r, cw * 0.09, 1.4, pal.line);
            p.text(s, r, style(cw * 0.42, 500, pal.faint.alpha(pal.faint.a * 0.5), Align::Center));
        };
        if !g.spider {
            for n in 0..4 {
                if g.cells[n].is_none() {
                    slot(p, self.place(ui.size, Spot::Cell(n), 0), "");
                }
                if g.base[n].is_empty() {
                    slot(p, self.place(ui.size, Spot::Base(n), 0), "A");
                }
            }
        } else if !won {
            let at = self.place(ui.size, Spot::Done(0), 0);
            if g.done.is_empty() {
                slot(p, at, "");
                p.text(tr!("As sequências do rei ao ás, do mesmo naipe, vêm para cá."), rect(at.0 + cw + 16.0, at.1, w * 0.42, cw * 1.4), style(13.0, 450, pal.faint, Align::Left));
            }
        }
        for t in (0..g.cols.len()).filter(|t| g.cols[*t].is_empty() && !won) {
            slot(p, self.place(ui.size, Spot::Col(t), 0), "");
        }
        ui.drag(rect(0.0, TOP, w, h - TOP), Act::Table);
        if won {
            let y = TOP + cw * 1.4 + 60.0;
            p.text(tr!("Você ganhou!"), rect(0.0, y, w, 44.0), style(30.0, 700, pal.text, Align::Center));
            let s = if self.wins == 1 { tr!("Melhor tempo {}  ·  1 vitória", clock(self.best)) } else { tr!("Melhor tempo {}  ·  {} vitórias", clock(self.best), self.wins) };
            p.text(&s, rect(0.0, y + 48.0, w, 24.0), style(14.0, 500, pal.dim, Align::Center));
            ui.button(p, rect(w / 2.0 - 80.0, y + 92.0, 160.0, 42.0), tr!("Jogar de novo"), Tone::Accent, Act::Fresh);
        } else if g.open() && !self.climb {
            ui.button(p, rect(w / 2.0 - 80.0, h - PAD - 46.0, 160.0, 42.0), tr!("Terminar"), Tone::Accent, Act::Finish);
        }
    }
    pub fn drag(&mut self, d: &mut Desk<App>, at: At, end: bool) -> Result<()> {
        if self.climb {
            return Ok(());
        }
        let (cw, ..) = self.sizes(d.size);
        let Some(mut hand) = self.hand.take() else {
            if end {
                return Ok(());
            }
            let Some((p, i)) = self.under(d.size, at) else { return Ok(()) };
            let cards = self.game.grab(p, i).unwrap_or_default();
            self.hand = Some(Hand { from: p, at: i, cards, start: self.place(d.size, p, i), mouse: at, moved: false });
            return Ok(());
        };
        let (dx, dy) = (at.0 - hand.mouse.0, at.1 - hand.mouse.1);
        if !hand.moved && dx.hypot(dy) >= 5.0 && !hand.cards.is_empty() {
            hand.moved = true;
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
            if from == Spot::Stock {
                self.stock(d)?;
            } else if let Some(to) = self.game.best(from, i) {
                self.play(d, |g| g.shift(from, i, to))?;
            }
            return Ok(());
        }
        let r = rect(hand.start.0 + dx, hand.start.1 + dy, cw, cw * 1.4);
        let all = (0..4).flat_map(|n| [Spot::Base(n), Spot::Cell(n)]).chain((0..self.game.cols.len()).map(Spot::Col));
        let to = all
            .filter(|p| *p != from && self.game.fits(&hand.cards, *p))
            .map(|p| {
                let o = self.place(d.size, p, if let Spot::Col(t) = p { self.game.cols[t].len().max(1) - 1 } else { 0 });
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
}
