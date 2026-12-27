//! A folha: desenha os parágrafos à vista, sabe onde está cada letra e desliza ao rolar.
//! Tudo aqui é medido sem o zoom; só o que vai para a tela é multiplicado por ele.
use crate::lay::{dip, ink, Fonts, Lay, CUT};
use crate::model::*;
use crate::shelf::{Shelf, Shot};
use smooth_base::halo::Halo;
use smooth_base::theme::Theme;
use smooth_base::{style, tr};
use smooth_compose::glass::{fade, go, put};
use smooth_compose::parts::Caret;
use smooth_compose::{Align, Gfx, Layer, Painter};
use smooth_motion::{Animated, Spring};
use smooth_shapes::color::{rgb, Color, Palette};
use smooth_shapes::{rect, Rect};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::IDWriteTextLayout;
use windows::UI::Composition::*;
use windows_numerics::Vector2;

/// Um parágrafo na folha. Antes de aparecer, a altura é um palpite.
struct Slot {
    h: f32,
    lay: Option<Rc<Lay>>,
    /// Palavras e letras.
    count: (usize, usize),
}
#[derive(Clone, Copy, PartialEq)]
struct Shape {
    /// Onde a folha começa e quanto mede; onde o texto começa nela e quanto mede.
    x: f32,
    w: f32,
    left: f32,
    room: f32,
    gap: f32,
}
pub struct View {
    fonts: Rc<Fonts>,
    hold: ContainerVisual,
    clip: RectangleClip,
    scroller: ContainerVisual,
    layer: Layer,
    caret: Caret,
    rail: Halo,
    k: f32,
    pub view: Rect,
    pub zoom: f32,
    pub dark: bool,
    paper: Paper,
    shape: Shape,
    /// O que está pintado agora, de cima a baixo.
    painted: (f32, f32),
    slots: Vec<Slot>,
    pub y: Animated,
    pub shelf: Shelf,
}

pub fn count(s: &str) -> (usize, usize) {
    (words(s), s.chars().filter(|c| *c != PIC && *c != TURN).count())
}
fn guess(p: &Para, room: f32) -> f32 {
    let em = p.runs.iter().map(|r| r.face.size).max().unwrap_or(p.face.size) as f32 * 2.0 / 3.0;
    let w = (room - dip(p.fmt.pad)).max(60.0);
    let row = em * 1.22 * match p.fmt.line {
        Line::Times(n) => n as f32 / 240.0,
        _ => 1.0,
    };
    let pics: f32 = p.runs.iter().filter_map(|r| r.face.pic.as_ref()).map(|q| dip(q.h as i32) * (w / dip(q.w as i32)).min(1.0)).sum();
    let rows = (p.text.len() as f32 * em * 0.47 / w).ceil().max(1.0);
    rows * row + pics + dip(p.fmt.before as i32 + p.fmt.after as i32) + if p.fmt.fresh { CUT } else { 0.0 }
}
fn draw(p: &Painter, l: &IDWriteTextLayout, x: f32, y: f32, b: &ID2D1SolidColorBrush) {
    unsafe { p.dc().DrawTextLayout(Vector2 { X: x, Y: y }, l, b, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT) }
}
fn brush(p: &Painter, c: Color) -> Option<ID2D1SolidColorBrush> {
    unsafe { p.dc().CreateSolidColorBrush(&Common::D2D1_COLOR_F { r: c.r, g: c.g, b: c.b, a: c.a }, None).ok() }
}

impl View {
    pub fn new(gfx: &Rc<Gfx>, fonts: Rc<Fonts>, into: &ContainerVisual, t: &Theme, k: f32, shelf: Shelf, zoom: f32, dark: bool) -> Result<View> {
        let c = &gfx.compositor;
        let hold = c.CreateContainerVisual()?;
        hold.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
        let clip = c.CreateRectangleClip()?;
        hold.SetClip(&clip)?;
        let scroller = c.CreateContainerVisual()?;
        let layer = gfx.layer()?;
        let caret = Caret::new(gfx, Palette::new(dark, t.pal.accent, 0.5).accent)?;
        scroller.Children()?.InsertAtTop(&layer.visual)?;
        scroller.Children()?.InsertAtTop(&caret.visual)?;
        hold.Children()?.InsertAtTop(&scroller)?;
        let rail = Halo::new(gfx, 3.0 * k, t.pal.faint.alpha(t.pal.faint.a * 0.7), Color::WHITE.alpha(0.0))?;
        into.Children()?.InsertAtTop(&hold)?;
        into.Children()?.InsertAtTop(&rail.visual)?;
        let shape = Shape { x: 0.0, w: 10.0, left: 0.0, room: 0.0, gap: 14.0 };
        Ok(View { fonts, hold, clip, scroller, layer, caret, rail, k, view: rect(0.0, 0.0, 10.0, 10.0), zoom, dark, paper: Paper::default(), shape, painted: (0.0, 0.0), slots: vec![], y: Animated::new(0.0), shelf })
    }
    /// A folha inteira se couber; senão as margens encolhem, e por fim o texto se ajeita na janela.
    fn shaped(&self) -> Shape {
        let (w, out) = (self.view.w / self.zoom, 14.0 / self.zoom);
        let (full, room) = (dip(self.paper.w), dip(self.paper.room().0));
        if full <= w - out * 2.0 {
            return Shape { x: (w - full) / 2.0, w: full, left: dip(self.paper.l), room, gap: out };
        }
        let sheet = (w - out * 2.0).max(80.0);
        let room = room.min(sheet - (56.0 / self.zoom).min(sheet * 0.3));
        Shape { x: out, w: sheet, left: (sheet - room) / 2.0, room, gap: out }
    }
    fn fit(&mut self, d: &Doc) {
        let s = self.shaped();
        let same = s.room == self.shape.room;
        self.shape = s;
        self.painted = (0.0, 0.0);
        if !same {
            self.reset(d);
        }
    }
    pub fn place(&mut self, v: Rect, d: &Doc) -> Result<()> {
        if v == self.view && self.paper == d.text.paper {
            return Ok(());
        }
        (self.view, self.paper) = (v, d.text.paper);
        let c = v.scale(self.k);
        self.clip.SetLeft(c.x)?;
        self.clip.SetTop(c.y)?;
        self.clip.SetRight(c.right())?;
        self.clip.SetBottom(c.bottom())?;
        put(&self.scroller, h!("Offset.X"), c.x.round())?;
        self.fit(d);
        self.scroll_to(self.y.target(), None)
    }
    /// Outro zoom; o ponto `at` da janela continua mostrando o mesmo lugar do texto.
    pub fn set_zoom(&mut self, z: f32, at: Option<f32>, d: &Doc) -> Result<()> {
        let z = z.clamp(0.3, 4.0);
        if z == self.zoom {
            return Ok(());
        }
        let sy = at.unwrap_or(self.view.cy()) - self.view.y;
        let y = sy / self.zoom + self.y.target();
        let line = self.line_at(y);
        let part = (y - self.top(line)) / self.slots[line].h.max(1.0);
        self.zoom = z;
        self.fit(d);
        let to = self.top(line) + part * self.slots[line].h - sy / z;
        self.scroll_to(to, None)
    }
    /// Outro texto: mede tudo de novo.
    pub fn reset(&mut self, d: &Doc) {
        self.painted = (0.0, 0.0);
        let room = self.shape.room;
        self.slots = d.paras().iter().map(|p| Slot { h: guess(p, room), lay: None, count: count(&p.text) }).collect();
    }
    /// Acompanha uma edição sem medir tudo de novo.
    pub fn changed(&mut self, d: &Doc, all: Vec<Change>) {
        if all.is_empty() {
            return;
        }
        self.painted = (0.0, 0.0);
        let mut new = vec![];
        for c in all {
            let end = (c.line + c.old).min(self.slots.len());
            let start = c.line.min(end);
            // O palpite de um parágrafo que só mudou um pouco é a altura que ele tinha.
            let was: Vec<f32> = self.slots[start..end].iter().map(|s| s.h).collect();
            self.slots.splice(start..end, (0..c.new).map(|i| Slot { h: if c.old == c.new { was.get(i).copied().unwrap_or(-1.0) } else { -1.0 }, lay: None, count: (0, 0) }));
            new.push((start, c.new));
        }
        if self.slots.len() != d.paras().len() {
            return self.reset(d);
        }
        let room = self.shape.room;
        for (from, n) in new {
            for i in from..(from + n).min(self.slots.len()) {
                let p = &d.paras()[i];
                self.slots[i].count = count(&p.text);
                if self.slots[i].h < 0.0 {
                    self.slots[i].h = guess(p, room);
                }
            }
        }
    }
    /// Palavras e letras do documento todo.
    pub fn total(&self) -> (usize, usize) {
        self.slots.iter().fold((0, 0), |a, s| (a.0 + s.count.0, a.1 + s.count.1))
    }
    fn lay(&mut self, d: &Doc, i: usize) -> Rc<Lay> {
        if let Some(l) = &self.slots[i].lay {
            return l.clone();
        }
        let p = &d.paras()[i];
        let blank = || Para::new(Arc::new(Face::default()), Fmt::default());
        // Uma fonte estragada não derruba nada: o parágrafo aparece vazio, e o texto continua no documento.
        let (w, h) = (self.shape.room, dip(self.paper.room().1));
        let l = Rc::new(self.fonts.lay(p, w, h).or_else(|_| self.fonts.lay(&blank(), w, h)).expect("DirectWrite"));
        self.slots[i].h = l.h;
        self.slots[i].lay = Some(l.clone());
        l
    }
    fn head(&self) -> f32 {
        self.shape.gap + dip(self.paper.t).min(96.0).min(self.shape.left * 1.6)
    }
    fn top(&self, i: usize) -> f32 {
        self.slots[..i].iter().map(|s| s.h).sum::<f32>() + self.head()
    }
    fn line_at(&self, y: f32) -> usize {
        let mut t = self.head();
        for (i, s) in self.slots.iter().enumerate() {
            t += s.h;
            if y < t {
                return i;
            }
        }
        self.slots.len().saturating_sub(1)
    }
    /// Onde a folha acaba.
    fn foot(&self) -> f32 {
        (self.top(self.slots.len()) + dip(self.paper.b).min(96.0).min(self.shape.left * 1.6)).max(self.shape.gap + dip(self.paper.h).min(1200.0))
    }
    fn most(&self) -> f32 {
        (self.foot() + self.shape.gap - self.view.h / self.zoom).max(0.0)
    }
    fn doc_y(&self, y: f32) -> f32 {
        (y - self.view.y) / self.zoom + self.y.value(Instant::now())
    }
    /// Que lugar do texto está neste ponto da janela.
    pub fn at(&mut self, d: &Doc, x: f32, y: f32) -> Pos {
        let y = self.doc_y(y);
        let i = self.line_at(y);
        self.near(d, i, (x - self.view.x) / self.zoom, y - self.top(i))
    }
    fn near(&mut self, d: &Doc, i: usize, x: f32, y: f32) -> Pos {
        let l = self.lay(d, i);
        let last = l.rows.last().map_or(0.0, |r| r.y + r.h - 1.0);
        let at = l.at(&d.paras()[i], x - self.shape.x - self.shape.left - l.x, (y - l.top).clamp(0.0, last.max(0.0)));
        d.clamp(pos(i, at))
    }
    /// A imagem neste ponto da janela.
    pub fn pic_at(&mut self, d: &Doc, x: f32, y: f32) -> Option<Pos> {
        let y = self.doc_y(y);
        let i = self.line_at(y);
        let l = self.lay(d, i);
        let (x, y) = ((x - self.view.x) / self.zoom - self.shape.x - self.shape.left - l.x, y - self.top(i) - l.top);
        let at = l.pics().find(|q| q.2.contains(x, y))?.0;
        Some(pos(i, crate::lay::byte(&d.paras()[i].text, at)))
    }
    /// Onde o cursor fica na folha, e a altura dele.
    pub fn spot(&mut self, d: &Doc, p: Pos) -> (f32, f32, f32) {
        let l = self.lay(d, p.line);
        let (x, y, h) = l.spot(&d.paras()[p.line], p.at);
        (self.shape.x + self.shape.left + l.x + x, self.top(p.line) + l.top + y, h)
    }
    /// O mesmo lugar, em pontos da janela.
    pub fn on_screen(&mut self, d: &Doc, p: Pos) -> (f32, f32, f32) {
        let (x, y, h) = self.spot(d, p);
        (self.view.x + x * self.zoom, self.view.y + (y - self.y.target()) * self.zoom, h * self.zoom)
    }
    /// A linha de cima ou de baixo, tentando ficar em `x`.
    pub fn vertical(&mut self, d: &Doc, p: Pos, x: f32, down: bool) -> Pos {
        let l = self.lay(d, p.line);
        let y = l.spot(&d.paras()[p.line], p.at).1;
        let r = l.row(y + 0.5);
        let mid = |l: &Lay, r: usize| l.top + l.rows[r].y + l.rows[r].h / 2.0;
        if down && r + 1 < l.rows.len() {
            return self.near(d, p.line, x, mid(&l, r + 1));
        }
        if !down && r > 0 {
            return self.near(d, p.line, x, mid(&l, r - 1));
        }
        if down {
            if p.line + 1 >= d.paras().len() {
                return d.end();
            }
            let l = self.lay(d, p.line + 1);
            return self.near(d, p.line + 1, x, mid(&l, 0));
        }
        if p.line == 0 {
            return Pos::default();
        }
        let l = self.lay(d, p.line - 1);
        self.near(d, p.line - 1, x, mid(&l, l.rows.len() - 1))
    }
    /// Uma janela inteira para cima ou para baixo.
    pub fn leap(&mut self, d: &Doc, p: Pos, x: f32, down: bool) -> Pos {
        let (_, y, h) = self.spot(d, p);
        let by = (self.view.h / self.zoom - h * 2.0).max(h);
        let to = y + h / 2.0 + if down { by } else { -by };
        if to < self.head() {
            return Pos::default();
        }
        if to > self.top(self.slots.len()) {
            return d.end();
        }
        let i = self.line_at(to);
        self.near(d, i, x, to - self.top(i))
    }
    /// O começo ou o fim da linha que se vê.
    pub fn edge(&mut self, d: &Doc, p: Pos, end: bool) -> Pos {
        let l = self.lay(d, p.line);
        let q = &d.paras()[p.line];
        let r = l.row(l.spot(q, p.at).1 + 0.5);
        let to = d.clamp(pos(p.line, l.at(q, if end { 1e6 } else { -1.0 }, l.rows[r].y + l.rows[r].h / 2.0)));
        // No fim de uma linha quebrada o lugar já é o começo da próxima.
        if end && l.row(l.spot(q, to.at).1 + 0.5) > r { d.left(to) } else { to }
    }

    pub fn scroll_to(&mut self, y: f32, on: Option<Spring>) -> Result<()> {
        let y = y.clamp(0.0, self.most());
        self.y.go(Instant::now(), y, on);
        go(&self.scroller, h!("Offset.Y"), None, ((self.view.y - y * self.zoom) * self.k).round(), on, Duration::ZERO)?;
        match self.thumb() {
            Some(r) => self.rail.go(r.scale(self.k), on, Duration::from_millis(120)),
            None => self.rail.hide(Duration::ZERO),
        }
    }
    /// Rola tantos pontos da janela.
    pub fn roll(&mut self, by: f32, on: Option<Spring>) -> Result<()> {
        self.scroll_to(self.y.target() + by / self.zoom, on)
    }
    pub fn thumb(&self) -> Option<Rect> {
        let (v, most) = (self.view, self.most());
        let room = v.h - 12.0;
        let h = (v.h / (most * self.zoom + v.h) * room).max(34.0);
        (most > 0.5).then(|| rect(v.right() - 8.0, v.y + 6.0 + (room - h) * self.y.target() / most, 5.0, h))
    }
    /// Leva a barra de rolagem até `y`, segura a `grip` do topo dela.
    pub fn drag_thumb(&mut self, y: f32, grip: f32) -> Result<()> {
        let Some(t) = self.thumb() else { return Ok(()) };
        let s = (y - grip - self.view.y - 6.0) / (self.view.h - 12.0 - t.h).max(1.0);
        self.scroll_to(s * self.most(), None)
    }
    /// Rola o bastante para o cursor aparecer; `middle` põe no meio se estava fora.
    pub fn reveal(&mut self, d: &Doc, p: Pos, middle: bool, on: Option<Spring>) -> Result<()> {
        let (_, y, h) = self.spot(d, p);
        let (tall, t) = (self.view.h / self.zoom, self.y.target());
        let pad = 12.0 / self.zoom;
        let up = y < t + pad;
        // Uma linha com imagem alta não cabe: vale o pé dela, onde o cursor está.
        let to = if !up && y + h <= t + tall - pad { t } else if middle { y - tall * 0.4 } else if up && h < tall - pad * 2.0 { y - pad } else { y + h - tall + pad };
        self.scroll_to(to, on)
    }
    pub fn stale(&mut self) {
        self.painted = (0.0, 0.0);
    }

    /// Pinta o que está à vista e um pouco além. `marks`: o que a busca achou.
    pub fn paint(&mut self, d: &Doc, t: &Theme, sel: (Pos, Pos), focus: bool, marks: &[(usize, usize, usize)]) -> Result<()> {
        if self.slots.len() != d.paras().len() {
            self.reset(d);
        }
        let (h, now) = (self.view.h / self.zoom, Instant::now());
        let (a, b) = (self.y.value(now), self.y.target());
        let (lo, hi) = (a.min(b).max(b - h * 2.0), a.max(b).min(b + h * 2.0) + h);
        let pal = Palette::new(self.dark, t.pal.accent, 0.5);
        if lo.max(0.0) < self.painted.0 || hi > self.painted.1 {
            // Muitos parágrafos guardados: esquece os que estão longe.
            if self.slots.iter().filter(|s| s.lay.is_some()).count() > 1500 {
                self.slots.iter_mut().for_each(|s| s.lay = None);
            }
            let from = (lo - h * 0.6).max(0.0).floor();
            let to = hi + h * 0.6;
            let first = self.line_at(from);
            // Mede de verdade o que vai aparecer; se algo acima da vista mudar de altura, compensa.
            let mut y = self.top(first);
            let start = y;
            let (mut above, mut lays) = (0.0, vec![]);
            while first + lays.len() < d.paras().len() && y < to {
                let i = first + lays.len();
                let was = self.slots[i].h;
                lays.push(self.lay(d, i));
                let h = self.slots[i].h;
                if y + was < b {
                    above += h - was;
                }
                y += h;
            }
            let last = first + lays.len();
            if above.abs() > 0.5 {
                self.scroll_to(b + above, None)?;
            }
            let (s, e) = (sel.0.min(sel.1), sel.0.max(sel.1));
            let (q, foot) = (self.shape, self.foot());
            let paper = if self.dark { rgb(0x1e1e21) } else { Color::WHITE };
            let text = if self.dark { rgb(0xececee) } else { rgb(0x1a1a1c) };
            let faint = text.alpha(0.45);
            let dark = self.dark;
            let hit = marks.partition_point(|m| m.0 < first);
            let mut number = if first < d.paras().len() { number(d.paras(), first) } else { 0 };
            let mut count = counted(d.paras(), first);
            let (fonts, shelf, zoom) = (&self.fonts, &mut self.shelf, self.zoom);
            self.layer.paint(self.view.w / zoom, to - from, self.k * zoom, |p| {
                let sheet = rect(q.x, q.gap - from, q.w, foot - q.gap);
                let r = 5.0 / zoom;
                for i in 1..=4 {
                    let i = i as f32 / zoom;
                    p.fill(sheet.inset(-i, -i).offset(0.0, i * 0.8), r + i, Color::BLACK.alpha(if t.pal.dark { 0.09 } else { 0.035 }));
                }
                p.fill(sheet, r, paper);
                let mut brushes: HashMap<[u8; 4], ID2D1SolidColorBrush> = HashMap::new();
                let Some(plain) = brush(p, text) else { return };
                let (mut y, mut m) = (start - from, hit);
                for (n, l) in (first..last).zip(&lays) {
                    let para = &d.paras()[n];
                    if n > first {
                        number = count.next(&para.fmt);
                    }
                    let (x, top) = (q.x + q.left + l.x, y + l.top);
                    let boxes = |a: usize, b: usize| l.boxes(para, a, b).into_iter().map(move |r| r.offset(x, top));
                    if para.fmt.fresh && n > 0 {
                        let cy = y + CUT / 2.0;
                        let name = tr!("Página nova");
                        let w = p.measure(name, 10.5, 450) + 16.0;
                        let mid = q.x + q.w / 2.0;
                        let mut dx = q.x + 12.0;
                        while dx < q.x + q.w - 12.0 {
                            if (dx - mid).abs() > w / 2.0 + 3.0 {
                                p.fill(rect(dx, cy, 4.0, 1.0), 0.0, faint);
                            }
                            dx += 8.0;
                        }
                        p.text(name, rect(mid - w / 2.0, cy - 9.0, w, 18.0), style(10.5, 450, faint, Align::Center));
                    }
                    for (a, b, f) in para.spans() {
                        if let Some(c) = f.mark {
                            boxes(a, b).for_each(|r| p.fill(r, 0.0, rgb(c)));
                        }
                    }
                    while m < marks.len() && marks[m].0 == n {
                        let (_, a, b) = marks[m];
                        m += 1;
                        // O achado atual fica com a cor do trecho marcado.
                        if (s, e) != (pos(n, a), pos(n, b)) {
                            boxes(a, b).for_each(|r| p.fill(r.inset(-1.0, 0.0), 3.0, rgb(0xf5a623).alpha(0.42)));
                        }
                    }
                    let chosen = (s != e && n >= s.line && n <= e.line).then(|| (if n == s.line { s.at } else { 0 }, if n == e.line { e.at } else { para.text.len() }));
                    let glow = pal.accent.alpha(if focus { 0.32 } else if marks.is_empty() { 0.2 } else { 0.5 });
                    if let Some((a, b)) = chosen {
                        boxes(a, b).for_each(|r| p.fill(r, 2.0, glow));
                        // O fim do parágrafo também está marcado.
                        if n < e.line {
                            let (cx, cy, ch) = l.spot(para, para.text.len());
                            p.fill(rect(x + cx, top + cy, 7.0, ch), 2.0, glow);
                        }
                    }
                    if let Some(g) = &para.fmt.list {
                        let f = para.runs.first().map_or(&para.face, |r| &r.face);
                        if let Ok((lay, w, base)) = fonts.label(&label(g, number), f) {
                            let hang = if para.fmt.first < 0 { dip(-para.fmt.first) } else { 24.0 };
                            let lx = x - hang.max(w + 4.0);
                            let b = ink(f, dark).filter(|_| f.mark.is_none() && f.link.is_none()).and_then(|c| brush(p, c));
                            draw(p, &lay, lx, top + l.rows[0].y + l.rows[0].base - base, b.as_ref().unwrap_or(&plain));
                        }
                    }
                    l.tint(para, &mut |f| {
                        let c = ink(f, dark)?;
                        let key = [c.r, c.g, c.b, c.a].map(|v| (v * 255.0).round() as u8);
                        if let std::collections::hash_map::Entry::Vacant(e) = brushes.entry(key) {
                            e.insert(brush(p, c)?);
                        }
                        brushes.get(&key).and_then(|b| b.cast().ok())
                    });
                    draw(p, &l.layout, x, top, &plain);
                    for (at, pic, r) in l.pics() {
                        let r = r.offset(x, top);
                        match shelf.get(pic) {
                            // Esticada como o documento manda, mesmo que mude a proporção.
                            Shot::Ready(b) => {
                                let k = (r.w / b.w as f32, r.h / b.h as f32);
                                if (k.0 / k.1 - 1.0).abs() < 0.02 { p.image(b, r, 0.0, 1.0) } else { p.image_fit(b, r, 1.0) }
                            }
                            Shot::Wait => p.fill(r, 4.0, text.alpha(0.06)),
                            Shot::Bad => {
                                p.fill(r, 4.0, text.alpha(0.06));
                                p.icon('\u{E8B9}', r, 22.0, faint);
                            }
                        }
                        let at = crate::lay::byte(&para.text, at);
                        if chosen.is_some_and(|c| at >= c.0 && at < c.1) {
                            p.fill(r, 0.0, pal.accent.alpha(0.35));
                            p.stroke(r, 0.0, 2.0, pal.accent);
                        }
                    }
                    y += l.h;
                }
            })?;
            self.layer.visual.SetOffset(windows_numerics::Vector3 { X: 0.0, Y: (from * self.zoom * self.k).round(), Z: 0.0 })?;
            self.painted = (from, if last == d.paras().len() { f32::MAX } else { to });
        }
        let (x, y, ch) = self.spot(d, sel.0);
        self.caret.visual.SetIsVisible(focus)?;
        let r = rect(x, y + ch * 0.06, 1.6 / self.zoom.min(1.0), ch * 0.88).scale(self.zoom);
        self.caret.glide(r.scale(self.k), t.motion.feedback())
    }
    /// Outro texto na folha: entra de leve.
    pub fn appear(&self, t: &Theme) -> Result<()> {
        fade(&self.hold, Some(0.0), 1.0, t.motion.content_in(), Duration::ZERO)
    }
}
/// A conta das listas já feita até o parágrafo `at`, inclusive.
fn counted(paras: &[Arc<Para>], at: usize) -> Count {
    let mut c = Count::default();
    if at < paras.len() {
        let from = paras[..at].iter().rposition(|p| p.fmt.list.is_none()).map_or(0, |i| i + 1);
        paras[from..=at].iter().for_each(|p| {
            c.next(&p.fmt);
        });
    }
    c
}
