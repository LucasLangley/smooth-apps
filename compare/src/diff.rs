//! O que muda entre duas sequências: Myers com memória linear. Acima de um limite de trabalho ele
//! aceita um caminho bom em vez do melhor, para nunca parar em arquivos grandes e muito diferentes.
use std::collections::HashMap;
use std::ops::Range;

/// Até quantas mudanças se procura o melhor caminho em cada pedaço.
const DEEP: i32 = 400;
/// Longe demais: esta diagonal não leva a lugar nenhum.
const NO: i32 = i32::MIN / 2;

/// Um trecho que muda: estas linhas de A viram estas de B. Um dos lados pode estar vazio.
#[derive(Clone, Debug, PartialEq)]
pub struct Hunk {
    pub a: Range<usize>,
    pub b: Range<usize>,
}

/// Onde cortar as duas em duas metades independentes. As pontas já são diferentes.
fn split(a: &[u32], b: &[u32], f: &mut Vec<i32>, r: &mut Vec<i32>, deep: i32) -> (usize, usize) {
    let (n, m) = (a.len() as i32, b.len() as i32);
    let (delta, zero) = (n - m, m + 1);
    let size = (n + m + 3) as usize;
    if f.len() < size {
        f.resize(size, NO);
        r.resize(size, NO);
    }
    let at = |k: i32| (k + zero) as usize;
    let reach = |v: &[i32], k: i32, d: i32| {
        if d == 0 {
            return 0;
        }
        // Para baixo gasta uma linha de B; para o lado, uma de A.
        let down = if k < d && k < n && v[at(k + 1)] >= 0 && v[at(k + 1)] - k <= m { v[at(k + 1)] } else { NO };
        let side = if k > -d && k > -m && (0..n).contains(&v[at(k - 1)]) { v[at(k - 1)] + 1 } else { NO };
        down.max(side)
    };
    let fits = |k: i32, d: i32| k.abs() <= d && (k - d) & 1 == 0;
    let mut used = 0;
    let out = 'found: {
        for d in 0..=(n + m + 1) / 2 {
            used = d;
            let ks = || (-d..=d).step_by(2).filter(|k| (-m..=n).contains(k));
            for k in ks() {
                let mut x = reach(f, k, d);
                while x >= 0 && x < n && x - k < m && a[x as usize] == b[(x - k) as usize] {
                    x += 1;
                }
                f[at(k)] = x;
                let o = delta - k;
                if delta & 1 != 0 && x >= 0 && fits(o, d - 1) && r[at(o)] >= 0 && x + r[at(o)] >= n {
                    break 'found (x, x - k);
                }
            }
            for k in ks() {
                let mut x = reach(r, k, d);
                while x >= 0 && x < n && x - k < m && a[(n - 1 - x) as usize] == b[(m - 1 - x + k) as usize] {
                    x += 1;
                }
                r[at(k)] = x;
                let o = delta - k;
                if delta & 1 == 0 && x >= 0 && fits(o, d) && f[at(o)] >= 0 && x + f[at(o)] >= n {
                    break 'found (n - x, m - x + k);
                }
            }
            if d >= deep {
                let best = |v: &[i32]| ks().filter(|k| v[at(*k)] >= 0).map(|k| (v[at(k)], v[at(k)] - k)).max_by_key(|p| p.0 + p.1).unwrap_or((0, 0));
                let (p, q) = (best(f), best(r));
                break 'found if p.0 + p.1 >= q.0 + q.1 { p } else { (n - q.0, m - q.1) };
            }
        }
        (n, 0)
    };
    // Só o que se usou é limpo: limpar tudo a cada corte custaria mais que procurar.
    for k in (-used - 1).max(-m - 1)..=(used + 1).min(n + 1) {
        (f[at(k)], r[at(k)]) = (NO, NO);
    }
    (out.0 as usize, out.1 as usize)
}
/// Marca o que não tem par.
fn mark(a: &[u32], b: &[u32], deep: i32, ca: &mut [bool], cb: &mut [bool]) {
    let (mut f, mut r) = (vec![], vec![]);
    let mut todo = vec![(0..a.len(), 0..b.len())];
    while let Some((mut p, mut q)) = todo.pop() {
        while !p.is_empty() && !q.is_empty() && a[p.start] == b[q.start] {
            (p.start, q.start) = (p.start + 1, q.start + 1);
        }
        while !p.is_empty() && !q.is_empty() && a[p.end - 1] == b[q.end - 1] {
            (p.end, q.end) = (p.end - 1, q.end - 1);
        }
        if p.is_empty() || q.is_empty() {
            ca[p].fill(true);
            cb[q].fill(true);
            continue;
        }
        let (x, y) = split(&a[p.clone()], &b[q.clone()], &mut f, &mut r, deep);
        todo.push((p.start + x..p.end, q.start + y..q.end));
        todo.push((p.start..p.start + x, q.start..q.start + y));
    }
}
/// Cada valor vira um número, o mesmo nos dois lados.
pub fn ids<T: std::hash::Hash + Eq>(a: impl Iterator<Item = T>, b: impl Iterator<Item = T>) -> (Vec<u32>, Vec<u32>) {
    let mut all = HashMap::new();
    let mut id = |t: T| {
        let n = all.len() as u32;
        *all.entry(t).or_insert(n)
    };
    let a = a.map(&mut id).collect();
    (a, b.map(id).collect())
}
fn find(a: &[u32], b: &[u32], deep: i32) -> Vec<Hunk> {
    // O que só existe de um lado nunca tem par: sai antes, e o resto fica muito menor.
    let top = a.iter().chain(b).max().map_or(0, |m| *m as usize + 1);
    let mut seen = vec![0u8; top];
    a.iter().for_each(|i| seen[*i as usize] |= 1);
    b.iter().for_each(|i| seen[*i as usize] |= 2);
    let keep = |v: &[u32]| -> (Vec<u32>, Vec<usize>) { v.iter().enumerate().filter(|(_, i)| seen[**i as usize] == 3).map(|(n, i)| (*i, n)).unzip() };
    let ((sa, ia), (sb, ib)) = (keep(a), keep(b));
    let (mut ca, mut cb) = (vec![false; sa.len()], vec![false; sb.len()]);
    mark(&sa, &sb, deep, &mut ca, &mut cb);
    let whole = |n: usize, at: &[usize], c: &[bool]| {
        let mut v = vec![true; n];
        at.iter().zip(c).for_each(|(i, c)| v[*i] = *c);
        v
    };
    let (ca, cb) = (whole(a.len(), &ia, &ca), whole(b.len(), &ib, &cb));
    let (mut i, mut j, mut v) = (0, 0, vec![]);
    while i < a.len() || j < b.len() {
        let (x, y) = (i, j);
        while i < a.len() && ca[i] {
            i += 1;
        }
        while j < b.len() && cb[j] {
            j += 1;
        }
        if (x, y) != (i, j) {
            v.push(Hunk { a: x..i, b: y..j });
        }
        while i < a.len() && j < b.len() && !ca[i] && !cb[j] {
            (i, j) = (i + 1, j + 1);
        }
    }
    v
}
pub fn hunks(a: &[u32], b: &[u32]) -> Vec<Hunk> {
    find(a, b, DEEP)
}
/// Um trecho só de um lado pode começar em mais de um lugar sem mudar nada: `rank` diz quanto uma
/// linha combina com o começo de um trecho, e vence o lugar mais natural.
pub fn slide(v: &mut [Hunk], a: &[u32], b: &[u32], rank_a: &dyn Fn(usize) -> i32, rank_b: &dyn Fn(usize) -> i32) {
    for n in 0..v.len() {
        let h = v[n].clone();
        if h.a.is_empty() == h.b.is_empty() {
            continue;
        }
        let left = h.b.is_empty();
        let (s, r, rank) = if left { (a, h.a, rank_a) } else { (b, h.b, rank_b) };
        // Pelo menos uma linha igual fica entre um trecho e o vizinho.
        let side = |h: &Hunk| if left { h.a.clone() } else { h.b.clone() };
        let low = if n == 0 { 0 } else { side(&v[n - 1]).end + 1 };
        let high = v.get(n + 1).map_or(s.len(), |h| side(h).start.saturating_sub(1));
        let (mut up, mut down) = (0, 0);
        while up < 500 && r.start - up > low && s[r.start - up - 1] == s[r.end - up - 1] {
            up += 1;
        }
        while down < 500 && r.end + down < high && s[r.start + down] == s[r.end + down] {
            down += 1;
        }
        let best = (-(up as isize)..=down as isize).max_by_key(|o| (rank((r.start as isize + o) as usize), *o == 0, *o)).unwrap_or(0);
        let go = |r: &Range<usize>| (r.start as isize + best) as usize..(r.end as isize + best) as usize;
        v[n] = Hunk { a: go(&v[n].a), b: go(&v[n].b) };
    }
}

/// As palavras de uma linha: letras e números juntos, espaços juntos, e cada sinal sozinho.
pub fn words(s: &str) -> Vec<&str> {
    let kind = |c: char| if c.is_alphanumeric() || c == '_' { 1 } else if c.is_whitespace() { 2 } else { 0 };
    let (mut v, mut from, mut last) = (vec![], 0, None);
    for (i, c) in s.char_indices() {
        let k = kind(c);
        if last.is_some_and(|l| l != k || k == 0) {
            v.push(&s[from..i]);
            from = i;
        }
        last = Some(k);
    }
    if from < s.len() {
        v.push(&s[from..]);
    }
    v
}
/// O que muda dentro de uma linha, em bytes de cada lado. `same` é como cada palavra se compara; as
/// que viram nada não contam.
pub fn inside(a: &str, b: &str, same: &dyn Fn(&str) -> String) -> (Vec<Range<usize>>, Vec<Range<usize>>) {
    type Word<'a> = (Range<usize>, String);
    let cut = |s: &str| -> Vec<Word> {
        let mut at = 0;
        words(s)
            .into_iter()
            .map(|w| {
                at += w.len();
                (at - w.len()..at, same(w))
            })
            .filter(|w| !w.1.is_empty())
            .collect()
    };
    let (wa, wb) = (cut(a), cut(b));
    if wa.len() + wb.len() > 20_000 {
        // Comprida demais para olhar palavra por palavra: do primeiro ponto que muda ao último.
        let head = wa.iter().zip(&wb).take_while(|(x, y)| x.1 == y.1).count();
        let tail = wa[head..].iter().rev().zip(wb[head..].iter().rev()).take_while(|(x, y)| x.1 == y.1).count();
        let mid = |w: &[Word]| if head + tail < w.len() { vec![w[head].0.start..w[w.len() - tail - 1].0.end] } else { vec![] };
        return (mid(&wa), mid(&wb));
    }
    let (ia, ib) = ids(wa.iter().map(|w| &w.1), wb.iter().map(|w| &w.1));
    let v = hunks(&ia, &ib);
    let spans = |w: &[Word], side: &dyn Fn(&Hunk) -> Range<usize>| {
        let mut o: Vec<Range<usize>> = vec![];
        for h in &v {
            let r = side(h);
            if !r.is_empty() {
                o.push(w[r.start].0.start..w[r.end - 1].0.end);
            }
        }
        o
    };
    (spans(&wa, &|h| h.a.clone()), spans(&wb, &|h| h.b.clone()))
}
/// Quanto duas linhas se parecem, de 0 a 100, pelas palavras que têm em comum.
fn alike(a: &[u64], b: &[u64]) -> u32 {
    let (mut i, mut j, mut n) = (0, 0, 0);
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            _ => (i, j, n) = (i + 1, j + 1, n + 1),
        }
    }
    (n * 200 / (a.len() + b.len()).max(1)) as u32
}
/// Que linha de um trecho fica ao lado de qual: as parecidas juntas, na ordem. `left` é quanto
/// trabalho ainda se pode gastar nisso.
pub fn pair(a: &[&str], b: &[&str], left: &mut usize) -> Vec<(Option<usize>, Option<usize>)> {
    let (n, m) = (a.len(), b.len());
    if n == 0 || m == 0 || n * m > *left || n * m > 40_000 {
        return (0..n.max(m)).map(|i| ((i < n).then_some(i), (i < m).then_some(i))).collect();
    }
    *left -= n * m;
    let bag = |s: &&str| {
        use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
        let mut v: Vec<u64> = words(s).into_iter().filter(|w| !w.trim().is_empty()).take(200).map(|w| BuildHasherDefault::<DefaultHasher>::default().hash_one(w)).collect();
        v.sort_unstable();
        v
    };
    let (ba, bb): (Vec<_>, Vec<_>) = (a.iter().map(bag).collect(), b.iter().map(bag).collect());
    let w = m + 1;
    let mut t = vec![0u32; (n + 1) * w];
    let score = |i: usize, j: usize| Some(alike(&ba[i], &bb[j])).filter(|s| *s >= 45);
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            let skip = t[(i + 1) * w + j].max(t[i * w + j + 1]);
            t[i * w + j] = score(i, j).map_or(skip, |s| skip.max(s + t[(i + 1) * w + j + 1]));
        }
    }
    let (mut i, mut j, mut v) = (0, 0, vec![]);
    let (mut la, mut lb): (Vec<usize>, Vec<usize>) = (vec![], vec![]);
    // As que sobram entre dois pares ficam uma ao lado da outra, sem buracos à toa.
    let flush = |la: &mut Vec<usize>, lb: &mut Vec<usize>, v: &mut Vec<_>| {
        for k in 0..la.len().max(lb.len()) {
            v.push((la.get(k).copied(), lb.get(k).copied()));
        }
        la.clear();
        lb.clear();
    };
    while i < n && j < m {
        let now = t[i * w + j];
        if now == t[(i + 1) * w + j] {
            la.push(i);
            i += 1;
        } else if now == t[i * w + j + 1] {
            lb.push(j);
            j += 1;
        } else {
            flush(&mut la, &mut lb, &mut v);
            v.push((Some(i), Some(j)));
            (i, j) = (i + 1, j + 1);
        }
    }
    la.extend(i..n);
    lb.extend(j..m);
    flush(&mut la, &mut lb, &mut v);
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Sorteio de mentira, sempre igual.
    struct Dice(u64);
    impl Dice {
        fn roll(&mut self, n: u64) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0 % n
        }
    }
    /// Aplicar o diff em A tem de dar B, e o que não está nele tem de ser igual.
    fn check(a: &[u32], b: &[u32], v: &[Hunk]) -> usize {
        let (mut out, mut i, mut j, mut n) = (vec![], 0, 0, 0);
        for h in v {
            assert!(h.a.start >= i && h.b.start >= j && (!h.a.is_empty() || !h.b.is_empty()));
            assert_eq!(h.a.start - i, h.b.start - j);
            assert_eq!(&a[i..h.a.start], &b[j..h.b.start]);
            out.extend_from_slice(&a[i..h.a.start]);
            out.extend_from_slice(&b[h.b.clone()]);
            (i, j, n) = (h.a.end, h.b.end, n + h.a.len() + h.b.len());
        }
        out.extend_from_slice(&a[i..]);
        assert_eq!(out, b);
        n
    }
    /// O menor número de mudanças, pela tabela inteira.
    fn least(a: &[u32], b: &[u32]) -> usize {
        let mut t = vec![vec![0usize; b.len() + 1]; a.len() + 1];
        for i in 0..a.len() {
            for j in 0..b.len() {
                t[i + 1][j + 1] = if a[i] == b[j] { t[i][j] + 1 } else { t[i][j + 1].max(t[i + 1][j]) };
            }
        }
        a.len() + b.len() - 2 * t[a.len()][b.len()]
    }
    #[test]
    fn reconstroi_e_e_o_menor() {
        let mut d = Dice(0x9E3779B97F4A7C15);
        for t in 0..6000 {
            let (n, m, k) = (d.roll(26), d.roll(26), 1 + d.roll(9));
            let a: Vec<u32> = (0..n).map(|_| d.roll(k) as u32).collect();
            let b: Vec<u32> = if t % 2 == 0 {
                (0..m).map(|_| d.roll(k) as u32).collect()
            } else {
                a.iter().filter_map(|x| if d.roll(5) == 0 { None } else if d.roll(5) == 0 { Some(d.roll(12) as u32) } else { Some(*x) }).collect()
            };
            let mut v = hunks(&a, &b);
            assert_eq!(check(&a, &b, &v), least(&a, &b), "{a:?} {b:?}");
            // Com o limite curto ainda está certo, mesmo que não seja o menor.
            check(&a, &b, &find(&a, &b, 1 + (t % 4) as i32));
            let n = v.len();
            slide(&mut v, &a, &b, &|i| *a.get(i).unwrap_or(&0) as i32, &|i| *b.get(i).unwrap_or(&0) as i32);
            assert_eq!(check(&a, &b, &v), least(&a, &b));
            assert_eq!(n, v.len());
        }
    }
    #[test]
    fn extremos() {
        assert!(hunks(&[], &[]).is_empty() && hunks(&[1, 2], &[1, 2]).is_empty());
        assert_eq!(hunks(&[], &[1]), [Hunk { a: 0..0, b: 0..1 }]);
        assert_eq!(hunks(&[1], &[]), [Hunk { a: 0..1, b: 0..0 }]);
        assert_eq!(hunks(&[1, 2, 3], &[1, 9, 3]), [Hunk { a: 1..2, b: 1..2 }]);
    }
    #[test]
    fn cem_mil_linhas_muito_diferentes() {
        let mut d = Dice(77);
        let t = std::time::Instant::now();
        // Poucas linhas repetidas mil vezes em outra ordem: o pior caso, sem nada que se possa tirar antes.
        let mut roll = |k: u64| -> Vec<u32> { (0..100_000).map(|_| d.roll(k) as u32).collect() };
        for k in [3, 300, 60_000] {
            let (a, b) = (roll(k), roll(k));
            check(&a, &b, &hunks(&a, &b));
        }
        let (a, b): (Vec<u32>, Vec<u32>) = ((0..100_000).collect(), (0..100_000).rev().collect());
        check(&a, &b, &hunks(&a, &b));
        println!("{:?}", t.elapsed());
        assert!(t.elapsed().as_secs() < 60);
    }
    #[test]
    fn palavras() {
        assert_eq!(words("a_1 = b+ç;"), ["a_1", " ", "=", " ", "b", "+", "ç", ";"]);
        assert!(words("").is_empty());
        let see = |a: &str, b: &str| {
            let (x, y) = inside(a, b, &|w| w.to_string());
            (x.into_iter().map(|r| a[r].to_string()).collect::<Vec<_>>(), y.into_iter().map(|r| b[r].to_string()).collect::<Vec<_>>())
        };
        assert_eq!(see("o preço é 10", "o preço era 12 reais"), (vec!["é".into(), "10".into()], vec!["era".into(), "12 reais".into()]));
        assert_eq!(see("igual", "igual"), (vec![], vec![]));
        // Uma linha enorme com uma palavra a mais no meio.
        let (a, b) = ("ab ".repeat(9000), format!("{}novo {}", "ab ".repeat(4000), "ab ".repeat(5000)));
        assert_eq!(inside(&a, &b, &|w| w.to_string()), (vec![], vec![12_000..12_005]));
        let (x, y) = inside("A  b", "a b", &|w| w.trim().to_lowercase());
        assert!(x.is_empty() && y.is_empty());
    }
    #[test]
    fn linhas_parecidas_ficam_lado_a_lado() {
        let mut left = 1000;
        let v = pair(&["let a = 1;", "let total = soma(b);"], &["// novo", "nada disso aqui", "let total = soma(c);"], &mut left);
        assert_eq!(v, [(Some(0), Some(0)), (None, Some(1)), (Some(1), Some(2))]);
        assert_eq!(left, 994);
        assert_eq!(pair(&["x"], &["y", "z"], &mut 0), [(Some(0), Some(0)), (None, Some(1))]);
        assert_eq!(pair(&[], &["y"], &mut 9), [(None, Some(0))]);
    }
    #[test]
    fn trecho_no_lugar_natural() {
        // fn a {} / fn b {} / fn c {}: o que entrou é a função do meio inteira, e não "} fn b {".
        let (a, b) = ([1, 2, 9, 3, 2, 9], [1, 2, 9, 4, 2, 9, 3, 2, 9]);
        let mut v = hunks(&a, &b);
        let rank = |s: &'static [i32]| move |i: usize| *s.get(i).unwrap_or(&0);
        slide(&mut v, &a, &b, &rank(&[5, 0, 0, 5, 0, 0]), &rank(&[5, 0, 0, 5, 0, 0, 5, 0, 0]));
        assert_eq!(v, [Hunk { a: 3..3, b: 3..6 }]);
    }
}
