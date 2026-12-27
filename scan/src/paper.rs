//! Um PDF feito à mão: cada página é uma imagem, com o texto invisível por cima, para procurar e copiar.
//! O Smooth Steps usa este mesmo arquivo.
/// Uma palavra e onde ela está: x, y, largura e altura, de 0 a 1 na página.
#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub text: String,
    pub r: [f32; 4],
}
pub type Lines = Vec<Vec<Word>>;

/// O que há de diferente entre a tabela de letras do Windows ocidental e a do Unicode.
const WEST: [(u8, char); 27] = [(0x80, '€'), (0x82, '‚'), (0x83, 'ƒ'), (0x84, '„'), (0x85, '…'), (0x86, '†'), (0x87, '‡'), (0x88, 'ˆ'), (0x89, '‰'), (0x8a, 'Š'), (0x8b, '‹'), (0x8c, 'Œ'), (0x8e, 'Ž'), (0x91, '‘'), (0x92, '’'), (0x93, '“'), (0x94, '”'), (0x95, '•'), (0x96, '–'), (0x97, '—'), (0x98, '˜'), (0x99, '™'), (0x9a, 'š'), (0x9b, '›'), (0x9c, 'œ'), (0x9e, 'ž'), (0x9f, 'Ÿ')];
pub fn west(c: char) -> Option<u8> {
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
    pub fn line(&mut self, s: &mut Vec<u8>, l: &[Word], (pw, ph): (f32, f32)) {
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
        self.put(WIDE + 4, &format!("<</Title <FEFF{}>/Producer(Smooth Apps)>>", hex(&self.title)), None);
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
