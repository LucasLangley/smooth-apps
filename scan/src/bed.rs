//! De onde vêm as páginas. O scanner de verdade fica em `real`; o de teste, aqui, desenha papéis inventados.
use crate::real;
use smooth_base::pic::{Format, Image};
use smooth_base::tr;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;

/// As versões de teste nunca ligam o scanner, nem olham quais existem.
pub const PRETEND: bool = cfg!(any(debug_assertions, test));

#[derive(Clone, Debug, PartialEq)]
pub enum Fault {
    Empty,
    Open,
    Jam,
    Paper,
    /// Entraram duas folhas juntas.
    Twice,
    Busy,
    Off,
    Warm,
    /// O aparelho pede algo no visor dele.
    Look,
    /// Quem usa mandou parar.
    Stopped,
    Other(String),
}
impl Fault {
    pub fn words(&self) -> (&'static str, String) {
        let (a, b) = match self {
            Fault::Empty => (tr!("O scanner está sem papel"), tr!("Coloque as folhas no alimentador e tente de novo.")),
            Fault::Open => (tr!("A tampa está aberta"), tr!("Feche a tampa do scanner e tente de novo.")),
            Fault::Jam => (tr!("O papel ficou preso"), tr!("Tire a folha presa com cuidado, feche o scanner e tente de novo.")),
            Fault::Paper => (tr!("O papel não passou direito"), tr!("Arrume as folhas, confira se nenhuma está dobrada e tente de novo.")),
            Fault::Twice => (tr!("Entraram duas folhas juntas"), tr!("Separe as folhas, coloque de novo no alimentador e continue da que faltou.")),
            Fault::Busy => (tr!("O scanner está em uso"), tr!("Outro programa ou outra pessoa está com ele. Espere terminar e tente de novo.")),
            Fault::Off => (tr!("O scanner não responde"), tr!("Veja se ele está ligado e se o cabo ou o Wi-Fi está funcionando.")),
            Fault::Warm => (tr!("O scanner está aquecendo"), tr!("Espere um minuto e tente de novo.")),
            Fault::Look => (tr!("O scanner pede atenção"), tr!("Veja a mensagem no visor do aparelho e tente de novo.")),
            Fault::Stopped => (tr!("Digitalização cancelada"), ""),
            Fault::Other(s) => return (tr!("O scanner não conseguiu terminar"), s.clone()),
        };
        (a, b.into())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Slot {
    Glass,
    Feeder,
    Auto,
}
impl Slot {
    pub const ALL: [Slot; 3] = [Slot::Glass, Slot::Feeder, Slot::Auto];
    /// Cabe ao lado da escolha dos dois lados.
    pub fn short(self) -> &'static str {
        if self == Slot::Feeder { tr!("Alimentador") } else { self.name() }
    }
    pub fn name(self) -> &'static str {
        match self {
            Slot::Glass => tr!("Vidro"),
            Slot::Feeder => tr!("Alimentador de folhas"),
            Slot::Auto => tr!("O aparelho escolhe"),
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ink {
    Color,
    Gray,
    Mono,
}
impl Ink {
    pub const ALL: [Ink; 3] = [Ink::Color, Ink::Gray, Ink::Mono];
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Paper {
    /// O aparelho descobre onde o papel acaba; se não sabe, vai a área toda.
    Auto,
    A4,
    Letter,
    Legal,
    A5,
    Photo,
}
impl Paper {
    pub const ALL: [Paper; 6] = [Paper::Auto, Paper::A4, Paper::Letter, Paper::Legal, Paper::A5, Paper::Photo];
    /// Em polegadas.
    pub fn size(self) -> Option<(f32, f32)> {
        let mm = |w: f32, h: f32| Some((w / 25.4, h / 25.4));
        match self {
            Paper::Auto => None,
            Paper::A4 => mm(210.0, 297.0),
            Paper::Letter => Some((8.5, 11.0)),
            Paper::Legal => Some((8.5, 14.0)),
            Paper::A5 => mm(148.0, 210.0),
            Paper::Photo => mm(100.0, 150.0),
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Paper::Auto => tr!("Automático"),
            Paper::A4 => "A4",
            Paper::Letter => tr!("Carta"),
            Paper::Legal => tr!("Ofício (Legal)"),
            Paper::A5 => "A5",
            Paper::Photo => tr!("Foto 10 × 15"),
        }
    }
    /// Muitos vidros são um dedo menores que a folha, e ainda assim servem para ela.
    pub fn fits(self, most: (f32, f32)) -> bool {
        self.size().is_none_or(|(w, h)| w <= most.0 + 0.2 && h <= most.1 + 0.2)
    }
    /// O número que o Windows dá a cada tamanho (`PrintMediaSize`).
    pub fn media(self) -> Option<i32> {
        match self {
            Paper::A4 => Some(12),
            Paper::A5 => Some(15),
            Paper::Legal => Some(111),
            Paper::Letter => Some(113),
            Paper::Auto | Paper::Photo => None,
        }
    }
}
/// Uma das entradas de papel do aparelho e o que ela sabe fazer.
#[derive(Clone, Debug, PartialEq)]
pub struct Tray {
    pub from: Slot,
    pub inks: Vec<Ink>,
    pub dpis: Vec<u32>,
    /// A maior área, em polegadas.
    pub most: (f32, f32),
    pub papers: Vec<Paper>,
    /// Descobre sozinha o tamanho do papel.
    pub auto: bool,
    /// Lê a frente e o verso.
    pub both: bool,
    pub peek: bool,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wish {
    pub from: Slot,
    pub both: bool,
    pub ink: Ink,
    pub dpi: u32,
    pub paper: Paper,
    /// Marcada na prévia: x, y, largura e altura em polegadas.
    pub area: Option<[f32; 4]>,
}
impl Wish {
    /// Escolhas que esta entrada aceita, o mais perto possível do que foi pedido.
    pub fn suit(mut self, t: &Tray) -> Wish {
        self.from = t.from;
        self.both &= t.both;
        if !t.inks.contains(&self.ink) {
            self.ink = t.inks.first().copied().unwrap_or(Ink::Color);
        }
        if let Some(d) = t.dpis.iter().min_by_key(|d| d.abs_diff(self.dpi)) {
            self.dpi = *d;
        }
        if !t.papers.contains(&self.paper) {
            self.paper = t.papers.first().copied().unwrap_or(Paper::Auto);
        }
        self
    }
    /// A parte do vidro a ler, sem passar da borda.
    pub fn region(&self, most: (f32, f32)) -> [f32; 4] {
        let [x, y, w, h] = self.area.or(self.paper.size().map(|(w, h)| [0.0, 0.0, w, h])).unwrap_or([0.0, 0.0, most.0, most.1]);
        let (x, y) = (x.clamp(0.0, most.0), y.clamp(0.0, most.1));
        [x, y, w.min(most.0 - x), h.min(most.1 - y)]
    }
}
/// As resoluções conhecidas que cabem no que o aparelho faz.
pub fn steps(lo: f32, hi: f32) -> Vec<u32> {
    let v: Vec<u32> = [75, 100, 150, 200, 300, 400, 600, 1200].into_iter().filter(|d| *d as f32 >= lo - 0.5 && *d as f32 <= hi + 0.5).collect();
    if v.is_empty() && hi >= 1.0 { vec![hi as u32] } else { v }
}
/// Se o arquivo de imagem foi escrito até o fim.
pub fn whole(b: &[u8]) -> bool {
    match b {
        [0xff, 0xd8, ..] => b.iter().rposition(|c| *c != 0).is_some_and(|e| b[..=e].ends_with(&[0xff, 0xd9])),
        [0x89, b'P', b'N', b'G', ..] => b.windows(4).rev().take(64).any(|w| w == b"IEND"),
        [b'B', b'M', a, c, d, e, ..] => b.len() >= u32::from_le_bytes([*a, *c, *d, *e]) as usize,
        _ => b.len() > 8,
    }
}

/// Uma página como saiu do aparelho. `dpi` é 0 quando ele não disse.
pub struct Raw {
    pub bytes: Vec<u8>,
    pub dpi: f32,
}
pub trait Bed {
    fn trays(&self) -> &[Tray];
    /// Uma imagem rápida da área toda.
    fn peek(&mut self, from: Slot, stop: &AtomicBool) -> Result<Image, Fault>;
    /// Entrega cada página assim que fica pronta; as que já saíram valem mesmo se der erro depois.
    fn scan(&mut self, w: &Wish, stop: &AtomicBool, page: &mut dyn FnMut(Raw)) -> Result<(), Fault>;
}
/// Os scanners ligados: o código e o nome.
pub fn list() -> Vec<(String, String)> {
    if PRETEND { Fake::list() } else { real::list() }
}
pub fn open(id: &str) -> Result<Box<dyn Bed>, Fault> {
    if PRETEND { Ok(Box::new(Fake::open(id)?)) } else { Ok(Box::new(real::Real::open(id)?)) }
}

pub struct Fake {
    trays: Vec<Tray>,
}
/// `SMOOTH_SCAN_TESTE` escolhe o que dá errado: nenhum, desligado, ocupado, tampa, vazio, preso.
fn plot() -> String {
    std::env::var("SMOOTH_SCAN_TESTE").unwrap_or_default()
}
impl Fake {
    fn list() -> Vec<(String, String)> {
        match plot().as_str() {
            "nenhum" => vec![],
            _ => vec![("um".into(), tr!("Multifuncional de teste").into()), ("dois".into(), tr!("Scanner de mesa de teste").into())],
        }
    }
    pub fn open(id: &str) -> Result<Fake, Fault> {
        if plot() == "desligado" {
            return Err(Fault::Off);
        }
        let glass = Tray { from: Slot::Glass, inks: Ink::ALL.to_vec(), dpis: steps(75.0, 600.0), most: (8.5, 11.7), papers: Paper::ALL.into_iter().filter(|p| p.fits((8.5, 11.7))).collect(), auto: false, both: false, peek: true };
        let feeder = Tray { from: Slot::Feeder, dpis: steps(100.0, 300.0), most: (8.5, 14.0), papers: vec![Paper::Auto, Paper::A4, Paper::Letter, Paper::Legal, Paper::A5], auto: true, both: true, peek: false, ..glass.clone() };
        let auto = Tray { from: Slot::Auto, inks: vec![], dpis: vec![], papers: vec![], both: false, auto: true, ..feeder.clone() };
        Ok(Fake { trays: if id == "dois" { vec![glass] } else { vec![glass, feeder, auto] } })
    }
    /// O aparelho leva um tempo; nos testes, nenhum.
    fn work(&self, stop: &AtomicBool) -> Result<(), Fault> {
        for _ in 0..if cfg!(test) { 1 } else { 12 } {
            if stop.load(Relaxed) {
                return Err(Fault::Stopped);
            }
            std::thread::sleep(Duration::from_millis(if cfg!(test) { 0 } else { 100 }));
        }
        Ok(())
    }
}
impl Bed for Fake {
    fn trays(&self) -> &[Tray] {
        &self.trays
    }
    fn peek(&mut self, from: Slot, stop: &AtomicBool) -> Result<Image, Fault> {
        self.work(stop)?;
        let t = self.trays.iter().find(|t| t.from == from && t.peek).ok_or(Fault::Look)?;
        Ok(fake::sheet(1, t.most, 60.0, Ink::Color))
    }
    fn scan(&mut self, w: &Wish, stop: &AtomicBool, page: &mut dyn FnMut(Raw)) -> Result<(), Fault> {
        match plot().as_str() {
            "ocupado" => return Err(Fault::Busy),
            "tampa" => return Err(Fault::Open),
            "vazio" => return Err(Fault::Empty),
            _ => {}
        }
        let t = self.trays.iter().find(|t| t.from == w.from).ok_or(Fault::Look)?;
        let n = if w.from == Slot::Glass { 1 } else if w.both { 4 } else { 3 };
        let dpi = if w.dpi == 0 || w.from == Slot::Auto { 100 } else { w.dpi } as f32;
        for i in 1..=n {
            self.work(stop)?;
            if i == 3 && plot() == "preso" {
                return Err(Fault::Jam);
            }
            let [x, y, wd, h] = if w.paper == Paper::Auto && t.auto { [0.0, 0.0, 210.0 / 25.4, 297.0 / 25.4] } else { w.region(t.most) };
            let all = fake::sheet(i, (t.most.0, t.most.1.min(11.7)), dpi, w.ink);
            let part = all.crop((x * dpi) as i32, (y * dpi) as i32, (wd * dpi).round() as i32, (h * dpi).round() as i32).ok_or(Fault::Look)?;
            page(Raw { bytes: part.encode(Format::Jpeg).map_err(|e| Fault::Other(e.message()))?, dpi });
        }
        Ok(())
    }
}

/// Os papéis inventados do scanner de teste.
pub mod fake {
    use super::Ink;
    use smooth_base::pic::Image;
    use windows::core::*;
    use windows::Win32::Foundation::*;
    use windows::Win32::Graphics::Gdi::*;

    /// Uma folha um pouco amarelada, mais escura embaixo, como sai de um scanner comum.
    pub fn sheet(n: u32, size: (f32, f32), dpi: f32, ink: Ink) -> Image {
        let (w, h) = ((size.0 * dpi) as i32, (size.1 * dpi) as i32);
        let q = |v: f32| (v * dpi) as i32;
        let mut i = write(w, h, &[
            (rect(q(0.9), q(0.9), w - q(0.7), q(1.6)), q(0.34), true, tr(n)),
            (rect(q(0.9), q(1.8), w - q(0.9), q(6.4)), q(0.19), false, BODY),
            (rect(q(0.9), q(9.6), w - q(0.9), q(10.4)), q(0.17), false, "Página de exemplo, sem valor."),
        ]);
        let (bw, bh) = (q(2.6), q(1.9));
        for y in 0..h {
            let v = y as f32 / h as f32;
            for x in 0..w {
                let p = &mut i.px[((y * w + x) * 4) as usize..][..4];
                let k = 0.93 - 0.13 * v;
                let (a, b) = (x - q(0.9), y - q(7.0));
                // Uma figura colorida no meio do texto.
                let c = if a >= 0 && a < bw && b >= 0 && b < bh { if b > bh * 6 / 10 - a / 6 { [96.0, 138.0, 84.0] } else { [214.0, 168.0, 104.0] } } else { [235.0 * p[0] as f32 / 255.0, 250.0 * p[1] as f32 / 255.0, p[2] as f32] };
                let c = c.map(|c| c * k);
                let g = c[0] * 0.11 + c[1] * 0.59 + c[2] * 0.3;
                let c = match ink { Ink::Color => c, Ink::Gray => [g; 3], Ink::Mono => [if g > 120.0 { 255.0 } else { 0.0 }; 3] };
                (p[0], p[1], p[2]) = (c[0] as u8, c[1] as u8, c[2] as u8);
            }
        }
        i
    }
    const BODY: &str = "Reunião da associação de moradores\n\nForam aprovados o orçamento do próximo mês,\na pintura do portão e a troca da iluminação.\n\nA próxima reunião será na terça-feira, às dezenove\nhoras, no salão. Quem não puder ir pode mandar\nsugestões por escrito até a véspera.";
    fn tr(n: u32) -> &'static str {
        ["Ata número um", "Ata número dois", "Ata número três", "Ata número quatro"][(n as usize - 1) % 4]
    }
    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT { left, top, right, bottom }
    }
    /// Texto preto em papel branco: onde, altura da letra, se é forte, e o quê.
    pub fn write(w: i32, h: i32, all: &[(RECT, i32, bool, &str)]) -> Image {
        unsafe {
            let dc = CreateCompatibleDC(None);
            let head = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
            let mut bits = std::ptr::null_mut();
            let mut px = vec![255u8; (w * h * 4) as usize];
            if let Ok(b) = CreateDIBSection(Some(dc), &head, DIB_RGB_COLORS, &mut bits, None, 0) {
                std::ptr::write_bytes(bits as *mut u8, 255, px.len());
                let was = SelectObject(dc, b.into());
                SetBkMode(dc, TRANSPARENT);
                for (r, size, bold, s) in all {
                    let f = CreateFontW(-size, 0, 0, 0, if *bold { 700 } else { 400 }, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, ANTIALIASED_QUALITY, 0, w!("Segoe UI"));
                    let old = SelectObject(dc, f.into());
                    let (mut r, mut t) = (*r, s.encode_utf16().collect::<Vec<_>>());
                    DrawTextW(dc, &mut t, &mut r, DT_NOPREFIX | DT_WORDBREAK);
                    SelectObject(dc, old);
                    let _ = DeleteObject(f.into());
                }
                let _ = GdiFlush();
                std::ptr::copy_nonoverlapping(bits as *const u8, px.as_mut_ptr(), px.len());
                SelectObject(dc, was);
                let _ = DeleteObject(b.into());
            }
            let _ = DeleteDC(dc);
            px.as_chunks_mut::<4>().0.iter_mut().for_each(|c| c[3] = 255);
            Image { w: w as u32, h: h as u32, px }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
    fn wish(from: Slot) -> Wish {
        Wish { from, both: false, ink: Ink::Color, dpi: 100, paper: Paper::A4, area: None }
    }
    #[test]
    fn scanner_de_teste() {
        // Nem aqui nem na versão de teste o scanner de verdade entra.
        assert!(PRETEND);
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        assert_eq!(list().len(), 2);
        let mut b = open("um").unwrap();
        let go = AtomicBool::new(false);
        let mut v = vec![];
        b.scan(&wish(Slot::Glass), &go, &mut |p| v.push(p)).unwrap();
        let i = Image::read(&v[0].bytes).unwrap();
        // A4 a 100 pontos por polegada.
        assert_eq!((v.len(), i.w, i.h, v[0].dpi), (1, 827, 1169, 100.0));
        assert!(whole(&v[0].bytes) && !whole(&v[0].bytes[..v[0].bytes.len() / 2]));
        v.clear();
        b.scan(&Wish { both: true, ..wish(Slot::Feeder) }, &go, &mut |p| v.push(p)).unwrap();
        assert_eq!(v.len(), 4);
        // Só o que foi marcado na prévia.
        v.clear();
        b.scan(&Wish { area: Some([1.0, 2.0, 3.0, 1.5]), ..wish(Slot::Glass) }, &go, &mut |p| v.push(p)).unwrap();
        let i = Image::read(&v[0].bytes).unwrap();
        assert_eq!((i.w, i.h), (300, 150));
        // Cancelado antes de começar.
        go.store(true, Relaxed);
        v.clear();
        assert_eq!(b.scan(&wish(Slot::Feeder), &go, &mut |p| v.push(p)), Err(Fault::Stopped));
        assert!(v.is_empty());
    }
    #[test]
    fn escolhas_que_o_aparelho_aceita() {
        assert_eq!(steps(100.0, 600.0), [100, 150, 200, 300, 400, 600]);
        assert_eq!(steps(240.0, 240.0), [240]);
        let f = Fake::open("um").unwrap();
        let w = Wish { from: Slot::Glass, both: true, ink: Ink::Gray, dpi: 600, paper: Paper::Photo, area: None };
        let g = w.suit(&f.trays[0]);
        assert_eq!((g.both, g.dpi, g.paper), (false, 600, Paper::Photo));
        let g = w.suit(&f.trays[1]);
        assert_eq!((g.from, g.both, g.dpi, g.paper), (Slot::Feeder, true, 300, Paper::Auto));
        // Um papel maior que o vidro fica do tamanho do vidro.
        assert_eq!(Wish { paper: Paper::Legal, ..w }.region((8.5, 11.7)), [0.0, 0.0, 8.5, 11.7]);
        assert_eq!(Wish { area: Some([8.0, 1.0, 3.0, 2.0]), ..w }.region((8.5, 11.7)), [8.0, 1.0, 0.5, 2.0]);
        assert!(Paper::A4.fits((8.27, 11.6)) && !Paper::Legal.fits((8.5, 11.7)));
    }
}
