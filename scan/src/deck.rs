//! A pilha de páginas: a ordem, as mudanças e como voltar atrás.
use crate::page::{Edit, Src};
use std::sync::Arc;

#[derive(Clone)]
pub struct Leaf {
    pub id: u64,
    pub src: Arc<Src>,
    pub edit: Edit,
}
#[derive(Clone)]
struct State {
    leaves: Vec<Leaf>,
    at: usize,
    /// Diz qual pilha é qual, para saber se é a que foi salva.
    mark: u64,
}
pub struct Deck {
    now: State,
    undo: Vec<State>,
    redo: Vec<State>,
    saved: u64,
    count: u64,
    /// O ajuste que está sendo arrastado: vira uma mudança só.
    held: Option<u64>,
}
const STEPS: usize = 200;

impl Deck {
    pub fn new() -> Deck {
        Deck { now: State { leaves: vec![], at: 0, mark: 0 }, undo: vec![], redo: vec![], saved: 0, count: 0, held: None }
    }
    pub fn all(&self) -> &[Leaf] {
        &self.now.leaves
    }
    pub fn at(&self) -> usize {
        self.now.at
    }
    pub fn here(&self) -> Option<&Leaf> {
        self.now.leaves.get(self.now.at)
    }
    pub fn go(&mut self, i: usize) {
        self.now.at = i.min(self.now.leaves.len().saturating_sub(1));
        self.held = None;
    }
    pub fn can(&self) -> (bool, bool) {
        (!self.undo.is_empty(), !self.redo.is_empty())
    }
    pub fn dirty(&self) -> bool {
        !self.now.leaves.is_empty() && self.now.mark != self.saved
    }
    pub fn mark(&self) -> u64 {
        self.now.mark
    }
    /// A pilha que tinha esta marca está salva.
    pub fn keep(&mut self, mark: u64) {
        self.saved = mark;
    }
    fn next(&mut self) -> u64 {
        self.count += 1;
        self.count
    }
    /// Uma página nova entra no fim. Ela não se desfaz: voltar atrás nunca leva embora o que foi digitalizado.
    /// `follow`: ela já aparece.
    pub fn add(&mut self, src: Arc<Src>, follow: bool) {
        let l = Leaf { id: self.next(), src, edit: Edit::default() };
        let mut n = self.count;
        for s in self.undo.iter_mut().chain(&mut self.redo).chain([&mut self.now]) {
            n += 1;
            s.leaves.push(l.clone());
            s.mark = n;
        }
        self.count = n;
        if follow {
            self.go(usize::MAX);
        }
    }
    fn step(&mut self) {
        self.undo.push(self.now.clone());
        if self.undo.len() > STEPS {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.now.mark = self.next();
        self.held = None;
    }
    /// Muda a página à vista. `hold`: ainda arrastando, e continua a mesma mudança.
    pub fn edit(&mut self, hold: bool, f: impl FnOnce(&mut Edit)) {
        let Some(l) = self.here() else { return };
        let (id, mut e) = (l.id, l.edit);
        f(&mut e);
        if e == l.edit {
            return;
        }
        if !(hold && self.held == Some(id)) {
            self.step();
        }
        self.held = hold.then_some(id);
        let at = self.now.at;
        self.now.leaves[at].edit = e;
    }
    /// Soltou o que arrastava.
    pub fn release(&mut self) {
        self.held = None;
    }
    pub fn shift(&mut self, from: usize, to: usize) {
        let n = self.now.leaves.len();
        if from >= n || to >= n || from == to {
            return;
        }
        self.step();
        let l = self.now.leaves.remove(from);
        self.now.leaves.insert(to, l);
        self.now.at = to;
    }
    pub fn drop(&mut self, i: usize) {
        if i < self.now.leaves.len() {
            self.step();
            self.now.leaves.remove(i);
            self.go(if i < self.now.at { self.now.at - 1 } else { self.now.at });
        }
    }
    pub fn back(&mut self, redo: bool) -> bool {
        let (from, to) = if redo { (&mut self.redo, &mut self.undo) } else { (&mut self.undo, &mut self.redo) };
        let Some(s) = from.pop() else { return false };
        to.push(std::mem::replace(&mut self.now, s));
        self.held = None;
        true
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::bed::Raw;
    use smooth_base::pic::{Format, Image};
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
    pub fn src(w: u32, h: u32, dpi: f32) -> Arc<Src> {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        Src::new(Raw { bytes: Image::new(w, h, [200, 210, 220, 255]).encode(Format::Png).unwrap(), dpi }).unwrap()
    }
    fn ids(d: &Deck) -> Vec<u32> {
        d.all().iter().map(|l| l.src.w).collect()
    }
    #[test]
    fn ordem_e_voltar() {
        let mut d = Deck::new();
        assert!(!d.dirty());
        (1..=4).for_each(|w| d.add(src(w, 5, 100.0), true));
        assert_eq!((ids(&d), d.at()), (vec![1, 2, 3, 4], 3));
        assert!(d.dirty() && d.can() == (false, false));
        d.shift(3, 0);
        assert_eq!((ids(&d), d.at()), (vec![4, 1, 2, 3], 0));
        d.shift(1, 2);
        assert_eq!((ids(&d), d.at()), (vec![4, 2, 1, 3], 2));
        d.shift(2, 9);
        d.drop(0);
        assert_eq!((ids(&d), d.at()), (vec![2, 1, 3], 1));
        d.back(false);
        assert_eq!(ids(&d), [4, 2, 1, 3]);
        // O que chega depois não some ao voltar, nem apaga o caminho.
        d.add(src(5, 5, 100.0), true);
        d.back(false);
        d.back(false);
        assert_eq!(ids(&d), [1, 2, 3, 4, 5]);
        assert!(!d.back(false));
        d.back(true);
        d.back(true);
        d.back(true);
        assert_eq!(ids(&d), [2, 1, 3, 5]);
        assert!(!d.back(true));
    }
    #[test]
    fn salvo_e_arrastado() {
        let mut d = Deck::new();
        d.add(src(3, 5, 100.0), true);
        d.keep(d.mark());
        assert!(!d.dirty());
        // Arrastar um ajuste é uma mudança só.
        for i in 1..9 {
            d.edit(true, |e| e.light = i as f32 / 10.0);
        }
        d.release();
        d.edit(true, |e| e.hard = 0.2);
        assert!(d.dirty());
        d.back(false);
        assert_eq!(d.here().unwrap().edit.light, 0.8);
        d.back(false);
        assert_eq!(d.here().unwrap().edit, Edit::default());
        assert!(!d.dirty());
        d.edit(false, |_| {});
        assert!(!d.dirty() && d.can().1);
        d.drop(0);
        // Sem páginas não há o que perder; mas elas voltam.
        assert!(!d.dirty() && d.here().is_none());
        d.back(false);
        assert_eq!(ids(&d), [3]);
        d.add(src(4, 5, 100.0), false);
        assert!(d.dirty() && d.at() == 0);
    }
}
