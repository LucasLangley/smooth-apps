//! Paciência: as regras, sem desenho. Cartas de 0 a 51: naipe `c / 13`, valor `c % 13`.
pub type Card = u8;
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Pile {
    Stock,
    Waste,
    Base(usize),
    Table(usize),
}
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Deal {
    /// O fim é o topo.
    pub stock: Vec<Card>,
    pub waste: Vec<Card>,
    pub base: [Vec<Card>; 4],
    /// Cada carta e se está virada para cima.
    pub table: [Vec<(Card, bool)>; 7],
    pub moves: u32,
    pub three: bool,
}
pub fn suit(c: Card) -> usize {
    c as usize / 13
}
pub fn rank(c: Card) -> u8 {
    c % 13
}
/// Copas e ouros.
pub fn red(c: Card) -> bool {
    matches!(suit(c), 1 | 2)
}
/// Sorteio simples; a semente vem do Windows.
pub struct Dice(pub u64);
impl Dice {
    pub fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) % n as u64) as usize
    }
}
impl Deal {
    pub fn new(dice: &mut Dice, three: bool) -> Deal {
        let mut v: Vec<Card> = (0..52).collect();
        for i in (1..52).rev() {
            v.swap(i, dice.below(i + 1));
        }
        let mut d = Deal { three, ..Default::default() };
        for i in 0..7 {
            for j in 0..=i {
                d.table[i].push((v.pop().unwrap(), j == i));
            }
        }
        d.stock = v;
        d
    }
    /// Vira do monte; acabou, a pilha volta para ele.
    pub fn turn(&mut self) -> bool {
        if self.stock.is_empty() {
            if self.waste.is_empty() {
                return false;
            }
            self.stock = self.waste.drain(..).rev().collect();
        } else {
            for _ in 0..if self.three { 3 } else { 1 } {
                self.waste.extend(self.stock.pop());
            }
        }
        self.moves += 1;
        true
    }
    /// As cartas que saem juntas a partir desta, se pode sair daqui.
    pub fn grab(&self, from: Pile, i: usize) -> Option<Vec<Card>> {
        match from {
            Pile::Stock => None,
            Pile::Waste => (i + 1 == self.waste.len()).then(|| vec![self.waste[i]]),
            Pile::Base(b) => (i + 1 == self.base[b].len()).then(|| vec![self.base[b][i]]),
            Pile::Table(t) => self.table[t].get(i).filter(|c| c.1).map(|_| self.table[t][i..].iter().map(|c| c.0).collect()),
        }
    }
    pub fn fits(&self, v: &[Card], to: Pile) -> bool {
        let Some(&c) = v.first() else { return false };
        match to {
            Pile::Base(b) if v.len() == 1 => match self.base[b].last() {
                Some(&t) => suit(t) == suit(c) && rank(t) + 1 == rank(c),
                None => rank(c) == 0,
            },
            Pile::Table(t) => match self.table[t].last() {
                Some(&(t, up)) => up && red(t) != red(c) && rank(t) == rank(c) + 1,
                None => rank(c) == 12,
            },
            _ => false,
        }
    }
    pub fn shift(&mut self, from: Pile, i: usize, to: Pile) -> bool {
        let Some(v) = self.grab(from, i).filter(|v| from != to && self.fits(v, to)) else { return false };
        match from {
            Pile::Waste => self.waste.truncate(i),
            Pile::Base(b) => self.base[b].truncate(i),
            Pile::Table(t) => {
                self.table[t].truncate(i);
                if let Some(c) = self.table[t].last_mut() {
                    c.1 = true;
                }
            }
            Pile::Stock => return false,
        }
        match to {
            Pile::Base(b) => self.base[b].extend(v),
            Pile::Table(t) => self.table[t].extend(v.into_iter().map(|c| (c, true))),
            _ => {}
        }
        self.moves += 1;
        true
    }
    /// Para onde a carta iria com um clique: primeiro as bases, depois a mesa.
    pub fn best(&self, from: Pile, i: usize) -> Option<Pile> {
        let v = self.grab(from, i)?;
        let base = (0..4).map(Pile::Base).find(|p| !matches!(from, Pile::Base(_)) && self.fits(&v, *p));
        let whole = matches!(from, Pile::Table(_)) && i == 0;
        base.or_else(|| {
            // Um rei que já está no fundo não ganha nada trocando de coluna.
            let table = |empty: bool| (0..7).filter(move |t| self.table[*t].is_empty() == empty).map(Pile::Table).find(|p| *p != from && self.fits(&v, *p));
            table(false).or_else(|| if whole { None } else { table(true) })
        })
    }
    /// Uma jogada que adianta alguma coisa.
    pub fn hint(&self) -> Option<(Pile, usize)> {
        let tops = (0..7).filter(|t| !self.table[*t].is_empty()).map(|t| (Pile::Table(t), self.table[t].len() - 1));
        let waste = self.waste.len().checked_sub(1).map(|i| (Pile::Waste, i));
        if let Some(m) = tops.chain(waste).find(|(p, i)| matches!(self.best(*p, *i), Some(Pile::Base(_)))) {
            return Some(m);
        }
        // Mover uma coluna aberta inteira, para descobrir a carta de baixo.
        for t in 0..7 {
            if let Some(i) = self.table[t].iter().position(|c| c.1) {
                let frees = i > 0 || self.table.iter().any(|v| v.last().is_some_and(|c| c.1 && rank(c.0) == 12));
                if frees && self.best(Pile::Table(t), i).is_some() {
                    return Some((Pile::Table(t), i));
                }
            }
        }
        if let Some(m) = waste.filter(|m| self.best(m.0, m.1).is_some()) {
            return Some(m);
        }
        let more = !self.stock.is_empty() || self.waste.len() > 1;
        more.then_some((Pile::Stock, self.stock.len().saturating_sub(1)))
    }
    pub fn won(&self) -> bool {
        self.base.iter().all(|b| b.len() == 13)
    }
    /// Nada mais escondido: o resto é só subir as cartas.
    pub fn open(&self) -> bool {
        !self.won() && self.table.iter().flatten().all(|c| c.1)
    }
    /// Um passo de quem termina sozinho.
    pub fn finish(&mut self) -> bool {
        for t in 0..7 {
            if let Some(i) = self.table[t].len().checked_sub(1) {
                if let Some(p @ Pile::Base(_)) = self.best(Pile::Table(t), i) {
                    return self.shift(Pile::Table(t), i, p);
                }
            }
        }
        if let Some(i) = self.waste.len().checked_sub(1) {
            if let Some(p @ Pile::Base(_)) = self.best(Pile::Waste, i) {
                return self.shift(Pile::Waste, i, p);
            }
        }
        // A próxima pode estar em qualquer lugar do monte.
        for v in [&mut self.waste, &mut self.stock] {
            for i in 0..v.len() {
                let c = v[i];
                if let Some(b) = self.base.iter_mut().enumerate().find(|(_, b)| b.last().map_or(rank(c) == 0, |t| suit(*t) == suit(c) && rank(*t) + 1 == rank(c))) {
                    b.1.push(c);
                    v.remove(i);
                    self.moves += 1;
                    return true;
                }
            }
        }
        false
    }
    pub fn write(&self) -> String {
        let one = |v: &[Card]| v.iter().map(|c| format!("{c:02x}")).collect::<String>();
        let mut v = vec![one(&self.stock), one(&self.waste)];
        v.extend(self.base.iter().map(|b| one(b)));
        v.extend(self.table.iter().map(|t| one(&t.iter().map(|c| c.0 | (c.1 as u8) << 6).collect::<Vec<_>>())));
        format!("{}/{}/{}", v.join("/"), self.moves, self.three as u8)
    }
    /// Só aceita um baralho inteiro, cada carta uma vez.
    pub fn read(s: &str) -> Option<Deal> {
        let p: Vec<&str> = s.split('/').collect();
        if p.len() != 15 {
            return None;
        }
        let one = |s: &str| -> Option<Vec<u8>> { (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect() };
        let v: Vec<Vec<u8>> = p[..13].iter().map(|s| one(s)).collect::<Option<_>>()?;
        let mut d = Deal { stock: v[0].clone(), waste: v[1].clone(), moves: p[13].parse().ok()?, three: p[14] == "1", ..Default::default() };
        (0..4).for_each(|i| d.base[i] = v[2 + i].clone());
        (0..7).for_each(|i| d.table[i] = v[6 + i].iter().map(|c| (c & 0x3f, c & 0x40 != 0)).collect());
        let mut all: Vec<u8> = d.stock.iter().chain(&d.waste).chain(d.base.iter().flatten()).copied().chain(d.table.iter().flatten().map(|c| c.0)).collect();
        all.sort_unstable();
        let right = all.iter().copied().eq(0..52)
            && d.base.iter().all(|b| b.iter().enumerate().all(|(i, c)| rank(*c) as usize == i && suit(*c) == suit(b[0])))
            && d.table.iter().all(|t| t.last().is_none_or(|c| c.1));
        right.then_some(d)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn da_as_cartas() {
        let d = Deal::new(&mut Dice(7), false);
        assert_eq!((d.stock.len(), d.table.iter().map(Vec::len).sum::<usize>()), (24, 28));
        assert!(d.table.iter().all(|t| t.iter().filter(|c| c.1).count() == 1 && t.last().unwrap().1));
        assert_eq!(Deal::read(&d.write()), Some(d.clone()));
        assert_ne!(d, Deal::new(&mut Dice(8), false));
        for s in ["", "a/b", &d.write().replacen('0', "1", 1), &d.write()[1..]] {
            assert!(Deal::read(s).is_none(), "{s}");
        }
    }
    #[test]
    fn regras() {
        let mut d = Deal { stock: vec![], ..Default::default() };
        // Sete de copas sobre oito de espadas; o ás abre a base.
        d.table[0] = vec![(20, false), (7, true)];
        d.table[1] = vec![(0, false), (13 + 6, true)];
        assert!(d.fits(&[13 + 6], Pile::Table(0)) && !d.fits(&[6], Pile::Table(0)) && !d.fits(&[13 + 5], Pile::Table(0)));
        assert!(d.grab(Pile::Table(1), 0).is_none());
        assert!(d.shift(Pile::Table(1), 1, Pile::Table(0)));
        assert_eq!((d.table[1].clone(), d.table[0].len(), d.moves), (vec![(0, true)], 3, 1));
        assert_eq!(d.best(Pile::Table(1), 0), Some(Pile::Base(0)));
        assert!(d.shift(Pile::Table(1), 0, Pile::Base(0)) && d.fits(&[1], Pile::Base(0)) && !d.fits(&[14], Pile::Base(0)));
        assert!(d.fits(&[12], Pile::Table(1)) && !d.fits(&[11], Pile::Table(1)));
        assert!(!d.shift(Pile::Table(5), 0, Pile::Table(1)));
    }
    #[test]
    fn o_monte_volta() {
        let mut d = Deal::new(&mut Dice(3), true);
        let was = d.stock.clone();
        for _ in 0..8 {
            assert!(d.turn());
        }
        assert!(d.stock.is_empty() && d.waste.len() == 24);
        assert!(d.turn());
        assert_eq!(d.stock, was);
    }
    /// Joga sozinho muitas partidas: nenhuma carta some, e algumas chegam ao fim.
    #[test]
    fn partidas_inteiras() {
        let mut won = 0;
        for seed in 0..150 {
            let mut d = Deal::new(&mut Dice(seed), false);
            for _ in 0..600 {
                if d.open() {
                    while d.finish() {}
                }
                let Some((p, i)) = d.hint().filter(|_| !d.won()) else { break };
                let ok = if p == Pile::Stock { d.turn() } else { let to = d.best(p, i).unwrap(); d.shift(p, i, to) };
                assert!(ok);
                assert!(Deal::read(&d.write()).is_some());
            }
            if d.won() && won == 0 {
                eprintln!("ganha com {seed}");
            }
            won += d.won() as u32;
        }
        assert!(won > 5, "{won}");
    }
}
