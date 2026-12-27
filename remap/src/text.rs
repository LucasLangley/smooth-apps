//! Os textos rápidos: o que entra no lugar de {data}, {hora} e {copiado}, e as teclas que escrevem
//! o resultado.
use crate::key::*;

/// Dia, mês, ano, hora e minuto.
#[derive(Clone, Copy, Debug)]
pub struct Now(pub u16, pub u16, pub u16, pub u16, pub u16);

/// Do que a pessoa copiou, só até aqui.
pub const COPIED: usize = 5000;

/// Se vai ser preciso ler o que está copiado.
pub fn wants_copied(s: &str) -> bool {
    s.contains("{copiado}") || s.contains("{copied}")
}
/// O texto pronto, e quantas letras o cursor volta no fim. Só olha o modelo: um {data} que esteja no
/// que foi copiado fica como está.
pub fn fill(s: &str, t: Now, copied: &str, english: bool) -> (String, usize) {
    let (mut o, mut rest, mut stop) = (String::with_capacity(s.len() + 32), s, None);
    while let Some(i) = rest.find('{') {
        o.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest.find('}').map_or(1, |e| e + 1);
        let used = match &rest[..end] {
            "{data}" | "{date}" if english => Some(format!("{:02}/{:02}/{}", t.1, t.0, t.2)),
            "{data}" | "{date}" => Some(format!("{:02}/{:02}/{}", t.0, t.1, t.2)),
            "{hora}" | "{time}" => Some(format!("{:02}:{:02}", t.3, t.4)),
            "{copiado}" | "{copied}" => Some(copied.replace("\r\n", "\n").chars().filter(|c| !c.is_control() || "\n\t".contains(*c)).take(COPIED).collect()),
            // Vale o primeiro.
            "{cursor}" => {
                stop.get_or_insert(o.len());
                Some(String::new())
            }
            _ => None,
        };
        // Uma chave qualquer é só uma chave.
        let n = if used.is_some() { end } else { 1 };
        o.push_str(used.as_deref().unwrap_or(&rest[..1]));
        rest = &rest[n..];
    }
    o.push_str(rest);
    let back = stop.map_or(0, |i| steps(&o[i..]));
    (o, back)
}
/// Quantas vezes a seta para a esquerda anda por cima deste trecho.
fn steps(s: &str) -> usize {
    let mut joined = false;
    s.chars()
        .filter(|c| {
            // O que se junta à letra de antes não é um passo.
            let glue = matches!(*c as u32, 0x300..=0x36f | 0x200d | 0xfe00..=0xfe0f | 0x1f3fb..=0x1f3ff);
            let skip = glue || joined;
            joined = *c == '\u{200d}';
            !skip
        })
        .count()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stroke {
    Tap(Key),
    /// Um pedaço de letra em UTF-16, que não depende do teclado.
    Unit(u16),
}
/// Apaga a abreviação, escreve e põe o cursor no lugar.
pub fn strokes(erase: usize, text: &str, back: usize) -> Vec<Stroke> {
    let mut v = vec![Stroke::Tap(BACK); erase];
    let mut b = [0; 2];
    for c in text.chars().filter(|c| *c != '\r') {
        match c {
            '\n' => v.push(Stroke::Tap(ENTER)),
            '\t' => v.push(Stroke::Tap(TAB)),
            c => v.extend(c.encode_utf16(&mut b).iter().map(|u| Stroke::Unit(*u))),
        }
    }
    v.extend(std::iter::repeat_n(Stroke::Tap(LEFT), back));
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    const T: Now = Now(5, 3, 2026, 9, 7);
    fn f(s: &str) -> (String, usize) {
        fill(s, T, "copiei\r\n{data}\u{7}", false)
    }
    #[test]
    fn preenche() {
        assert_eq!(f("Dia {data}, às {hora}."), ("Dia 05/03/2026, às 09:07.".into(), 0));
        assert_eq!(fill("{date} {time}", T, "", true).0, "03/05/2026 09:07");
        // O que foi copiado entra como está.
        assert_eq!(f("[{copiado}]").0, "[copiei\n{data}]");
        assert_eq!(f("{ {} {x} {{hora}} fim{").0, "{ {} {x} {09:07} fim{");
        assert!(wants_copied("a {copiado}") && !wants_copied("{data}"));
        assert_eq!(fill("{copiado}", T, &"a".repeat(COPIED + 9), false).0.len(), COPIED);
    }
    #[test]
    fn lugar_do_cursor() {
        assert_eq!(f("Olá, {cursor}!\nAté"), ("Olá, !\nAté".into(), 5));
        assert_eq!(f("({cursor}) {cursor}"), ("() ".into(), 2));
        assert_eq!(f("{cursor}👍🏽 e\u{301}"), ("👍🏽 e\u{301}".into(), 3));
        assert_eq!(f("{cursor}"), (String::new(), 0));
    }
    #[test]
    fn teclas_do_texto() {
        use Stroke::*;
        assert_eq!(strokes(2, "é\r\n\tz", 1), [Tap(BACK), Tap(BACK), Unit(0xe9), Tap(ENTER), Tap(TAB), Unit(0x7a), Tap(LEFT)]);
        assert_eq!(strokes(0, "👍", 0), [Unit(0xd83d), Unit(0xdc4d)]);
    }
}
