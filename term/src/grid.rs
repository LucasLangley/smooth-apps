//! A folha do terminal: desenha os quadrados à vista, com o cursor e a rolagem que deslizam.
use crate::vt::{self, Cell, Ink, Line, Screen, BOLD, DIM, HIDE, STRIKE, SWAP, TAIL, UNDER, WIDE};
use smooth_base::halo::Halo;
use smooth_base::theme::Theme;
use smooth_compose::glass::{fade, go, put};
use smooth_compose::painter::{Para, Type};
use smooth_compose::parts::Caret;
use smooth_compose::{Gfx, Layer, Painter};
use smooth_motion::{Animated, Spring};
use smooth_shapes::color::{rgb, Color, Palette};
use smooth_shapes::{rect, Rect};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::UI::Composition::*;

/// Um lugar: a linha, contada desde que a aba abriu, e a coluna.
pub type Spot = (usize, usize);

/// As dezesseis cores de sempre, para o fundo escuro e para o claro.
const DARK: [u32; 16] = [0x3b3f4a, 0xf0717a, 0x8ccf7e, 0xe5c07b, 0x6cb0f5, 0xcf8ef4, 0x5cc8d0, 0xc9ced8, 0x767d8c, 0xff8b92, 0xa6e39a, 0xf5d68f, 0x8cc4ff, 0xe0adff, 0x7fdfe6, 0xf4f6fa];
const LIGHT: [u32; 16] = [0x24272e, 0xc0303c, 0x2c7a34, 0x8a5a00, 0x1d5fbf, 0x8a35b0, 0x0b7078, 0x5c626e, 0x767c88, 0xd23a46, 0x35863d, 0x946200, 0x2a6fd6, 0x9a45c2, 0x127f88, 0x3a3f49];

fn indexed(n: u8, pal: &Palette) -> Color {
    match n {
        0..=15 => rgb(if pal.dark { DARK } else { LIGHT }[n as usize]),
        16..=231 => {
            let n = n - 16;
            let v = |i: u8| if i == 0 { 0 } else { 55 + 40 * i as u32 };
            rgb(v(n / 36) << 16 | v(n / 6 % 6) << 8 | v(n % 6))
        }
        _ => rgb((8 + 10 * (n as u32 - 232)) * 0x10101),
    }
}
/// As cores com que um quadrado aparece: a letra, e o fundo quando tem um próprio.
fn colors(c: &Cell, pal: &Palette) -> (Color, Option<Color>) {
    let ink = |i: Ink| match i {
        Ink::Plain => None,
        Ink::Pal(n) => Some(indexed(n, pal)),
        Ink::Rgb(r, g, b) => Some(rgb((r as u32) << 16 | (g as u32) << 8 | b as u32)),
    };
    // Negrito com uma das oito cores usa a versão clara dela.
    let f = match c.fg {
        Ink::Pal(n @ 0..=7) if c.how & BOLD != 0 => ink(Ink::Pal(n + 8)),
        f => ink(f),
    };
    let (mut f, mut b) = (f, ink(c.bg));
    if c.how & SWAP != 0 {
        (f, b) = (Some(b.unwrap_or(pal.solid.alpha(1.0))), Some(f.unwrap_or(pal.text.alpha(1.0))));
    }
    let under = b.unwrap_or(pal.solid.alpha(1.0));
    let mut f = f.unwrap_or(if b.is_some_and(|b| b.contrast(pal.text.alpha(1.0)) < 3.0) { if under.luminance() > 0.4 { Color::BLACK } else { Color::WHITE } } else { pal.text });
    // Uma cor pensada para o outro fundo sumiria neste.
    if c.fg != Ink::Plain && f.contrast(under) < 3.2 {
        let to = if under.luminance() > 0.4 { Color::BLACK } else { Color::WHITE };
        for i in 1..=8 {
            let g = f.mix(to, i as f32 / 8.0);
            if g.contrast(under) >= 3.2 || i == 8 {
                f = g;
                break;
            }
        }
    }
    if c.how & DIM != 0 {
        f = f.alpha(f.a * 0.62);
    }
    (f, b)
}
/// Os traços das caixas: esquerda, direita, cima e baixo; 1 fino, 2 grosso, 3 duplo.
fn joint(c: char) -> Option<[u8; 4]> {
    Some(match c {
        '─' => [1, 1, 0, 0],
        '━' => [2, 2, 0, 0],
        '│' => [0, 0, 1, 1],
        '┃' => [0, 0, 2, 2],
        '┌' => [0, 1, 0, 1],
        '┐' => [1, 0, 0, 1],
        '└' => [0, 1, 1, 0],
        '┘' => [1, 0, 1, 0],
        '├' => [0, 1, 1, 1],
        '┤' => [1, 0, 1, 1],
        '┬' => [1, 1, 0, 1],
        '┴' => [1, 1, 1, 0],
        '┼' => [1, 1, 1, 1],
        '┏' => [0, 2, 0, 2],
        '┓' => [2, 0, 0, 2],
        '┗' => [0, 2, 2, 0],
        '┛' => [2, 0, 2, 0],
        '┣' => [0, 2, 2, 2],
        '┫' => [2, 0, 2, 2],
        '┳' => [2, 2, 0, 2],
        '┻' => [2, 2, 2, 0],
        '╋' => [2, 2, 2, 2],
        '═' => [3, 3, 0, 0],
        '║' => [0, 0, 3, 3],
        '╔' => [0, 3, 0, 3],
        '╗' => [3, 0, 0, 3],
        '╚' => [0, 3, 3, 0],
        '╝' => [3, 0, 3, 0],
        '╠' => [0, 3, 3, 3],
        '╣' => [3, 0, 3, 3],
        '╦' => [3, 3, 0, 3],
        '╩' => [3, 3, 3, 0],
        '╬' => [3, 3, 3, 3],
        _ => return None,
    })
}
/// Desenha os sinais que têm de encostar uns nos outros. Diz se era um deles.
fn block(p: &Painter, c: char, r: Rect, col: Color, k: f32) -> bool {
    let px = |v: f32| (v * k).round() / k;
    let thin = px(1.0f32.max(r.w / 9.0)).max(1.0 / k);
    if let Some(j) = joint(c) {
        let (cx, cy) = (px(r.cx() - thin / 2.0), px(r.cy() - thin / 2.0));
        let gap = thin + 1.0 / k;
        let double = j.contains(&3);
        for (i, w) in j.into_iter().enumerate().filter(|w| w.1 > 0) {
            let t = if w == 2 { thin * 2.0 } else { thin };
            let lanes: &[f32] = if w == 3 { &[-1.0, 1.0] } else { &[0.0] };
            for l in lanes {
                let off = l * gap;
                // Cada traço vai até o outro lado do encontro, para não faltar o canto.
                let over = if double { gap + thin } else { t };
                let a = match i {
                    0 => rect(r.x, cy + off, cx - r.x + over, t),
                    1 => rect(cx - if double { gap } else { 0.0 }, cy + off, r.right() - cx + if double { gap } else { 0.0 }, t),
                    2 => rect(cx + off, r.y, t, cy - r.y + over),
                    _ => rect(cx + off, cy - if double { gap } else { 0.0 }, t, r.bottom() - cy + if double { gap } else { 0.0 }),
                };
                // No meio de um encontro duplo, o traço de dentro para antes.
                let a = if w == 3 { inner(j, i, *l, a, cx, cy, gap, thin) } else { a };
                p.fill(a, 0.0, col);
            }
        }
        return true;
    }
    match c {
        '╭' | '╮' | '╯' | '╰' => {
            let q = (r.w / 2.0).min(r.h / 2.0);
            let (right, down) = (matches!(c, '╭' | '╰'), matches!(c, '╭' | '╮'));
            let (cx, cy) = (px(r.cx() - thin / 2.0) + thin / 2.0, px(r.cy() - thin / 2.0) + thin / 2.0);
            let (sx, sy) = (if right { 1.0 } else { -1.0 }, if down { 1.0 } else { -1.0 });
            let mut pts = vec![(cx, if down { r.bottom() } else { r.y })];
            for i in 0..=8 {
                let a = i as f32 / 8.0 * std::f32::consts::FRAC_PI_2;
                pts.push((cx + sx * q * (1.0 - a.cos()), cy + sy * q * (1.0 - a.sin())));
            }
            pts.push((if right { r.right() } else { r.x }, cy));
            p.line(&pts, thin, col);
        }
        '▀' => p.fill(rect(r.x, r.y, r.w, px(r.h / 2.0)), 0.0, col),
        '▁'..='█' => {
            let h = px(r.h * (c as u32 - 0x2580) as f32 / 8.0);
            p.fill(rect(r.x, r.bottom() - h, r.w, h), 0.0, col);
        }
        '▉'..='▏' => p.fill(rect(r.x, r.y, px(r.w * (0x2590 - c as u32) as f32 / 8.0), r.h), 0.0, col),
        '▐' => p.fill(rect(px(r.cx()), r.y, r.right() - px(r.cx()), r.h), 0.0, col),
        '░' | '▒' | '▓' => p.fill(r, 0.0, col.alpha(col.a * (c as u32 - 0x2590) as f32 * 0.25)),
        '▖'..='▟' => {
            const Q: [u8; 10] = [4, 8, 1, 13, 9, 7, 11, 2, 6, 14];
            let q = Q[c as usize - 0x2596];
            let (mx, my) = (px(r.cx()), px(r.cy()));
            for (bit, a) in [(1, rect(r.x, r.y, mx - r.x, my - r.y)), (2, rect(mx, r.y, r.right() - mx, my - r.y)), (4, rect(r.x, my, mx - r.x, r.bottom() - my)), (8, rect(mx, my, r.right() - mx, r.bottom() - my))] {
                if q & bit != 0 {
                    p.fill(a, 0.0, col);
                }
            }
        }
        _ => return false,
    }
    true
}
#[allow(clippy::too_many_arguments)]
fn inner(j: [u8; 4], i: usize, l: f32, a: Rect, cx: f32, cy: f32, gap: f32, t: f32) -> Rect {
    let (left, right, up, down) = (j[0] > 0, j[1] > 0, j[2] > 0, j[3] > 0);
    if i < 2 {
        // Um traço deitado: há algo saindo para o lado dele, e do outro?
        let (this, that) = if l < 0.0 { (up, down) } else { (down, up) };
        let (lo, hi) = (cx - gap, cx + gap);
        return if i == 0 {
            let end = if this { lo + t } else if that { hi + t } else { a.right() };
            rect(a.x, a.y, end - a.x, a.h)
        } else {
            let from = if this { hi } else if that { lo } else { a.x };
            rect(from, a.y, a.right() - from, a.h)
        };
    }
    let (this, that) = if l < 0.0 { (left, right) } else { (right, left) };
    let (lo, hi) = (cy - gap, cy + gap);
    if i == 2 {
        let end = if this { lo + t } else if that { hi + t } else { a.bottom() };
        rect(a.x, a.y, a.w, end - a.y)
    } else {
        let from = if this { hi } else if that { lo } else { a.y };
        rect(a.x, from, a.w, a.bottom() - from)
    }
}

pub struct Grid {
    gfx: Rc<Gfx>,
    hold: ContainerVisual,
    clip: RectangleClip,
    scroller: ContainerVisual,
    layer: Layer,
    caret: Caret,
    rail: Halo,
    kinds: [Type; 2],
    pub size: f32,
    pub cell: f32,
    pub row: f32,
    k: f32,
    pub view: Rect,
    words: HashMap<(String, bool), Para>,
    /// A linha que fica no zero; muda de vez em quando para os números não crescerem demais.
    zero: usize,
    y: Animated,
    /// Preso no fim: o que chega empurra a vista.
    pub stuck: bool,
    painted: (f32, f32),
    /// A folha mudou de lugar, e a rolagem ainda não acompanhou.
    moved: bool,
}
pub struct Marks<'a> {
    pub sel: Option<(Spot, Spot)>,
    /// O que a busca achou: linha, começo e fim.
    pub found: &'a [(usize, usize, usize)],
    pub now: Option<usize>,
}
const EDGE: f32 = 12.0;

impl Grid {
    pub fn new(gfx: &Rc<Gfx>, into: &ContainerVisual, t: &Theme, k: f32, size: f32) -> Result<Grid> {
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
        let (kinds, cell, row) = Self::font(gfx, size, k)?;
        Ok(Grid { gfx: gfx.clone(), hold, clip, scroller, layer, caret, rail, kinds, size, cell, row, k, view: rect(0.0, 0.0, 10.0, 10.0), words: HashMap::new(), zero: 0, y: Animated::new(0.0), stuck: true, painted: (0.0, 0.0), moved: true })
    }
    fn font(gfx: &Gfx, size: f32, k: f32) -> Result<([Type; 2], f32, f32)> {
        let f = &gfx.shared;
        let name = if f.has_family("Cascadia Mono") { "Cascadia Mono" } else { "Consolas" };
        // Fileiras com um número inteiro de pixels, para os fundos encostarem.
        let row = (size * 1.34 * k).round() / k;
        let kinds = [f.kind(name, size, 400, false, row)?, f.kind(name, size, 700, false, row)?];
        let cell = f.para(&kinds[0], "0000000000", 1e5, 0.0)?.width / 10.0;
        Ok((kinds, cell, row))
    }
    pub fn set_size(&mut self, size: f32) -> Result<()> {
        (self.kinds, self.cell, self.row) = Self::font(&self.gfx, size, self.k)?;
        self.size = size;
        self.words.clear();
        self.painted = (0.0, 0.0);
        Ok(())
    }
    pub fn place(&mut self, v: Rect) -> Result<()> {
        if v == self.view {
            return Ok(());
        }
        self.view = v;
        let c = v.scale(self.k);
        self.clip.SetLeft(c.x)?;
        // A folga de cima fica vazia, sem um pedaço da linha que já subiu.
        self.clip.SetTop(c.y + (7.0 * self.k).round())?;
        self.clip.SetRight(c.right())?;
        self.clip.SetBottom(c.bottom())?;
        let r = windows_numerics::Vector2 { X: 13.0 * self.k, Y: 13.0 * self.k };
        self.clip.SetBottomLeftRadius(r)?;
        self.clip.SetBottomRightRadius(r)?;
        self.painted = (0.0, 0.0);
        self.moved = true;
        put(&self.scroller, h!("Offset.X"), c.x.round())
    }
    /// Quantas colunas e fileiras cabem.
    pub fn fits(&self) -> (usize, usize) {
        let n = |v: f32| v.max(1.0) as usize;
        (n((self.view.w - EDGE * 2.0) / self.cell).max(2), n((self.view.h - 16.0) / self.row))
    }
    fn top(&self, s: &Screen) -> f32 {
        (s.gone - self.zero.min(s.gone)) as f32 * self.row
    }
    /// O fim: a tela do terminal encostada no topo da vista, com a sobra embaixo.
    fn end(&self, s: &Screen) -> f32 {
        self.top(s) + (s.len() - s.rows) as f32 * self.row
    }
    /// Outra aba: a vista vai direto para o lugar dela.
    pub fn change(&mut self, s: &Screen, up: f32) -> Result<()> {
        self.zero = s.gone;
        self.stuck = up <= 0.0;
        self.painted = (0.0, 0.0);
        self.scroll_to(s, self.end(s) - up, None)
    }
    /// Quanto está acima do fim.
    pub fn up(&self, s: &Screen) -> f32 {
        if self.stuck { 0.0 } else { (self.end(s) - self.y.target()).max(0.0) }
    }
    pub fn stale(&mut self) {
        self.painted = (0.0, 0.0);
    }
    pub fn scroll_to(&mut self, s: &Screen, y: f32, on: Option<Spring>) -> Result<()> {
        let (lo, hi) = (self.top(s), self.end(s));
        let y = y.clamp(lo, hi);
        self.stuck = y >= hi - 0.5;
        self.moved = false;
        self.y.go(Instant::now(), y, on);
        go(&self.scroller, h!("Offset.Y"), None, ((self.view.y + 8.0 - y) * self.k).round(), on, Duration::ZERO)?;
        self.rail(s, on)
    }
    pub fn scroll(&mut self, s: &Screen, rows: f32, on: Option<Spring>) -> Result<()> {
        let to = ((self.y.target() - self.top(s)) / self.row + rows).round() * self.row + self.top(s);
        self.scroll_to(s, to, on)
    }
    fn rail(&self, s: &Screen, on: Option<Spring>) -> Result<()> {
        match self.thumb(s) {
            Some(r) => self.rail.go(r.scale(self.k), on, Duration::from_millis(120)),
            None => self.rail.hide(Duration::from_millis(120)),
        }
    }
    pub fn thumb(&self, s: &Screen) -> Option<Rect> {
        let (v, most) = (self.view, self.end(s) - self.top(s));
        let room = v.h - 12.0;
        let h = (v.h / (most + v.h) * room).max(34.0);
        (most > 0.0).then(|| rect(v.right() - 8.0, v.y + 6.0 + (room - h) * (self.y.target() - self.top(s)) / most, 5.0, h))
    }
    pub fn drag_thumb(&mut self, s: &Screen, y: f32, grip: f32) -> Result<()> {
        let Some(t) = self.thumb(s) else { return Ok(()) };
        let f = (y - grip - self.view.y - 6.0) / (self.view.h - 12.0 - t.h).max(1.0);
        self.scroll_to(s, self.top(s) + f * (self.end(s) - self.top(s)), None)
    }
    /// Chegou coisa nova: acompanha, deslizando quando é pouco.
    pub fn follow(&mut self, s: &Screen, on: Option<Spring>) -> Result<()> {
        self.painted = (0.0, 0.0);
        if s.gone > self.zero + 20_000 {
            let up = self.up(s);
            return self.change(s, up);
        }
        let (now, end) = (self.y.target(), self.end(s));
        if self.stuck {
            let far = (end - now).abs();
            if far > 0.5 || self.moved {
                return self.scroll_to(s, end, if !self.moved && far <= self.row * s.rows as f32 { on } else { None });
            }
        } else if self.moved || now < self.top(s) || now > end {
            return self.scroll_to(s, now, None);
        }
        self.rail(s, None)
    }
    /// A linha e a coluna deste ponto; `half`: a divisa mais perto, para marcar.
    pub fn at(&self, s: &Screen, x: f32, y: f32, half: bool) -> Spot {
        let line = ((y - self.view.y - 8.0 + self.y.value(Instant::now()) - self.top(s)) / self.row).floor();
        let col = (x - self.view.x - EDGE) / self.cell;
        let col = if half { col.round() } else { col.floor() };
        (s.gone + (line.max(0.0) as usize).min(s.len() - 1), (col.max(0.0) as usize).min(s.cols - usize::from(!half)))
    }
    /// Leva a linha até a vista.
    pub fn reveal(&mut self, s: &Screen, line: usize, on: Option<Spring>) -> Result<()> {
        let y = self.top(s) + (line.saturating_sub(s.gone)) as f32 * self.row;
        let t = self.y.target();
        if y < t || y + self.row > t + self.view.h - 16.0 { self.scroll_to(s, y - self.view.h * 0.4, on) } else { Ok(()) }
    }

    pub fn paint(&mut self, s: &Screen, t: &Theme, focus: bool, m: &Marks) -> Result<()> {
        let (h, now, row, k) = (self.view.h, Instant::now(), self.row, self.k);
        let (a, b) = (self.y.value(now), self.y.target());
        let far = h * 1.5;
        let (lo, hi) = (a.min(b).max(b - far), a.max(b).min(b + far) + h);
        let top = self.top(s);
        if lo < self.painted.0 || hi > self.painted.1 || self.painted.1 == 0.0 {
            // Quem está lendo o histórico vai rolar mais; quem está no fim, não.
            let more = if self.stuck { 0.0 } else { h * 0.6 };
            let first = (((lo - more - top) / row).floor().max(0.0) as usize).min(s.len() - 1);
            let last = (((hi + more - top) / row).ceil().max(0.0) as usize).clamp(first + 1, s.len());
            if self.words.len() > 6000 {
                self.words.clear();
            }
            let (gfx, kinds, words, cell, pal) = (&self.gfx, &self.kinds, &mut self.words, self.cell, t.pal);
            let block_at = (s.block && s.shown && focus).then(|| s.cursor());
            self.layer.paint(self.view.w, (last - first) as f32 * row + 1.0, k, |p| {
                for i in first..last {
                    let y = (i - first) as f32 * row;
                    line(p, s.line(i), s.gone + i, y, s.cols, &pal, m, focus, cell, row, k, block_at.filter(|c| c.1 == i).map(|c| c.0), &mut |p, text, bold, x, y, col| {
                        let key = (text, bold);
                        if !words.contains_key(&key) {
                            let Ok(q) = gfx.shared.para(&kinds[usize::from(bold)], &key.0, 1e5, 0.0) else { return };
                            words.insert(key.clone(), q);
                        }
                        p.para(&words[&key], x, y, col);
                    });
                }
            })?;
            let y = top + first as f32 * row;
            self.layer.visual.SetOffset(windows_numerics::Vector3 { X: 0.0, Y: (y * k).round(), Z: 0.0 })?;
            self.painted = (if first == 0 { f32::MIN } else { y }, if last == s.len() { f32::MAX } else { top + last as f32 * row });
        }
        let (x, y) = s.cursor();
        self.caret.visual.SetIsVisible(s.shown && !s.block && focus)?;
        let r = rect(EDGE + x as f32 * self.cell, top + y as f32 * row + row * 0.06, 2.0, row * 0.88);
        self.caret.glide(r.scale(k), t.motion.feedback())
    }
    pub fn appear(&self, t: &Theme) -> Result<()> {
        fade(&self.hold, Some(0.0), 1.0, t.motion.content_in(), Duration::ZERO)
    }
}

/// Letras que a fonte do terminal tem, todas com a mesma largura.
fn plain(c: char) -> bool {
    (c as u32) < 0x250 || matches!(c as u32, 0x370..=0x52f | 0x2010..=0x2027 | 0x2190..=0x2193)
}
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn line(p: &Painter, l: &Line, n: usize, y: f32, cols: usize, pal: &Palette, m: &Marks, focus: bool, cell: f32, row: f32, k: f32, cur: Option<usize>, text: &mut dyn FnMut(&Painter, String, bool, f32, f32, Color)) {
    let x = |c: usize| ((EDGE + c as f32 * cell) * k).round() / k;
    let len = l.cells.len().min(cols);
    // Os fundos primeiro, juntando os iguais.
    let mut i = 0;
    while i < len {
        let b = colors(&l.cells[i], pal).1;
        let mut j = i + 1;
        while j < len && colors(&l.cells[j], pal).1 == b {
            j += 1;
        }
        if let Some(b) = b {
            p.fill(rect(x(i), y, x(j) - x(i), row), 0.0, b);
        }
        i = j;
    }
    let from = m.found.partition_point(|f| f.0 < n);
    for (q, f) in m.found.iter().enumerate().skip(from).take_while(|f| f.1 .0 == n) {
        p.fill(rect(x(f.1), y + 1.0, x(f.2) - x(f.1), row - 2.0), 4.0, if m.now == Some(q) { pal.accent.alpha(0.6) } else { pal.warn.alpha(0.32) });
    }
    if let Some((a, b)) = m.sel.filter(|(a, b)| n >= a.0 && n <= b.0) {
        let from = if n == a.0 { a.1 } else { 0 };
        let to = if n == b.0 { b.1 } else if l.wraps { cols } else { vt_len(l).max(from) + 1 };
        if to > from {
            p.fill(rect(x(from), y, x(to) - x(from), row), 4.0, pal.accent.alpha(if focus { 0.38 } else { 0.22 }));
        }
    }
    if let Some(c) = cur {
        p.fill(rect(x(c), y, x(c + 1) - x(c), row), 2.0, pal.accent);
    }
    let mut i = 0;
    while i < len {
        let c = l.cells[i];
        if c.how & (TAIL | HIDE) != 0 || c.c == ' ' && c.how & (UNDER | STRIKE) == 0 {
            i += 1;
            continue;
        }
        let col = if cur == Some(i) { pal.on_accent } else { colors(&c, pal).0 };
        let wide = if c.how & WIDE != 0 { 2 } else { 1 };
        let mut j = i + wide;
        if block(p, c.c, rect(x(i), y, x(j) - x(i), row), col, k) {
            i = j;
            continue;
        }
        if plain(c.c) && cur != Some(i) {
            while j < len && cur != Some(j) && plain(l.cells[j].c) && (l.cells[j].fg, l.cells[j].bg, l.cells[j].how) == (c.fg, c.bg, c.how) {
                j += 1;
            }
        }
        let s = l.text(i, j);
        text(p, s.trim_end().to_string(), c.how & BOLD != 0, EDGE + i as f32 * cell, y, col);
        let w = x(j) - x(i);
        if c.how & UNDER != 0 {
            p.fill(rect(x(i), y + ((row * 0.9) * k).round() / k, w, 1.0), 0.0, col);
        }
        if c.how & STRIKE != 0 {
            p.fill(rect(x(i), y + ((row * 0.54) * k).round() / k, w, 1.0), 0.0, col);
        }
        i = j;
    }
}
/// Até onde vai o que está escrito.
pub fn vt_len(l: &Line) -> usize {
    l.cells.iter().rposition(|c| c.c != ' ' || c.how & TAIL != 0).map_or(0, |i| i + 1)
}

/// O texto de um trecho: as linhas quebradas pela largura voltam a ser uma só.
pub fn copy(s: &Screen, a: Spot, b: Spot) -> String {
    let mut o = String::new();
    for n in a.0.max(s.gone)..=b.0.min(s.gone + s.len() - 1) {
        let l = s.line(n - s.gone);
        let from = if n == a.0 { a.1 } else { 0 };
        let last = n == b.0;
        let t = l.text(from, if last { b.1 } else { usize::MAX });
        if l.wraps && !last {
            o.push_str(&t);
        } else {
            o.push_str(t.trim_end());
            if !last {
                o.push_str("\r\n");
            }
        }
    }
    o
}
/// A palavra em volta de um lugar; caminhos e endereços contam como uma só.
pub fn word(s: &Screen, at: Spot) -> (Spot, Spot) {
    let l = s.line(at.0 - s.gone);
    let kind = |i: usize| {
        let c = l.at(i);
        if c.how & TAIL != 0 || !c.c.is_whitespace() && !"\"'`()[]{}<>|,;│".contains(c.c) { 1 } else if c.c.is_whitespace() { 0 } else { 2 }
    };
    let k = kind(at.1);
    let (mut a, mut b) = (at.1, at.1 + 1);
    while a > 0 && kind(a - 1) == k {
        a -= 1;
    }
    while b < s.cols && kind(b) == k {
        b += 1;
    }
    ((at.0, a), (at.0, b))
}
/// Tudo o que é igual a `q`, sem diferenciar maiúsculas.
pub fn find(s: &Screen, q: &str) -> Vec<(usize, usize, usize)> {
    let low = |c: char| c.to_lowercase().next().unwrap_or(c);
    let q: Vec<char> = q.chars().map(low).collect();
    let mut v = vec![];
    if q.is_empty() {
        return v;
    }
    for i in 0..s.len() {
        let l: Vec<(usize, char)> = s.line(i).cells.iter().enumerate().filter(|c| c.1.how & TAIL == 0).map(|(x, c)| (x, low(c.c))).collect();
        let mut x = 0;
        while x + q.len() <= l.len() {
            if q.iter().zip(&l[x..]).all(|(a, b)| *a == b.1) {
                let end = l[x + q.len() - 1];
                v.push((s.gone + i, l[x].0, end.0 + vt::width(end.1).max(1)));
                x += q.len();
            } else {
                x += 1;
            }
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn marcar_copiar_e_procurar() {
        let mut s = Screen::new(10, 3);
        s.feed("um C:\\ab\\cd ef\r\nOutra  \r\n你好 outra".as_bytes());
        // "um C:\ab\cd ef" ocupa duas linhas de dez.
        assert_eq!(copy(&s, (0, 0), (3, 10)), "um C:\\ab\\cd ef\r\nOutra\r\n你好 outra");
        assert_eq!(copy(&s, (0, 3), (1, 1)), "C:\\ab\\cd");
        assert_eq!(word(&s, (0, 5)), ((0, 3), (0, 10)));
        assert_eq!(find(&s, "OUTRA"), [(2, 0, 5), (3, 5, 10)]);
        assert_eq!(find(&s, "好"), [(3, 2, 4)]);
        assert!(find(&s, "").is_empty());
    }
}
