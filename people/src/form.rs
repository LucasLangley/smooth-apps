//! A ficha enquanto se escreve nela: que campos há, onde cada um fica e como voltam para o contato.
use crate::card::{Card, Entry, CITY, COUNTRY, STATE, STREET, ZIP};
use crate::time::Born;
use smooth_base::field::Field;
use smooth_base::lang;
use smooth_shapes::{rect, Rect};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Set {
    Phone,
    Mail,
    Place,
    Site,
}
pub const SETS: [Set; 4] = [Set::Phone, Set::Mail, Set::Place, Set::Site];
impl Card {
    pub fn list(&self, s: Set) -> &Vec<Entry> {
        match s {
            Set::Phone => &self.phones,
            Set::Mail => &self.mails,
            Set::Place => &self.places,
            Set::Site => &self.sites,
        }
    }
    pub fn list_mut(&mut self, s: Set) -> &mut Vec<Entry> {
        match s {
            Set::Phone => &mut self.phones,
            Set::Mail => &mut self.mails,
            Set::Place => &mut self.places,
            Set::Site => &mut self.sites,
        }
    }
    /// Sem as linhas que ficaram em branco.
    pub fn tidy(mut self) -> Card {
        SETS.iter().for_each(|s| self.list_mut(*s).retain(|e| !e.blank()));
        self
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum What {
    Find,
    Given,
    Family,
    Org,
    Role,
    /// Qual da lista, e que parte dela.
    Entry(Set, usize, usize),
    Born,
    Groups,
    Note,
}
fn glue(v: &[&String]) -> String {
    v.iter().map(|s| s.trim()).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ")
}
pub fn date(b: Born) -> String {
    let (x, y) = if lang::english() { (b.month, b.day) } else { (b.day, b.month) };
    b.year.map_or(format!("{x:02}/{y:02}"), |n| format!("{x:02}/{y:02}/{n}"))
}
pub fn shown(c: &Card, w: What) -> String {
    match w {
        What::Find => String::new(),
        What::Given => glue(&[&c.name[3], &c.name[1], &c.name[2]]),
        What::Family => glue(&[&c.name[0], &c.name[4]]),
        What::Org => c.org.clone(),
        What::Role => c.role.clone(),
        What::Entry(s, i, p) => c.list(s).get(i).and_then(|e| e.parts.get(p)).map_or(String::new(), |s| if p == STREET { s.replace('\n', ", ") } else { s.clone() }),
        What::Born => c.born.map_or(String::new(), date),
        What::Groups => c.groups.join(", "),
        What::Note => c.note.clone(),
    }
}
/// Falso se não é um valor que sirva.
fn put(c: &mut Card, w: What, s: &str) -> bool {
    let t = s.trim().to_string();
    match w {
        What::Find => {}
        What::Given => (c.name[3], c.name[1], c.name[2]) = (String::new(), t, String::new()),
        What::Family => (c.name[0], c.name[4]) = (t, String::new()),
        What::Org => c.org = t,
        What::Role => c.role = t,
        What::Entry(set, i, p) => {
            if let Some(x) = c.list_mut(set).get_mut(i).and_then(|e| e.parts.get_mut(p)) {
                *x = t;
            }
        }
        What::Born if t.is_empty() => c.born = None,
        What::Born => match Born::typed(&t, lang::english()) {
            Some(b) => {
                c.born = Some(b);
                c.rest.retain(|l| crate::card::rest_name(l) != "BDAY");
            }
            None => return false,
        },
        What::Groups => {
            c.groups.clear();
            for g in t.split(',').map(str::trim).filter(|g| !g.is_empty()) {
                if !c.groups.iter().any(|x| x == g) {
                    c.groups.push(g.into());
                }
            }
        }
        What::Note => c.note = s.trim_end().into(),
    }
    true
}

pub struct Slot {
    pub what: What,
    pub field: Field,
    /// Onde o texto começa, para o ponteiro marcar a letra certa.
    pub left: f32,
}
pub fn slot(what: What, s: &str) -> Slot {
    Slot { what, field: Field::new(s), left: 0.0 }
}
/// Os campos na ordem do Tab. Os de `old` que continuam existindo ficam como estão.
pub fn slots(c: &Card, old: Vec<Slot>) -> Vec<Slot> {
    let mut v = vec![What::Given, What::Family, What::Org, What::Role];
    for s in SETS {
        for i in 0..c.list(s).len() {
            let parts: &[usize] = if s == Set::Place { &[STREET, CITY, STATE, ZIP, COUNTRY] } else { &[0] };
            v.extend(parts.iter().map(|p| What::Entry(s, i, *p)));
        }
    }
    v.extend([What::Born, What::Groups, What::Note]);
    let mut old = old;
    v.into_iter()
        .map(|w| match old.iter().position(|o| o.what == w && !matches!(w, What::Entry(..))) {
            Some(i) => old.swap_remove(i),
            None => slot(w, &shown(c, w)),
        })
        .collect()
}
/// O contato com o que está escrito nos campos, e o campo que não serve, se houver. Só muda o que a
/// pessoa mudou: o que a tela não mostra inteiro continua como veio.
pub fn pull(draft: &Card, slots: &[Slot]) -> (Card, Option<usize>) {
    let mut c = draft.clone();
    let mut bad = None;
    for (i, s) in slots.iter().enumerate() {
        let t = s.field.string();
        if t != shown(draft, s.what) && !put(&mut c, s.what, &t) {
            bad = bad.or(Some(i));
        }
    }
    if c.name != draft.name || draft.full.is_empty() || draft.full == draft.compose() {
        c.full = c.compose();
    }
    (c, bad)
}

/// Um pedaço da ficha: o que é e onde fica.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Piece {
    Photo,
    /// O campo com este número, e a legenda em cima dele.
    Field(usize, bool),
    Title(Set),
    Label(Set, usize),
    Less(Set, usize),
    Plus(Set),
}
pub const LINE: f32 = 38.0;
/// Onde fica cada pedaço numa coluna desta largura, e a altura de tudo.
pub fn layout(slots: &[Slot], wide: f32) -> (Vec<(Rect, Piece)>, f32) {
    let w = (wide - 40.0).min(680.0);
    let x = ((wide - w) / 2.0).floor();
    let at = |q: What| slots.iter().position(|s| s.what == q).unwrap_or(0);
    let mut v = vec![(rect(x, 24.0, 96.0, 96.0), Piece::Photo)];
    let (hx, hw) = (x + 116.0, (w - 116.0 - 10.0) / 2.0);
    for (i, q) in [What::Given, What::Family, What::Org, What::Role].into_iter().enumerate() {
        v.push((rect(hx + (i % 2) as f32 * (hw + 10.0), 24.0 + (i / 2) as f32 * 62.0, hw, LINE), Piece::Field(at(q), true)));
    }
    let mut y = 142.0;
    let (lw, less) = (112.0, 34.0);
    for s in SETS {
        v.push((rect(x, y, w, 22.0), Piece::Title(s)));
        y += 28.0;
        let n = slots.iter().filter_map(|q| if let What::Entry(t, i, _) = q.what { (t == s).then_some(i + 1) } else { None }).max().unwrap_or(0);
        for i in 0..n {
            let r = rect(x + lw + 8.0, y, w - lw - less - 14.0, LINE);
            v.push((rect(x, y, lw, LINE), Piece::Label(s, i)));
            v.push((rect(r.right() + 6.0, y + 2.0, less, 34.0), Piece::Less(s, i)));
            if s == Set::Place {
                v.push((r, Piece::Field(at(What::Entry(s, i, STREET)), false)));
                y += 44.0;
                let room = r.w - 24.0;
                let mut cx = r.x;
                for (p, k) in [(CITY, 0.36), (STATE, 0.17), (ZIP, 0.22), (COUNTRY, 0.25)] {
                    v.push((rect(cx, y, (room * k).floor(), LINE), Piece::Field(at(What::Entry(s, i, p)), false)));
                    cx += (room * k).floor() + 8.0;
                }
            } else {
                v.push((r, Piece::Field(at(What::Entry(s, i, 0)), false)));
            }
            y += 46.0;
        }
        v.push((rect(x, y, 190.0, 30.0), Piece::Plus(s)));
        y += 46.0;
    }
    y += 18.0;
    v.push((rect(x, y, 170.0, LINE), Piece::Field(at(What::Born), true)));
    v.push((rect(x + 180.0, y, w - 180.0, LINE), Piece::Field(at(What::Groups), true)));
    y += 62.0;
    v.push((rect(x, y, w, 120.0), Piece::Field(at(What::Note), true)));
    (v, y + 136.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ana() -> Card {
        let mut c = Card {
            full: "Dra. Ana Maria Souza Jr.".into(),
            name: ["Souza", "Ana", "Maria", "Dra.", "Jr."].map(String::from),
            phones: vec![Entry::new("CELL", "5555-0101"), Entry::new("WORK", "5555-0102")],
            places: vec![Entry { parts: ["9", "", "Rua A\nfundos", "Campinas", "SP", "", ""].map(String::from).to_vec(), ..Entry::place("HOME") }],
            born: Born::new(Some(1985), 4, 12),
            groups: vec!["Família".into()],
            rest: vec!["X-A:1".into()],
            ..Default::default()
        };
        c.full = c.compose();
        c
    }
    fn write(v: &mut [Slot], w: What, s: &str) {
        v.iter_mut().find(|x| x.what == w).unwrap().field = Field::new(s);
    }
    #[test]
    fn so_muda_o_que_se_escreveu() {
        let c = ana();
        let mut v = slots(&c, vec![]);
        assert_eq!(pull(&c, &v), (c.clone(), None));
        write(&mut v, What::Family, "Lima");
        write(&mut v, What::Entry(Set::Phone, 1, 0), " 5555-0199 ");
        write(&mut v, What::Entry(Set::Place, 0, ZIP), "13000");
        write(&mut v, What::Groups, "Família, Clube,, Clube");
        write(&mut v, What::Born, "1/2");
        let (n, bad) = pull(&c, &v);
        assert_eq!((n.full.as_str(), n.name[1].as_str(), n.phones[1].text(), bad), ("Dra. Ana Maria Lima", "Ana", "5555-0199", None));
        assert_eq!((n.places[0].parts[0].as_str(), n.places[0].parts[STREET].as_str(), n.places[0].parts[ZIP].as_str()), ("9", "Rua A\nfundos", "13000"));
        assert_eq!((n.groups.len(), n.born, n.rest.len()), (2, Born::new(None, 2, 1), 1));
        write(&mut v, What::Born, "40/2");
        assert!(pull(&c, &v).1.is_some());
        // Mais uma linha: o que já estava escrito nos outros campos fica.
        let mut n = pull(&c, &v).0;
        n.phones.push(Entry::new("CELL", ""));
        let v = slots(&n, v);
        assert_eq!(v.iter().find(|s| s.what == What::Born).unwrap().field.string(), "40/2");
        assert_eq!(v.iter().filter(|s| matches!(s.what, What::Entry(Set::Phone, ..))).count(), 3);
        assert_eq!(n.tidy().phones.len(), 2);
    }
    #[test]
    fn nome_de_empresa_e_nome_escolhido() {
        let firm = Card { full: "Oficina Lua".into(), org: "Oficina Lua".into(), ..Default::default() };
        let mut v = slots(&firm, vec![]);
        write(&mut v, What::Org, "Oficina Sol");
        assert_eq!(pull(&firm, &v).0.full, "Oficina Sol");
        // Um nome que não é a soma das partes só muda quando o nome muda.
        let nick = Card { full: "Naná".into(), ..ana() };
        let mut v = slots(&nick, vec![]);
        write(&mut v, What::Org, "Sol");
        assert_eq!(pull(&nick, &v).0.full, "Naná");
        write(&mut v, What::Given, "Bia");
        assert_eq!(pull(&nick, &v).0.full, "Bia Souza Jr.");
    }
    #[test]
    fn nada_se_sobrepoe() {
        let mut c = ana();
        c.mails = vec![Entry::new("", "a@example.com")];
        c.sites = vec![Entry::new("", "example.com")];
        let s = slots(&c, vec![]);
        for w in [560.0, 598.0, 900.0, 1600.0] {
            let (v, tall) = layout(&s, w);
            for (i, (a, p)) in v.iter().enumerate() {
                assert!(a.x >= 0.0 && a.right() <= w && a.bottom() <= tall, "{p:?} {w}");
                assert!(v[i + 1..].iter().all(|(b, _)| a.right() <= b.x || b.right() <= a.x || a.bottom() <= b.y || b.bottom() <= a.y), "{p:?} {w}");
            }
            assert_eq!(v.iter().filter(|x| matches!(x.1, Piece::Field(..))).count(), s.len());
        }
    }
}
