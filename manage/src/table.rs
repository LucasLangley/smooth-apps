//! O que toda página tem em comum: linhas com células, que se procuram e se ordenam.
use smooth_base::files::plain;

/// Como a linha está, para a bolinha da primeira coluna.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Dot {
    #[default]
    None,
    Good,
    Off,
    Warn,
    Bad,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Line {
    /// Como o Windows chama isto; é o que as ações recebem.
    pub id: String,
    /// Linhas do mesmo grupo ficam juntas, sob o nome dele.
    pub group: String,
    pub dot: Dot,
    pub cells: Vec<String>,
    /// Para ordenar pelo valor, e não pelo texto. Vazio: pelo texto.
    pub nums: Vec<u64>,
    /// O que os botões precisam saber: está ligado, está parado…
    pub on: bool,
    pub more: Vec<(&'static str, String)>,
}
impl Line {
    pub fn new(id: impl Into<String>, cells: Vec<String>) -> Line {
        Line { id: id.into(), cells, ..Default::default() }
    }
    pub fn dot(mut self, d: Dot) -> Line {
        self.dot = d;
        self
    }
    pub fn group(mut self, g: impl Into<String>) -> Line {
        self.group = g.into();
        self
    }
    /// Um detalhe; o que está vazio não aparece.
    pub fn with(mut self, what: &'static str, v: impl Into<String>) -> Line {
        let v = v.into();
        if !v.trim().is_empty() {
            self.more.push((what, v));
        }
        self
    }
    fn has(&self, words: &[String]) -> bool {
        let all = plain(&format!("{} {} {} {}", self.cells.join(" "), self.group, self.id, self.more.iter().map(|m| m.1.as_str()).collect::<Vec<_>>().join(" ")));
        words.iter().all(|w| all.contains(w))
    }
}
/// O que aparece na lista, na ordem.
#[derive(Clone, Debug, PartialEq)]
pub enum Seen {
    Head(String, usize),
    Row(usize),
}
pub fn see(all: &[Line], query: &str, sort: Option<(usize, bool)>, grouped: bool, keep: impl Fn(&Line) -> bool) -> Vec<Seen> {
    let words: Vec<String> = plain(query).split_whitespace().map(str::to_string).collect();
    let mut v: Vec<usize> = (0..all.len()).filter(|i| keep(&all[*i]) && all[*i].has(&words)).collect();
    if let Some((c, down)) = sort {
        let text: Vec<String> = all.iter().map(|l| l.cells.get(c).map(|s| plain(s)).unwrap_or_default()).collect();
        v.sort_by(|a, b| {
            let num = |i: usize| all[i].nums.get(c).copied().filter(|_| !all[i].nums.is_empty());
            // O que não tem valor vai para o fim nos dois sentidos.
            let o = text[*a].is_empty().cmp(&text[*b].is_empty());
            let by = num(*a).cmp(&num(*b)).then_with(|| text[*a].cmp(&text[*b]));
            o.then(if down { by.reverse() } else { by })
        });
    }
    if !grouped {
        return v.into_iter().map(Seen::Row).collect();
    }
    let mut names: Vec<&str> = vec![];
    // Os grupos ficam no lugar de sempre; a ordem escolhida vale dentro de cada um.
    let mut in_place = v.clone();
    in_place.sort_unstable();
    for i in &in_place {
        if !names.contains(&all[*i].group.as_str()) {
            names.push(&all[*i].group);
        }
    }
    let mut out = vec![];
    for n in names {
        let mine: Vec<usize> = v.iter().copied().filter(|i| all[*i].group == n).collect();
        out.push(Seen::Head(n.to_string(), mine.len()));
        out.extend(mine.into_iter().map(Seen::Row));
    }
    out
}
/// A lista como texto, para colar numa planilha.
pub fn export(names: &[&str], all: &[Line], seen: &[Seen]) -> String {
    let clean = |s: &str| s.replace(['\t', '\r', '\n'], " ");
    let mut o = names.join("\t") + "\r\n";
    for s in seen {
        match s {
            Seen::Head(n, _) => o += &format!("{}\r\n", clean(n)),
            Seen::Row(i) => o += &(all[*i].cells.iter().map(|c| clean(c)).collect::<Vec<_>>().join("\t") + "\r\n"),
        }
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    fn l(n: &str, g: &str, size: u64) -> Line {
        Line { nums: vec![0, size], ..Line::new(n, vec![n.into(), format!("{size} MB")]).group(g) }
    }
    #[test]
    fn procura_ordena_e_agrupa() {
        let all = [l("Beta", "x", 20), l("alfa", "y", 100), l("Áustria", "x", 3)];
        let r = |v: Vec<Seen>| v.into_iter().map(|s| match s { Seen::Row(i) => all[i].id.clone(), Seen::Head(n, c) => format!("[{n} {c}]") }).collect::<Vec<_>>().join(" ");
        assert_eq!(r(see(&all, "", Some((0, false)), false, |_| true)), "alfa Áustria Beta");
        assert_eq!(r(see(&all, "", Some((1, true)), false, |_| true)), "alfa Beta Áustria");
        assert_eq!(r(see(&all, "aust", None, false, |_| true)), "Áustria");
        assert_eq!(r(see(&all, "x", None, true, |_| true)), "[x 2] Beta Áustria");
        assert_eq!(r(see(&all, "", Some((0, false)), true, |_| true)), "[x 2] Áustria Beta [y 1] alfa");
        assert_eq!(r(see(&all, "", None, true, |l| l.group == "y")), "[y 1] alfa");
        assert_eq!(export(&["Nome", "Tamanho"], &all, &[Seen::Head("x".into(), 1), Seen::Row(0)]), "Nome\tTamanho\r\nx\r\nBeta\t20 MB\r\n");
    }
}
