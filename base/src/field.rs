//! Uma linha de texto que se edita: a busca e a troca de nome usam a mesma.
use crate::style;
use smooth_compose::{Align, Painter};
use smooth_shapes::color::Palette;
use smooth_shapes::{rect, Rect};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

#[derive(Clone, Debug, Default)]
pub struct Field {
    text: Vec<char>,
    pub caret: usize,
    /// A outra ponta do trecho marcado; igual ao cursor quando não há nada marcado.
    anchor: usize,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Did {
    Nothing,
    Moved,
    Changed,
}

impl Field {
    pub fn new(s: &str) -> Field {
        let text: Vec<char> = s.chars().collect();
        let n = text.len();
        Field { text, caret: n, anchor: n }
    }
    pub fn string(&self) -> String {
        self.text.iter().collect()
    }
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }
    /// O mesmo campo com bolinhas no lugar das letras.
    pub fn dots(&self) -> Field {
        Field { text: vec!['•'; self.text.len()], ..*self }
    }
    /// Esvazia, e apaga da memória o que estava escrito.
    pub fn wipe(&mut self) {
        for c in &mut self.text {
            unsafe { std::ptr::write_volatile(c, '\0') };
        }
        *self = Field::default();
    }
    pub fn span(&self) -> (usize, usize) {
        (self.caret.min(self.anchor), self.caret.max(self.anchor))
    }
    pub fn part(&self, from: usize, to: usize) -> String {
        self.text[from..to].iter().collect()
    }
    pub fn marked(&self) -> String {
        let (a, b) = self.span();
        self.part(a, b)
    }
    pub fn mark(&mut self, from: usize, to: usize) {
        self.anchor = from.min(self.text.len());
        self.caret = to.min(self.text.len());
    }
    pub fn mark_all(&mut self) {
        self.mark(0, self.text.len());
    }
    pub fn insert(&mut self, s: &str) {
        let (a, b) = self.span();
        let new: Vec<char> = s.chars().collect();
        self.caret = a + new.len();
        self.anchor = self.caret;
        self.text.splice(a..b, new);
    }
    pub fn key(&mut self, k: VIRTUAL_KEY, ctrl: bool, shift: bool) -> Did {
        let n = self.text.len();
        let (a, b) = self.span();
        let to = match k {
            VK_A if ctrl => {
                self.mark_all();
                return Did::Moved;
            }
            VK_BACK | VK_DELETE => {
                if a == b {
                    match k {
                        VK_BACK if ctrl => self.anchor = 0,
                        VK_BACK => self.anchor = a.saturating_sub(1),
                        _ => self.anchor = (a + 1).min(n),
                    }
                }
                if self.anchor == self.caret {
                    return Did::Nothing;
                }
                self.insert("");
                return Did::Changed;
            }
            // Com um trecho marcado, a seta vai para a ponta dele.
            VK_LEFT if a != b && !shift => a,
            VK_RIGHT if a != b && !shift => b,
            VK_LEFT => self.caret.saturating_sub(1),
            VK_RIGHT => (self.caret + 1).min(n),
            VK_HOME => 0,
            VK_END => n,
            _ => return Did::Nothing,
        };
        self.caret = to;
        if !shift {
            self.anchor = to;
        }
        Did::Moved
    }
}

/// Um campo de uma linha com o trecho marcado e o cursor sempre à vista. Devolve onde está o
/// cursor e onde começa o texto, contados da borda do pintor.
pub fn text_field(p: &mut Painter, f: &Field, t: Rect, weight: u16, pal: &Palette, center: bool) -> (f32, f32) {
    let s = f.string();
    let wide = |to: usize| p.measure(&f.part(0, to), 13.0, weight);
    let (all, caret) = (p.measure(&s, 13.0, weight), wide(f.caret));
    let slip = if all > t.w { (caret - t.w + 2.0).max(0.0) } else if center { (all - t.w) / 2.0 } else { 0.0 };
    let x = t.x - slip;
    let (a, b) = f.span();
    let (from, to) = (wide(a), wide(b));
    p.clip(t.inset(-2.0, 0.0));
    if a != b {
        p.fill(rect(x + from - 1.0, t.y + 6.0, to - from + 2.0, t.h - 12.0), 4.0, pal.accent.alpha(0.38));
    }
    p.text(&s, rect(x, t.y, all + 6.0, t.h), style(13.0, weight, pal.text, Align::Left));
    p.unclip();
    (x + caret, x)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edita_como_se_espera() {
        let mut f = Field::new("ação.txt");
        f.mark(0, 4);
        f.insert("nota");
        assert_eq!(f.string(), "nota.txt");
        assert_eq!(f.key(VK_BACK, false, false), Did::Changed);
        assert_eq!(f.string(), "not.txt");
        f.key(VK_HOME, false, false);
        assert_eq!(f.key(VK_BACK, false, false), Did::Nothing);
        f.key(VK_RIGHT, false, true);
        assert_eq!(f.marked(), "n");
        f.key(VK_DELETE, false, false);
        assert_eq!((f.string().as_str(), f.caret), ("ot.txt", 0));
        f.key(VK_A, true, false);
        f.insert("");
        assert!(f.is_empty());
    }
}
