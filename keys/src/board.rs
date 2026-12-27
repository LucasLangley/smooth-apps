//! Onde fica cada tecla. As medidas são em teclas: 1 é a largura de uma letra e a altura de uma linha.
use smooth_shapes::{rect, Rect};

/// O número que o teclado manda ao Windows; com `E0` na frente, o das teclas que vieram depois.
pub type Scan = u16;
/// Não é uma tecla de verdade: mostra e esconde a linha de F1 a F12.
pub const FN: Scan = 0;
pub const ESC: Scan = 0x01;
pub const BACK: Scan = 0x0e;
pub const TAB: Scan = 0x0f;
pub const ENTER: Scan = 0x1c;
pub const CTRL: Scan = 0x1d;
pub const CTRL_R: Scan = 0xe01d;
pub const SHIFT: Scan = 0x2a;
pub const SHIFT_R: Scan = 0x36;
pub const ALT: Scan = 0x38;
pub const ALT_R: Scan = 0xe038;
pub const SPACE: Scan = 0x39;
pub const CAPS: Scan = 0x3a;
pub const WIN: Scan = 0xe05b;
const MENU: Scan = 0xe05d;
/// A tecla ao lado do Shift esquerdo, a de cima do Enter, e a que só o ABNT2 tem.
pub const SIDE: Scan = 0x56;
pub const SLASH: Scan = 0x2b;
pub const EXTRA: Scan = 0x73;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    /// Enter baixo, sem tecla ao lado do Shift esquerdo.
    Ansi,
    /// Enter alto e uma tecla a mais ao lado do Shift esquerdo.
    Iso,
    /// O ISO com mais uma antes do Shift direito.
    Abnt,
}
/// Pelos sinais que o layout dá às teclas que nem todo teclado tem.
pub fn shape(sign: impl Fn(Scan) -> Option<String>) -> Shape {
    match (sign(EXTRA), sign(SIDE)) {
        (Some(_), _) => Shape::Abnt,
        // Um layout sem ela repete ali a tecla de cima do Enter.
        (_, None) => Shape::Ansi,
        (_, s) if s == sign(SLASH) => Shape::Ansi,
        _ => Shape::Iso,
    }
}

pub enum Face {
    Word(&'static str),
    Icon(char),
}
/// O que está escrito nas teclas que não dão letra.
pub fn face(s: Scan) -> Option<Face> {
    use Face::*;
    Some(match s {
        FN => Word("F1-F12"),
        ESC => Word("Esc"),
        BACK => Icon('\u{E750}'),
        TAB => Word("Tab"),
        ENTER => Icon('\u{E751}'),
        CTRL | CTRL_R => Word("Ctrl"),
        SHIFT | SHIFT_R => Icon('\u{E752}'),
        ALT => Word("Alt"),
        ALT_R => Word("AltGr"),
        SPACE => Word(""),
        CAPS => Word("Caps"),
        WIN => Word("Win"),
        MENU => Icon('\u{E700}'),
        0x3b..=0x44 => Word(["F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10"][s as usize - 0x3b]),
        0x57 => Word("F11"),
        0x58 => Word("F12"),
        0xe052 => Word("Ins"),
        0xe047 => Word("Home"),
        0xe049 => Word("PgUp"),
        0xe053 => Word("Del"),
        0xe04f => Word("End"),
        0xe051 => Word("PgDn"),
        0xe037 => Word("PrtSc"),
        0xe048 => Icon('\u{E74A}'),
        0xe04b => Icon('\u{E72B}'),
        0xe050 => Icon('\u{E74B}'),
        0xe04d => Icon('\u{E72A}'),
        _ => return None,
    })
}
/// Para contar o que seria mandado.
pub fn name(s: Scan, sign: Option<&str>) -> String {
    match (s, face(s)) {
        (SPACE, _) => smooth_base::tr!("Espaço").into(),
        (BACK, _) => "Backspace".into(),
        (ENTER, _) => "Enter".into(),
        (SHIFT | SHIFT_R, _) => "Shift".into(),
        (0xe048, _) => "↑".into(),
        (0xe04b, _) => "←".into(),
        (0xe050, _) => "↓".into(),
        (0xe04d, _) => "→".into(),
        (_, Some(Face::Word(w))) => w.into(),
        (_, Some(Face::Icon(_))) => "Menu".into(),
        _ => sign.map_or_else(|| format!("{s:X}"), str::to_uppercase),
    }
}
/// As que se repetem enquanto ficam apertadas.
pub fn repeats(s: Scan) -> bool {
    !matches!(s, FN | ESC | CAPS | MENU | 0xe037 | 0xe052 | 0x3b..=0x44 | 0x57 | 0x58)
}

#[derive(Clone, Copy, Debug)]
pub struct Key {
    pub scan: Scan,
    pub r: Rect,
}
pub const WIDE: f32 = 19.25;
/// As teclas e quantas linhas elas ocupam. `top`: com F1 a F12.
pub fn keys(shape: Shape, top: bool) -> (Vec<Key>, f32) {
    let mut v: Vec<Key> = vec![];
    let mut y = 0.0;
    let mut row = |x: f32, y: f32, all: &[(Scan, f32)]| {
        let mut x = x;
        for (scan, w) in all {
            v.push(Key { scan: *scan, r: rect(x, y, *w, 1.0) });
            x += w;
        }
    };
    let ones = |from: Scan, to: Scan| (from..=to).map(|s| (s, 1.0)).collect::<Vec<_>>();
    const SIDE_X: f32 = 16.25;
    if top {
        let f: Vec<(Scan, f32)> = (0x3b..=0x44).chain([0x57, 0x58]).map(|s| (s, 4.0 / 3.0)).collect();
        row(0.0, y, &f);
        y += 1.0;
    }
    let iso = shape != Shape::Ansi;
    row(0.0, y, &[vec![(ESC, 1.0), (0x29, 1.0)], ones(0x02, 0x0d), vec![(BACK, 2.0)]].concat());
    row(SIDE_X, y, &[(0xe052, 1.0), (0xe047, 1.0), (0xe049, 1.0)]);
    let (tab, last) = if iso { (1.75, vec![]) } else { (1.5, vec![(SLASH, 2.5)]) };
    row(0.0, y + 1.0, &[vec![(TAB, tab)], ones(0x10, 0x1b), last].concat());
    row(SIDE_X, y + 1.0, &[(0xe053, 1.0), (0xe04f, 1.0), (0xe051, 1.0)]);
    let last = if iso { (SLASH, 1.0) } else { (ENTER, 3.25) };
    row(0.0, y + 2.0, &[vec![(CAPS, 1.75)], ones(0x1e, 0x28), vec![last]].concat());
    row(SIDE_X, y + 2.0, &[(0xe037, 1.25), (FN, 1.75)]);
    let (first, last) = match shape {
        Shape::Ansi => (vec![(SHIFT, 2.25)], vec![(SHIFT_R, 3.75)]),
        Shape::Iso => (vec![(SHIFT, 1.5), (SIDE, 1.0)], vec![(SHIFT_R, 3.5)]),
        Shape::Abnt => (vec![(SHIFT, 1.5), (SIDE, 1.0)], vec![(EXTRA, 1.0), (SHIFT_R, 2.5)]),
    };
    row(0.0, y + 3.0, &[first, ones(0x2c, 0x35), last].concat());
    row(SIDE_X + 1.0, y + 3.0, &[(0xe048, 1.0)]);
    row(0.0, y + 4.0, &[(CTRL, 1.5), (WIN, 1.25), (ALT, 1.25), (SPACE, 8.0), (ALT_R, 1.25), (MENU, 1.25), (CTRL_R, 1.5)]);
    row(SIDE_X, y + 4.0, &[(0xe04b, 1.0), (0xe050, 1.0), (0xe04d, 1.0)]);
    if iso {
        v.push(Key { scan: ENTER, r: rect(13.75, y + 1.0, 2.25, 2.0) });
    }
    (v, y + 5.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn teclas_sem_buraco_nem_sobra() {
        for (shape, n) in [(Shape::Ansi, 73), (Shape::Iso, 74), (Shape::Abnt, 75)] {
            for top in [false, true] {
                let (v, rows) = keys(shape, top);
                assert_eq!((v.len(), rows), (n + if top { 12 } else { 0 }, if top { 6.0 } else { 5.0 }));
                let mut area = 0.0;
                for (i, a) in v.iter().enumerate() {
                    area += a.r.w * a.r.h;
                    assert!(a.r.x >= 0.0 && a.r.right() <= WIDE + 0.001 && a.r.bottom() <= rows);
                    for b in &v[i + 1..] {
                        assert_ne!(a.scan, b.scan);
                        let apart = a.r.right() <= b.r.x + 0.001 || b.r.right() <= a.r.x + 0.001 || a.r.bottom() <= b.r.y || b.r.bottom() <= a.r.y;
                        assert!(apart, "{:x} {:x}", a.scan, b.scan);
                    }
                }
                // A parte principal, 16 por linha, e o lado: 3 linhas cheias, a seta de cima e as três de baixo.
                assert!((area - (rows * 16.0 + 13.0)).abs() < 0.01, "{shape:?} {area}");
            }
        }
    }
    #[test]
    fn forma_pelo_layout() {
        let of = |all: &'static [(Scan, &str)]| shape(|s| all.iter().find(|a| a.0 == s).map(|a| a.1.to_string()));
        assert_eq!(of(&[(SLASH, "\\"), (SIDE, "\\")]), Shape::Ansi);
        assert_eq!(of(&[(SLASH, "#"), (SIDE, "\\")]), Shape::Iso);
        assert_eq!(of(&[(SLASH, "]"), (SIDE, "\\"), (EXTRA, "/")]), Shape::Abnt);
        assert_eq!(of(&[(SLASH, "\\")]), Shape::Ansi);
    }
    #[test]
    fn toda_tecla_sem_letra_tem_nome() {
        for k in keys(Shape::Abnt, true).0 {
            let letter = matches!(k.scan, 0x02..=0x0d | 0x10..=0x1b | 0x1e..=0x29 | SLASH | 0x2c..=0x35 | SIDE | EXTRA);
            assert_eq!(face(k.scan).is_none(), letter, "{:x}", k.scan);
        }
        assert_eq!((name(0x1e, Some("a")), name(ENTER, None)), ("A".into(), "Enter".into()));
    }
}
