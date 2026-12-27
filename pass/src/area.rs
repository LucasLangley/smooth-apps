//! Um texto de várias linhas que se edita: as anotações. O conteúdo é um `Field` com quebras.
use smooth_base::field::Field;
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
    /// Devolve onde pisca o cursor, se ele está à vista.
    pub fn draw(&mut self, p: &mut Painter, pal: &Palette, r: Rect, f: &Field, edit: bool) -> Option<Rect> {
        if self.kind.is_none() {
            self.kind = p.shared().kind("", 13.0, 450, true, ROW).ok();
        }
        self.room = r;
        self.para = self.kind.as_ref().and_then(|k| p.shared().para(k, &f.string(), r.w, 0.0).ok());
        let para = self.para.as_ref()?;
        let (x, y) = para.spot(units(f, f.caret));
        if std::mem::take(&mut self.follow) {
            self.top = self.top.clamp((y + ROW - r.h).max(0.0), y.max(0.0));
        }
        self.top = self.top.clamp(0.0, (para.height - r.h).max(0.0));
        p.clip(r.inset(-2.0, 0.0));
        let (a, b) = f.span();
        if a != b && edit {
            for q in para.boxes(units(f, a), units(f, b)) {
                p.fill(rect(r.x + q.x, r.y - self.top + q.y, q.w.max(3.0), q.h), 3.0, pal.accent.alpha(0.38));
            }
        }
        p.para(para, r.x, r.y - self.top, pal.text);
        p.unclip();
        let c = rect(r.x + x, r.y - self.top + y + 1.0, 1.4, 18.0);
        (c.y >= r.y - 2.0 && c.bottom() <= r.bottom() + 2.0).then_some(c)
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
