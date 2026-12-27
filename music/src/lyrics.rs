//! A letra: primeiro a do LRCLIB, que diz a hora de cada verso; sem ela, a do próprio YouTube Music.
use smooth_base::net;
use windows::core::HSTRING;
use windows::Data::Json::{JsonArray, JsonObject, JsonValueType};

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Words {
    /// O segundo em que cada verso é cantado, se alguém contou. Verso vazio: ninguém canta.
    pub lines: Vec<(f64, String)>,
    pub timed: bool,
    pub from: String,
    /// A duração da gravação de que estes tempos são.
    pub len: f64,
}
impl Words {
    pub fn plain(text: &str, from: &str) -> Option<Words> {
        let lines: Vec<_> = text.lines().take(1000).map(|l| (0.0, clean(l))).collect();
        lines.iter().any(|l| !l.1.is_empty()).then(|| Words { lines, timed: false, from: from.into(), len: 0.0 })
    }
    /// Se os tempos servem para o que está tocando: um clipe com introdução tem outros.
    pub fn follows(&self, len: f64) -> bool {
        self.timed && (self.len - len).abs() <= 3.0
    }
    pub fn at(&self, t: f64) -> Option<usize> {
        self.lines.partition_point(|l| l.0 <= t).checked_sub(1)
    }
    /// Quanto falta para o próximo verso.
    pub fn wait(&self, t: f64) -> Option<f64> {
        self.lines.get(self.lines.partition_point(|l| l.0 <= t)).map(|l| l.0 - t)
    }
}
fn clean(s: &str) -> String {
    s.trim().chars().filter(|c| !c.is_control()).take(240).collect()
}
/// `01:23.45`
fn seconds(s: &str) -> Option<f64> {
    let (m, s) = s.split_once(':')?;
    let (m, s): (u32, f64) = (m.trim().parse().ok()?, s.trim().parse().ok()?);
    (0.0..60.0).contains(&s).then_some(m as f64 * 60.0 + s)
}
fn timed(text: &str, len: f64) -> Option<Words> {
    let mut lines = vec![];
    for line in text.lines().take(1000) {
        // Os mesmos versos podem voltar: [00:10.00][00:20.00]De novo
        let (mut rest, mut times) = (line.trim(), vec![]);
        while let Some((t, after)) = rest.strip_prefix('[').and_then(|r| r.split_once(']')) {
            let Some(t) = seconds(t) else { break };
            times.push(t);
            rest = after.trim_start();
        }
        lines.extend(times.into_iter().map(|t| (t, clean(rest))));
    }
    lines.truncate(1000);
    lines.sort_by(|a: &(f64, String), b| a.0.total_cmp(&b.0));
    lines.iter().any(|l| !l.1.is_empty()).then(|| Words { lines, timed: true, from: "LRCLIB".into(), len })
}

/// Os nomes juntos do jeito que o LRCLIB e os outros tocadores escrevem: "A, B & C".
pub fn together(who: &[String]) -> String {
    match who {
        [] => String::new(),
        [a] => a.clone(),
        [a @ .., z] => format!("{} & {z}", a.join(", ")),
    }
}
/// O nome da música sem o que só interessa ao vídeo: "(Clipe Oficial)", "[Official Video]".
pub fn bare(title: &str) -> String {
    let mut out = String::new();
    let mut rest = title;
    while let Some(i) = rest.find(['(', '[']) {
        let end = if rest[i..].starts_with('(') { ')' } else { ']' };
        let Some(j) = rest[i..].find(end) else { break };
        let low = rest[i + 1..i + j].to_lowercase();
        let video = ["official", "oficial", "video", "vídeo", "clipe", "visualizer", "lyric", "letra", "audio", "áudio", "legendado"].iter().any(|w| low.contains(w));
        out.push_str(&rest[..if video { i } else { i + j + 1 }]);
        rest = &rest[i + j + 1..];
        if video {
            out.truncate(out.trim_end().len());
        }
    }
    out.push_str(rest);
    let out = out.trim();
    if out.is_empty() { title.trim().into() } else { out.into() }
}
/// O nome sem nada entre parênteses, para comparar e para procurar.
fn core(title: &str) -> String {
    let s = title.split([' ']).take_while(|w| !w.starts_with(['(', '['])).collect::<Vec<_>>().join(" ");
    if s.is_empty() { title.into() } else { s }
}
fn plainly(s: &str) -> String {
    s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}
fn encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}
fn text(o: &JsonObject, k: &str) -> String {
    let k = HSTRING::from(k);
    match o.GetNamedValue(&k).and_then(|v| v.ValueType()) {
        Ok(JsonValueType::String) => o.GetNamedString(&k).map(|s| s.to_string()).unwrap_or_default(),
        _ => String::new(),
    }
}
struct Found {
    title: String,
    who: String,
    len: f64,
    timed: String,
    plain: String,
}
fn found(o: &JsonObject) -> Found {
    Found { title: text(o, "trackName"), who: text(o, "artistName"), len: o.GetNamedNumber(&HSTRING::from("duration")).unwrap_or(0.0), timed: text(o, "syncedLyrics"), plain: text(o, "plainLyrics") }
}
fn get(url: &str) -> Option<String> {
    net::fetch(url, 2 << 20, |_| true).ok().map(|b| String::from_utf8_lossy(&b).into_owned())
}
/// O nome sem o que é do vídeo e sem os convidados: "Nome (part. Alguém)" e "Nome" são a mesma música.
fn whole(title: &str) -> String {
    let t = bare(title);
    let guest = |i: usize| ["feat.", "feat ", "ft.", "ft ", "part.", "part ", "with ", "com "].iter().any(|w| t[i + 1..].to_lowercase().starts_with(w));
    match t.find(['(', '[']).filter(|i| *i > 0 && guest(*i)) {
        Some(i) => plainly(&t[..i]),
        None => plainly(&t),
    }
}
/// Das respostas, a que é a mesma música: mesmo nome, um dos artistas e, com tempos, a mesma duração. Sem tempos a duração
/// pode ser outra, que é a do clipe, mas aí o nome tem de ser o mesmo por inteiro: "Nome" e "Nome (Outra coisa)" podem ser
/// duas músicas do mesmo artista.
fn choose(all: Vec<Found>, title: &str, who: &[String], len: f64) -> Option<Words> {
    let want = plainly(&core(title));
    let names: Vec<String> = who.iter().map(|w| plainly(w)).filter(|w| !w.is_empty()).collect();
    let mut same: Vec<Found> = all.into_iter().filter(|f| plainly(&core(&f.title)) == want && names.iter().any(|n| plainly(&f.who).contains(n.as_str()))).collect();
    same.sort_by(|a, b| (a.len - len).abs().total_cmp(&(b.len - len).abs()));
    let near = |f: &&Found| (f.len - len).abs() <= 3.0;
    let name = whole(title);
    same.iter().filter(near).find_map(|f| timed(&f.timed, f.len)).or_else(|| same.iter().filter(|f| near(f) || whole(&f.title) == name).find_map(|f| Words::plain(&f.plain, "LRCLIB")))
}
/// Pergunta ao LRCLIB. Vão o nome da música, os artistas e a duração, e mais nada.
pub fn ask(title: &str, who: &[String], len: f64) -> Option<Words> {
    let title = bare(title);
    if title.is_empty() || who.is_empty() || !(20.0..3600.0).contains(&len) {
        return None;
    }
    let exact = |who: &str| {
        let s = get(&format!("https://lrclib.net/api/get?track_name={}&artist_name={}&duration={}", encode(&title), encode(who), len.round() as i64))?;
        let f = found(&JsonObject::Parse(&HSTRING::from(s)).ok()?);
        timed(&f.timed, f.len)
    };
    if let Some(w) = exact(&together(who)) {
        return Some(w);
    }
    let s = get(&format!("https://lrclib.net/api/search?track_name={}&artist_name={}", encode(&core(&title)), encode(&who[0])))?;
    let a = JsonArray::Parse(&HSTRING::from(s)).ok()?;
    choose((0..a.Size().ok()?).filter_map(|i| Some(found(&a.GetObjectAt(i).ok()?))).collect(), &title, who, len)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }
    #[test]
    fn acompanha_a_musica() {
        let w = timed("[ar:Alguém]\n[00:05.50] Um\n[00:10.00][00:20.00]De novo\n[00:12.00]\n[00:75.00]não", 200.0).unwrap();
        assert_eq!((w.at(0.0), w.at(5.5), w.at(13.0), w.at(99.0)), (None, Some(0), Some(2), Some(3)));
        assert_eq!((w.wait(5.0), w.wait(20.0)), (Some(0.5), None));
        assert!(w.follows(202.0) && !w.follows(215.0));
        assert!(timed("a\n[x:y]b", 1.0).is_none() && Words::plain(" \n\n", "").is_none());
    }
    #[test]
    fn nomes_como_o_servico_escreve() {
        assert_eq!(together(&s(&["A"])), "A");
        assert_eq!(together(&s(&["A", "B", "C"])), "A, B & C");
        for (a, b) in [("Trem (Clipe Oficial)", "Trem"), ("Trem (Ao Vivo) [Official Video]", "Trem (Ao Vivo)"), ("(Official Video)", "(Official Video)"), ("Trem (sem fim", "Trem (sem fim"), ("Trem", "Trem")] {
            assert_eq!(bare(a), b);
        }
        assert_eq!(encode("Zé & B"), "Z%C3%A9%20%26%20B");
    }
    #[test]
    fn so_a_mesma_musica() {
        let f = |t: &str, w: &str, len| Found { title: t.into(), who: w.into(), len, timed: "[00:01.00]a".into(), plain: "a".into() };
        let who = s(&["Ana Prado", "Caio"]);
        let pick = |v| choose(v, "Maré Alta", &who, 200.0);
        assert!(pick(vec![f("Outra", "Ana Prado", 200.0), f("Maré Alta", "Alguém", 200.0)]).is_none());
        assert_eq!(pick(vec![f("Maré Alta", "Ana Prado", 230.0), f("Maré alta (feat. Caio)", "ana prado", 201.0)]).unwrap().len, 201.0);
        // Outra gravação: a letra serve, os tempos não.
        assert!(!pick(vec![f("Maré Alta", "Ana Prado", 260.0)]).unwrap().timed);
        assert!(pick(vec![f("Maré Alta (part. Caio)", "Ana Prado", 260.0)]).is_some());
        // Quase o mesmo nome e outra duração: é outra música.
        assert!(pick(vec![f("Maré Alta (Um Filme) - Ondas", "Ana Prado", 205.0), f("Maré Alta, Ondas", "Ana Prado", 200.0), f("Maré Alta (Party)", "Ana Prado", 260.0)]).is_none());
    }
    /// Pergunta de verdade ao LRCLIB: `cargo test -p smooth-music -- --ignored homonima`.
    #[test]
    #[ignore]
    fn homonima_de_verdade() {
        let who = s(&["M4rkim"]);
        assert!(ask("BEELZEBUB", &who, 283.0).is_none(), "a de 2026 não tem letra lá, e a de 2023 é outra");
        assert!(ask("Beelzebub, Moscas", &who, 280.0).unwrap().timed);
    }
}
