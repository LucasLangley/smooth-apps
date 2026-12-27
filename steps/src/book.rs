//! Os passos e o arquivo em que ficam: um pedaço atrás do outro, com as imagens como estão.
use crate::tape::{small, Raw};
use smooth_base::lock::{Open, Pack};
use smooth_base::pic::Image;
use std::sync::Arc;

pub const EXT: &str = "passos";
const HEAD: &str = "Smooth Steps 1";

#[derive(Clone)]
pub struct Step {
    pub text: String,
    /// Onde foi o clique, na imagem.
    pub at: Option<(i32, i32)>,
    pub png: Arc<Vec<u8>>,
    pub size: (u32, u32),
    pub thumb: Arc<Image>,
}
/// Os passos de uma gravação, cada um com a sua frase.
pub fn told(v: Vec<Raw>) -> Vec<Step> {
    let mut before = String::new();
    v.into_iter()
        .map(|r| {
            let text = crate::tape::say(&r, &before);
            before = r.window;
            Step { text, at: r.at, thumb: Arc::new(r.thumb), png: r.png, size: r.size }
        })
        .collect()
}
impl PartialEq for Step {
    fn eq(&self, o: &Step) -> bool {
        self.text == o.text && self.at == o.at && Arc::ptr_eq(&self.png, &o.png)
    }
}
impl Step {
    pub fn image(&self) -> Option<Image> {
        Image::read(&self.png).ok()
    }
    /// Uma cor só por cima do pedaço: diferente do embaçado, não há como descobrir o que estava escrito.
    pub fn cover(&self, (x, y, w, h): (i32, i32, i32, i32)) -> Option<Step> {
        let mut i = self.image()?;
        let part = i.crop(x, y, w, h)?.blocks(u32::MAX);
        i.put(&part, x.max(0), y.max(0), true);
        let png = i.encode(smooth_base::pic::Format::Png).ok()?;
        Some(Step { thumb: Arc::new(small(&i)), png: Arc::new(png), ..self.clone() })
    }
}
pub fn write(title: &str, all: &[Step]) -> Vec<u8> {
    let mut p = Pack::default();
    p.put(HEAD).put(title).num(all.len() as u32);
    for s in all {
        p.put(&s.text).put(&*s.png);
        let (x, y) = s.at.unwrap_or((-1, -1));
        p.num(x as u32).num(y as u32);
    }
    p.0
}
/// `None` se não for um arquivo destes, ou se estiver estragado.
pub fn read(b: &[u8]) -> Option<(String, Vec<Step>)> {
    let mut o = Open(b);
    if o.take()? != HEAD.as_bytes() {
        return None;
    }
    let title = o.str()?;
    let n = o.num()?;
    let mut v = vec![];
    for _ in 0..n {
        let (text, png) = (o.str()?, o.take()?.to_vec());
        let (x, y) = (o.num()? as i32, o.num()? as i32);
        let i = Image::read(&png).ok()?;
        let at = (x >= 0 && y >= 0 && x < i.w as i32 && y < i.h as i32).then_some((x, y));
        v.push(Step { text, at, size: (i.w, i.h), thumb: Arc::new(small(&i)), png: Arc::new(png) });
    }
    Some((title, v))
}

#[cfg(test)]
pub fn small_step(text: &str) -> Step {
    use smooth_base::pic::Format;
    let i = Image::new(60, 40, [200, 100, 50, 255]);
    Step { text: text.into(), at: Some((10, 20)), png: Arc::new(i.encode(Format::Png).unwrap()), size: (60, 40), thumb: Arc::new(small(&i)) }
}
#[cfg(test)]
mod tests {
    use super::*;
    use super::small_step as step;
    use smooth_base::pic::Format;
    #[test]
    fn guarda_e_le() {
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
        let v = [step("Clique em “Salvar”"), Step { at: None, ..step("") }];
        let b = write("Mudar a senha", &v);
        let (t, w) = read(&b).unwrap();
        assert_eq!((t.as_str(), w.len()), ("Mudar a senha", 2));
        for (a, b) in v.iter().zip(&w) {
            assert!(a.text == b.text && a.at == b.at && a.png == b.png && a.size == b.size);
        }
        // Cortado em qualquer lugar, não abre nem derruba.
        for n in 0..b.len() {
            assert!(read(&b[..n]).is_none());
        }
        assert!(read(b"outra coisa").is_none());
    }
    #[test]
    fn tampar_nao_deixa_rastro() {
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
        let mut i = Image::new(60, 40, [255; 4]);
        i.put(&Image::new(5, 5, [0, 0, 0, 255]), 22, 12, true);
        let s = Step { png: Arc::new(i.encode(Format::Png).unwrap()), ..step("") };
        let j = s.cover((20, 10, 15, 15)).unwrap().image().unwrap();
        let p = |x: usize, y: usize| j.px[(y * 60 + x) * 4];
        assert!((20..35).all(|x| (10..25).all(|y| p(x, y) == p(20, 10))) && p(20, 10) < 255 && p(19, 10) == 255 && p(35, 24) == 255);
        // Começando fora da imagem, tampa só o que está dentro.
        assert!(s.cover((-10, -10, 15, 15)).is_some() && s.cover((100, 0, 5, 5)).is_none());
    }
}
