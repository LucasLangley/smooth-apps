//! A folha: desenha as linhas à vista, sabe onde está cada letra e desliza ao rolar.
use crate::doc::{pos, Change, Doc, Pos};
use smooth_base::halo::Halo;
use smooth_base::theme::Theme;
use smooth_base::style;
use smooth_compose::glass::{fade, go, put};
use smooth_compose::parts::Caret;
use smooth_compose::painter::{Para, Type};
use smooth_compose::{Align, Gfx, Layer};
use smooth_motion::{Animated, Spring};
use smooth_shapes::color::Color;
use smooth_shapes::{rect, Rect};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::UI::Composition::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub size: f32,
    pub mono: bool,
    pub wrap: bool,
    pub numbers: bool,
}
pub struct Page {
    gfx: Rc<Gfx>,
    hold: ContainerVisual,
    clip: RectangleClip,
    scroller: ContainerVisual,
    layer: Layer,
    caret: Caret,
    rail: Halo,
    kind: Type,
    look: Look,
    /// Largura de um algarismo.
    cell: f32,
    k: f32,
    pub view: Rect,
    /// O que está pintado agora, de cima a baixo.
    painted: (f32, f32),
    paras: HashMap<usize, Para>,
    /// Quantas fileiras cada linha ocupa.
    rows: Vec<u32>,
    pub y: Animated,
    pub x: f32,
}

pub fn units(s: &str) -> usize {
    s.chars().map(|c| c.len_utf16()).sum()
}
/// O byte em que caem tantas unidades de UTF-16.
fn byte(s: &str, n: usize) -> usize {
    let mut u = 0;
    for (i, c) in s.char_indices() {
        if u >= n {
            return i;
        }
        u += c.len_utf16();
    }
    s.len()
}

const LEFT: f32 = 14.0;

impl Page {
    pub fn new(gfx: &Rc<Gfx>, into: &ContainerVisual, t: &Theme, k: f32, look: Look) -> Result<Page> {
        let c = &gfx.compositor;
        let hold = c.CreateContainerVisual()?;
        hold.SetRelativeSizeAdjustment(windows_numerics::Vector2 { X: 1.0, Y: 1.0 })?;
        let clip = c.CreateRectangleClip()?;
        hold.SetClip(&clip)?;
        let scroller = c.CreateContainerVisual()?;
        let layer = gfx.layer()?;
        let caret = Caret::new(gfx, t.pal.accent)?;
        scroller.Children()?.InsertAtTop(&layer.visual)?;
        scroller.Children()?.InsertAtTop(&caret.visual)?;
        hold.Children()?.InsertAtTop(&scroller)?;
        let rail = Halo::new(gfx, 3.0 * k, t.pal.faint.alpha(t.pal.faint.a * 0.7), Color::WHITE.alpha(0.0))?;
        into.Children()?.InsertAtTop(&hold)?;
        into.Children()?.InsertAtTop(&rail.visual)?;
        let (kind, cell) = Self::font(gfx, look)?;
        Ok(Page { gfx: gfx.clone(), hold, clip, scroller, layer, caret, rail, kind, look, cell, k, view: rect(0.0, 0.0, 10.0, 10.0), painted: (0.0, 0.0), paras: HashMap::new(), rows: vec![], y: Animated::new(0.0), x: 0.0 })
    }
    fn font(gfx: &Gfx, l: Look) -> Result<(Type, f32)> {
        let f = &gfx.shared;
        let name = if !l.mono { "" } else if f.has_family("Cascadia Mono") { "Cascadia Mono" } else { "Consolas" };
        let kind = f.kind(name, l.size, 400, l.wrap, (l.size * 1.46).round())?;
        let cell = f.para(&kind, "0000000000", 1e5, 0.0)?.width / 10.0;
        Ok((kind, cell))
    }
    pub fn row(&self) -> f32 {
        self.kind.row
    }
    pub fn set_look(&mut self, l: Look, d: &Doc) -> Result<()> {
        if l != self.look {
            (self.kind, self.cell) = Self::font(&self.gfx, l)?;
            self.look = l;
            self.x = 0.0;
            self.reset(d);
        }
        Ok(())
    }
    pub fn place(&mut self, v: Rect, d: &Doc) -> Result<()> {
        if v == self.view {
            return Ok(());
        }
        let same = v.w == self.view.w;
        self.view = v;
        let c = v.scale(self.k);
        self.clip.SetLeft(c.x)?;
        self.clip.SetTop(c.y)?;
        self.clip.SetRight(c.right())?;
        self.clip.SetBottom(c.bottom())?;
        let r = windows_numerics::Vector2 { X: 11.0 * self.k, Y: 11.0 * self.k };
        self.clip.SetTopLeftRadius(r)?;
        self.clip.SetTopRightRadius(r)?;
        self.clip.SetBottomLeftRadius(r)?;
        self.clip.SetBottomRightRadius(r)?;
        put(&self.scroller, h!("Offset.X"), c.x.round())?;
        if same { self.painted = (0.0, 0.0) } else { self.reset(d) }
        self.scroll_to(self.y.target(), None)
    }
    /// Outro texto, ou outro jeito de mostrar: mede tudo de novo.
    pub fn reset(&mut self, d: &Doc) {
        self.paras.clear();
        self.painted = (0.0, 0.0);
        self.rows = d.lines.iter().map(|l| self.guess(l)).collect();
    }
    fn gutter(&self) -> f32 {
        if self.look.numbers { (self.rows.len().max(100).ilog10() + 1) as f32 * self.cell * 0.86 + 26.0 } else { LEFT }
    }
    fn wide(&self) -> f32 {
        (self.view.w - self.gutter() - 16.0).max(40.0)
    }
    /// Quantas fileiras a linha deve ocupar, quebrando nos espaços, sem pedir ao DirectWrite.
    fn guess(&self, l: &str) -> u32 {
        if !self.look.wrap {
            return 1;
        }
        let max = (self.wide() / self.cell).floor().max(1.0) as usize;
        if l.len() <= max {
            return 1;
        }
        let (mut rows, mut col, mut word) = (1, 0, 0);
        for c in l.chars() {
            if c == ' ' {
                (col, word) = (col + 1, 0);
                continue;
            }
            col += 1;
            word += 1;
            if col > max {
                rows += 1;
                if word >= max {
                    word = 1;
                }
                col = word;
            }
        }
        rows
    }
    /// Acompanha uma edição sem medir tudo de novo.
    pub fn changed(&mut self, d: &Doc, all: Vec<Change>) {
        for c in all {
            let end = (c.line + c.old).min(self.rows.len());
            self.rows.splice(c.line..end, std::iter::repeat_n(0, c.new));
            if c.old == c.new {
                for l in c.line..c.line + c.new {
                    self.paras.remove(&l);
                }
            } else {
                self.paras = std::mem::take(&mut self.paras)
                    .into_iter()
                    .filter_map(|(l, p)| if l < c.line { Some((l, p)) } else if l >= c.line + c.old { Some((l + c.new - c.old, p)) } else { None })
                    .collect();
            }
        }
        if self.rows.len() != d.lines.len() {
            return self.reset(d);
        }
        for l in 0..self.rows.len() {
            if self.rows[l] == 0 {
                self.rows[l] = self.guess(&d.lines[l]);
            }
        }
        self.painted = (0.0, 0.0);
    }
    fn para(&mut self, d: &Doc, line: usize) -> &Para {
        if !self.paras.contains_key(&line) {
            if self.paras.len() > 900 {
                self.paras.clear();
            }
            let w = if self.look.wrap { self.wide() } else { 1e6 };
            let p = self.gfx.shared.para(&self.kind, &d.lines[line], w, self.cell * 4.0).unwrap_or_else(|_| self.gfx.shared.para(&self.kind, "", w, 0.0).unwrap());
            self.rows[line] = p.rows as u32;
            self.paras.insert(line, p);
        }
        &self.paras[&line]
    }
    fn top(&self, line: usize) -> f32 {
        self.rows[..line].iter().map(|r| *r as f32).sum::<f32>() * self.kind.row + 8.0
    }
    fn line_at(&self, y: f32) -> usize {
        let mut t = 8.0;
        for (i, r) in self.rows.iter().enumerate() {
            t += *r as f32 * self.kind.row;
            if y < t {
                return i;
            }
        }
        self.rows.len() - 1
    }
    fn tall(&self) -> f32 {
        self.top(self.rows.len()) + self.view.h * 0.35
    }
    fn most(&self) -> f32 {
        let all = self.top(self.rows.len()) + 8.0;
        if all <= self.view.h { 0.0 } else { self.tall() - self.view.h }
    }
    /// Que lugar do texto está neste ponto da janela.
    pub fn at(&mut self, d: &Doc, x: f32, y: f32) -> Pos {
        let y = y - self.view.y + self.y.value(Instant::now());
        let line = self.line_at(y);
        let (top, left) = (self.top(line), self.view.x + self.gutter() - self.x);
        let u = self.para(d, line).at(x - left, (y - top).max(0.0));
        d.clamp(pos(line, byte(&d.lines[line], u)))
    }
    /// Onde o cursor fica, contado do começo do texto.
    pub fn spot(&mut self, d: &Doc, p: Pos) -> (f32, f32) {
        let u = units(&d.lines[p.line][..p.at]);
        let (x, y) = self.para(d, p.line).spot(u);
        (x, self.top(p.line) + y)
    }
    /// Sobe ou desce fileiras, tentando ficar em `x`.
    pub fn vertical(&mut self, d: &Doc, p: Pos, x: f32, by: f32) -> Pos {
        let y = self.spot(d, p).1 + self.kind.row * (by + 0.5);
        if y < 8.0 {
            return Pos::default();
        }
        if y > self.top(self.rows.len()) {
            return d.end();
        }
        let line = self.line_at(y);
        let top = self.top(line);
        let u = self.para(d, line).at(x, y - top);
        d.clamp(pos(line, byte(&d.lines[line], u)))
    }
    /// O começo ou o fim da fileira em que está.
    pub fn edge(&mut self, d: &Doc, p: Pos, end: bool) -> Pos {
        let u = units(&d.lines[p.line][..p.at]);
        let row = self.kind.row;
        let q = self.para(d, p.line);
        let y = q.spot(u).1;
        let last = y + row * 1.5 > q.height;
        let to = q.at(if end { 1e6 } else { 0.0 }, y + row / 2.0);
        let r = d.clamp(pos(p.line, byte(&d.lines[p.line], to)));
        // No fim de uma fileira quebrada o lugar já é o começo da próxima.
        if end && !last { d.left(r) } else { r }
    }
    pub fn page_rows(&self) -> f32 {
        (self.view.h / self.kind.row - 2.0).max(1.0).floor()
    }

    pub fn scroll_to(&mut self, y: f32, on: Option<Spring>) -> Result<()> {
        let y = y.clamp(0.0, self.most());
        self.y.go(Instant::now(), y, on);
        go(&self.scroller, h!("Offset.Y"), None, ((self.view.y - y) * self.k).round(), on, Duration::ZERO)?;
        match self.thumb() {
            Some(r) => self.rail.go(r.scale(self.k), on, Duration::from_millis(120)),
            None => self.rail.hide(Duration::ZERO),
        }
    }
    pub fn thumb(&self) -> Option<Rect> {
        let (v, most) = (self.view, self.most());
        let room = v.h - 12.0;
        let h = (v.h / (most + v.h) * room).max(34.0);
        (most > 0.0).then(|| rect(v.right() - 8.0, v.y + 6.0 + (room - h) * self.y.target() / most, 5.0, h))
    }
    /// Leva a barra de rolagem até `y`, segura a `grip` do topo dela.
    pub fn drag_thumb(&mut self, y: f32, grip: f32) -> Result<()> {
        let Some(t) = self.thumb() else { return Ok(()) };
        let s = (y - grip - self.view.y - 6.0) / (self.view.h - 12.0 - t.h).max(1.0);
        self.scroll_to(s * self.most(), None)
    }
    /// Rola o bastante para o cursor aparecer; `middle` põe no meio se estava fora.
    pub fn reveal(&mut self, d: &Doc, p: Pos, middle: bool, on: Option<Spring>) -> Result<()> {
        // Medir de verdade a linha pode mudar a altura do que está acima dela só por ela mesma.
        let (x, y) = self.spot(d, p);
        let (row, h, t) = (self.kind.row, self.view.h, self.y.target());
        let to = if y < t + 4.0 || y + row > t + h - 6.0 {
            if middle { y - h * 0.4 } else if y < t + 4.0 { y - 8.0 } else { y + row - h + 10.0 }
        } else {
            t
        };
        if !self.look.wrap {
            let w = self.wide();
            let was = self.x;
            if x < self.x + 4.0 {
                self.x = (x - w * 0.25).max(0.0);
            } else if x > self.x + w - 8.0 {
                self.x = x - w * 0.75;
            }
            if was != self.x {
                self.painted = (0.0, 0.0);
            }
        }
        self.scroll_to(to, on)
    }
    pub fn sideways(&mut self, by: f32) {
        if !self.look.wrap {
            let most = self.paras.values().map(|p| p.width).fold(0.0, f32::max) - self.wide() * 0.5;
            self.x = (self.x + by).clamp(0.0, most.max(0.0));
            self.painted = (0.0, 0.0);
        }
    }
    pub fn stale(&mut self) {
        self.painted = (0.0, 0.0);
    }

    /// Pinta o que está à vista e um pouco além. `marks`: o que a busca achou.
    #[allow(clippy::too_many_arguments)]
    pub fn paint(&mut self, d: &Doc, t: &Theme, sel: (Pos, Pos), focus: bool, marks: &[(usize, usize, usize)], glide: bool) -> Result<()> {
        let (h, now) = (self.view.h, Instant::now());
        let (a, b) = (self.y.value(now), self.y.target());
        let (lo, hi) = (a.min(b).max(b - h * 2.0), a.max(b).min(b + h * 2.0) + h);
        if lo.max(0.0) < self.painted.0 || hi > self.painted.1 {
            let from = (lo - h * 0.7).max(0.0).floor();
            let to = hi + h * 0.7;
            let first = self.line_at(from);
            // Mede de verdade o que vai aparecer; se algo acima da vista mudar de altura, compensa.
            let mut y = self.top(first);
            let mut last = first;
            let (mut above, base) = (0.0, b);
            while last < d.lines.len() && y < to {
                let was = self.rows[last];
                self.para(d, last);
                let r = self.rows[last];
                if y < base {
                    above += (r as f32 - was as f32) * self.kind.row;
                }
                y += r as f32 * self.kind.row;
                last += 1;
            }
            if above != 0.0 {
                let on = b + above;
                self.scroll_to(on, None)?;
            }
            let (gutter, pal, cell, row, x) = (self.gutter(), t.pal, self.cell, self.kind.row, self.x);
            let (s, e) = (sel.0.min(sel.1), sel.0.max(sel.1));
            let top = self.top(first);
            let paras = &self.paras;
            // Todas as marcas com a altura inteira da fileira.
            let snap = move |r: Rect| rect(r.x, (r.cy() / row).floor() * row, r.w, row);
            let numbers = self.look.numbers;
            let hit = marks.partition_point(|m| m.0 < first);
            self.layer.paint(self.view.w, to - from, self.k, |p| {
                let mut y = top - from;
                let mut m = hit;
                if numbers {
                    p.fill(rect(gutter - 13.0, 0.0, 1.0, to - from), 0.0, pal.line);
                }
                p.clip(rect(gutter - 3.0, 0.0, 1e5, to - from));
                for n in first..last {
                    let q = &paras[&n];
                    let l = &d.lines[n];
                    while m < marks.len() && marks[m].0 == n {
                        let (_, a, b) = marks[m];
                        m += 1;
                        // O achado atual fica com a cor do trecho marcado.
                        if (s, e) == (pos(n, a), pos(n, b)) {
                            continue;
                        }
                        for r in q.boxes(units(&l[..a]), units(&l[..b])) {
                            p.fill(snap(r).offset(gutter - x, y).inset(-1.0, 1.0), 4.0, pal.warn.alpha(0.3));
                        }
                    }
                    if s != e && n >= s.line && n <= e.line {
                        let from = if n == s.line { units(&l[..s.at]) } else { 0 };
                        let to = if n == e.line { units(&l[..e.at]) } else { units(l) };
                        let col = pal.accent.alpha(if focus { 0.36 } else if marks.is_empty() { 0.22 } else { 0.7 });
                        if to > from {
                            for r in q.boxes(from, to) {
                                p.fill(snap(r).offset(gutter - x, y), 4.0, col);
                            }
                        }
                        // O fim da linha também está marcado.
                        if n < e.line {
                            let (a, b) = q.spot(units(l));
                            p.fill(rect(gutter - x + a, y + ((b + row / 2.0) / row).floor() * row, cell * 0.7, row), 4.0, col);
                        }
                    }
                    p.para(q, gutter - x, y, pal.text);
                    y += q.height;
                }
                p.unclip();
                if numbers {
                    let mut y = top - from;
                    for n in first..last {
                        let c = if n == sel.0.line { pal.text } else { pal.faint };
                        p.text(&(n + 1).to_string(), rect(0.0, y, gutter - 20.0, row), style(self.look.size * 0.84, 400, c, Align::Right));
                        y += paras[&n].height;
                    }
                }
            })?;
            self.layer.visual.SetOffset(windows_numerics::Vector3 { X: 0.0, Y: (from * self.k).round(), Z: 0.0 })?;
            self.painted = (from, if last == d.lines.len() { f32::MAX } else { to });
        }
        let (x, y) = self.spot(d, sel.0);
        let cx = self.gutter() + x - self.x;
        self.caret.visual.SetIsVisible(focus && cx >= self.gutter() - 2.0)?;
        let r = rect(cx, y + self.kind.row * 0.08, 1.6, self.kind.row * 0.84);
        self.caret.glide(r.scale(self.k), if glide { t.motion.feedback() } else { None })
    }
    /// Outro texto na folha: entra de leve.
    pub fn appear(&self, t: &Theme) -> Result<()> {
        fade(&self.hold, Some(0.0), 1.0, t.motion.content_in(), Duration::ZERO)
    }
}
