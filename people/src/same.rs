//! Quem parece estar duas vezes na agenda, e como dois contatos viram um sem perder nada.
use crate::card::{digits, rest_name, Card, Entry};
use smooth_base::files::plain;
use smooth_base::tr;
use std::collections::HashMap;
use std::rc::Rc;

/// O número sem o que muda de uma agenda para outra: o país, o zero da operadora e o nono dígito.
pub fn number(s: &str) -> String {
    let d = digits(s);
    let mut d = d.trim_start_matches('0');
    if d.starts_with("55") && (12..=13).contains(&d.len()) {
        d = &d[2..];
    }
    match (d.len(), d.as_bytes()) {
        (11, [_, _, b'9', ..]) => format!("{}{}", &d[..2], &d[3..]),
        (9, [b'9', ..]) => d[1..].into(),
        _ => d.into(),
    }
}
/// Sem o DDD de um dos dois, valem os números que os dois têm.
pub fn same_number(a: &str, b: &str) -> bool {
    let (a, b) = (number(a), number(b));
    let (short, long) = if a.len() < b.len() { (&a, &b) } else { (&b, &a) };
    a == b && !a.is_empty() || short.len() >= 8 && long.ends_with(short.as_str())
}
fn words(c: &Card) -> Vec<String> {
    let own = c.name.iter().any(|s| !s.is_empty());
    // Tratamentos não dizem quem é.
    let s = if own { [&c.name[1], &c.name[2], &c.name[0]].map(|s| s.as_str()).join(" ") } else { c.full.clone() };
    plain(&s).split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty() && !["de", "da", "do", "dos", "das", "e"].contains(w)).map(String::from).collect()
}
/// Se dois nomes podem ser da mesma pessoa: um cabe no outro, e a primeira palavra é a mesma.
fn alike(a: &[String], b: &[String]) -> bool {
    let (short, long) = if a.len() < b.len() { (a, b) } else { (b, a) };
    let fits = |w: &String| long.iter().any(|l| l == w || w.chars().count() == 1 && l.starts_with(w.as_str()));
    short.is_empty() || short[0] == long[0] && short.iter().all(fits)
}
fn twins(a: &Card, b: &Card) -> bool {
    if a.apart.contains(&b.id) || b.apart.contains(&a.id) {
        return false;
    }
    if let (Some(x), Some(y)) = (a.born, b.born) {
        if (x.month, x.day) != (y.month, y.day) || x.year.is_some() && y.year.is_some() && x.year != y.year {
            return false;
        }
    }
    let (x, y) = (words(a), words(b));
    if !alike(&x, &y) {
        return false;
    }
    let mail = a.mails.iter().any(|m| b.mails.iter().any(|n| m.text().trim().eq_ignore_ascii_case(n.text().trim())));
    let phone = a.phones.iter().any(|m| b.phones.iter().any(|n| same_number(m.text(), n.text())));
    // Só o nome: precisa ser inteiro, com sobrenome, e igual.
    mail || phone || x.len() > 1 && x == y || x.len() == 1 && x == y && (a.phones.is_empty() && a.mails.is_empty() || b.phones.is_empty() && b.mails.is_empty())
}
/// Os grupos de prováveis repetidos, pelas posições em `all`. Dentro de cada um, todos combinam com todos.
pub fn find(all: &[Rc<Card>]) -> Vec<Vec<usize>> {
    let mut by: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, c) in all.iter().enumerate().filter(|c| c.1.gone.is_none()) {
        let mut keys: Vec<String> = c.mails.iter().map(|e| format!("@{}", e.text().trim().to_lowercase())).collect();
        keys.extend(c.phones.iter().map(|e| number(e.text())).filter(|n| !n.is_empty()).map(|n| n[n.len().saturating_sub(8)..].to_string()));
        keys.push(format!("={}", words(c).join(" ")));
        keys.sort();
        keys.dedup();
        for k in keys.into_iter().filter(|k| k.len() > 1) {
            by.entry(k).or_default().push(i);
        }
    }
    let mut near: HashMap<usize, Vec<usize>> = HashMap::new();
    for v in by.values() {
        // O telefone geral de uma empresa, em centenas de contatos, não diz quem é quem.
        for (n, a) in v.iter().enumerate().take(200) {
            for b in v[n + 1..].iter().take(200) {
                near.entry(*a).or_default().push(*b);
            }
        }
    }
    let mut used = vec![false; all.len()];
    let mut out = vec![];
    for i in 0..all.len() {
        let Some(v) = near.get_mut(&i).filter(|_| !used[i]) else { continue };
        v.sort();
        v.dedup();
        let mut set = vec![i];
        for j in v.iter().copied() {
            if !used[j] && set.iter().all(|k| twins(&all[*k], &all[j])) {
                set.push(j);
            }
        }
        if set.len() > 1 {
            set.iter().for_each(|i| used[*i] = true);
            out.push(set);
        }
    }
    out
}
fn wealth(c: &Card) -> usize {
    c.phones.len() + c.mails.len() + c.places.len() + c.sites.len() + c.photo.is_some() as usize * 2 + c.born.is_some() as usize + !c.org.is_empty() as usize + !c.role.is_empty() as usize + !c.note.is_empty() as usize + words(c).len()
}
/// Um contato com tudo o que os outros tinham. O mais completo manda; o que não cabe vai para as notas.
pub fn join(v: &[Rc<Card>]) -> Card {
    let mut v: Vec<&Rc<Card>> = v.iter().collect();
    v.sort_by_key(|c| std::cmp::Reverse(wealth(c)));
    let Some((first, others)) = v.split_first() else { return Card::default() };
    let mut c: Card = (***first).clone();
    let mut notes: Vec<String> = vec![];
    fn add(to: &mut Vec<Entry>, from: &[Entry], same: impl Fn(&Entry, &Entry) -> bool) {
        for e in from {
            match to.iter_mut().find(|t| same(t, e)) {
                Some(t) => {
                    // Fica o número mais completo (o zero da operadora não conta), e um rótulo de verdade.
                    let full = |e: &Entry| digits(e.text()).trim_start_matches('0').len();
                    if e.parts.len() == 1 && full(e) > full(t) && !e.text().contains('@') {
                        t.parts = e.parts.clone();
                    }
                    if t.label().is_empty() && !e.label().is_empty() {
                        t.set_label(e.label());
                    }
                }
                None => to.push(e.clone()),
            }
        }
    }
    for (n, o) in others.iter().enumerate() {
        let o = &apart(o, n + 2);
        if words(o).len() > words(&c).len() {
            (c.name, c.full) = (o.name.clone(), o.full.clone());
        }
        let mut keep = |mine: &mut String, theirs: &String, what: &str| {
            if mine.trim().is_empty() {
                *mine = theirs.clone();
            } else if !theirs.trim().is_empty() && plain(mine) != plain(theirs) {
                notes.push(format!("{what}: {theirs}"));
            }
        };
        if c.org.is_empty() {
            c.unit = o.unit.clone();
        }
        keep(&mut c.org, &o.org, tr!("Empresa"));
        keep(&mut c.role, &o.role, tr!("Cargo"));
        if !o.note.trim().is_empty() && !c.note.contains(o.note.trim()) {
            c.note = if c.note.is_empty() { o.note.clone() } else { format!("{}\n{}", c.note, o.note) };
        }
        add(&mut c.phones, &o.phones, |a, b| same_number(a.text(), b.text()) || a.text().trim() == b.text().trim());
        add(&mut c.mails, &o.mails, |a, b| a.text().trim().eq_ignore_ascii_case(b.text().trim()));
        add(&mut c.sites, &o.sites, |a, b| bare(a.text()) == bare(b.text()));
        add(&mut c.places, &o.places, |a, b| plain(&a.line()) == plain(&b.line()));
        c.born = match (c.born, o.born) {
            (Some(a), Some(b)) if a.year.is_none() => Some(crate::time::Born { year: b.year, ..a }),
            (a, b) => a.or(b),
        };
        c.photo = c.photo.or_else(|| o.photo.clone());
        c.star |= o.star;
        for g in &o.groups {
            if !c.groups.contains(g) {
                c.groups.push(g.clone());
            }
        }
        c.apart.extend(o.apart.iter().filter(|a| !c.apart.contains(a)).cloned().collect::<Vec<_>>());
        for l in &o.rest {
            if rest_name(l) != "REV" && !c.rest.contains(l) {
                c.rest.push(l.clone());
            }
        }
    }
    c.rest.retain(|l| rest_name(l) != "REV");
    for n in notes {
        if !c.note.contains(&n) {
            c.note = if c.note.is_empty() { n } else { format!("{}\n{n}", c.note) };
        }
    }
    c
}
/// Se `a` já tem tudo o que `b` traz.
pub fn holds(a: &Rc<Card>, b: &Rc<Card>) -> bool {
    let old = |c: &Card| {
        let mut c = c.clone();
        c.rest.retain(|l| rest_name(l) != "REV");
        // A foto que vem de fora encolhe, e o nome do grupo de linhas é só daquele arquivo.
        (c.photo, c.star) = (None, false);
        c
    };
    let (x, y) = (Rc::new(old(a)), Rc::new(Card { apart: vec![], ..old(b) }));
    let plus = b.photo.is_some() && a.photo.is_none() || b.star && !a.star;
    !plus && join(&[x.clone(), y]) == *x
}
/// Os dois podem ter um "item1", cada um com o seu rótulo: os deste ganham outro nome.
fn apart(c: &Card, n: usize) -> Card {
    let mut c = c.clone();
    for e in c.phones.iter_mut().chain(&mut c.mails).chain(&mut c.places).chain(&mut c.sites).filter(|e| !e.group.is_empty()) {
        e.group = format!("{}-{n}", e.group);
    }
    for l in &mut c.rest {
        if let Some((g, r)) = l.split_once('.').filter(|x| !x.0.contains([':', ';'])) {
            *l = format!("{g}-{n}.{r}");
        }
    }
    c
}
fn bare(s: &str) -> String {
    let s = s.trim().to_lowercase();
    let s = s.split_once("://").map_or(s.as_str(), |x| x.1);
    s.strip_prefix("www.").unwrap_or(s).trim_end_matches('/').into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::Born;
    fn one(id: &str, name: &str, phones: &[&str], mails: &[&str]) -> Card {
        let (a, b) = name.split_once(' ').unwrap_or((name, ""));
        Card { id: id.into(), full: name.into(), name: [b, a, "", "", ""].map(String::from), phones: phones.iter().map(|p| Entry::new("", p)).collect(), mails: mails.iter().map(|p| Entry::new("", p)).collect(), ..Default::default() }
    }
    fn groups(v: Vec<Card>) -> Vec<Vec<usize>> {
        find(&v.into_iter().map(Rc::new).collect::<Vec<_>>())
    }
    #[test]
    fn numeros_iguais() {
        for (a, b) in [("+55 (11) 95555-0101", "011 95555-0101"), ("11 95555-0101", "11 5555-0101"), ("95555-0101", "+55 11 95555-0101"), ("190", "190")] {
            assert!(same_number(a, b) && same_number(b, a), "{a} {b}");
        }
        for (a, b) in [("11 95555-0101", "21 95555-0101"), ("190", "5555-0190"), ("", ""), ("11 5555-0101", "11 5555-0102")] {
            assert!(!same_number(a, b), "{a} {b}");
        }
    }
    #[test]
    fn quem_parece_repetido() {
        // O mesmo telefone, e um nome que cabe no outro.
        assert_eq!(groups(vec![one("a", "Ana Souza", &["11 95555-0101"], &[]), one("b", "Bia", &["5555-0102"], &[]), one("c", "Ana", &["+5511955550101"], &[])]), [[0, 2]]);
        // Uma família com o mesmo telefone não é uma pessoa só.
        assert!(groups(vec![one("a", "Ana Souza", &["5555-0101"], &[]), one("b", "Bruno Souza", &["5555-0101"], &[])]).is_empty());
        assert_eq!(groups(vec![one("a", "José Reis", &[], &["Ze@example.com"]), one("b", "Jose dos Reis", &["1"], &["ze@example.com "])]), [[0, 1]]);
        assert_eq!(groups(vec![one("a", "José Reis", &["1"], &[]), one("b", "JOSE REIS", &["2"], &[])]), [[0, 1]]);
        // Só o primeiro nome igual, com dados diferentes, não basta.
        assert!(groups(vec![one("a", "Ana", &["1"], &[]), one("b", "Ana", &["2"], &[])]).is_empty());
        // "Ana" combina com as duas, mas as duas não combinam entre si.
        assert_eq!(groups(vec![one("a", "Ana Souza", &["5555-0101"], &[]), one("b", "Ana", &["5555-0101"], &[]), one("c", "Ana Lima", &["5555-0101"], &[])]), [[0, 1]]);
        // Aniversários diferentes, na lixeira, ou já separados pela pessoa.
        let v = |go: fn(&mut Card, &mut Card)| {
            let (mut a, mut b) = (one("a", "Ana Souza", &["1"], &[]), one("b", "Ana Souza", &["1"], &[]));
            go(&mut a, &mut b);
            groups(vec![a, b]).len()
        };
        assert_eq!(v(|_, _| {}), 1);
        assert_eq!(v(|a, b| (a.born, b.born) = (Born::new(Some(1980), 1, 2), Born::new(None, 1, 2))), 1);
        assert_eq!(v(|a, b| (a.born, b.born) = (Born::new(Some(1980), 1, 2), Born::new(Some(2010), 1, 2))), 0);
        assert_eq!(v(|a, _| a.gone = Some(1)), 0);
        assert_eq!(v(|a, _| a.apart.push("b".into())), 0);
        // Muitos com o mesmo número não travam.
        let t = std::time::Instant::now();
        groups((0..20_000).map(|i| one(&i.to_string(), &format!("Pessoa{i} Silva"), &["11 5555-0100", &format!("{}", 20_000_000 + i)], &[])).collect());
        assert!(t.elapsed().as_secs() < 20);
    }
    #[test]
    fn juntar_nao_perde() {
        let mut a = one("a", "Ana", &["95555-0101"], &["ana@example.com"]);
        (a.org, a.note, a.star, a.rest) = ("Sol".into(), "irmã da Bia".into(), true, vec!["REV:1".into(), "X-A:1".into()]);
        let mut b = one("b", "Ana Maria Souza", &["+55 11 95555-0101", "5555-0102"], &["ANA@example.com", "am@example.com"]);
        (b.org, b.role, b.groups, b.rest) = ("Lua".into(), "Chefe".into(), vec!["Clube".into()], vec!["X-A:1".into(), "X-B:2".into()]);
        b.phones[0].set_label("CELL");
        b.sites = vec![Entry::new("", "https://www.example.com/")];
        b.born = Born::new(None, 1, 2);
        a.born = Born::new(Some(1980), 1, 2);
        a.sites = vec![Entry::new("", "example.com")];
        let c = join(&[Rc::new(a), Rc::new(b)]);
        assert_eq!((c.id.as_str(), c.full.as_str(), c.org.as_str(), c.role.as_str(), c.star), ("b", "Ana Maria Souza", "Lua", "Chefe", true));
        assert_eq!(c.phones.iter().map(|e| (e.label(), e.text())).collect::<Vec<_>>(), [("CELL", "+55 11 95555-0101"), ("", "5555-0102")]);
        assert_eq!((c.mails.len(), c.sites.len(), c.groups.len(), c.born), (2, 1, 1, Born::new(Some(1980), 1, 2)));
        assert!(c.note.contains("irmã da Bia") && c.note.contains("Sol"));
        assert_eq!(c.rest, ["X-A:1", "X-B:2"]);
        // O rótulo de cada um continua sendo o dele.
        let own = |id: &str, l: &str, p: &str| {
            let mut c = one(id, "Ana Souza", &[p], &[]);
            (c.phones[0].group, c.phones[0].own, c.rest) = ("item1".into(), l.into(), vec![format!("item1.X-Z:{l}")]);
            Rc::new(c)
        };
        let c = join(&[own("a", "Praia", "1"), own("b", "Sítio", "2")]);
        let (v, _) = crate::card::read(crate::card::write(&[Rc::new(c)], true).as_bytes());
        assert_eq!(v[0].phones.iter().map(|e| e.label()).collect::<Vec<_>>(), ["Praia", "Sítio"]);
        assert_eq!(v[0].rest, ["item1.X-Z:Praia", "item1-2.X-Z:Sítio"]);
        assert_eq!(join(&[]), Card::default());
        // Trazer de novo o mesmo arquivo não traz nada; um dado a mais, traz.
        let (a, mut b) = (one("a", "Ana Souza", &["11 5555-0101", "5555-0102"], &["ana@example.com"]), one("", "Ana Souza", &["5555-0101"], &[]));
        assert!(holds(&Rc::new(a.clone()), &Rc::new(b.clone())) && holds(&Rc::new(a.clone()), &Rc::new(a.clone())));
        b.role = "Chefe".into();
        assert!(!holds(&Rc::new(a), &Rc::new(b)));
    }
}
