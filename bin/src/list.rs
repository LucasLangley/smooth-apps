//! O que a janela mostra da Lixeira: a busca, a ordem e quem está escolhido. A escolha segue o
//! item, e não a linha, então uma lista lida de novo continua com os mesmos.
use super::trash::{Id, Thing};
use smooth_base::files::plain;
use std::cmp::Ordering;
use std::collections::HashSet;
use windows::core::HSTRING;
use windows::Win32::UI::Shell::StrCmpLogicalW;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum By {
    Time,
    Name,
    Size,
}
pub struct List {
    pub all: Vec<Thing>,
    /// Os que a busca deixa ver, na ordem da tela.
    pub shown: Vec<usize>,
    pub sel: HashSet<Id>,
    /// Onde estão as setas, e de onde parte uma faixa.
    at: Option<Id>,
    from: Option<Id>,
    words: Vec<String>,
    pub by: By,
    pub down: bool,
}

impl List {
    pub fn new(by: By, down: bool) -> List {
        List { all: vec![], shown: vec![], sel: HashSet::new(), at: None, from: None, words: vec![], by, down }
    }
    pub fn get(&self, i: usize) -> Option<&Thing> {
        self.shown.get(i).map(|n| &self.all[*n])
    }
    /// Uma leitura nova, no lugar da que havia.
    pub fn fill(&mut self, v: Vec<Thing>) {
        self.all = v;
        self.arrange();
    }
    pub fn look(&mut self, q: &str) {
        self.words = plain(q).split_whitespace().map(str::to_string).collect();
        self.arrange();
    }
    /// A mesma escolha de novo inverte. Por nome começa do A; por data e tamanho, do maior.
    pub fn order(&mut self, by: By) {
        (self.by, self.down) = (by, if self.by == by { !self.down } else { by != By::Name });
        self.arrange();
    }
    fn arrange(&mut self) {
        let a = &self.all;
        let name = |i: usize| HSTRING::from(&a[i].name);
        let mut v: Vec<(usize, HSTRING)> = (0..a.len()).filter(|i| self.words.iter().all(|w| a[*i].low.contains(w))).map(|i| (i, name(i))).collect();
        v.sort_by(|(i, m), (j, n)| {
            // "foto 2" antes de "foto 10", como o Windows faz.
            let names = || unsafe { StrCmpLogicalW(m, n) }.cmp(&0);
            let o = match self.by {
                By::Time => a[*i].time.cmp(&a[*j].time),
                By::Name => names(),
                By::Size => a[*i].size.cmp(&a[*j].size),
            };
            let o = if self.down { o.reverse() } else { o };
            if o == Ordering::Equal { names().then(a[*j].time.cmp(&a[*i].time)) } else { o }
        });
        self.shown = v.into_iter().map(|x| x.0).collect();
        // O que não está à vista não fica escolhido: um botão agiria sobre ele sem ninguém ver.
        let seen: HashSet<&Id> = self.shown.iter().map(|n| &a[*n].id).collect();
        self.sel.retain(|id| seen.contains(id));
        self.at = self.at.take().filter(|id| seen.contains(id));
        self.from = self.from.take().filter(|id| seen.contains(id));
    }
    fn spot(&self, id: &Option<Id>) -> Option<usize> {
        let id = id.as_ref()?;
        self.shown.iter().position(|n| self.all[*n].id == *id)
    }
    /// A linha em que as setas estão.
    pub fn row(&self) -> Option<usize> {
        self.spot(&self.at)
    }
    pub fn pick(&mut self, i: usize, ctrl: bool, shift: bool) {
        let Some(id) = self.get(i).map(|t| t.id.clone()) else { return };
        if shift {
            let a = self.spot(&self.from).unwrap_or(i);
            if !ctrl {
                self.sel.clear();
            }
            self.sel.extend(self.shown[a.min(i)..=a.max(i)].iter().map(|n| self.all[*n].id.clone()));
            self.from = Some(self.all[self.shown[a]].id.clone());
        } else {
            if !ctrl {
                self.sel.clear();
            }
            if !self.sel.remove(&id) {
                self.sel.insert(id.clone());
            }
            self.from = Some(id.clone());
        }
        self.at = Some(id);
    }
    /// Põe as setas numa linha sem mudar quem está escolhido.
    pub fn lead(&mut self, i: usize) {
        self.at = self.get(i).map(|t| t.id.clone());
    }
    /// Anda `n` linhas; sem ter começado, vai para a primeira. Diz onde parou.
    pub fn step(&mut self, n: isize, shift: bool) -> Option<usize> {
        let last = self.shown.len().checked_sub(1)?;
        let i = self.row().map_or(0, |i| i.saturating_add_signed(n).min(last));
        self.pick(i, false, shift);
        Some(i)
    }
    pub fn pick_all(&mut self) {
        self.sel = self.shown.iter().map(|n| self.all[*n].id.clone()).collect();
    }
    pub fn chosen(&self) -> impl Iterator<Item = &Thing> {
        self.shown.iter().map(|n| &self.all[*n]).filter(|t| self.sel.contains(&t.id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn things(v: &[(&str, &str, u64, u64)]) -> Vec<Thing> {
        v.iter().map(|(n, d, t, s)| Thing::new(format!("{d}/{n}/{t}").as_bytes(), n.to_string(), d.into(), *t, *s, false, "".into())).collect()
    }
    fn some() -> List {
        let mut l = List::new(By::Time, true);
        l.fill(things(&[("foto 10.jpg", r"D:\Férias", 10, 500), ("Orçamento.pdf", r"C:\Casa", 40, 90), ("foto 2.jpg", r"D:\Férias", 20, 700), ("ata.txt", r"C:\Trabalho", 30, 90)]));
        l
    }
    fn names(l: &List) -> Vec<&str> {
        (0..l.shown.len()).map(|i| l.get(i).unwrap().name.as_str()).collect()
    }
    fn picked(l: &List) -> Vec<&str> {
        l.chosen().map(|t| t.name.as_str()).collect()
    }
    #[test]
    fn ordena_e_inverte() {
        let mut l = some();
        assert_eq!(names(&l), ["Orçamento.pdf", "ata.txt", "foto 2.jpg", "foto 10.jpg"]);
        l.order(By::Time);
        assert_eq!(names(&l), ["foto 10.jpg", "foto 2.jpg", "ata.txt", "Orçamento.pdf"]);
        l.order(By::Name);
        assert_eq!(names(&l), ["ata.txt", "foto 2.jpg", "foto 10.jpg", "Orçamento.pdf"]);
        l.order(By::Name);
        assert_eq!(names(&l), ["Orçamento.pdf", "foto 10.jpg", "foto 2.jpg", "ata.txt"]);
        // Empate no tamanho sai pelo nome.
        l.order(By::Size);
        assert_eq!(names(&l), ["foto 2.jpg", "foto 10.jpg", "ata.txt", "Orçamento.pdf"]);
    }
    #[test]
    fn busca_no_nome_e_na_pasta() {
        let mut l = some();
        let mut f = |q: &str| {
            l.look(q);
            names(&l).join("|")
        };
        assert_eq!(f("ORCAMENTO"), "Orçamento.pdf");
        assert_eq!(f("ferias"), "foto 2.jpg|foto 10.jpg");
        assert_eq!(f("10 férias"), "foto 10.jpg");
        assert_eq!(f("nada disso"), "");
        assert_eq!(f("  ").split('|').count(), 4);
    }
    #[test]
    fn escolhe_faixa() {
        let mut l = some();
        l.pick(1, false, false);
        l.pick(3, false, true);
        assert_eq!(picked(&l), ["ata.txt", "foto 2.jpg", "foto 10.jpg"]);
        // A faixa parte sempre do mesmo lugar.
        l.pick(0, false, true);
        assert_eq!(picked(&l), ["Orçamento.pdf", "ata.txt"]);
        l.pick(3, true, false);
        l.pick(0, true, false);
        assert_eq!(picked(&l), ["ata.txt", "foto 10.jpg"]);
        l.pick(2, false, false);
        assert_eq!((l.step(1, true), l.step(1, true)), (Some(3), Some(3)));
        assert_eq!(picked(&l), ["foto 2.jpg", "foto 10.jpg"]);
        l.step(-9, false);
        assert_eq!(picked(&l), ["Orçamento.pdf"]);
    }
    #[test]
    fn a_escolha_segue_o_item() {
        let mut l = some();
        l.pick(2, false, false);
        let mut v = l.all.clone();
        v.extend(things(&[("novo.txt", r"C:\", 99, 1)]));
        l.fill(v);
        assert_eq!((picked(&l), l.row()), (vec!["foto 2.jpg"], Some(3)));
        l.order(By::Name);
        assert_eq!(picked(&l), ["foto 2.jpg"]);
        // Escondido pela busca, deixa de estar escolhido.
        l.look("ata");
        l.look("");
        assert!(l.sel.is_empty() && l.row().is_none());
        l.pick_all();
        assert_eq!(l.chosen().count(), 5);
        l.fill(vec![]);
        assert!(l.sel.is_empty() && l.step(1, false).is_none());
    }
    #[test]
    fn milhares_sem_demora() {
        let mut l = List::new(By::Name, false);
        l.fill((0..20_000u64).map(|i| Thing::new(&i.to_le_bytes(), format!("arquivo {}.txt", i * 7919 % 20_000), r"C:\Pasta".into(), i, i, false, "".into())).collect());
        assert_eq!((l.get(0).unwrap().name.as_str(), l.get(19_999).unwrap().name.as_str()), ("arquivo 0.txt", "arquivo 19999.txt"));
    }
}
