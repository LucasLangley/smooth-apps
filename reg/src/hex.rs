//! O editor de bytes: os endereços, os bytes em hexa e o texto deles, com o mesmo cursor.
use crate::value::{hex, unhex};
use smooth_base::style;
use smooth_compose::{Align, Painter};
use smooth_shapes::color::Palette;
use smooth_shapes::{rect, Rect};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

pub const WIDE: usize = 16;
const ROW: f32 = 21.0;
const CELL: f32 = 23.5;
const LETTER: f32 = 10.0;
const ADDR: f32 = 50.0;
/// Quanto pede de largura.
pub const NEED: f32 = ADDR + WIDE as f32 * (CELL + LETTER) + 26.0;

#[derive(Default)]
pub struct Hex {
    pub data: Vec<u8>,
    /// Entre bytes: de 0 até o tamanho.
    pub at: usize,
    from: usize,
    /// Já digitou o primeiro algarismo do byte em que está.
    half: bool,
    /// O cursor está na coluna do texto.
    pub letters: bool,
    /// Digitar empurra o que vem depois, em vez de trocar.
    pub push: bool,
    top: f32,
    room: Rect,
    follow: bool,
}
impl Hex {
    pub fn new(data: Vec<u8>) -> Hex {
        Hex { data, ..Default::default() }
    }
    pub fn span(&self) -> (usize, usize) {
        (self.at.min(self.from), self.at.max(self.from))
    }
    pub fn mark(&mut self, from: usize, to: usize) {
        (self.from, self.at) = (from.min(self.data.len()), to.min(self.data.len()));
        (self.half, self.follow) = (false, true);
    }
    fn cut(&mut self) -> bool {
        let (a, b) = self.span();
        self.data.drain(a..b);
        self.mark(a, a);
        a != b
    }
    pub fn insert(&mut self, b: &[u8]) {
        self.cut();
        self.data.splice(self.at..self.at, b.iter().copied());
        self.mark(self.at + b.len(), self.at + b.len());
    }
    pub fn typed(&mut self, c: char) {
        if self.letters {
            let c = c as u32;
            if !(0x20..0x100).contains(&c) || c == 0x7f {
                return;
            }
            if self.cut() || self.push || self.at == self.data.len() {
                self.data.insert(self.at, c as u8);
            } else {
                self.data[self.at] = c as u8;
            }
            return self.mark(self.at + 1, self.at + 1);
        }
        let Some(d) = c.to_digit(16).map(|d| d as u8) else { return };
        if self.half {
            let i = self.at;
            self.data[i] = self.data[i] & 0xf0 | d;
            return self.mark(i + 1, i + 1);
        }
        if self.cut() || self.push || self.at == self.data.len() {
            self.data.insert(self.at, d << 4);
        } else {
            self.data[self.at] = d << 4 | self.data[self.at] & 0xf;
        }
        self.mark(self.at, self.at);
        self.half = true;
    }
    pub fn marked(&self) -> String {
        let (a, b) = self.span();
        if self.letters { self.data[a..b].iter().map(|b| letter(*b)).collect() } else { hex(&self.data[a..b]) }
    }
    /// Cola bytes em hexa; na coluna do texto, as letras. Diz se deu.
    pub fn paste(&mut self, s: &str) -> bool {
        let b = if self.letters { s.chars().map(|c| u8::try_from(c as u32).ok()).collect() } else { unhex(s) };
        b.map(|b| self.insert(&b)).is_some()
    }
    pub fn key(&mut self, k: VIRTUAL_KEY, ctrl: bool, shift: bool) -> bool {
        let (n, page) = (self.data.len(), ((self.room.h / ROW) as usize).max(1) * WIDE);
        let line = self.at / WIDE * WIDE;
        let to = match k {
            VK_A if ctrl => {
                self.mark(0, n);
                return true;
            }
            VK_INSERT => {
                self.push = !self.push;
                return true;
            }
            VK_BACK | VK_DELETE => {
                if !self.cut() {
                    let i = if k == VK_BACK && !self.half { self.at.wrapping_sub(1) } else { self.at };
                    if i < n {
                        self.data.remove(i);
                        self.mark(i, i);
                    }
                }
                return true;
            }
            VK_LEFT => self.at.saturating_sub(1),
            VK_RIGHT => self.at + 1,
            VK_UP => self.at.checked_sub(WIDE).unwrap_or(self.at),
            VK_DOWN => self.at + WIDE,
            VK_PRIOR => self.at.saturating_sub(page),
            VK_NEXT => self.at + page,
            VK_HOME if ctrl => 0,
            VK_END if ctrl => n,
            VK_HOME => line,
            VK_END => line + WIDE - 1,
            _ => return false,
        };
        let from = if shift { self.from } else { to };
        self.mark(from, to);
        true
    }
    pub fn wheel(&mut self, n: i32) {
        self.top -= n as f32 / 120.0 * ROW * 3.0;
    }
    /// O byte num ponto, e se é na coluna do texto.
    pub fn spot(&self, (x, y): (f32, f32)) -> (usize, bool) {
        let (x, y) = (x - self.room.x - ADDR, (y - self.room.y + self.top).max(0.0));
        let split = WIDE as f32 * CELL + 13.0;
        let letters = x > split;
        let col = if letters { (x - split - 6.0) / LETTER } else { (x - if x > 8.0 * CELL { 6.0 } else { 0.0 }) / CELL };
        let col = col.clamp(0.0, WIDE as f32 - 1.0) as usize;
        (((y / ROW) as usize * WIDE + col).min(self.data.len()), letters)
    }
    /// Desenha e devolve onde pisca o cursor.
    pub fn draw(&mut self, p: &mut Painter, pal: &Palette, r: Rect, edit: bool) -> Option<Rect> {
        self.room = r;
        let rows = self.data.len() / WIDE + 1;
        let y = (self.at / WIDE) as f32 * ROW;
        if std::mem::take(&mut self.follow) {
            self.top = self.top.clamp((y + ROW - r.h).max(0.0), y);
        }
        self.top = self.top.clamp(0.0, (rows as f32 * ROW - r.h).max(0.0));
        let (a, b) = self.span();
        let mut caret = None;
        p.clip(r);
        for n in (self.top / ROW) as usize..rows.min(((self.top + r.h) / ROW) as usize + 1) {
            let y = r.y + n as f32 * ROW - self.top;
            p.text(&format!("{:05x}", n * WIDE), rect(r.x, y, ADDR, ROW), style(12.0, 450, pal.faint, Align::Left));
            for c in 0..WIDE {
                let i = n * WIDE + c;
                let x = r.x + ADDR + c as f32 * CELL + if c >= 8 { 6.0 } else { 0.0 };
                let t = r.x + ADDR + WIDE as f32 * CELL + 19.0 + c as f32 * LETTER;
                if i == self.at {
                    let c = if self.letters { rect(t, y + 2.0, 1.4, 17.0) } else { rect(x + if self.half { CELL / 2.0 } else { 2.0 }, y + 2.0, 1.4, 17.0) };
                    caret = Some(c).filter(|c| edit && c.y >= r.y - 1.0 && c.bottom() <= r.bottom() + 1.0);
                    // Onde se está, na outra coluna.
                    p.fill(if self.letters { rect(x + 1.0, y + 1.0, CELL - 2.0, ROW - 2.0) } else { rect(t, y + 1.0, LETTER, ROW - 2.0) }, 4.0, pal.track);
                }
                let Some(v) = self.data.get(i) else { continue };
                if (a..b).contains(&i) {
                    p.fill(rect(x, y + 1.0, CELL + if c == 7 && i + 1 < b { 6.0 } else { 0.0 }, ROW - 2.0), 3.0, pal.accent.alpha(0.38));
                    p.fill(rect(t, y + 1.0, LETTER, ROW - 2.0), 2.0, pal.accent.alpha(0.38));
                }
                p.text(&format!("{v:02x}"), rect(x, y, CELL, ROW), style(13.0, 450, if *v == 0 { pal.dim } else { pal.text }, Align::Center));
                let l = letter(*v);
                p.text(l.encode_utf8(&mut [0; 4]), rect(t - 3.0, y, LETTER + 6.0, ROW), style(12.5, 450, if l == '·' { pal.faint } else { pal.text }, Align::Center));
            }
        }
        p.unclip();
        caret
    }
    /// Quanto não cabe, e onde se está.
    pub fn slack(&self) -> (f32, f32) {
        (((self.data.len() / WIDE + 1) as f32 * ROW - self.room.h).max(0.0), self.top)
    }
}
fn letter(b: u8) -> char {
    if (0x21..0x7f).contains(&b) || b > 0xa0 { b as char } else if b == b' ' { ' ' } else { '·' }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn digita_troca_e_apaga() {
        let mut h = Hex::new(vec![1, 2, 3]);
        "ff".chars().for_each(|c| h.typed(c));
        assert_eq!((h.data.clone(), h.at), (vec![0xff, 2, 3], 1));
        // Sair no meio de um byte deixa o outro algarismo como estava.
        h.typed('a');
        h.key(VK_RIGHT, false, false);
        assert_eq!((h.data.clone(), h.at), (vec![0xff, 0xa2, 3], 2));
        h.key(VK_END, true, false);
        "1x2".chars().for_each(|c| h.typed(c));
        assert_eq!(h.data, vec![0xff, 0xa2, 3, 0x12]);
        h.key(VK_BACK, false, false);
        h.key(VK_HOME, true, false);
        h.key(VK_DELETE, false, false);
        assert_eq!(h.data, vec![0xa2, 3]);
        h.key(VK_INSERT, false, false);
        "00".chars().for_each(|c| h.typed(c));
        assert_eq!(h.data, vec![0, 0xa2, 3]);
        h.key(VK_BACK, false, false);
        h.key(VK_BACK, false, false);
        assert_eq!(h.data, vec![0xa2, 3]);
    }
    #[test]
    fn letras_e_trechos() {
        let mut h = Hex::new(b"casa".to_vec());
        h.letters = true;
        h.typed('m');
        assert_eq!(h.data, b"masa");
        h.mark(1, 3);
        assert_eq!(h.marked(), "as");
        h.typed('o');
        assert_eq!((h.data.as_slice(), h.at), (&b"moa"[..], 2));
        h.letters = false;
        h.key(VK_A, true, false);
        assert_eq!(h.marked(), "6d 6f 61");
        assert!(!h.paste("xyz") && h.paste("01,02"));
        assert_eq!(h.data, [1, 2]);
        h.letters = true;
        assert!(h.paste("é") && !h.paste("🎈"));
        assert_eq!(h.data, [1, 2, 0xe9]);
        h.key(VK_DOWN, false, false);
        assert_eq!(h.at, 3);
    }
}
