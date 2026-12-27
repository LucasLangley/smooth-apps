//! De onde vêm as imagens. A câmera de verdade fica em `real`; a de teste, aqui, só desenha.
use crate::real;
use crate::sums::{apart, sizes, Mode};
use smooth_base::pic::Image;
use std::time::{Duration, Instant};

/// As versões de teste nunca ligam a câmera nem o microfone, nem olham quais existem.
pub const PRETEND: bool = cfg!(any(debug_assertions, test));

#[derive(Clone, Debug, PartialEq)]
pub enum Fault {
    /// Não há câmera.
    Missing,
    Busy,
    /// O Windows não deixa usar.
    Blocked,
    /// Foi desligada do computador.
    Gone,
    /// Está ligada, mas não manda imagem.
    Quiet,
    Other(String),
}
/// Brilho e contraste, de 0 a 1; vazio no que a câmera não tem.
pub type Knobs = [Option<f32>; 2];

pub trait Eye {
    /// Os tamanhos que ela oferece, já sem repetir.
    fn modes(&self) -> &[Mode];
    fn choose(&mut self, i: usize) -> Result<(), Fault>;
    /// O quadro mais novo. Espera só um pouco; vazio se não chegou nenhum.
    fn frame(&mut self) -> Result<Option<Image>, Fault>;
    /// Uma foto na melhor resolução.
    fn photo(&mut self) -> Result<Image, Fault>;
    fn knobs(&self) -> Knobs;
    fn turn(&mut self, which: usize, v: f32);
    /// Volta ao que veio de fábrica.
    fn plain(&mut self);
}
/// As câmeras ligadas: o código e o nome.
pub fn list() -> Vec<(String, String)> {
    let v = if PRETEND { Fake::list() } else { real::list() };
    let (ids, names): (Vec<_>, Vec<_>) = v.into_iter().unzip();
    ids.into_iter().zip(apart(names)).collect()
}
pub fn open(id: &str) -> Result<Box<dyn Eye>, Fault> {
    if PRETEND { Ok(Box::new(Fake::open(id)?)) } else { Ok(Box::new(real::Real::open(id)?)) }
}

/// Uma câmera inventada: um sol que anda sobre um morro. Um quadrado laranja fica à esquerda, para se ver o que é espelhado.
pub struct Fake {
    modes: Vec<Mode>,
    at: usize,
    begun: Instant,
    next: Instant,
    knobs: Knobs,
    back: Option<Image>,
}
/// `SMOOTH_CAMERA_TESTE` escolhe o que dá errado: nenhuma, ocupada, bloqueada, cai.
fn plot() -> String {
    std::env::var("SMOOTH_CAMERA_TESTE").unwrap_or_default()
}
impl Fake {
    fn list() -> Vec<(String, String)> {
        match plot().as_str() {
            "nenhuma" => vec![],
            _ => vec![("um".into(), "Webcam HD".into()), ("dois".into(), "Webcam HD".into())],
        }
    }
    pub fn open(id: &str) -> Result<Fake, Fault> {
        match plot().as_str() {
            "ocupada" => return Err(Fault::Busy),
            "bloqueada" => return Err(Fault::Blocked),
            _ => {}
        }
        let m = |w, h, at| Mode { w, h, fps: 30.0, at };
        let mut all = vec![m(640, 480, 0), m(1280, 720, 1), m(1280, 720, 2)];
        if id != "dois" {
            all.push(m(1920, 1080, 3));
        }
        let now = Instant::now();
        Ok(Fake { modes: sizes(&all), at: 0, begun: now, next: now, knobs: [Some(0.5); 2], back: None })
    }
    fn paint(&mut self, w: u32, h: u32) -> Image {
        if self.back.as_ref().is_none_or(|b| (b.w, b.h) != (w, h)) {
            self.back = Some(ground(w, h, self.knobs));
        }
        let mut i = self.back.clone().unwrap();
        let t = self.begun.elapsed().as_secs_f32();
        let (fw, fh) = (w as f32, h as f32);
        disc(&mut i, fw * (0.5 + 0.3 * (t * 0.7).sin()), fh * (0.3 + 0.05 * (t * 1.9).cos()), fh * 0.09, [120, 214, 255, 255]);
        let q = (fh * 0.16) as u32;
        block(&mut i, w / 10, (fh * 0.62) as u32, q, ORANGE);
        i
    }
}
pub const ORANGE: [u8; 4] = [40, 130, 245, 255];
fn ground(w: u32, h: u32, knobs: Knobs) -> Image {
    let (light, hard) = (knobs[0].unwrap_or(0.5) - 0.5, knobs[1].unwrap_or(0.5) + 0.5);
    let tone = |c: [f32; 3]| c.map(|v| (((v / 255.0 - 0.5) * hard + 0.5 + light * 0.6) * 255.0).clamp(0.0, 255.0) as u8);
    let hill: Vec<f32> = (0..w).map(|x| { let q = x as f32 / w as f32; 0.66 - 0.12 * (q * 5.0 + 0.6).sin() }).collect();
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        let v = y as f32 / h as f32;
        let sky = tone([210.0 - 70.0 * v, 130.0 + 60.0 * v, 70.0 + 150.0 * v]);
        let land = tone([110.0 - 50.0 * v, 130.0 - 40.0 * v, 60.0 - 20.0 * v]);
        for top in &hill {
            let c = if v < *top { sky } else { land };
            px.extend([c[0], c[1], c[2], 255]);
        }
    }
    Image { w, h, px }
}
fn row(i: &mut Image, y: u32, from: u32, to: u32, c: [u8; 4]) {
    let (from, to) = (from.min(i.w), to.min(i.w));
    if y < i.h && from < to {
        let o = (y * i.w) as usize * 4;
        i.px[o + from as usize * 4..o + to as usize * 4].chunks_exact_mut(4).for_each(|p| p.copy_from_slice(&c));
    }
}
fn block(i: &mut Image, x: u32, y: u32, side: u32, c: [u8; 4]) {
    (y..y + side).for_each(|l| row(i, l, x, x + side, c));
}
fn disc(i: &mut Image, x: f32, y: f32, r: f32, c: [u8; 4]) {
    for l in (y - r).max(0.0) as u32..=(y + r) as u32 {
        let half = (r * r - (l as f32 - y).powi(2)).max(0.0).sqrt();
        row(i, l, (x - half).max(0.0) as u32, (x + half) as u32, c);
    }
}
impl Eye for Fake {
    fn modes(&self) -> &[Mode] {
        &self.modes
    }
    fn choose(&mut self, i: usize) -> Result<(), Fault> {
        self.at = i;
        Ok(())
    }
    fn frame(&mut self) -> Result<Option<Image>, Fault> {
        if plot() == "cai" && self.begun.elapsed() > Duration::from_secs(3) {
            return Err(Fault::Gone);
        }
        std::thread::sleep(self.next.saturating_duration_since(Instant::now()));
        self.next = self.next.max(Instant::now() - Duration::from_millis(33)) + Duration::from_nanos(33_333_333);
        let m = self.modes[self.at];
        Ok(Some(self.paint(m.w, m.h)))
    }
    fn photo(&mut self) -> Result<Image, Fault> {
        let m = self.modes[0];
        Ok(self.paint(m.w, m.h))
    }
    fn knobs(&self) -> Knobs {
        self.knobs
    }
    fn turn(&mut self, which: usize, v: f32) {
        self.knobs[which] = Some(v);
        self.back = None;
    }
    fn plain(&mut self) {
        (self.knobs, self.back) = ([Some(0.5); 2], None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn camera_de_teste() {
        // Nem aqui nem na versão de teste a câmera de verdade entra.
        assert!(PRETEND);
        assert_eq!(list().iter().map(|c| c.1.as_str()).collect::<Vec<_>>(), ["Webcam HD", "Webcam HD (2)"]);
        let mut e = open("um").unwrap();
        assert_eq!(e.modes().iter().map(|m| (m.w, m.h)).collect::<Vec<_>>(), [(1920, 1080), (1280, 720), (640, 480)]);
        e.choose(2).unwrap();
        let i = e.frame().unwrap().unwrap();
        assert_eq!((i.w, i.h, i.px.len()), (640, 480, 640 * 480 * 4));
        let at = |i: &Image, x: u32, y: u32| i.px[((y * i.w + x) * 4) as usize..][..4].to_vec();
        assert_eq!(at(&i, 80, 320), ORANGE);
        assert_ne!(at(&i, 560, 320), ORANGE);
        // A foto vem na maior, mesmo com a imagem ao vivo na menor.
        let p = e.photo().unwrap();
        assert_eq!((p.w, p.h), (1920, 1080));
        let was = at(&i, 5, 5);
        e.turn(0, 1.0);
        assert!(at(&e.frame().unwrap().unwrap(), 5, 5)[0] > was[0]);
        assert_eq!(e.knobs()[0], Some(1.0));
        e.plain();
        assert_eq!(e.knobs(), [Some(0.5); 2]);
    }
}
