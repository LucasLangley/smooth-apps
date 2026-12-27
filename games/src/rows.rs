//! FreeCell e Spider: as regras, sem desenho. Cada carta tem um número só dela; `face` diz qual é.
use crate::cards::{rank, red, suit, Card, Dice};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Spot {
    Col(usize),
    Cell(usize),
    Base(usize),
    /// O monte do Spider, e as sequências já completas.
    Stock,
    Done(usize),
}
#[derive(Clone, PartialEq, Debug)]
pub struct Game {
    pub spider: bool,
    /// Quantos naipes o Spider usa: 1, 2 ou 4.
    pub suits: u8,
    pub cols: Vec<Vec<(Card, bool)>>,
    pub cells: [Option<Card>; 4],
    pub base: [Vec<Card>; 4],
    pub stock: Vec<Card>,
    pub done: Vec<Vec<Card>>,
    pub moves: u32,
}
impl Game {
    pub fn new(dice: &mut Dice, spider: bool, suits: u8) -> Game {
        let n = if spider { 104 } else { 52 };
        let mut v: Vec<Card> = (0..n).collect();
        for i in (1..v.len()).rev() {
            v.swap(i, dice.below(i + 1));
        }
        let cols = if spider { 10 } else { 8 };
        let mut g = Game { spider, suits, cols: vec![vec![]; cols], cells: [None; 4], base: Default::default(), stock: vec![], done: vec![], moves: 0 };
        for i in 0..if spider { 54 } else { 52 } {
            g.cols[i % cols].push((v.pop().unwrap(), !spider || i >= 44));
        }
        g.stock = v;
        g
    }
    /// Que carta é: de 0 a 51, com os naipes que o jogo usa.
    pub fn face(&self, c: Card) -> Card {
        let c = c % 52;
        if !self.spider {
            return c;
        }
        let s = match self.suits {
            1 => 0,
            2 => suit(c) % 2,
            _ => suit(c),
        };
        (s * 13) as u8 + rank(c)
    }
    fn follows(&self, up: Card, down: Card) -> bool {
        let (a, b) = (self.face(up), self.face(down));
        rank(a) == rank(b) + 1 && if self.spider { suit(a) == suit(b) } else { red(a) != red(b) }
    }
    /// Quantas cartas dá para levar de uma vez no FreeCell, passando pelos lugares livres.
    pub fn power(&self, to_empty: bool) -> usize {
        let free = self.cells.iter().filter(|c| c.is_none()).count();
        let empty = self.cols.iter().filter(|c| c.is_empty()).count().saturating_sub(to_empty as usize);
        (free + 1) << empty
    }
    pub fn grab(&self, from: Spot, i: usize) -> Option<Vec<Card>> {
        match from {
            Spot::Col(t) => {
                let v = self.cols[t].get(i..).filter(|v| !v.is_empty() && v[0].1)?;
                v.windows(2).all(|w| self.follows(w[0].0, w[1].0)).then(|| v.iter().map(|c| c.0).collect())
            }
            Spot::Cell(c) => self.cells[c].map(|c| vec![c]),
            Spot::Base(b) => self.base[b].last().map(|c| vec![*c]),
            _ => None,
        }
    }
    pub fn fits(&self, v: &[Card], to: Spot) -> bool {
        let Some(&c) = v.first() else { return false };
        match to {
            Spot::Col(t) => match self.cols[t].last() {
                Some(&(top, _)) if self.spider => rank(self.face(top)) == rank(self.face(c)) + 1,
                Some(&(top, _)) => self.follows(top, c) && v.len() <= self.power(false),
                None => self.spider || v.len() <= self.power(true),
            },
            Spot::Cell(n) => !self.spider && v.len() == 1 && self.cells[n].is_none(),
            Spot::Base(b) if !self.spider && v.len() == 1 => match self.base[b].last() {
                Some(&t) => suit(t) == suit(c) && rank(t) + 1 == rank(c),
                None => rank(c) == 0,
            },
            _ => false,
        }
    }
    pub fn shift(&mut self, from: Spot, i: usize, to: Spot) -> bool {
        let Some(v) = self.grab(from, i).filter(|v| from != to && self.fits(v, to)) else { return false };
        match from {
            Spot::Col(t) => {
                self.cols[t].truncate(i);
                if let Some(c) = self.cols[t].last_mut() {
                    c.1 = true;
                }
            }
            Spot::Cell(c) => self.cells[c] = None,
            Spot::Base(b) => {
                self.base[b].pop();
            }
            _ => return false,
        }
        match to {
            Spot::Col(t) => {
                self.cols[t].extend(v.into_iter().map(|c| (c, true)));
                self.gather(t);
            }
            Spot::Cell(c) => self.cells[c] = Some(v[0]),
            Spot::Base(b) => self.base[b].extend(v),
            _ => {}
        }
        self.moves += 1;
        true
    }
    /// Do rei ao ás, tudo do mesmo naipe: a sequência sai da mesa.
    fn gather(&mut self, t: usize) {
        let n = self.cols[t].len();
        if !self.spider || n < 13 {
            return;
        }
        let v = &self.cols[t][n - 13..];
        if rank(self.face(v[0].0)) == 12 && v[0].1 && v.windows(2).all(|w| w[1].1 && self.follows(w[0].0, w[1].0)) {
            let run = self.cols[t].split_off(n - 13);
            self.done.push(run.into_iter().map(|c| c.0).collect());
            if let Some(c) = self.cols[t].last_mut() {
                c.1 = true;
            }
        }
    }
    /// Uma carta do monte para cada coluna; o Spider não deixa com coluna vazia.
    pub fn deal(&mut self) -> bool {
        if !self.spider || self.stock.len() < self.cols.len() || self.cols.iter().any(Vec::is_empty) {
            return false;
        }
        for t in 0..self.cols.len() {
            let c = self.stock.pop().unwrap();
            self.cols[t].push((c, true));
        }
        (0..self.cols.len()).for_each(|t| self.gather(t));
        self.moves += 1;
        true
    }
    /// Para onde vai com um clique.
    pub fn best(&self, from: Spot, i: usize) -> Option<Spot> {
        let v = self.grab(from, i)?;
        let whole = matches!(from, Spot::Col(_)) && i == 0;
        let cols = || (0..self.cols.len()).map(Spot::Col).filter(|p| *p != from && self.fits(&v, *p));
        let full = |p: &Spot| matches!(p, Spot::Col(t) if !self.cols[*t].is_empty());
        if self.spider {
            // Primeiro onde continua o mesmo naipe.
            let same = |p: &Spot| matches!(p, Spot::Col(t) if self.cols[*t].last().is_some_and(|c| self.follows(c.0, v[0])));
            return cols().find(same).or_else(|| cols().find(full)).or_else(|| cols().find(|_| !whole));
        }
        let base = (0..4).map(Spot::Base).filter(|_| !matches!(from, Spot::Base(_))).find(|p| self.fits(&v, *p));
        base.or_else(|| cols().find(full)).or_else(|| cols().find(|_| !whole && !matches!(from, Spot::Base(_)))).or_else(|| (0..4).map(Spot::Cell).find(|p| matches!(from, Spot::Col(_)) && self.fits(&v, *p)))
    }
    /// Onde começa o trecho que sai inteiro do fim desta coluna.
    fn run(&self, t: usize) -> Option<usize> {
        (0..self.cols[t].len()).find(|i| self.grab(Spot::Col(t), *i).is_some())
    }
    /// Uma jogada que adianta alguma coisa. Com `Stock`, a dica é distribuir.
    pub fn hint(&self) -> Option<(Spot, usize, Spot)> {
        let n = self.cols.len();
        if self.spider {
            let mut best: Option<(i32, (Spot, usize, Spot))> = None;
            for t in 0..n {
                let Some(i) = self.run(t) else { continue };
                for to in 0..n {
                    let v = self.grab(Spot::Col(t), i).unwrap();
                    if to == t || !self.fits(&v, Spot::Col(to)) || self.cols[to].is_empty() && i == 0 {
                        continue;
                    }
                    let joins = self.cols[to].last().is_some_and(|c| self.follows(c.0, v[0]));
                    let bares = i == 0 || !self.cols[t][i - 1].1;
                    // Só trocar de carta igual não leva a nada.
                    let same = i > 0 && self.cols[t][i - 1].1 && self.cols[to].last().is_some_and(|c| rank(self.face(c.0)) == rank(self.face(self.cols[t][i - 1].0)));
                    let score = joins as i32 * 40 + bares as i32 * 25 + v.len() as i32 - self.cols[to].is_empty() as i32 * 20 - (same && !joins) as i32 * 60;
                    if score > 0 && best.as_ref().is_none_or(|b| score > b.0) {
                        best = Some((score, (Spot::Col(t), i, Spot::Col(to))));
                    }
                }
            }
            return best.map(|b| b.1).or_else(|| (!self.stock.is_empty() && self.cols.iter().all(|c| !c.is_empty())).then_some((Spot::Stock, 0, Spot::Stock)));
        }
        let tops = (0..n).filter_map(|t| Some((Spot::Col(t), self.cols[t].len().checked_sub(1)?))).chain((0..4).filter(|c| self.cells[*c].is_some()).map(|c| (Spot::Cell(c), 0)));
        let tops: Vec<_> = tops.collect();
        for (p, i) in &tops {
            if let Some(b @ Spot::Base(_)) = self.best(*p, *i) {
                return Some((*p, *i, b));
            }
        }
        let full = |v: &[Card], from: Spot| (0..n).map(Spot::Col).find(|p| *p != from && !matches!(p, Spot::Col(t) if self.cols[*t].is_empty()) && self.fits(v, *p));
        for c in 0..4 {
            if let Some((v, to)) = self.grab(Spot::Cell(c), 0).and_then(|v| full(&v, Spot::Cell(c)).map(|t| (v, t))) {
                debug_assert!(!v.is_empty());
                return Some((Spot::Cell(c), 0, to));
            }
        }
        for t in 0..n {
            if let Some(i) = self.run(t) {
                // Levar o trecho inteiro para cima de outra carta; partir um trecho não adianta.
                if let Some(to) = full(&self.grab(Spot::Col(t), i).unwrap(), Spot::Col(t)) {
                    return Some((Spot::Col(t), i, to));
                }
            }
        }
        // Abrir caminho até a carta baixa mais perto de sair.
        let next = |c: Card| self.base.iter().find(|b| b.first().is_some_and(|x| suit(*x) == suit(c))).map_or(0, |b| b.len()) as u8 == rank(c);
        let t = (0..n).filter(|t| self.cols[*t].iter().any(|c| next(c.0))).min_by_key(|t| self.cols[*t].iter().rev().position(|c| next(c.0)));
        let t = t.or_else(|| (0..n).find(|t| !self.cols[*t].is_empty()))?;
        let i = self.cols[t].len() - 1;
        self.best(Spot::Col(t), i).map(|to| (Spot::Col(t), i, to))
    }
    pub fn won(&self) -> bool {
        if self.spider { self.done.len() == 8 } else { self.base.iter().all(|b| b.len() == 13) }
    }
    /// No FreeCell, cada coluna já desce em ordem: o resto é só subir as cartas.
    pub fn open(&self) -> bool {
        !self.spider && !self.won() && self.cols.iter().all(|v| v.windows(2).all(|w| rank(w[0].0) >= rank(w[1].0)))
    }
    pub fn finish(&mut self) -> bool {
        if self.spider {
            return false;
        }
        let all = (0..self.cols.len()).filter_map(|t| Some((Spot::Col(t), self.cols[t].len().checked_sub(1)?))).chain((0..4).map(|c| (Spot::Cell(c), 0)));
        let one = all.filter_map(|(p, i)| (0..4).map(Spot::Base).find(|b| self.grab(p, i).is_some_and(|v| self.fits(&v, *b))).map(|b| (p, i, b))).next();
        one.is_some_and(|(p, i, b)| self.shift(p, i, b))
    }
    pub fn write(&self) -> String {
        let one = |v: &[Card]| v.iter().map(|c| format!("{c:02x}")).collect::<String>();
        let mut v = vec![format!("{}{}", if self.spider { 's' } else { 'f' }, self.suits), self.moves.to_string(), one(&self.stock)];
        v.push(self.cells.iter().map(|c| format!("{:02x}", c.unwrap_or(0xff))).collect());
        v.extend(self.base.iter().map(|b| one(b)));
        v.extend(self.cols.iter().map(|t| one(&t.iter().map(|c| c.0 | (c.1 as u8) << 7).collect::<Vec<_>>())));
        v.push(self.done.iter().map(|d| one(d)).collect::<Vec<_>>().join(","));
        v.join("/")
    }
    /// Só aceita o baralho inteiro, cada carta uma vez.
    pub fn read(s: &str) -> Option<Game> {
        let p: Vec<&str> = s.split('/').collect();
        let spider = p[0].starts_with('s');
        let cols = if spider { 10 } else { 8 };
        if p.len() != 9 + cols || !p[0].starts_with(['s', 'f']) {
            return None;
        }
        let one = |s: &str| -> Option<Vec<u8>> { if s.is_ascii() && s.len() % 2 == 0 { (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect() } else { None } };
        let cells: [u8; 4] = one(p[3])?.try_into().ok()?;
        let mut g = Game {
            spider,
            suits: p[0][1..].parse().ok().filter(|n| [1, 2, 4].contains(n))?,
            moves: p[1].parse().ok()?,
            stock: one(p[2])?,
            cells: cells.map(|c| (c != 0xff).then_some(c)),
            base: Default::default(),
            cols: p[8..8 + cols].iter().map(|s| Some(one(s)?.into_iter().map(|c| (c & 0x7f, c & 0x80 != 0)).collect())).collect::<Option<_>>()?,
            done: p[8 + cols].split(',').filter(|s| !s.is_empty()).map(one).collect::<Option<_>>()?,
        };
        for i in 0..4 {
            g.base[i] = one(p[4 + i])?;
        }
        g.whole().then_some(g)
    }
    fn whole(&self) -> bool {
        let mut all: Vec<Card> = self.stock.iter().chain(self.base.iter().flatten()).chain(self.done.iter().flatten()).copied().chain(self.cells.iter().flatten().copied()).chain(self.cols.iter().flatten().map(|c| c.0)).collect();
        all.sort_unstable();
        all.iter().copied().eq(0..if self.spider { 104 } else { 52 })
            && self.stock.len() % 10 == 0
            && self.base.iter().all(|b| b.iter().enumerate().all(|(i, c)| rank(*c) as usize == i && suit(*c) == suit(b[0])))
            && self.done.iter().all(|d| d.len() == 13)
            && self.cols.iter().all(|t| t.last().is_none_or(|c| c.1))
            && (self.spider || self.cols.iter().flatten().all(|c| c.1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn empty(spider: bool) -> Game {
        Game { spider, suits: 4, cols: vec![vec![]; if spider { 10 } else { 8 }], cells: [None; 4], base: Default::default(), stock: vec![], done: vec![], moves: 0 }
    }
    #[test]
    fn distribui_e_guarda() {
        for (s, n) in [(false, 4), (true, 1), (true, 2), (true, 4)] {
            let g = Game::new(&mut Dice(5), s, n);
            assert!(g.whole());
            assert_eq!(Game::read(&g.write()), Some(g.clone()));
            assert!(Game::read(&g.write()[1..]).is_none());
            if s {
                assert_eq!((g.stock.len(), g.cols.iter().flatten().filter(|c| c.1).count()), (50, 10));
                let faces: std::collections::HashSet<_> = (0..104).map(|c| suit(g.face(c))).collect();
                assert_eq!(faces.len(), n as usize);
            }
        }
        for s in ["", "f4", "s9////////", "f4/1/zz/ffffffff////////////", "f4/é/"] {
            assert!(Game::read(s).is_none(), "{s}");
        }
    }
    #[test]
    fn regras_do_freecell() {
        let mut g = empty(false);
        // Oito, sete e seis alternando a cor.
        g.cols[0] = vec![(7, true), (13 + 6, true), (5, true)];
        g.cols[1] = vec![(13 + 8, true)];
        for (i, c) in [30, 31, 32, 33, 34, 35].into_iter().enumerate() {
            g.cols[2 + i] = vec![(c, true)];
        }
        assert_eq!(g.power(false), 5);
        assert!(g.grab(Spot::Col(0), 0).is_some_and(|v| v.len() == 3));
        g.cells = [Some(40), Some(41), Some(42), None];
        assert_eq!(g.power(false), 2);
        assert!(!g.fits(&[7, 19, 5], Spot::Col(1)) && g.fits(&[7], Spot::Col(1)));
        g.cells = [None; 4];
        assert!(g.shift(Spot::Col(0), 0, Spot::Col(1)) && g.cols[1].len() == 4 && g.cols[0].is_empty());
        // Para uma coluna vazia, ela mesma não conta como lugar de passagem.
        assert_eq!((g.power(false), g.power(true)), (10, 5));
        assert!(g.fits(&[0], Spot::Base(2)) && !g.fits(&[1], Spot::Base(2)));
        assert!(g.shift(Spot::Col(1), 3, Spot::Cell(1)) && !g.fits(&[9], Spot::Cell(1)));
    }
    #[test]
    fn regras_do_spider() {
        let mut g = empty(true);
        g.cols[0] = vec![(20, false)];
        g.cols[0].extend((1..13).rev().map(|c| (c, true)));
        g.cols[1] = vec![(0, true)];
        assert!(g.grab(Spot::Col(0), 0).is_none());
        assert!(g.shift(Spot::Col(1), 0, Spot::Col(0)));
        // A sequência inteira sai, e a de baixo se vira.
        assert_eq!((g.done.len(), g.cols[0].clone()), (1, vec![(20, true)]));
        // Aceita outro naipe, mas não sai junto.
        g.cols[2] = vec![(5, true)];
        g.cols[3] = vec![(13 + 4, true)];
        assert!(g.shift(Spot::Col(3), 0, Spot::Col(2)));
        assert!(g.grab(Spot::Col(2), 0).is_none() && g.grab(Spot::Col(2), 1).is_some());
        g.stock = (60..70).collect();
        assert!(!g.deal(), "há colunas vazias");
        for t in 0..10 {
            g.cols[t].push((70 + t as u8, true));
        }
        assert!(g.deal() && g.stock.is_empty());
    }
    /// Joga sozinho muitas partidas: nada some, nada trava, e algumas chegam ao fim.
    #[test]
    fn partidas_inteiras() {
        let mut won = [0, 0];
        for seed in 0..120u64 {
            for (k, spider) in [false, true].into_iter().enumerate() {
                let (mut g, mut dice) = (Game::new(&mut Dice(seed), spider, 1), Dice(seed ^ 77));
                for _ in 0..900 {
                    while g.open() && g.finish() {}
                    if g.won() {
                        break;
                    }
                    // Às vezes uma jogada qualquer, para sair das voltas.
                    let any: Option<(Spot, usize, Spot)> = (dice.below(6) == 0)
                        .then(|| {
                            let t = dice.below(g.cols.len());
                            let i = g.cols[t].len().checked_sub(1)?;
                            Some((Spot::Col(t), i, g.best(Spot::Col(t), i)?))
                        })
                        .flatten();
                    let Some((p, i, to)) = any.or_else(|| g.hint()) else { break };
                    let ok = if p == Spot::Stock { g.deal() } else { g.shift(p, i, to) };
                    assert!(ok, "{p:?} {i} {to:?} {}", g.write());
                    assert!(g.whole());
                }
                won[k] += g.won() as u32;
            }
        }
        eprintln!("freecell {} spider {}", won[0], won[1]);
        assert!(won[0] > 0 && won[1] > 0, "{won:?}");
    }
    #[test]
    fn termina_sozinho() {
        let mut g = empty(false);
        for s in 0..4u8 {
            g.cols[s as usize] = (0..13).rev().map(|r| (s * 13 + r, true)).collect();
        }
        assert!(g.open() && g.whole());
        while g.finish() {}
        assert!(g.won());
    }
}
