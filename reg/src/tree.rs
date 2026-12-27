//! A árvore de chaves: só se lê o que foi aberto, e só se pergunta por cada linha quando ela aparece.
use crate::store::{low, Key, Oops, Reg, ROOTS};
use std::collections::HashSet;

pub struct Node {
    pub key: Key,
    pub depth: usize,
    kids: Option<Vec<usize>>,
    pub open: bool,
    /// Se tem outras dentro e se não se pode ler; `None` enquanto ninguém olhou.
    pub seen: Option<(bool, bool)>,
}
#[derive(Default)]
pub struct Tree {
    pub nodes: Vec<Node>,
    /// As linhas à vista, de cima para baixo.
    pub rows: Vec<usize>,
}
impl Tree {
    pub fn new() -> Tree {
        let node = |i| Node { key: Key::root(i), depth: 0, kids: None, open: false, seen: None };
        Tree { nodes: (0..ROOTS.len()).map(node).collect(), rows: (0..ROOTS.len()).collect() }
    }
    pub fn look(&mut self, i: usize, reg: &dyn Reg) -> (bool, bool) {
        let n = &mut self.nodes[i];
        *n.seen.get_or_insert_with(|| match reg.deep(&n.key) {
            Ok(d) => (d, false),
            Err(e) => (false, e != Oops::Missing),
        })
    }
    fn load(&mut self, i: usize, reg: &dyn Reg) {
        if self.nodes[i].kids.is_some() {
            return;
        }
        let (key, depth) = (self.nodes[i].key.clone(), self.nodes[i].depth + 1);
        let r = reg.read(&key, false);
        let shut = r.is_err();
        let mut names = r.map(|f| f.kids).unwrap_or_default();
        names.sort_by_cached_key(|n| low(n));
        let from = self.nodes.len();
        self.nodes.extend(names.iter().map(|n| Node { key: key.join(n), depth, kids: None, open: false, seen: None }));
        self.nodes[i].seen = Some((!names.is_empty(), shut));
        self.nodes[i].kids = Some((from..self.nodes.len()).collect());
    }
    fn flat(&mut self) {
        let mut rows = vec![];
        let mut todo: Vec<usize> = (0..ROOTS.len()).rev().collect();
        while let Some(i) = todo.pop() {
            rows.push(i);
            let n = &self.nodes[i];
            if let (true, Some(k)) = (n.open, &n.kids) {
                todo.extend(k.iter().rev());
            }
        }
        self.rows = rows;
    }
    pub fn set_open(&mut self, i: usize, open: bool, reg: &dyn Reg) {
        if open {
            self.load(i, reg);
        }
        self.nodes[i].open = open && self.nodes[i].kids.as_ref().is_some_and(|k| !k.is_empty());
        self.flat();
    }
    /// A linha de uma chave, se ela está à vista.
    pub fn row(&self, k: &Key) -> Option<usize> {
        self.rows.iter().position(|i| self.nodes[*i].key.path.len() == k.path.len() && self.nodes[*i].key == *k)
    }
    /// Abre o caminho até a chave. Devolve a mais próxima que existe.
    pub fn reveal(&mut self, k: &Key, reg: &dyn Reg) -> Key {
        let mut at = k.root;
        for step in k.trail().iter().skip(1) {
            self.load(at, reg);
            let same = |i: &&usize| self.nodes[**i].key == *step;
            let Some(i) = self.nodes[at].kids.as_ref().and_then(|v| v.iter().find(same).copied()) else { break };
            self.nodes[at].open = true;
            at = i;
        }
        self.flat();
        self.nodes[at].key.clone()
    }
    /// Lê tudo de novo e deixa aberto o que estava.
    pub fn refresh(&mut self, reg: &dyn Reg) {
        let open: HashSet<String> = self.nodes.iter().filter(|n| n.open).map(|n| n.key.id()).collect();
        *self = Tree::new();
        let mut i = 0;
        while i < self.nodes.len() {
            if open.contains(&self.nodes[i].key.id()) {
                self.load(i, reg);
                self.nodes[i].open = self.nodes[i].kids.as_ref().is_some_and(|k| !k.is_empty());
            }
            i += 1;
        }
        self.flat();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::tests::k;
    use crate::store::Fake;
    fn names(t: &Tree) -> Vec<&str> {
        t.rows.iter().map(|i| t.nodes[*i].key.name()).collect()
    }
    #[test]
    fn abre_fecha_e_acha() {
        let f = Fake::sample();
        let mut t = Tree::new();
        assert_eq!(t.rows.len(), 5);
        assert_eq!(t.nodes.len(), 5);
        t.set_open(0, true, &f);
        assert_eq!(names(&t)[..6], ["HKEY_CURRENT_USER", "Console", "Control Panel", "Environment", "Software", "HKEY_LOCAL_MACHINE"]);
        assert_eq!(t.reveal(&k("hkcu\\software\\exemplo\\editor"), &f).full(), "HKEY_CURRENT_USER\\Software\\Exemplo\\Editor");
        assert_eq!(t.row(&k("HKCU\\Software\\Exemplo\\Editor")), Some(6));
        // Uma chave que não existe leva até onde dá.
        assert_eq!(t.reveal(&k("HKCU\\Software\\Nada\\Aqui"), &f), k("HKCU\\Software"));
        f.fill("HKCU\\Agora", &[]);
        t.refresh(&f);
        assert_eq!(names(&t)[1], "Agora");
        assert_eq!(t.row(&k("HKCU\\Software\\Exemplo\\Editor")), Some(7));
        t.set_open(0, false, &f);
        assert_eq!(t.rows.len(), 5);
        // Fechada, a de dentro não está à vista; aberta outra vez, continua como estava.
        assert_eq!(t.row(&k("HKCU\\Software")), None);
        t.set_open(0, true, &f);
        assert!(t.row(&k("HKCU\\Software\\Exemplo\\Editor")).is_some());
    }
    #[test]
    fn trancada_e_enorme() {
        let f = Fake::sample();
        let mut t = Tree::new();
        t.reveal(&k("HKLM\\SAM"), &f);
        let sam = t.rows[t.row(&k("HKLM\\SAM")).unwrap()];
        assert_eq!(t.look(sam, &f), (false, true));
        t.set_open(sam, true, &f);
        assert!(!t.nodes[sam].open);
        t.reveal(&k("HKCR\\CLSID"), &f);
        let c = t.rows[t.row(&k("HKCR\\CLSID")).unwrap()];
        t.set_open(c, true, &f);
        assert!(t.rows.len() > 5000);
    }
}
