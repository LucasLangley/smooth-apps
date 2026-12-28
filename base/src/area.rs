//! Um texto de várias linhas que se edita: as anotações. O conteúdo é um `Field` com quebras.
use crate::field::Field;
use smooth_compose::painter::{Para, Type};
use smooth_compose::Painter;
use smooth_shapes::color::Palette;
use smooth_shapes::{rect, Rect};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

const ROW: f32 = 20.0;
#[derive(Default)]
pub struct Area {
    top: f32,
    /// O cursor andou: a próxima pintura rola até ele.
    pub follow: bool,
    room: Rect,
    para: Option<Para>,
    kind: Option<Type>,
    /// O texto e a largura com que as linhas foram quebradas.
    made: (String, f32),
    /// De onde até onde, em unidades de UTF-16: negritos, e os links com a sua cor.
    bold: Vec<(usize, usize)>,
    links: Vec<(usize, usize)>,
}
/// Lugares em letras para lugares em UTF-16, e de volta.
fn units(f: &Field, n: usize) -> usize {
    f.part(0, n).encode_utf16().count()
}
fn letters(f: &Field, n: usize) -> usize {
    let mut u = 0;
    f.string().chars().take_while(|c| {
        u += c.len_utf16();
        u <= n
    })
    .count()
}
impl Area {
    /// Só para ler: com negritos e links.
    pub fn page(bold: Vec<(usize, usize)>, links: Vec<(usize, usize)>) -> Area {
        Area { bold, links, ..Area::default() }
    }
    /// Devolve onde pisca o cursor, se ele está à vista.
    pub fn draw(&mut self, p: &mut Painter, pal: &Palette, r: Rect, f: &Field, edit: bool) -> Option<Rect> {
        if self.kind.is_none() {
            self.kind = p.shared().kind("", 13.0, 450, true, ROW).ok();
        }
        self.room = r;
        let text = f.string();
        if self.para.is_none() || self.made.1 != r.w || self.made.0 != text {
            self.para = self.kind.as_ref().and_then(|k| p.shared().para(k, &text, r.w, 0.0).ok());
            if let Some(p) = self.para.as_mut().filter(|_| !self.bold.is_empty()) {
                p.heavy(&self.bold);
            }
            self.made = (text, r.w);
        }
        let para = self.para.as_ref()?;
        let (x, y) = para.spot(units(f, f.caret));
        if std::mem::take(&mut self.follow) {
            // Com a altura de uma linha só, o arredondamento pode deixar o menor acima do maior.
            let least = (y + ROW - r.h).max(0.0);
            self.top = self.top.clamp(least, y.max(least));
        }
        self.top = self.top.clamp(0.0, (para.height - r.h).max(0.0));
        p.clip(r.inset(-2.0, 0.0));
        let (a, b) = f.span();
        if a != b {
            for q in para.boxes(units(f, a), units(f, b)) {
                p.fill(rect(r.x + q.x, r.y - self.top + q.y, q.w.max(3.0), q.h), 3.0, pal.accent.alpha(0.38));
            }
        }
        p.para(para, r.x, r.y - self.top, pal.text);
        for (a, b) in &self.links {
            let v = para.boxes(*a, *b);
            p.para_in(para, r.x, r.y - self.top, &v, pal.accent);
            for q in v {
                p.fill(rect(r.x + q.x, r.y - self.top + q.y + ROW * 0.86, q.w, 1.0), 0.0, pal.accent.alpha(0.5));
            }
        }
        p.unclip();
        let c = rect(r.x + x, r.y - self.top + y + 1.0, 1.4, 18.0);
        (edit && c.y >= r.y - 2.0 && c.bottom() <= r.bottom() + 2.0).then_some(c)
    }
    /// O link debaixo deste ponto.
    pub fn link(&self, (x, y): (f32, f32)) -> Option<usize> {
        let p = self.para.as_ref().filter(|_| self.room.contains(x, y))?;
        let (x, y) = (x - self.room.x, y - self.room.y + self.top);
        self.links.iter().position(|(a, b)| p.boxes(*a, *b).iter().any(|q| q.contains(x, y)))
    }
    pub fn room(&self) -> Rect {
        self.room
    }
    /// Quanto do texto não cabe, e onde se está.
    pub fn slack(&self) -> (f32, f32) {
        (self.para.as_ref().map_or(0.0, |p| p.height - self.room.h).max(0.0), self.top)
    }
    pub fn at(&self, (x, y): (f32, f32), f: &Field) -> usize {
        self.para.as_ref().map_or(0, |p| letters(f, p.at(x - self.room.x, y - self.room.y + self.top)))
    }
    /// Sobe, desce e vai às pontas da linha que se vê.
    pub fn step(&mut self, f: &mut Field, k: VIRTUAL_KEY, shift: bool) {
        let Some(p) = &self.para else { return };
        let (x, y) = p.spot(units(f, f.caret));
        let to = match k {
            VK_HOME => p.at(-1.0, y + 2.0),
            VK_END => p.at(1e5, y + 2.0),
            VK_UP if y < ROW * 0.5 => 0,
            VK_UP => p.at(x, y - ROW * 0.5),
            _ => p.at(x, y + ROW * 1.5),
        };
        let to = letters(f, to);
        let (a, b) = f.span();
        let from = if f.caret == a { b } else { a };
        f.mark(if shift { from } else { to }, to);
        self.follow = true;
    }
    pub fn wheel(&mut self, n: i32) -> bool {
        let most = self.para.as_ref().map_or(0.0, |p| p.height - self.room.h).max(0.0);
        let to = (self.top - n as f32 / 120.0 * ROW * 3.0).clamp(0.0, most);
        std::mem::replace(&mut self.top, to) != to
    }
}
