//! A folha: os pontos, e como voltar atrás.
use smooth_base::pic::Image;
use smooth_compose::{Gfx, Painter};
use smooth_shapes::{rect, Rect};

enum What {
    /// Um pedaço como era antes.
    Patch(i32, i32, Image),
    Whole(Image),
}
struct Step {
    what: What,
    /// Volta junto com o de antes: tirar de um lugar e pôr em outro é uma coisa só.
    join: bool,
}
pub struct Board {
    pub img: Image,
    /// Tem partes transparentes; a borracha então apaga de verdade em vez de pintar de branco.
    pub clear: bool,
    undo: Vec<Step>,
    redo: Vec<Step>,
    count: i64,
    saved: i64,
}
const MEMORY: usize = 600 << 20;

impl Board {
    pub fn new(img: Image) -> Board {
        Board { clear: img.clear(), img, undo: vec![], redo: vec![], count: 0, saved: 0 }
    }
    pub fn size(&self) -> (f32, f32) {
        (self.img.w as f32, self.img.h as f32)
    }
    pub fn dirty(&self) -> bool {
        self.count != self.saved
    }
    pub fn mark(&mut self) {
        self.saved = self.count;
    }
    pub fn can(&self) -> (bool, bool) {
        (!self.undo.is_empty(), !self.redo.is_empty())
    }
    fn push(&mut self, what: What, join: bool) {
        self.redo.clear();
        if self.saved > self.count {
            // O que estava salvo não volta mais.
            self.saved = -1;
        }
        self.count += 1;
        self.undo.push(Step { what, join });
        let size = |s: &Step| match &s.what { What::Patch(_, _, i) | What::Whole(i) => i.px.len() };
        let mut all: usize = self.undo.iter().map(size).sum();
        while all > MEMORY && self.undo.len() > 1 {
            all -= size(&self.undo.remove(0));
        }
    }
    /// Vai mexer dentro de `r`: guarda como está. Devolve os pontos inteiros, já dentro da folha.
    pub fn touch(&mut self, r: Rect, join: bool) -> Option<(i32, i32, i32, i32)> {
        let (x, y) = (r.x.floor() as i32, r.y.floor() as i32);
        let (w, h) = (r.right().ceil() as i32 - x, r.bottom().ceil() as i32 - y);
        let c = self.img.crop(x, y, w, h)?;
        let (x, y, w, h) = (x.max(0), y.max(0), c.w as i32, c.h as i32);
        self.push(What::Patch(x, y, c), join);
        Some((x, y, w, h))
    }
    /// Troca a folha toda.
    pub fn swap(&mut self, img: Image) {
        let old = std::mem::replace(&mut self.img, img);
        self.push(What::Whole(old), false);
        self.clear = self.img.clear();
    }
    /// Desenha em cima, dentro de `r`. `erase`: em vez de pintar, apaga.
    pub fn stamp(&mut self, gfx: &Gfx, r: Rect, erase: bool, draw: impl FnOnce(&Painter, (f32, f32))) {
        let Some((x, y, w, h)) = self.touch(r, false) else { return };
        let Ok(px) = gfx.offscreen(w as u32, h as u32, 1.0, |p| draw(p, (-x as f32, -y as f32))) else { return };
        let ink = Image { w: w as u32, h: h as u32, px };
        if !erase {
            return self.img.put(&ink, x, y, false);
        }
        for l in 0..h {
            for c in 0..w {
                let a = 255 - ink.px[((l * w + c) * 4 + 3) as usize] as u32;
                if a == 255 {
                    continue;
                }
                let t = &mut self.img.px[(((y + l) * self.img.w as i32 + x + c) * 4) as usize..][..4];
                let back = if self.clear { 0 } else { 255 - a };
                t.iter_mut().for_each(|v| *v = ((*v as u32 * a + 127) / 255 + back).min(255) as u8);
            }
        }
    }
    /// Tira um pedaço, deixando branco ou transparente no lugar.
    pub fn lift(&mut self, r: Rect) -> Option<Image> {
        let (x, y, w, h) = self.touch(r, false)?;
        let c = self.img.crop(x, y, w, h)?;
        let hole = Image::new(w as u32, h as u32, if self.clear { [0; 4] } else { [255; 4] });
        self.img.put(&hole, x, y, true);
        Some(c)
    }
    pub fn drop(&mut self, i: &Image, x: i32, y: i32, join: bool) {
        let join = join && !self.undo.is_empty();
        if self.touch(rect(x as f32, y as f32, i.w as f32, i.h as f32), join).is_some() {
            self.img.put(i, x, y, false);
        }
    }
    pub fn pour(&mut self, x: f32, y: f32, col: [u8; 4]) {
        if x < 0.0 || y < 0.0 || x >= self.img.w as f32 || y >= self.img.h as f32 {
            return;
        }
        let mut n = self.img.clone();
        if let Some((x, y, w, h)) = n.pour(x as u32, y as u32, col, 28) {
            self.touch(rect(x as f32, y as f32, w as f32, h as f32), false);
            self.img = n;
        }
    }
    /// A folha cresce ou encolhe pelo canto de baixo, sem esticar o desenho.
    pub fn sheet(&mut self, w: u32, h: u32) {
        let mut n = Image::new(w, h, if self.clear { [0; 4] } else { [255; 4] });
        n.put(&self.img, 0, 0, true);
        self.swap(n);
    }
    pub fn back(&mut self, redo: bool) -> bool {
        let mut any = false;
        loop {
            let from = if redo { &mut self.redo } else { &mut self.undo };
            // Refazendo, o que anda junto vem depois; desfazendo, vem antes.
            if redo && any && !from.last().is_some_and(|s| s.join) {
                break;
            }
            let Some(s) = from.pop() else { break };
            let what = match s.what {
                What::Whole(i) => What::Whole(std::mem::replace(&mut self.img, i)),
                What::Patch(x, y, i) => {
                    let old = self.img.crop(x, y, i.w as i32, i.h as i32).unwrap();
                    self.img.put(&i, x, y, true);
                    What::Patch(x, y, old)
                }
            };
            any = true;
            let n = Step { what, join: s.join };
            if redo { self.undo.push(n) } else { self.redo.push(n) }
            self.count += if redo { 1 } else { -1 };
            if !redo && !s.join {
                break;
            }
        }
        if any {
            self.clear = self.img.clear();
        }
        any
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn dot(i: &Image, x: u32, y: u32) -> [u8; 4] {
        i.px[((y * i.w + x) * 4) as usize..][..4].try_into().unwrap()
    }
    #[test]
    fn mover_volta_de_uma_vez() {
        let mut b = Board::new(Image::new(10, 10, [255; 4]));
        b.pour(3.0, 3.0, [1, 2, 3, 255]);
        let was = b.img.clone();
        let i = b.lift(rect(0.0, 0.0, 4.0, 4.0)).unwrap();
        assert_eq!(dot(&b.img, 1, 1), [255; 4]);
        b.drop(&Image::new(i.w, i.h, [9, 9, 9, 255]), 5, 5, true);
        let end = b.img.clone();
        assert!(b.dirty() && b.back(false) && b.img == was);
        assert!(b.back(true) && b.img == end);
        assert!(b.back(false) && b.back(false) && !b.dirty() && !b.back(false));
    }
    #[test]
    fn salvar_e_mudar_a_folha() {
        let mut b = Board::new(Image::new(4, 4, [255; 4]));
        b.sheet(6, 3);
        b.mark();
        assert_eq!((b.img.w, b.img.h, b.dirty()), (6, 3, false));
        b.back(false);
        assert!(b.dirty() && b.img.w == 4);
        // Depois de voltar e fazer outra coisa, o que foi salvo não é mais alcançado.
        b.pour(0.0, 0.0, [0, 0, 0, 255]);
        assert!(b.dirty());
        assert!(!b.clear);
    }
}
