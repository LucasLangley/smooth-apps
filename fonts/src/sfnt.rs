//! O que um arquivo de fonte diz de si: lido do próprio arquivo, sem confiar em nenhum número dele.
use smooth_base::tr;

/// Um desenho dentro do arquivo; um .ttc tem vários.
#[derive(Clone, Debug, PartialEq)]
pub struct Face {
    pub family: String,
    /// Família e estilo juntos: é por este nome que o Windows a registra.
    pub full: String,
    /// Curvas do tipo OpenType, e não TrueType.
    pub cff: bool,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Bad {
    /// É outro tipo de arquivo.
    Other,
    Broken,
}
impl Bad {
    pub fn says(self) -> &'static str {
        match self {
            Bad::Other => tr!("não é uma fonte que o Windows instala"),
            Bad::Broken => tr!("o arquivo está estragado ou incompleto"),
        }
    }
}

fn u16_at(b: &[u8], i: usize) -> Option<usize> {
    Some(u16::from_be_bytes(b.get(i..i.checked_add(2)?)?.try_into().ok()?) as usize)
}
fn u32_at(b: &[u8], i: usize) -> Option<usize> {
    Some(u32::from_be_bytes(b.get(i..i.checked_add(4)?)?.try_into().ok()?) as usize)
}
fn part(b: &[u8], from: usize, long: usize) -> Option<&[u8]> {
    b.get(from..from.checked_add(long)?)
}

pub fn read(b: &[u8]) -> Result<Vec<Face>, Bad> {
    if b.get(..4) != Some(b"ttcf") {
        return Ok(vec![face(b, 0)?]);
    }
    let n = u32_at(b, 8).filter(|n| (1..=512).contains(n)).ok_or(Bad::Broken)?;
    (0..n).map(|i| face(b, u32_at(b, 12 + i * 4).ok_or(Bad::Broken)?).map_err(|_| Bad::Broken)).collect()
}
fn face(b: &[u8], at: usize) -> Result<Face, Bad> {
    if ![Some(&[0, 1, 0, 0][..]), Some(b"OTTO"), Some(b"true")].contains(&part(b, at, 4)) {
        return Err(Bad::Other);
    }
    tables(b, at).ok_or(Bad::Broken)
}
fn tables(b: &[u8], at: usize) -> Option<Face> {
    let (mut name, mut seen, mut cff, mut need) = (None, false, false, 0);
    for i in 0..u16_at(b, at + 4)? {
        let r = at + 12 + i * 16;
        let t = part(b, u32_at(b, r + 8)?, u32_at(b, r + 12)?)?;
        match part(b, r, 4)? {
            b"name" => name = Some(t),
            b"CFF " | b"CFF2" => (seen, cff) = (true, true),
            b"glyf" | b"CBDT" | b"EBDT" | b"sbix" => seen = true,
            b"cmap" | b"head" | b"maxp" | b"hhea" | b"hmtx" => need += 1,
            _ => {}
        }
    }
    if !seen || need < 5 {
        return None;
    }
    let name = name?;
    let family = pick(name, 16).or_else(|| pick(name, 1))?;
    let full = pick(name, 4).unwrap_or_else(|| family.clone());
    Some(Face { family, full, cff })
}
/// Um dos nomes: o em inglês do Windows, que é o que o Registro usa; se não houver, outro.
fn pick(t: &[u8], id: usize) -> Option<String> {
    let (n, base) = (u16_at(t, 2)?, u16_at(t, 4)?);
    let mut best: Option<(u8, String)> = None;
    for i in 0..n {
        let r = 6 + i * 12;
        let f = |k: usize| u16_at(t, r + k * 2);
        if f(3)? != id {
            continue;
        }
        let Some(s) = part(t, base + f(5)?, f(4)?) else { continue };
        let (rank, text) = match (f(0)?, f(1)?, f(2)?) {
            (3, _, lang) => (if lang == 0x409 { 0 } else { 1 }, wide(s)),
            (0, ..) => (2, wide(s)),
            // No Macintosh cada letra é um byte; fora do ASCII a tabela é outra.
            (1, 0, _) => (3, s.iter().map(|c| if c.is_ascii() { *c as char } else { '?' }).collect()),
            _ => continue,
        };
        let text: String = text.chars().filter(|c| !c.is_control()).collect::<String>().trim().into();
        if !text.is_empty() && best.as_ref().is_none_or(|b| rank < b.0) {
            best = Some((rank, text));
        }
    }
    best.map(|b| b.1)
}
fn wide(s: &[u8]) -> String {
    char::decode_utf16(s.as_chunks::<2>().0.iter().map(|c| u16::from_be_bytes(*c))).map(|c| c.unwrap_or('\u{fffd}')).collect()
}
/// O nome do valor no Registro, como o Windows escreve: "Cambria & Cambria Math (TrueType)".
pub fn value(all: &[Face]) -> String {
    let mut names: Vec<&str> = vec![];
    for f in all {
        if !names.contains(&f.full.as_str()) {
            names.push(&f.full);
        }
    }
    format!("{} ({})", names.join(" & "), if all.iter().any(|f| f.cff) { "OpenType" } else { "TrueType" })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn font(n: &str) -> Vec<u8> {
        std::fs::read(format!(r"C:\Windows\Fonts\{n}")).unwrap()
    }
    #[test]
    fn nomes_do_arquivo() {
        let a = read(&font("arialbd.ttf")).unwrap();
        assert_eq!(a, [Face { family: "Arial".into(), full: "Arial Bold".into(), cff: false }]);
        assert_eq!(value(&a), "Arial Bold (TrueType)");
        // O mesmo nome que o próprio Windows deu a ela.
        let c = read(&font("cambria.ttc")).unwrap();
        assert_eq!(value(&c), "Cambria & Cambria Math (TrueType)");
    }
    #[test]
    fn recusa_o_que_nao_e_fonte() {
        assert_eq!(read(b""), Err(Bad::Other));
        assert_eq!(read(b"PK\x03\x04 um zip com nome de fonte"), Err(Bad::Other));
        assert_eq!(read(b"wOF2 comprimida"), Err(Bad::Other));
        assert_eq!(read(b"ttcf\0\x01\0\0\xff\xff\xff\xff"), Err(Bad::Broken));
        let a = font("arial.ttf");
        assert_eq!(read(&a[..a.len() / 2]), Err(Bad::Broken));
        assert_eq!(read(&a[..4]), Err(Bad::Broken));
        // Números estragados de propósito nunca derrubam a leitura.
        for i in 0..400 {
            let mut b = a.clone();
            b[i] = 0xff;
            let _ = read(&b);
        }
    }
    #[test]
    fn nome_no_registro() {
        let f = |full: &str, cff| Face { family: "X".into(), full: full.into(), cff };
        assert_eq!(value(&[f("X Bold", true)]), "X Bold (OpenType)");
        assert_eq!(value(&[f("X", false), f("X", false), f("X UI", false)]), "X & X UI (TrueType)");
    }
}
