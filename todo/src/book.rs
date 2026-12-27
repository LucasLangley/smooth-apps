//! As listas e as tarefas, o arquivo delas, e as contas de repetir e de avisar.
use crate::time::{civil, day, month_day, month_len, weekday, DAY};
use smooth_base::{files, lock};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use windows::core::HSTRING;
use windows::Data::Json::{JsonObject, JsonValueType};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Rule {
    Day,
    Work,
    Week,
    Month,
    Year,
}
pub const RULES: [(Rule, &str); 5] = [(Rule::Day, "dia"), (Rule::Work, "dias uteis"), (Rule::Week, "semana"), (Rule::Month, "mes"), (Rule::Year, "ano")];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Step {
    pub text: String,
    pub done: bool,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Task {
    pub id: u64,
    pub text: String,
    /// Zero é nenhuma: aparece só em Todas.
    pub list: u64,
    /// Quando foi feita, em minutos desde 1970 no relógio daqui.
    pub done: Option<i64>,
    pub star: bool,
    pub day: Option<i64>,
    /// Minutos do dia. Com hora, avisa.
    pub time: Option<i64>,
    pub rule: Option<Rule>,
    /// O dia do mês que se escolheu: 31 volta a ser 31 depois de fevereiro.
    pub dom: u32,
    /// O dia em que a pessoa a pôs em Meu dia.
    pub mine: Option<i64>,
    pub note: String,
    pub steps: Vec<Step>,
}
impl Task {
    pub fn set_day(&mut self, d: Option<i64>) {
        self.day = d;
        match d {
            Some(d) => self.dom = civil(d).2,
            None => (self.time, self.rule, self.dom) = (None, None, 0),
        }
        self.fix();
    }
    pub fn set_time(&mut self, t: Option<i64>, now: i64) {
        self.time = t;
        if let (Some(t), None) = (t, self.day) {
            self.set_day(Some(now.div_euclid(DAY) + (t <= now.rem_euclid(DAY)) as i64));
        }
    }
    pub fn set_rule(&mut self, r: Option<Rule>, today: i64) {
        self.rule = r;
        if r.is_some() && self.day.is_none() {
            self.set_day(Some(today));
        }
        self.fix();
    }
    /// "Dias úteis" nunca começa num sábado.
    fn fix(&mut self) {
        if let (Some(Rule::Work), Some(d)) = (self.rule, self.day) {
            self.day = Some(work(d));
        }
    }
    /// Hora do aviso, se há um por dar.
    pub fn alert(&self) -> Option<i64> {
        self.done.is_none().then_some(self.day? * DAY + self.time?)
    }
    pub fn late(&self, now: i64) -> bool {
        self.done.is_none() && self.day.is_some_and(|d| d * DAY + self.time.unwrap_or(DAY - 1) < now)
    }
    /// Está em Meu dia: porque a puseram lá, ou porque a data chegou.
    pub fn today(&self, today: i64) -> bool {
        match self.done {
            Some(t) => t.div_euclid(DAY) == today && (self.mine == Some(today) || self.day.is_some_and(|d| d <= today)),
            None => self.mine == Some(today) || self.day.is_some_and(|d| d <= today),
        }
    }
    pub fn has(&self, q: &str) -> bool {
        let t = files::plain(&format!("{} {} {}", self.text, self.note, self.steps.iter().map(|s| s.text.as_str()).collect::<Vec<_>>().join(" ")));
        q.split_whitespace().all(|w| t.contains(w))
    }
}
fn work(d: i64) -> i64 {
    if weekday(d) > 4 { d + 7 - weekday(d) } else { d }
}
/// A próxima vez depois de `d`, que não caia no passado.
pub fn again(r: Rule, d: i64, dom: u32, today: i64) -> i64 {
    let from = (d + 1).max(today);
    match r {
        Rule::Day => from,
        Rule::Work => work(from),
        Rule::Week => from + (d - from).rem_euclid(7),
        Rule::Month | Rule::Year => {
            let step = if r == Rule::Year { 12 } else { 1 };
            let ((y, m, _), (y2, m2, _)) = (civil(d), civil(from));
            let gone = ((y2 - y) * 12 + m2 as i32 - m as i32) / step;
            (gone..).map(|n| month_day(d, n * step, dom.max(1))).find(|x| *x >= from).unwrap_or(from)
        }
    }
}
/// Qual é o próximo aviso depois de `after`: a hora e de quem. Na mesma hora, um de cada vez.
pub fn next(all: &[Task], after: (i64, u64)) -> Option<(i64, u64)> {
    all.iter().filter_map(|t| Some((t.alert()?, t.id))).filter(|a| *a > after).min()
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Book {
    pub lists: Vec<(u64, String)>,
    /// Na ordem em que aparecem.
    pub tasks: Vec<Task>,
}
impl Book {
    pub fn id(&self) -> u64 {
        self.lists.iter().map(|l| l.0).chain(self.tasks.iter().map(|t| t.id)).max().unwrap_or(0) + 1
    }
    pub fn at(&self, id: u64) -> Option<&Task> {
        self.tasks.iter().find(|t| t.id == id)
    }
    pub fn edit(&mut self, id: u64, go: impl FnOnce(&mut Task)) {
        if let Some(t) = self.tasks.iter_mut().find(|t| t.id == id) {
            go(t);
        }
    }
    /// Feita: a que se repete deixa uma cópia feita e segue para a próxima vez.
    pub fn finish(&mut self, id: u64, now: i64) {
        let copy = self.id();
        let Some(i) = self.tasks.iter().position(|t| t.id == id && t.done.is_none()) else { return };
        let t = &mut self.tasks[i];
        let (Some(r), Some(d)) = (t.rule, t.day) else {
            t.done = Some(now);
            return;
        };
        let old = Task { id: copy, done: Some(now), rule: None, ..t.clone() };
        t.day = Some(again(r, d, t.dom, now.div_euclid(DAY)));
        t.mine = None;
        t.steps.iter_mut().for_each(|s| s.done = false);
        self.tasks.insert(i + 1, old);
    }
    /// Põe a tarefa antes de outra, ou depois da última que se vê.
    pub fn shift(&mut self, id: u64, before: Option<u64>, last: Option<u64>) {
        let Some(i) = self.tasks.iter().position(|t| t.id == id).filter(|_| before != Some(id)) else { return };
        let t = self.tasks.remove(i);
        let of = |x: Option<u64>| self.tasks.iter().position(|t| Some(t.id) == x);
        let to = of(before).or(of(last).map(|n| n + 1)).unwrap_or(i);
        self.tasks.insert(to, t);
    }

    pub fn write(&self) -> String {
        let mut o = String::from("{\n\"versao\": 1,\n\"listas\": [");
        let sep = |o: &mut String, i: usize| o.push_str(if i > 0 { ",\n  " } else { "\n  " });
        for (i, (id, name)) in self.lists.iter().enumerate() {
            sep(&mut o, i);
            o += &format!("{{\"id\": {id}, \"nome\": {}}}", quote(name));
        }
        o += "\n],\n\"tarefas\": [";
        for (i, t) in self.tasks.iter().enumerate() {
            sep(&mut o, i);
            o += &format!("{{\"id\": {}, \"texto\": {}", t.id, quote(&t.text));
            let mut put = |k: &str, v: Option<String>| {
                if let Some(v) = v {
                    o += &format!(", \"{k}\": {v}");
                }
            };
            put("lista", (t.list > 0).then(|| t.list.to_string()));
            put("feita", t.done.map(|d| quote(&format!("{} {}", iso(d.div_euclid(DAY)), crate::time::clock(d)))));
            put("importante", t.star.then(|| "true".into()));
            put("dia", t.day.map(|d| quote(&iso(d))));
            put("hora", t.time.map(|h| quote(&crate::time::clock(h))));
            put("repete", t.rule.and_then(|r| RULES.iter().find(|x| x.0 == r)).map(|r| quote(r.1)));
            put("dia_do_mes", (t.dom > 0).then(|| t.dom.to_string()));
            put("meu_dia", t.mine.map(|d| quote(&iso(d))));
            put("anotacao", (!t.note.is_empty()).then(|| quote(&t.note)));
            put("passos", (!t.steps.is_empty()).then(|| format!("[{}]", t.steps.iter().map(|s| format!("{{\"texto\": {}, \"feito\": {}}}", quote(&s.text), s.done)).collect::<Vec<_>>().join(", "))));
            o.push('}');
        }
        o + "\n]\n}\n"
    }
    /// Tudo ou nada: um arquivo que se entende pela metade não pode ser gravado de volta.
    pub fn read(s: &str) -> Option<Book> {
        let o = JsonObject::Parse(&HSTRING::from(s.trim_start_matches('\u{feff}'))).ok()?;
        if num(&o, "versao")?? != 1 {
            return None;
        }
        let mut b = Book::default();
        for l in list(&o, "listas")?? {
            b.lists.push((num(&l, "id")??, text(&l, "nome")??));
        }
        for t in list(&o, "tarefas")?? {
            let when = |k: &str| -> Option<Option<i64>> { text(&t, k)?.map_or(Some(None), |s| from_iso(&s).map(Some)) };
            let done = match text(&t, "feita")? {
                Some(s) => Some(from_iso(s.get(..10)?)? * DAY + crate::time::read_time(s.get(11..)?)?),
                None => None,
            };
            b.tasks.push(Task {
                id: num(&t, "id")??,
                text: text(&t, "texto")??,
                list: num(&t, "lista")?.unwrap_or(0),
                done,
                star: flag(&t, "importante")?,
                day: when("dia")?,
                time: text(&t, "hora")?.map_or(Some(None), |s| crate::time::read_time(&s).map(Some))?,
                rule: text(&t, "repete")?.map_or(Some(None), |s| RULES.iter().find(|r| r.1 == s).map(|r| Some(r.0)))?,
                dom: num(&t, "dia_do_mes")?.unwrap_or(0).min(31) as u32,
                mine: when("meu_dia")?,
                note: text(&t, "anotacao")?.unwrap_or_default(),
                steps: match list(&t, "passos")? {
                    Some(v) => v.iter().map(|s| Some(Step { text: text(s, "texto")??, done: flag(s, "feito")? })).collect::<Option<_>>()?,
                    None => vec![],
                },
            });
        }
        // Números repetidos fariam mexer em duas de uma vez.
        let mut seen = std::collections::HashSet::new();
        b.lists.iter().map(|l| l.0).chain(b.tasks.iter().map(|t| t.id)).all(|i| i > 0 && seen.insert(i)).then_some(b)
    }
}
fn quote(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' | '\\' => o.extend(['\\', c]),
            '\n' => o += "\\n",
            c if c.is_control() => o += &format!("\\u{:04x}", c as u32),
            c => o.push(c),
        }
    }
    o + "\""
}
fn iso(d: i64) -> String {
    let (y, m, k) = civil(d);
    format!("{y:04}-{m:02}-{k:02}")
}
fn from_iso(s: &str) -> Option<i64> {
    let v: Vec<u32> = s.split('-').map(|p| p.parse().ok()).collect::<Option<_>>()?;
    let [y, m, d] = v[..] else { return None };
    ((1..=9999).contains(&y) && (1..=12).contains(&m) && (1..=month_len(y as i32, m)).contains(&d)).then(|| day(y as i32, m, d))
}
/// `None` é um campo do tipo errado; `Some(None)`, um que não está lá.
fn field(o: &JsonObject, k: &str, kind: JsonValueType) -> Option<Option<HSTRING>> {
    let k = HSTRING::from(k);
    if !o.HasKey(&k).ok()? {
        return Some(None);
    }
    (o.GetNamedValue(&k).ok()?.ValueType().ok()? == kind).then_some(Some(k))
}
fn text(o: &JsonObject, k: &str) -> Option<Option<String>> {
    match field(o, k, JsonValueType::String)? {
        Some(k) => Some(Some(o.GetNamedString(&k).ok()?.to_string())),
        None => Some(None),
    }
}
fn num(o: &JsonObject, k: &str) -> Option<Option<u64>> {
    match field(o, k, JsonValueType::Number)? {
        Some(k) => {
            let n = o.GetNamedNumber(&k).ok()?;
            (n >= 0.0 && n.fract() == 0.0 && n < 9e15).then_some(Some(n as u64))
        }
        None => Some(None),
    }
}
fn flag(o: &JsonObject, k: &str) -> Option<bool> {
    match field(o, k, JsonValueType::Boolean)? {
        Some(k) => o.GetNamedBoolean(&k).ok(),
        None => Some(false),
    }
}
fn list(o: &JsonObject, k: &str) -> Option<Option<Vec<JsonObject>>> {
    match field(o, k, JsonValueType::Array)? {
        Some(k) => {
            let a = o.GetNamedArray(&k).ok()?;
            Some(Some((0..a.Size().ok()?).map(|i| a.GetObjectAt(i).ok()).collect::<Option<_>>()?))
        }
        None => Some(None),
    }
}

pub fn file(dir: &Path) -> PathBuf {
    dir.join("tarefas.json")
}
pub fn before(dir: &Path) -> PathBuf {
    dir.join("tarefas.anterior.json")
}
#[derive(Debug, PartialEq)]
pub enum How {
    Good,
    /// Não se entendia: ficou guardado à parte. `true` se a cópia do dia anterior serviu.
    Broken(bool),
    /// Nem deu para ler: gravar por cima perderia o que há lá.
    Shut,
}
pub fn load(dir: &Path) -> (Book, How) {
    let f = file(dir);
    let mut tries = 0;
    let b = loop {
        match std::fs::read(&f) {
            Ok(b) => break b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (Book::default(), How::Good),
            // Um antivírus ou uma cópia de segurança solta logo.
            Err(_) if tries < 15 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(_) => return (Book::default(), How::Shut),
        }
    };
    let read = |b: &[u8]| std::str::from_utf8(b).ok().and_then(Book::read);
    if let Some(b) = read(&b) {
        return (b, How::Good);
    }
    let n = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_millis());
    if std::fs::rename(&f, dir.join(format!("tarefas.ilegivel-{n}.json"))).is_err() {
        return (Book::default(), How::Shut);
    }
    let old = std::fs::read(before(dir)).ok().and_then(|b| read(&b));
    let ok = old.is_some();
    (old.unwrap_or_default(), How::Broken(ok))
}
/// Antes da primeira gravação do dia, o que havia vira a cópia do dia anterior.
pub fn save(dir: &Path, b: &Book, now: i64) -> bool {
    let f = file(dir);
    if let Ok(t) = std::fs::metadata(&f).and_then(|m| m.modified()) {
        let age = SystemTime::now().duration_since(t).unwrap_or_default().as_secs() as i64 / 60;
        if (now - age).div_euclid(DAY) < now.div_euclid(DAY) {
            if let Ok(b) = std::fs::read(&f) {
                lock::swap(&before(dir), &b);
            }
        }
    }
    lock::swap(&f, b.write().as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn temp(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("smooth-todo-{n}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }
    fn full() -> Book {
        let t = Task { id: 3, text: "Pagar \"luz\" \\ água\t😀".into(), list: 1, star: true, day: Some(day(2027, 1, 31)), time: Some(870), rule: Some(Rule::Month), dom: 31, mine: Some(day(2026, 12, 27)), note: "linha 1\nlinha 2\u{1}".into(), steps: vec![Step { text: "um".into(), done: true }, Step { text: "dois".into(), done: false }], done: None };
        Book { lists: vec![(1, "Casa".into()), (2, "Compras, \"etc\"".into())], tasks: vec![t, Task { id: 4, text: "feita".into(), done: Some(day(2026, 12, 26) * DAY + 61), ..Task::default() }] }
    }
    #[test]
    fn vai_e_volta() {
        let d = temp("ida");
        assert_eq!(load(&d), (Book::default(), How::Good));
        for b in [Book::default(), full()] {
            assert_eq!(Book::read(&b.write()), Some(b.clone()));
            assert!(save(&d, &b, crate::time::now()));
            assert_eq!(load(&d), (b, How::Good));
        }
        // Gravar duas vezes no mesmo dia não mexe na cópia.
        assert!(!before(&d).exists());
        std::fs::remove_dir_all(&d).unwrap();
    }
    #[test]
    fn a_copia_do_dia_anterior() {
        let d = temp("copia");
        let now = crate::time::now();
        assert!(save(&d, &full(), now));
        // Como se tivesse sido ontem.
        std::fs::File::options().write(true).open(file(&d)).unwrap().set_modified(SystemTime::now() - Duration::from_secs(86400)).unwrap();
        assert!(save(&d, &Book::default(), now));
        assert_eq!(Book::read(&std::fs::read_to_string(before(&d)).unwrap()), Some(full()));
        assert_eq!(load(&d).0, Book::default());
        std::fs::remove_dir_all(&d).unwrap();
    }
    #[test]
    fn arquivo_estragado_fica_guardado() {
        let d = temp("ruim");
        std::fs::create_dir_all(&d).unwrap();
        let aside = || std::fs::read_dir(&d).unwrap().flatten().filter(|f| f.file_name().to_string_lossy().starts_with("tarefas.ilegivel-")).map(|f| std::fs::read(f.path()).unwrap()).collect::<Vec<_>>();
        std::fs::write(file(&d), b"{\"versao\": 1, \"tar\xff").unwrap();
        assert_eq!(load(&d), (Book::default(), How::Broken(false)));
        assert_eq!(aside(), [b"{\"versao\": 1, \"tar\xff"]);
        // Com a cópia de antes, volta o que ela tem.
        std::fs::write(before(&d), full().write()).unwrap();
        std::fs::write(file(&d), "").unwrap();
        assert_eq!(load(&d), (full(), How::Broken(true)));
        assert_eq!(aside().len(), 2);
        std::fs::remove_dir_all(&d).unwrap();
    }
    #[test]
    fn so_aceita_o_que_entende_inteiro() {
        let t = |s: &str| format!("{{\"versao\": 1, \"listas\": [], \"tarefas\": [{s}]}}");
        assert!(Book::read(&t("{\"id\": 1, \"texto\": \"a\", \"outra_coisa\": 5}")).is_some());
        for s in ["{\"id\": 1}", "{\"texto\": \"a\"}", "5", "{\"id\": 1, \"texto\": \"a\", \"dia\": \"2026-02-30\"}", "{\"id\": 1, \"texto\": \"a\", \"dia\": 3}", "{\"id\": 1, \"texto\": \"a\", \"repete\": \"lua\"}", "{\"id\": 1, \"texto\": \"a\"}, {\"id\": 1, \"texto\": \"b\"}", "{\"id\": 1, \"texto\": \"a\", \"passos\": [{}]}"] {
            assert_eq!(Book::read(&t(s)), None, "{s}");
        }
        assert_eq!(Book::read("{\"versao\": 2, \"listas\": [], \"tarefas\": []}"), None);
        assert_eq!(Book::read("[]"), None);
    }
    #[test]
    fn a_proxima_vez() {
        let d = |y, m, k| day(y, m, k);
        // 27/12/2026 é domingo.
        let t = d(2026, 12, 27);
        assert_eq!(again(Rule::Day, t, 0, t), t + 1);
        assert_eq!(again(Rule::Day, t - 9, 0, t), t);
        assert_eq!(again(Rule::Work, d(2026, 12, 25), 0, t - 2), d(2026, 12, 28));
        assert_eq!(again(Rule::Week, t, 0, t), t + 7);
        // Atrasada: a mesma segunda-feira, sem ficar no passado.
        assert_eq!(again(Rule::Week, d(2026, 12, 7), 0, t), d(2026, 12, 28));
        assert_eq!(again(Rule::Month, d(2027, 1, 31), 31, t), d(2027, 2, 28));
        assert_eq!(again(Rule::Month, d(2027, 2, 28), 31, t), d(2027, 3, 31));
        assert_eq!(again(Rule::Month, d(2026, 3, 5), 5, t), d(2027, 1, 5));
        assert_eq!(again(Rule::Month, d(2026, 3, 27), 27, t), t);
        assert_eq!(again(Rule::Year, d(2024, 2, 29), 29, t), d(2027, 2, 28));
        assert_eq!(again(Rule::Year, d(2027, 2, 28), 29, d(2027, 2, 28)), d(2028, 2, 29));
    }
    #[test]
    fn feita_e_que_se_repete() {
        let now = day(2027, 1, 31) * DAY + 900;
        let mut b = full();
        b.finish(3, now);
        assert_eq!((b.tasks.len(), b.tasks[0].id, b.tasks[0].day, b.tasks[0].done), (3, 3, Some(day(2027, 2, 28)), None));
        assert!(!b.tasks[0].steps[0].done && b.tasks[0].time == Some(870));
        assert_eq!((b.tasks[1].id, b.tasks[1].done, b.tasks[1].rule, b.tasks[1].steps[0].done), (5, Some(now), None, true));
        b.edit(3, |t| t.set_rule(None, 0));
        b.finish(3, now);
        assert_eq!((b.tasks.len(), b.tasks[0].done), (3, Some(now)));
    }
    #[test]
    fn o_proximo_aviso() {
        let t = |id, d, h: Option<i64>| Task { id, day: Some(d), time: h, ..Task::default() };
        let all = [t(1, 10, Some(600)), t(2, 10, None), t(3, 10, Some(600)), t(4, 11, Some(0)), Task { done: Some(5), ..t(5, 10, Some(700)) }, Task { id: 6, ..Task::default() }];
        let mut got = vec![];
        let mut at = (10 * DAY, u64::MAX);
        while let Some(n) = next(&all, at) {
            got.push(n);
            at = n;
        }
        assert_eq!(got, [(10 * DAY + 600, 1), (10 * DAY + 600, 3), (11 * DAY, 4)]);
        assert_eq!(next(&all, (10 * DAY + 600, u64::MAX)), Some((11 * DAY, 4)));
        assert_eq!(next(&[], (0, 0)), None);
    }
    #[test]
    fn datas_de_uma_tarefa() {
        let sun = day(2026, 12, 27);
        let mut t = Task::default();
        t.set_time(Some(480), sun * DAY + 600);
        assert_eq!((t.day, t.dom), (Some(sun + 1), 28));
        assert!(!t.late(sun * DAY + 600) && t.late((sun + 1) * DAY + 481));
        t.set_day(Some(sun));
        t.set_rule(Some(Rule::Work), sun);
        assert_eq!(t.day, Some(sun + 1));
        t.set_day(None);
        assert_eq!((t.time, t.rule), (None, None));
        assert!(!t.today(sun));
        t.mine = Some(sun);
        assert!(t.today(sun) && !t.today(sun + 1));
    }
    #[test]
    fn mudar_a_ordem() {
        let mut b = Book { tasks: (1..=4).map(|id| Task { id, ..Task::default() }).collect(), ..Book::default() };
        let ids = |b: &Book| b.tasks.iter().map(|t| t.id).collect::<Vec<_>>();
        b.shift(4, Some(2), Some(3));
        assert_eq!(ids(&b), [1, 4, 2, 3]);
        b.shift(1, None, Some(2));
        assert_eq!(ids(&b), [4, 2, 1, 3]);
        b.shift(2, Some(2), None);
        b.shift(9, Some(2), None);
        assert_eq!(ids(&b), [4, 2, 1, 3]);
    }
}
