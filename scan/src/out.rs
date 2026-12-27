//! O que vai para o disco: o PDF, as imagens numeradas, e o jeito de gravar sem estragar o que já existe.
use crate::read::Lines;
use smooth_base::ops;
use smooth_base::tr;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH};

/// O que há de diferente entre a tabela de letras do Windows ocidental e a do Unicode.
const WEST: [(u8, char); 27] = [(0x80, '€'), (0x82, '‚'), (0x83, 'ƒ'), (0x84, '„'), (0x85, '…'), (0x86, '†'), (0x87, '‡'), (0x88, 'ˆ'), (0x89, '‰'), (0x8a, 'Š'), (0x8b, '‹'), (0x8c, 'Œ'), (0x8e, 'Ž'), (0x91, '‘'), (0x92, '’'), (0x93, '“'), (0x94, '”'), (0x95, '•'), (0x96, '–'), (0x97, '—'), (0x98, '˜'), (0x99, '™'), (0x9a, 'š'), (0x9b, '›'), (0x9c, 'œ'), (0x9e, 'ž'), (0x9f, 'Ÿ')];
fn west(c: char) -> Option<u8> {
    match c as u32 {
        0x20..=0x7e | 0xa1..=0xff => Some(c as u32 as u8),
        _ => WEST.iter().find(|w| w.1 == c).map(|w| w.0),
    }
}
/// Largura, altura e quantas cores tem um JPEG. `None` se for de um tipo que o PDF não mostra direito.
pub fn jpeg(b: &[u8]) -> Option<(u32, u32, u8)> {
    let mut i = 2;
    if !b.starts_with(&[0xff, 0xd8]) {
        return None;
    }
    loop {
        while *b.get(i)? == 0xff && *b.get(i + 1)? == 0xff {
            i += 1;
        }
        let (m, n) = (*b.get(i + 1)?, u16::from_be_bytes([*b.get(i + 2)?, *b.get(i + 3)?]) as usize);
        if b[i] != 0xff {
            return None;
        }
        match m {
            0xc0..=0xc2 => {
                let at = |k: usize| b.get(i + k).map(|v| *v as u32);
                let c = *b.get(i + 9)?;
                return (at(4)? == 8 && (c == 1 || c == 3)).then_some((at(7)? << 8 | at(8)?, at(5)? << 8 | at(6)?, c));
            }
            0xda | 0xd9 => return None,
            _ => i += 2 + n,
        }
    }
}

/// Os objetos com número fixo; as páginas vêm depois.
const FONT: usize = 3;
const WIDE: usize = 4;
const FIRST: usize = 9;
/// Um PDF que cresce página a página. O texto que se procura vai invisível por cima da imagem, em Courier: nela toda
/// letra tem 0,6 da altura, então basta esticar cada palavra até a largura que ela tem no papel.
pub struct Pdf {
    o: Vec<u8>,
    at: Vec<usize>,
    pages: Vec<usize>,
    title: String,
    /// Letras de fora do alfabeto ocidental, na ordem em que apareceram.
    odd: Vec<char>,
}
impl Pdf {
    pub fn new(title: &str) -> Pdf {
        Pdf { o: b"%PDF-1.5\n%\xe2\xe3\xcf\xd3\n".to_vec(), at: vec![0; FIRST], pages: vec![], title: title.into(), odd: vec![] }
    }
    fn put(&mut self, id: usize, body: &str, data: Option<&[u8]>) {
        self.at[id] = self.o.len();
        self.o.extend(format!("{id} 0 obj\n").bytes());
        match data {
            Some(d) => {
                self.o.extend(format!("<<{body}/Length {}>>\nstream\n", d.len()).bytes());
                self.o.extend(d);
                self.o.extend(b"\nendstream");
            }
            None => self.o.extend(body.bytes()),
        }
        self.o.extend(b"\nendobj\n");
    }
    fn add(&mut self, body: &str, data: Option<&[u8]>) -> usize {
        self.at.push(0);
        let id = self.at.len() - 1;
        self.put(id, body, data);
        id
    }
    /// `size` em 1/72 de polegada. O JPEG entra como está.
    pub fn page(&mut self, jpg: &[u8], size: (f32, f32), text: &Lines) -> bool {
        let Some((w, h, c)) = jpeg(jpg) else { return false };
        let space = if c == 1 { "DeviceGray" } else { "DeviceRGB" };
        let img = self.add(&format!("/Type/XObject/Subtype/Image/Width {w}/Height {h}/ColorSpace/{space}/BitsPerComponent 8/Filter/DCTDecode"), Some(jpg));
        let mut s = format!("q {:.3} 0 0 {:.3} 0 0 cm /I Do Q\n", size.0, size.1).into_bytes();
        if !text.is_empty() {
            s.extend(b"BT 3 Tr\n");
            text.iter().for_each(|l| self.line(&mut s, l, size));
            s.extend(b"ET\n");
        }
        let body = self.add("", Some(&s));
        let page = self.add(&format!("<</Type/Page/Parent 2 0 R/MediaBox[0 0 {:.3} {:.3}]/Contents {body} 0 R/Resources<</XObject<</I {img} 0 R>>/Font<</F {FONT} 0 R/W {WIDE} 0 R>>>>>>", size.0, size.1), None);
        self.pages.push(page);
        true
    }
    fn line(&mut self, s: &mut Vec<u8>, l: &[crate::read::Word], (pw, ph): (f32, f32)) {
        let tall = l.iter().map(|w| w.r[3]).fold(0.0, f32::max) * ph;
        for (n, w) in l.iter().enumerate() {
            let len = w.text.chars().count();
            if len == 0 || w.r[2] <= 0.0 || tall <= 0.0 {
                continue;
            }
            let size = tall.max(1.0);
            // A caixa vai até a perna das letras que descem; a linha de base fica acima dela.
            let low = if w.text.contains(['g', 'j', 'p', 'q', 'y', 'ç', 'Q', ',', ';']) { 0.22 * size } else { 0.0 };
            let (x, y) = (w.r[0] * pw, ph - (w.r[1] + w.r[3]) * ph + low);
            let wide = w.r[2] * pw / (0.6 * size * len as f32) * 100.0;
            // O espaço no fim separa as palavras para quem copia.
            let text = if n + 1 < l.len() { format!("{} ", w.text) } else { w.text.clone() };
            let west: Option<Vec<u8>> = text.chars().map(west).collect();
            let font = if west.is_some() { 'F' } else { 'W' };
            s.extend(format!("/{font} {size:.2} Tf {wide:.2} Tz 1 0 0 1 {x:.2} {y:.2} Tm ").bytes());
            match west {
                Some(b) => {
                    s.push(b'(');
                    for c in b {
                        match c {
                            b'(' | b')' | b'\\' => s.extend([b'\\', c]),
                            0x20..=0x7e => s.push(c),
                            _ => s.extend(format!("\\{c:03o}").bytes()),
                        }
                    }
                    s.extend(b") Tj\n");
                }
                None => {
                    s.push(b'<');
                    for c in text.chars() {
                        let i = self.odd.iter().position(|o| *o == c).unwrap_or_else(|| { self.odd.push(c); self.odd.len() - 1 });
                        s.extend(format!("{:04X}", i + 1).bytes());
                    }
                    s.extend(b"> Tj\n");
                }
            }
        }
    }
    pub fn end(mut self) -> Vec<u8> {
        let kids: String = self.pages.iter().map(|p| format!("{p} 0 R ")).collect();
        self.put(1, "<</Type/Catalog/Pages 2 0 R>>", None);
        self.put(2, &format!("<</Type/Pages/Kids[{kids}]/Count {}>>", self.pages.len()), None);
        self.put(FONT, "<</Type/Font/Subtype/Type1/BaseFont/Courier/Encoding/WinAnsiEncoding>>", None);
        self.put(WIDE, &format!("<</Type/Font/Subtype/Type0/BaseFont/Courier/Encoding/Identity-H/DescendantFonts[{} 0 R]/ToUnicode {} 0 R>>", WIDE + 1, WIDE + 3), None);
        self.put(WIDE + 1, &format!("<</Type/Font/Subtype/CIDFontType2/BaseFont/Courier/CIDSystemInfo<</Registry(Adobe)/Ordering(Identity)/Supplement 0>>/FontDescriptor {} 0 R/DW 600/CIDToGIDMap/Identity>>", WIDE + 2), None);
        self.put(WIDE + 2, "<</Type/FontDescriptor/FontName/Courier/Flags 5/FontBBox[0 -250 600 900]/ItalicAngle 0/Ascent 750/Descent -250/CapHeight 600/StemV 80/MissingWidth 600>>", None);
        let mut map = String::from("/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo <</Registry (Adobe) /Ordering (UCS) /Supplement 0>> def\n/CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n");
        for (n, part) in self.odd.chunks(100).enumerate() {
            map += &format!("{} beginbfchar\n", part.len());
            for (i, c) in part.iter().enumerate() {
                map += &format!("<{:04X}> <{}>\n", n * 100 + i + 1, hex(&c.to_string()));
            }
            map += "endbfchar\n";
        }
        map += "endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend";
        self.put(WIDE + 3, "", Some(map.as_bytes()));
        self.put(WIDE + 4, &format!("<</Title <FEFF{}>/Producer(Smooth Scan)>>", hex(&self.title)), None);
        let x = self.o.len();
        let mut o = self.o;
        o.extend(format!("xref\n0 {}\n0000000000 65535 f \n", self.at.len()).bytes());
        self.at[1..].iter().for_each(|a| o.extend(format!("{a:010} 00000 n \n").bytes()));
        o.extend(format!("trailer\n<</Size {}/Root 1 0 R/Info {} 0 R>>\nstartxref\n{x}\n%%EOF\n", self.at.len(), WIDE + 4).bytes());
        o
    }
}
fn hex(s: &str) -> String {
    s.encode_utf16().map(|u| format!("{u:04X}")).collect()
}

/// Escreve na imagem quantos pontos por polegada ela tem, para sair do tamanho certo na impressora.
pub fn stamp(mut b: Vec<u8>, dpi: f32) -> Vec<u8> {
    if b.starts_with(&[0xff, 0xd8, 0xff, 0xe0]) && b.get(6..11) == Some(b"JFIF\0") && b.len() > 18 {
        let d = (dpi.round() as u16).max(1).to_be_bytes();
        b[13] = 1;
        b[14..18].copy_from_slice(&[d[0], d[1], d[0], d[1]]);
    } else if b.starts_with(b"\x89PNG") && b.len() > 33 {
        // Em pontos por metro, logo depois do cabeçalho; o que já houver sai.
        let d = ((dpi / 0.0254).round() as u32).to_be_bytes();
        let mut c = b"pHYs".to_vec();
        [&d[..], &d[..], &[1]].iter().for_each(|x| c.extend(*x));
        let sum = !c.iter().fold(!0u32, |a, v| (0..8).fold(a ^ *v as u32, |a, _| if a & 1 == 1 { a >> 1 ^ 0xedb8_8320 } else { a >> 1 }));
        let mut n = 9u32.to_be_bytes().to_vec();
        n.extend(c);
        n.extend(sum.to_be_bytes());
        let mut i = 33;
        while let Some(h) = b.get(i..i + 8) {
            let (len, kind) = (u32::from_be_bytes([h[0], h[1], h[2], h[3]]) as usize + 12, h[4..8].to_vec());
            if kind == b"pHYs" {
                b.drain(i..(i + len).min(b.len()));
            } else if kind == b"IDAT" {
                break;
            } else {
                i += len;
            }
        }
        b.splice(33..33, n);
    }
    b
}

/// Nomes para `n` imagens, que nenhum arquivo da pasta tem: "Ata 01.jpg", "Ata 02.jpg"… Se algum já existe, muda o
/// grupo todo: "Ata (2) 01.jpg".
pub fn names(dir: &Path, stem: &str, ext: &str, n: usize) -> Vec<PathBuf> {
    if n == 1 {
        return vec![ops::free(dir, stem, &format!(".{ext}"))];
    }
    let wide = n.to_string().len().max(2);
    (1..).map(|g| {
        let stem = if g == 1 { stem.to_string() } else { format!("{stem} ({g})") };
        (1..=n).map(|i| dir.join(format!("{stem} {i:0wide$}.{ext}"))).collect::<Vec<_>>()
    }).find(|v| !v.iter().any(|p| ops::exists(p))).unwrap_or_default()
}
fn why(e: std::io::Error) -> String {
    match e.kind() {
        ErrorKind::PermissionDenied => tr!("O Windows não deixou salvar aí").into(),
        ErrorKind::AlreadyExists => tr!("Já existe um arquivo com esse nome. Escolha outro.").into(),
        ErrorKind::StorageFull => tr!("Não há espaço no disco para salvar").into(),
        _ => tr!("Não foi possível salvar: {}", e),
    }
}
/// Grava ao lado e só então dá o nome certo: nunca fica um arquivo pela metade. Sem `over`, não troca um que exista.
pub fn land(to: &Path, b: &[u8], over: bool) -> std::result::Result<(), String> {
    let name = to.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let new = ops::free(to.parent().unwrap_or(Path::new(".")), &name, ".parte");
    let go = || -> std::io::Result<()> {
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&new)?;
        f.write_all(b)?;
        f.sync_all()?;
        drop(f);
        let how = if over { MOVEFILE_WRITE_THROUGH | MOVEFILE_REPLACE_EXISTING } else { MOVEFILE_WRITE_THROUGH };
        unsafe { MoveFileExW(&HSTRING::from(&*new), &HSTRING::from(to), how) }.map_err(|e| std::io::Error::from_raw_os_error(e.code().0 & 0xffff))
    };
    go().map_err(|e| {
        let _ = std::fs::remove_file(&new);
        why(e)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bed::fake::write;
    use crate::page::points;
    use crate::read::{self, Word};
    use smooth_base::pic::{Format, Image};
    use windows::Data::Pdf::PdfDocument;
    use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream};
    use windows::Win32::Foundation::RECT;
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

    fn com() {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    }
    fn dir(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("smooth-scan-teste-{n}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    fn word(s: &str, x: f32, y: f32, w: f32) -> Word {
        Word { text: s.into(), r: [x, y, w, 0.03] }
    }
    /// O tamanho de cada página, como o leitor do Windows vê, em 1/72 de polegada.
    fn sizes(b: &[u8]) -> Vec<(f32, f32)> {
        let s = InMemoryRandomAccessStream::new().unwrap();
        let w = DataWriter::CreateDataWriter(&s.GetOutputStreamAt(0).unwrap()).unwrap();
        w.WriteBytes(b).unwrap();
        w.StoreAsync().unwrap().join().unwrap();
        w.FlushAsync().unwrap().join().unwrap();
        let d = PdfDocument::LoadFromStreamAsync(&s).unwrap().join().unwrap();
        (0..d.PageCount().unwrap()).map(|i| {
            let p = d.GetPage(i).unwrap();
            let m = InMemoryRandomAccessStream::new().unwrap();
            p.RenderToStreamAsync(&m).unwrap().join().unwrap();
            assert!(m.Size().unwrap() > 100);
            let z = p.Size().unwrap();
            (z.Width * 0.75, z.Height * 0.75)
        }).collect()
    }
    #[test]
    fn pdf_reaberto() {
        com();
        let mut p = Pdf::new("Ata da reunião");
        for (w, h) in [(827, 1169), (1100, 850)] {
            let j = Image::new(w, h, [230, 240, 250, 255]).encode(Format::Jpeg).unwrap();
            assert_eq!(jpeg(&j), Some((w, h, 3)));
            assert!(p.page(&j, points((w, h), 100.0), &vec![vec![word("Reunião", 0.1, 0.1, 0.2), word("às", 0.32, 0.1, 0.05)], vec![word("дом", 0.1, 0.2, 0.1)]]));
        }
        assert!(!p.page(b"nada disso", (10.0, 10.0), &vec![]));
        let b = p.end();
        let v = sizes(&b);
        assert_eq!(v.len(), 2);
        assert!((v[0].0 - 595.44).abs() < 0.6 && (v[0].1 - 841.68).abs() < 0.6, "{v:?}");
        assert!((v[1].0 - 792.0).abs() < 0.6 && (v[1].1 - 612.0).abs() < 0.6, "{v:?}");
        // O texto está lá, com os acentos na tabela do Windows, e o de outro alfabeto com a tradução dele.
        let s = String::from_utf8_lossy(&b);
        assert!(s.contains("(Reuni\\343o ) Tj") && s.contains("(\\340s) Tj") && s.contains("3 Tr"));
        assert!(s.contains("<000100020003> Tj") && s.contains("<0001> <0434>") && s.contains("<0003> <043C>"));
        // Cada linha da tabela aponta para o começo do seu objeto.
        let x = b.windows(5).rposition(|w| w == b"xref\n").unwrap();
        let x = b[..x].windows(5).rposition(|w| w == b"xref\n").unwrap_or(x);
        for (i, l) in String::from_utf8_lossy(&b[x..]).lines().skip(3).take_while(|l| l.ends_with(" n ")).enumerate() {
            let a: usize = l[..10].parse().unwrap();
            assert!(b[a..].starts_with(format!("{} 0 obj", i + 1).as_bytes()));
        }
    }
    #[test]
    fn palavra_no_lugar() {
        let mut p = Pdf::new("");
        let mut s = vec![];
        // Dez por cento da largura, a um quarto do topo.
        p.line(&mut s, &[Word { text: "casa".into(), r: [0.1, 0.2, 0.1, 0.05] }], (600.0, 800.0));
        // Letra de 40 pontos: quatro letras ocupam 96, e a palavra tem 60.
        assert_eq!(String::from_utf8(s).unwrap(), "/F 40.00 Tf 62.50 Tz 1 0 0 1 60.00 600.00 Tm (casa) Tj\n");
        let mut s = vec![];
        p.line(&mut s, &[word("(a\\b)", 0.0, 0.0, 0.1)], (600.0, 800.0));
        assert!(String::from_utf8(s).unwrap().contains("(\\(a\\\\b\\)) Tj"));
        assert_eq!([west('ã'), west('€'), west('ж'), west('“')], [Some(0xe3), Some(0x80), None, Some(0x93)]);
    }
    /// Escreve, lê e confere que a palavra está onde foi escrita. Sem o leitor de texto no Windows, não há o que conferir.
    #[test]
    fn le_com_acentos() {
        com();
        if !read::able() {
            return;
        }
        let i = write(1200, 400, &[(RECT { left: 100, top: 100, right: 1150, bottom: 300 }, 64, false, "Reunião da associação")]);
        let v = read::read(&i).unwrap();
        assert!(!v.is_empty());
        let s = read::plain(&v);
        // Um leitor de outra língua pode errar os acentos, mas acha a palavra.
        assert!(s.starts_with("Reuni"), "{s}");
        let r = v[0][0].r;
        assert!((r[0] - 100.0 / 1200.0).abs() < 0.02 && r[1] > 0.25 && r[1] + r[3] < 0.5, "{r:?}");
    }
    #[test]
    fn imagens_com_a_resolucao() {
        com();
        let i = Image::new(30, 20, [9, 200, 100, 255]);
        for f in [Format::Jpeg, Format::Png] {
            let b = stamp(stamp(i.encode(f).unwrap(), 150.0), 300.0);
            // Relido, diz o que foi escrito por último.
            let s = crate::page::Src::new(crate::bed::Raw { bytes: b, dpi: 0.0 }).unwrap();
            assert!((s.dpi - 300.0).abs() < 0.5, "{f:?} {}", s.dpi);
            assert_eq!((s.w, s.h), (30, 20));
        }
        assert_eq!(stamp(vec![1, 2, 3], 300.0), [1, 2, 3]);
    }
    #[test]
    fn nomes_que_nao_cobrem_outros() {
        let d = dir("nomes");
        let f = |n: usize| names(&d, "Ata", "jpg", n).iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect::<Vec<_>>();
        assert_eq!(f(1), ["Ata.jpg"]);
        assert_eq!(f(3), ["Ata 01.jpg", "Ata 02.jpg", "Ata 03.jpg"]);
        assert_eq!(f(120)[119], "Ata 120.jpg");
        std::fs::write(d.join("Ata 02.jpg"), b"x").unwrap();
        std::fs::write(d.join("Ata.jpg"), b"x").unwrap();
        assert_eq!(f(1), ["Ata (2).jpg"]);
        assert_eq!(f(2), ["Ata (2) 01.jpg", "Ata (2) 02.jpg"]);
        std::fs::remove_dir_all(&d).unwrap();
    }
    #[test]
    fn grava_inteiro_ou_nada() {
        let d = dir("gravar");
        let p = d.join("Ata.pdf");
        land(&p, b"um", false).unwrap();
        // Sem licença não troca, e não deixa sobras.
        assert!(land(&p, b"dois", false).is_err());
        assert_eq!(std::fs::read(&p).unwrap(), b"um");
        land(&p, b"dois", true).unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"dois");
        assert!(land(&d.join("nao/existe.pdf"), b"x", true).is_err());
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1);
        std::fs::remove_dir_all(&d).unwrap();
    }
}
