//! Procurar: passa pelas chaves uma a uma, em outra thread, e entrega o que acha aos poucos.
use crate::store::{low, Key, Reg, Val};
use crate::value::*;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Where {
    Key,
    Name,
    Data,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub what: Where,
    pub key: Key,
    pub val: Option<String>,
    pub shown: String,
}
#[derive(Clone, Debug)]
pub struct Quest {
    pub text: String,
    /// Chaves, valores, dados.
    pub on: [bool; 3],
    /// `None` procura em tudo.
    pub from: Option<Key>,
}
/// Achados demais não ajudam ninguém.
pub const FULL: usize = 5000;

struct Seek {
    text: String,
    numbers: Vec<u64>,
    bytes: Option<Vec<u8>>,
}
impl Seek {
    fn new(s: &str) -> Seek {
        let numbers = [parse_number(s, false, QWORD), s.to_lowercase().starts_with("0x").then(|| parse_number(s, true, QWORD)).flatten()].into_iter().flatten().collect();
        // Um byte só acharia quase tudo.
        Seek { text: low(s), numbers, bytes: unhex(s).filter(|b| b.len() > 1) }
    }
    fn is_in(&self, s: &str) -> bool {
        low(s).contains(&self.text)
    }
    fn data(&self, kind: u32, b: &[u8]) -> bool {
        match kind {
            SZ | EXPAND | LINK => self.is_in(&text(b).0),
            MULTI => many(b).0.split('\n').any(|l| self.is_in(l)),
            _ => match number(kind, b) {
                Some(n) => self.numbers.contains(&n),
                None => self.bytes.as_ref().is_some_and(|x| b.windows(x.len()).any(|w| w == x)),
            },
        }
    }
}
/// `found` recebe cada achado; `at`, a chave em que se está. Diz se chegou ao fim.
pub fn go(reg: &dyn Reg, q: &Quest, stop: &AtomicBool, mut found: impl FnMut(Hit), mut at: impl FnMut(&Key)) -> bool {
    let s = Seek::new(&q.text);
    let mut n = 0;
    // As classes já estão dentro das outras duas raízes.
    let mut todo: Vec<(Key, bool)> = match &q.from {
        Some(k) => vec![(k.clone(), false)],
        None => [4, 3, 1, 0].map(|r| (Key::root(r), false)).into(),
    };
    let twice = if q.from.is_none() { reg.me() } else { vec![] };
    while let Some((k, linked)) = todo.pop() {
        if stop.load(Ordering::Relaxed) || n >= FULL {
            return false;
        }
        at(&k);
        let mut hit = |what, val: Option<&Val>| {
            n += 1;
            found(Hit { what, key: k.clone(), val: val.map(|v| v.name.clone()), shown: val.map(|v| show(v.kind, &v.data)).unwrap_or_default() });
        };
        if q.on[0] && !k.path.is_empty() && q.from.as_ref() != Some(&k) && s.is_in(k.name()) {
            hit(Where::Key, None);
        }
        let Ok(f) = reg.read(&k, q.on[1] || q.on[2]) else { continue };
        for v in &f.vals {
            if q.on[1] && s.is_in(&v.name) {
                hit(Where::Name, Some(v));
            } else if q.on[2] && s.data(v.kind, &v.data) {
                hit(Where::Data, Some(v));
            }
        }
        // Atalho dentro de atalho poderia dar voltas sem fim.
        if !(f.link && linked) {
            let skip = |n: &String| k.root == 3 && k.path.is_empty() && twice.iter().any(|t| t.eq_ignore_ascii_case(n));
            todo.extend(f.kids.iter().rev().filter(|n| !skip(n)).map(|n| (k.join(n), linked || f.link)));
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Fake;
    fn all(f: &Fake, text: &str, on: [bool; 3], from: Option<&str>) -> Vec<Hit> {
        let mut v = vec![];
        let q = Quest { text: text.into(), on, from: from.and_then(Key::parse) };
        assert!(go(f, &q, &AtomicBool::new(false), |h| v.push(h), |_| {}));
        v
    }
    #[test]
    fn acha_em_cada_lugar() {
        let f = Fake::sample();
        let v = all(&f, "ATALHOS", [true; 3], Some("HKCU"));
        assert_eq!((v.len(), v[0].what, v[0].key.name()), (1, Where::Key, "Atalhos"));
        let v = all(&f, "tema", [false, true, true], Some("HKCU\\Software\\Exemplo"));
        assert_eq!((v.len(), v[0].what, v[0].val.as_deref()), (1, Where::Name, Some("Tema")));
        assert_eq!(all(&f, "compras", [true; 3], None).len(), 1);
        assert_eq!(all(&f, "compras", [true, true, false], None).len(), 0);
        // Números pelo valor, em decimal ou hexa; bytes em sequência.
        assert_eq!(all(&f, "42", [false, false, true], Some("HKCU")).len(), 1);
        assert_eq!(all(&f, "0x2A", [false, false, true], Some("HKCU")).len(), 1);
        assert_eq!(all(&f, "6d 6f 6f 74", [false, false, true], Some("HKCU\\Software\\Exemplo")).len(), 1);
    }
    #[test]
    fn para_quando_se_pede() {
        let f = Fake::sample();
        let q = Quest { text: "a".into(), on: [true; 3], from: None };
        let stop = AtomicBool::new(false);
        let mut n = 0;
        let end = go(&f, &q, &stop, |_| {
            n += 1;
            stop.store(n >= 3, Ordering::Relaxed);
        }, |_| {});
        assert!(!end && (3..10).contains(&n));
    }
    #[test]
    fn voltas_nao_prendem() {
        let f = Fake::empty();
        f.fill("HKCU\\A\\B\\C", &[("x", SZ, "achado")]);
        f.point("HKCU\\A");
        f.point("HKCU\\A\\B");
        // O primeiro atalho se segue, o de dentro dele não.
        assert_eq!(all(&f, "achado", [true; 3], Some("HKCU")).len(), 0);
        let g = Fake::empty();
        g.fill("HKCU\\A\\B\\C", &[("x", SZ, "achado")]);
        g.point("HKCU\\A");
        assert_eq!(all(&g, "achado", [true; 3], Some("HKCU")).len(), 1);
    }
}
