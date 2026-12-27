//! Os caracteres: a que bloco do Unicode cada um pertence, como se escreve e como se procura.
use smooth_base::lang::t;
use smooth_base::tr;
use std::sync::OnceLock;

type Block = (u32, u32, &'static str);
/// Início, fim e nome, em ordem.
fn blocks() -> &'static [Block] {
    static B: OnceLock<Vec<Block>> = OnceLock::new();
    B.get_or_init(|| {
        let hex = |s| u32::from_str_radix(s, 16).ok();
        include_str!("blocos.txt")
            .lines()
            .filter_map(|l| {
                let mut p = l.splitn(3, ' ');
                Some((hex(p.next()?)?, hex(p.next()?)?, p.next()?))
            })
            .collect()
    })
}
fn block(c: char) -> Option<&'static Block> {
    let b = blocks();
    b[..b.partition_point(|b| b.0 <= c as u32)].last().filter(|b| c as u32 <= b.1)
}
pub fn block_name(c: char) -> &'static str {
    block(c).map_or(tr!("Outras escritas"), |b| t(b.2))
}

/// Um bloco com os caracteres que a fonte tem dele: onde começam em `Map::all` e quantos são.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub name: &'static str,
    pub from: usize,
    pub n: usize,
}
#[derive(Default)]
pub struct Map {
    pub all: Vec<char>,
    pub parts: Vec<Part>,
}
pub const HEAD: f32 = 34.0;
impl Map {
    /// Dos intervalos que a fonte declara. Sinais de controle não têm desenho.
    pub fn new(ranges: &[(u32, u32)]) -> Map {
        let mut m = Map::default();
        for c in ranges.iter().flat_map(|r| r.0..=r.1).filter_map(char::from_u32).filter(|c| !c.is_control()) {
            let name = block_name(c);
            match m.parts.last_mut().filter(|p| p.name == name) {
                Some(p) => p.n += 1,
                None => m.parts.push(Part { name, from: m.all.len(), n: 1 }),
            }
            m.all.push(c);
        }
        m
    }
    pub fn find(&self, c: char) -> Option<usize> {
        self.all.binary_search(&c).ok()
    }
    pub fn part_of(&self, i: usize) -> usize {
        self.parts.partition_point(|p| p.from <= i).saturating_sub(1)
    }
    /// Onde começa cada bloco numa grade com `cols` colunas, e a altura toda.
    pub fn tops(&self, cols: usize, cell: f32) -> (Vec<f32>, f32) {
        let mut y = 0.0;
        let mut v = vec![];
        for p in &self.parts {
            v.push(y);
            y += HEAD + p.n.div_ceil(cols) as f32 * cell;
        }
        (v, y)
    }
    /// A linha de cima ou de baixo, na mesma coluna quando ela existe lá.
    pub fn step(&self, i: usize, cols: usize, down: bool) -> usize {
        let at = self.part_of(i);
        let p = &self.parts[at];
        let (k, last) = (i - p.from, (p.n - 1) / cols);
        let (row, col) = (k / cols, k % cols);
        let land = |p: &Part, row: usize| p.from + (row * cols + col).min(p.n - 1);
        match down {
            true if row < last => land(p, row + 1),
            true => self.parts.get(at + 1).map_or(i, |p| land(p, 0)),
            false if row > 0 => i - cols,
            false if at > 0 => land(&self.parts[at - 1], (self.parts[at - 1].n - 1) / cols),
            false => i,
        }
    }
}

pub fn code(c: char) -> String {
    format!("U+{:04X}", c as u32)
}
fn names() -> &'static [(char, &'static str)] {
    static N: OnceLock<Vec<(char, &'static str)>> = OnceLock::new();
    N.get_or_init(|| include_str!("html.txt").lines().filter_map(|l| l.split_once(' ')).filter_map(|(c, n)| Some((char::from_u32(u32::from_str_radix(c, 16).ok()?)?, n))).collect())
}
/// A entidade com nome, quando o HTML tem uma; senão, a do número.
pub fn html(c: char) -> String {
    names().iter().find(|n| n.0 == c).map_or_else(|| format!("&#{};", c as u32), |n| format!("&{};", n.1))
}
/// De 0x80 a 0x9F, a tabela 1252 do Windows; o ponto é um lugar vazio.
const MIDDLE: &str = "€.‚ƒ„…†‡ˆ‰Š‹Œ.Ž..‘’“”•–—˜™š›œ.žŸ";
/// O número que se digita com Alt no teclado numérico, com o zero da frente quando precisa.
pub fn alt(c: char) -> Option<String> {
    let n = match c as u32 {
        n @ 0x20..=0x7e => return Some(format!("Alt+{n}")),
        n @ 0xa0..=0xff => n,
        _ if c != '.' => 0x80 + MIDDLE.chars().position(|m| m == c)? as u32,
        _ => return None,
    };
    Some(format!("Alt+0{n}"))
}

/// O caractere que se procura: ele mesmo, `U+00E7`, `e7`, `0xE7`, `\u00e7`, `&#231;` ou `&ccedil;`.
pub fn seek(s: &str) -> Option<char> {
    // O espaço também é um caractere; em volta de um código, não quer dizer nada.
    let mut one = s.chars();
    if let (Some(c), None) = (one.next(), one.next()) {
        return Some(c);
    }
    let s = s.trim();
    let hex = |s: &str| u32::from_str_radix(s, 16).ok().filter(|_| s.len() <= 6 && s.bytes().all(|b| b.is_ascii_hexdigit())).and_then(char::from_u32);
    if let Some(n) = s.strip_prefix('&').and_then(|n| n.strip_suffix(';')) {
        return match n.strip_prefix('#') {
            Some(n) => match n.strip_prefix(['x', 'X']) {
                Some(n) => hex(n),
                None => n.parse().ok().and_then(char::from_u32),
            },
            None => names().iter().find(|x| x.1 == n).map(|x| x.0),
        };
    }
    let low = s.to_ascii_lowercase();
    for p in ["u+", "0x", "\\u", "&#x"] {
        if let Some(n) = low.strip_prefix(p) {
            return hex(n.trim_matches(['{', '}']));
        }
    }
    hex(s).or_else(|| s.chars().next().filter(|c| !c.is_ascii()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn blocos_do_unicode() {
        let b = blocks();
        assert_eq!(b.len(), include_str!("blocos.txt").lines().count());
        for w in b.windows(2) {
            assert!(w[0].0 <= w[0].1 && w[0].1 < w[1].0, "{:X}", w[1].0);
        }
        assert_eq!(block_name('ç'), "Latim-1 suplementar");
        assert_eq!(block_name('→'), "Setas");
        assert_eq!(block_name('\u{10ffff}'), "Uso particular B");
        assert_eq!(block_name('\u{16b00}'), "Outras escritas");
    }
    /// Os limites são os mesmos que o Windows conhece.
    #[test]
    fn blocos_como_no_windows() {
        use windows::Win32::Globalization::ublock_getCode;
        let id = |c: u32| unsafe { ublock_getCode(c as i32) }.0;
        for (a, z, name) in blocks() {
            assert_eq!(id(*a), id(*z), "{name}");
            assert!(*a == 0 || id(a - 1) != id(*a), "{name}");
            assert!(*z == 0x10ffff || id(z + 1) != id(*z), "{name}");
        }
    }
    #[test]
    fn le_o_que_se_procura() {
        for s in ["ç", "U+00E7", "u+e7", "e7", "E7", "0xE7", "\\u00e7", "\\u{e7}", "&#231;", "&#xE7;", "&ccedil;", " e7 "] {
            assert_eq!(seek(s), Some('ç'), "{s}");
        }
        assert_eq!(seek("e"), Some('e'));
        assert_eq!(seek(" "), Some(' '));
        assert_eq!(seek("1F600"), Some('😀'));
        assert_eq!(seek("❤️"), Some('❤'));
        for s in ["", "U+", "U+D800", "110000", "oi gente", "&nada;", "+7", "00000e7"] {
            assert_eq!(seek(s), None, "{s}");
        }
    }
    #[test]
    fn como_se_escreve() {
        assert_eq!((code('ç'), html('ç'), alt('ç')), ("U+00E7".into(), "&ccedil;".into(), Some("Alt+0231".into())));
        assert_eq!((code('😀'), html('😀'), alt('😀')), ("U+1F600".into(), "&#128512;".into(), None));
        assert_eq!(alt('€').unwrap(), "Alt+0128");
        assert_eq!(alt('Ÿ').unwrap(), "Alt+0159");
        assert_eq!(alt('—').unwrap(), "Alt+0151");
        assert_eq!(alt('A').unwrap(), "Alt+65");
        assert_eq!(alt('.').unwrap(), "Alt+46");
        assert_eq!(alt('\u{81}'), None);
    }
    #[test]
    fn grade_por_bloco() {
        // 95 do latim básico, 10 do suplementar e 3 setas; os de controle ficam de fora.
        let m = Map::new(&[(0, 0x7f), (0xe0, 0xe9), (0x2190, 0x2192)]);
        assert_eq!(m.parts.iter().map(|p| (p.from, p.n)).collect::<Vec<_>>(), [(0, 95), (95, 10), (105, 3)]);
        assert_eq!(m.find('→'), Some(107));
        assert_eq!((m.find('ß'), m.part_of(94), m.part_of(95)), (None, 0, 1));
        let (tops, tall) = m.tops(10, 40.0);
        assert_eq!(tops, [0.0, HEAD + 400.0, HEAD * 2.0 + 440.0]);
        assert_eq!(tall, HEAD * 3.0 + 480.0);
        // Da última linha, curta, cai na primeira do bloco seguinte, e volta.
        assert_eq!(m.step(92, 10, true), 97);
        assert_eq!(m.step(97, 10, false), 92);
        assert_eq!(m.step(104, 10, true), 107);
        assert_eq!((m.step(107, 10, true), m.step(3, 10, false), m.step(3, 10, true)), (107, 3, 13));
    }
}
