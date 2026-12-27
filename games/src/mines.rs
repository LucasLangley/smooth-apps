//! Campo minado: as regras. O primeiro toque nunca acerta uma mina, nem encosta em uma.
use crate::cards::Dice;

pub const LEVELS: [(usize, usize, usize); 3] = [(9, 9, 10), (16, 16, 40), (30, 16, 99)];
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Cell {
    pub mine: bool,
    pub open: bool,
    pub flag: bool,
    pub near: u8,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum State {
    New,
    Playing,
    Won,
    /// Em qual casa explodiu.
    Lost(usize),
}
pub struct Field {
    pub w: usize,
    pub h: usize,
    pub mines: usize,
    pub cells: Vec<Cell>,
    pub state: State,
}
impl Field {
    pub fn new(level: usize) -> Field {
        let (w, h, mines) = LEVELS[level.min(2)];
        Field { w, h, mines, cells: vec![Cell::default(); w * h], state: State::New }
    }
    pub fn around(&self, i: usize) -> impl Iterator<Item = usize> {
        let (x, y, w, h) = ((i % self.w) as i32, (i / self.w) as i32, self.w as i32, self.h as i32);
        (-1..=1).flat_map(move |a| (-1..=1).map(move |b| (x + b, y + a))).filter(move |p| *p != (x, y) && p.0 >= 0 && p.1 >= 0 && p.0 < w && p.1 < h).map(move |p| (p.1 * w + p.0) as usize)
    }
    fn plant(&mut self, first: usize, dice: &mut Dice) {
        let clear: Vec<usize> = self.around(first).chain([first]).collect();
        let mut free: Vec<usize> = (0..self.cells.len()).filter(|i| !clear.contains(i)).collect();
        for _ in 0..self.mines {
            let i = free.swap_remove(dice.below(free.len()));
            self.cells[i].mine = true;
        }
        for i in 0..self.cells.len() {
            self.cells[i].near = self.around(i).filter(|n| self.cells[*n].mine).count() as u8;
        }
    }
    pub fn over(&self) -> bool {
        matches!(self.state, State::Won | State::Lost(_))
    }
    /// Abre uma casa; num número com as bandeiras certas em volta, abre as vizinhas.
    pub fn open(&mut self, i: usize, dice: &mut Dice) {
        if self.over() || self.cells[i].flag {
            return;
        }
        if self.state == State::New {
            self.plant(i, dice);
            self.state = State::Playing;
        }
        let mut todo = vec![i];
        if self.cells[i].open {
            if self.around(i).filter(|n| self.cells[*n].flag).count() != self.cells[i].near as usize {
                return;
            }
            todo = self.around(i).collect();
        }
        while let Some(i) = todo.pop() {
            let c = &mut self.cells[i];
            if c.open || c.flag {
                continue;
            }
            c.open = true;
            if c.mine {
                self.state = State::Lost(i);
                return;
            }
            if c.near == 0 {
                todo.extend(self.around(i));
            }
        }
        if self.cells.iter().all(|c| c.open || c.mine) {
            self.state = State::Won;
            self.cells.iter_mut().filter(|c| c.mine).for_each(|c| c.flag = true);
        }
    }
    pub fn flag(&mut self, i: usize) {
        if !self.over() && !self.cells[i].open {
            self.cells[i].flag ^= true;
        }
    }
    pub fn left(&self) -> i32 {
        self.mines as i32 - self.cells.iter().filter(|c| c.flag).count() as i32
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn primeiro_toque_seguro() {
        for seed in 0..60 {
            for (l, level) in LEVELS.iter().enumerate() {
                let mut f = Field::new(l);
                let i = seed as usize * 7 % f.cells.len();
                f.open(i, &mut Dice(seed));
                assert_eq!(f.cells.iter().filter(|c| c.mine).count(), level.2);
                assert!(f.cells[i].open && f.cells[i].near == 0 && f.state != State::Lost(i));
            }
        }
    }
    #[test]
    fn ganha_perde_e_marca() {
        let mut f = Field::new(0);
        f.flag(0);
        f.open(0, &mut Dice(1));
        assert!(f.state == State::New && !f.cells[0].open && f.left() == 9);
        f.flag(0);
        f.open(40, &mut Dice(1));
        let m = f.cells.iter().position(|c| c.mine).unwrap();
        for i in (0..81).filter(|i| !f.cells[*i].mine).collect::<Vec<_>>() {
            if !f.cells[i].open {
                f.open(i, &mut Dice(1));
            }
        }
        assert!(f.state == State::Won && f.left() == 0 && f.cells[m].flag);
        let mut f = Field::new(0);
        f.open(40, &mut Dice(1));
        f.open(m, &mut Dice(1));
        assert_eq!(f.state, State::Lost(m));
        f.flag(m);
        assert!(!f.cells[m].flag);
    }
    #[test]
    fn abre_em_volta() {
        let mut f = Field::new(0);
        f.open(40, &mut Dice(5));
        let i = (0..81).find(|i| f.cells[*i].open && f.cells[*i].near > 0).unwrap();
        let n = f.cells.iter().filter(|c| c.open).count();
        f.open(i, &mut Dice(5));
        assert_eq!(f.cells.iter().filter(|c| c.open).count(), n);
        for m in f.around(i).filter(|n| f.cells[*n].mine).collect::<Vec<_>>() {
            f.flag(m);
        }
        f.open(i, &mut Dice(5));
        assert!(f.around(i).all(|n| f.cells[n].open || f.cells[n].flag) && !matches!(f.state, State::Lost(_)));
    }
}
