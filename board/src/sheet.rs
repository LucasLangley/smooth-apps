//! O que há num quadro: riscos, formas, textos e notas; como se acha, muda, guarda e desfaz.
use smooth_base::ink::{Stroke, Tool};
use smooth_compose::painter::{Para, Shared};
use smooth_compose::Painter;
use smooth_shapes::color::{rgb, Color, Palette};
use smooth_shapes::{rect, Rect};
use std::rc::Rc;

/// A cor do texto do tema: preta no claro, branca no escuro.
pub const AUTO: u32 = u32::MAX;
type At = (f32, f32);

#[derive(Clone, Debug, PartialEq)]
pub struct Words {
    pub at: At,
    pub size: f32,
    pub text: String,
    /// Papel colorido atrás, com largura certa.
    pub note: bool,
    pub w: f32,
    pub h: f32,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Ink(Stroke),
    Words(Words),
}
#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    pub col: u32,
    pub kind: Kind,
}
pub fn tint(col: u32, pal: &Palette) -> Color {
    if col == AUTO { pal.text } else { rgb(col) }
}
impl Words {
    pub fn new(at: At, size: f32, note: bool) -> Words {
        let mut w = Words { at, size, text: String::new(), note, w: 0.0, h: 0.0 };
        (w.w, w.h) = w.least();
        w
    }
    fn least(&self) -> At {
        if self.note { (self.size * 12.5, self.size * 12.5) } else { (self.size * 0.5, self.size * 1.35) }
    }
    fn pad(&self) -> f32 {
        if self.note { self.size * 0.8 } else { 0.0 }
    }
    /// O texto arrumado, ampliado `z` vezes.
    pub fn para(&self, s: &Shared, z: f32) -> Option<Para> {
        let size = self.size * z;
        let t = s.kind("", size, 500, self.note, size * 1.35).ok()?;
        s.para(&t, &self.text, if self.note { (self.w - 2.0 * self.pad()) * z } else { 1e5 }, 0.0).ok()
    }
    /// Onde o texto começa, no quadro.
    pub fn start(&self) -> At {
        (self.at.0 + self.pad(), self.at.1 + self.pad())
    }
    pub fn fit(&mut self, s: &Shared) {
        let least = self.least();
        self.w = least.0;
        // Medido ampliado, para a medida não depender do arredondamento das letras.
        let m = self.para(s, 1.0).map_or((0.0, 0.0), |p| (p.width, p.height));
        if !self.note {
            self.w = least.0.max(m.0);
        }
        self.h = least.1.max(m.1 + 2.0 * self.pad());
    }
}
impl Shape {
    pub fn bounds(&self) -> Rect {
        match &self.kind {
            Kind::Ink(s) => s.bounds(),
            Kind::Words(w) => rect(w.at.0, w.at.1, w.w, w.h),
        }
    }
    pub fn shift(&mut self, dx: f32, dy: f32) {
        match &mut self.kind {
            Kind::Ink(s) => s.points.iter_mut().for_each(|p| *p = (p.0 + dx, p.1 + dy)),
            Kind::Words(w) => w.at = (w.at.0 + dx, w.at.1 + dy),
        }
    }
    /// Cresce ou encolhe a partir de um canto parado.
    pub fn scale(&mut self, o: At, f: f32) {
        let go = |p: At| (o.0 + (p.0 - o.0) * f, o.1 + (p.1 - o.1) * f);
        match &mut self.kind {
            Kind::Ink(s) => {
                s.points.iter_mut().for_each(|p| *p = go(*p));
                s.width = (s.width * f).clamp(0.05, 4000.0);
            }
            Kind::Words(w) => {
                w.at = go(w.at);
                (w.size, w.w, w.h) = (w.size * f, w.w * f, w.h * f);
            }
        }
    }
    /// Se o ponto pega nisto, com `slack` de folga.
    pub fn hit(&self, at: At, slack: f32) -> bool {
        let b = self.bounds();
        if !b.inset(-slack, -slack).contains(at.0, at.1) {
            return false;
        }
        let Kind::Ink(s) = &self.kind else { return true };
        let far = s.width / 2.0 + slack;
        match s.tool {
            Tool::Box | Tool::Oval if s.fill => s.frame().inset(-slack, -slack).contains(at.0, at.1),
            Tool::Box => {
                let f = s.frame();
                f.inset(-far, -far).contains(at.0, at.1) && !(f.w > 2.0 * far && f.h > 2.0 * far && f.inset(far, far).contains(at.0, at.1))
            }
            Tool::Oval => {
                let f = s.frame();
                let (a, b) = (f.w / 2.0, f.h / 2.0);
                let e = |a: f32, b: f32| if a <= 0.0 || b <= 0.0 { f32::MAX } else { ((at.0 - f.cx()) / a).powi(2) + ((at.1 - f.cy()) / b).powi(2) };
                e(a + far, b + far) <= 1.0 && e(a - far, b - far) >= 1.0
            }
            _ if s.points.len() == 1 => dist(at, s.points[0], s.points[0]) <= far,
            _ => s.points.windows(2).any(|p| dist(at, p[0], p[1]) <= far),
        }
    }
    /// `o`: onde fica o começo do quadro na tela; `z`: a ampliação.
    pub fn draw(&self, p: &mut Painter, pal: &Palette, o: At, z: f32) {
        match &self.kind {
            Kind::Ink(s) => Stroke { color: tint(self.col, pal), ..s.clone() }.draw(p, o, z),
            Kind::Words(w) => {
                let r = rect(o.0 + w.at.0 * z, o.1 + w.at.1 * z, w.w * z, w.h * z);
                let ink = if w.note {
                    let c = if self.col == AUTO { rgb(0xf5d565) } else { rgb(self.col).mix(Color::WHITE, 0.35) };
                    p.fill(r, 8.0 * (w.size * z / 16.0).min(2.0), c);
                    rgb(0x1c1c1f)
                } else {
                    tint(self.col, pal)
                };
                // Longe demais para ler, o texto não vale o trabalho.
                if w.size * z >= 2.5 {
                    if let Some(t) = w.para(p.shared(), z) {
                        let s = w.start();
                        p.para(&t, o.0 + s.0 * z, o.1 + s.1 * z, ink);
                    }
                }
            }
        }
    }
}
/// Do ponto até o trecho mais próximo de uma reta.
pub fn dist(p: At, a: At, b: At) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let n = dx * dx + dy * dy;
    let t = if n > 0.0 { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / n).clamp(0.0, 1.0) } else { 0.0 };
    (p.0 - a.0 - t * dx).hypot(p.1 - a.1 - t * dy)
}
pub fn around<'a>(v: impl Iterator<Item = &'a Shape>) -> Option<Rect> {
    v.map(Shape::bounds).reduce(|a, b| {
        let (x, y) = (a.x.min(b.x), a.y.min(b.y));
        rect(x, y, a.right().max(b.right()) - x, a.bottom().max(b.bottom()) - y)
    })
}

#[derive(Default)]
pub struct Sheet {
    pub all: Vec<Rc<Shape>>,
    /// Canto do quadro que está no canto da tela, e a ampliação.
    pub pan: At,
    pub zoom: f32,
    undo: Vec<Vec<Rc<Shape>>>,
    redo: Vec<Vec<Rc<Shape>>>,
}
const STEPS: usize = 200;
impl Sheet {
    pub fn new() -> Sheet {
        Sheet { zoom: 1.0, ..Default::default() }
    }
    /// Guarda como está, antes de mudar.
    pub fn mark(&mut self) {
        self.undo.push(self.all.clone());
        if self.undo.len() > STEPS {
            self.undo.remove(0);
        }
        self.redo.clear();
    }
    /// Se a mudança não mudou nada, esquece que ela existiu.
    pub fn unmark(&mut self) {
        if self.undo.last().is_some_and(|u| u.len() == self.all.len() && u.iter().zip(&self.all).all(|(a, b)| Rc::ptr_eq(a, b) || a == b)) {
            self.undo.pop();
        }
    }
    /// Junta o último passo ao anterior a ele: a peça nova e o que se escreve nela são um só.
    pub fn forget_last(&mut self) {
        if let Some(last) = self.undo.last_mut() {
            last.pop();
        }
    }
    pub fn can(&self, back: bool) -> bool {
        !if back { &self.undo } else { &self.redo }.is_empty()
    }
    pub fn step(&mut self, back: bool) -> bool {
        let (from, to) = if back { (&mut self.undo, &mut self.redo) } else { (&mut self.redo, &mut self.undo) };
        let Some(v) = from.pop() else { return false };
        to.push(std::mem::replace(&mut self.all, v));
        true
    }
    pub fn at(&self, p: At, slack: f32) -> Option<usize> {
        self.all.iter().rposition(|s| s.hit(p, slack))
    }
    pub fn write(&self) -> String {
        let mut o = format!("quadro 1\nv {:.1} {:.1} {:.3}\n", self.pan.0, self.pan.1, self.zoom);
        for s in &self.all {
            let c = if s.col == AUTO { "-".into() } else { format!("{:06x}", s.col) };
            match &s.kind {
                Kind::Ink(k) => {
                    o += &format!("i {} {c} {:.2} {}", TOOLS.iter().find(|t| t.1 == k.tool).map_or("p", |t| t.0), k.width, k.fill as u8);
                    k.points.iter().for_each(|p| o += &format!(" {:.1},{:.1}", p.0, p.1));
                }
                Kind::Words(w) => o += &format!("{} {c} {:.1} {:.1} {:.2} {}", if w.note { 'n' } else { 't' }, w.at.0, w.at.1, w.size, w.text.replace('\\', "\\\\").replace('\n', "\\n")),
            }
            o.push('\n');
        }
        o
    }
    /// `None` se não é um quadro. Linha que não se entende fica de fora.
    pub fn read(s: &str) -> Option<Sheet> {
        let mut l = s.lines();
        if l.next()?.trim() != "quadro 1" {
            return None;
        }
        let mut b = Sheet::new();
        for l in l {
            if let Some(v) = l.strip_prefix("v ") {
                if let [x, y, z] = v.split(' ').filter_map(num).collect::<Vec<_>>()[..] {
                    (b.pan, b.zoom) = ((x, y), z.clamp(LEAST, MOST));
                }
            } else if let Some(s) = shape(l) {
                b.all.push(Rc::new(s));
            }
        }
        Some(b)
    }
}
pub const LEAST: f32 = 0.05;
pub const MOST: f32 = 8.0;
const TOOLS: [(&str, Tool); 6] = [("p", Tool::Pen), ("m", Tool::Marker), ("l", Tool::Line), ("a", Tool::Arrow), ("r", Tool::Box), ("o", Tool::Oval)];
/// Um número que cabe num quadro.
fn num(s: &str) -> Option<f32> {
    s.parse::<f32>().ok().filter(|n| n.is_finite() && n.abs() < 1e7)
}
fn shape(l: &str) -> Option<Shape> {
    let col = |s: &str| if s == "-" { Some(AUTO) } else { u32::from_str_radix(s, 16).ok().filter(|c| *c <= 0xffffff) };
    if let Some(l) = l.strip_prefix("i ") {
        let mut v = l.split(' ');
        let t = v.next()?;
        let tool = TOOLS.iter().find(|x| x.0 == t)?.1;
        let (c, width, fill) = (col(v.next()?)?, num(v.next()?)?, v.next()? == "1");
        let points: Vec<At> = v.map(|p| p.split_once(',').and_then(|(x, y)| Some((num(x)?, num(y)?)))).collect::<Option<_>>()?;
        if points.is_empty() || width <= 0.0 {
            return None;
        }
        return Some(Shape { col: c, kind: Kind::Ink(Stroke { tool, color: Color::WHITE, width, fill, points }) });
    }
    let mut v = l.splitn(6, ' ');
    let note = match v.next()? {
        "n" => true,
        "t" => false,
        _ => return None,
    };
    let (c, x, y, size) = (col(v.next()?)?, num(v.next()?)?, num(v.next()?)?, num(v.next()?)?);
    if size <= 0.0 {
        return None;
    }
    let (mut text, mut esc) = (String::new(), false);
    for ch in v.next().unwrap_or("").chars() {
        match (esc, ch) {
            (false, '\\') => {
                esc = true;
                continue;
            }
            (true, 'n') => text.push('\n'),
            _ => text.push(ch),
        }
        esc = false;
    }
    Some(Shape { col: c, kind: Kind::Words(Words { text, ..Words::new((x, y), size, note) }) })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ink(tool: Tool, fill: bool, p: &[At]) -> Shape {
        Shape { col: 0xe5484d, kind: Kind::Ink(Stroke { tool, color: Color::WHITE, width: 4.0, fill, points: p.to_vec() }) }
    }
    #[test]
    fn vai_e_volta() {
        let mut b = Sheet::new();
        b.pan = (-12.5, 40.0);
        b.zoom = 1.25;
        b.all = vec![
            Rc::new(ink(Tool::Pen, false, &[(0.0, 0.0), (10.5, -3.0)])),
            Rc::new(ink(Tool::Oval, true, &[(0.0, 0.0), (50.0, 30.0)])),
            Rc::new(Shape { col: AUTO, kind: Kind::Words(Words { text: "um dois\n\\n três\\".into(), ..Words::new((5.0, 6.0), 16.0, true) }) }),
        ];
        let s = b.write();
        let c = Sheet::read(&s).unwrap();
        assert_eq!((c.all.clone(), c.pan, c.zoom), (b.all.clone(), b.pan, b.zoom));
        assert_eq!(c.write(), s);
    }
    #[test]
    fn estragado_nao_derruba() {
        assert!(Sheet::read("").is_none() && Sheet::read("outra coisa\n").is_none());
        let b = Sheet::read("quadro 1\nv 1 2\nv NaN 0 1\ni p zz 4 0 1,1\ni p - 4 0\ni p - 4 0 1,inf\ni x - 4 0 1,1\nt - 1 1 -5 oi\nn - 1\nlixo\ni l - 4 0 1,1 2,2\n").unwrap();
        assert_eq!((b.all.len(), b.zoom), (1, 1.0));
    }
    #[test]
    fn onde_pega() {
        let l = ink(Tool::Pen, false, &[(0.0, 0.0), (100.0, 0.0)]);
        assert!(l.hit((50.0, 3.0), 2.0) && !l.hit((50.0, 9.0), 2.0) && !l.hit((120.0, 0.0), 2.0));
        let b = ink(Tool::Box, false, &[(0.0, 0.0), (100.0, 100.0)]);
        assert!(b.hit((1.0, 50.0), 2.0) && !b.hit((50.0, 50.0), 2.0));
        assert!(ink(Tool::Box, true, &[(0.0, 0.0), (100.0, 100.0)]).hit((50.0, 50.0), 2.0));
        let o = ink(Tool::Oval, false, &[(0.0, 0.0), (100.0, 60.0)]);
        assert!(o.hit((100.0, 30.0), 2.0) && !o.hit((50.0, 30.0), 2.0) && !o.hit((1.0, 1.0), 2.0));
    }
    #[test]
    fn desfaz_e_refaz() {
        let mut b = Sheet::new();
        b.mark();
        b.unmark();
        assert!(!b.can(true));
        b.mark();
        b.all.push(Rc::new(ink(Tool::Line, false, &[(0.0, 0.0), (9.0, 9.0)])));
        b.unmark();
        assert!(b.step(true) && b.all.is_empty() && !b.step(true));
        assert!(b.step(false) && b.all.len() == 1 && !b.can(false));
    }
    #[test]
    fn move_e_cresce() {
        let mut s = ink(Tool::Line, false, &[(10.0, 10.0), (20.0, 20.0)]);
        s.shift(5.0, -5.0);
        s.scale((15.0, 5.0), 2.0);
        let Kind::Ink(k) = &s.kind else { unreachable!() };
        assert_eq!((k.points.clone(), k.width), (vec![(15.0, 5.0), (35.0, 25.0)], 8.0));
    }
}
