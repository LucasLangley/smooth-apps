//! Dados inventados: os programas de teste nunca abrem a página nem mostram a conta de ninguém.
use super::data::quote;
use super::lyrics::Words;
use super::web::Do;
use smooth_base::pic::Image;
use std::cell::RefCell;

const SONGS: [(&str, &str, &str, u32); 14] = [
    ("Maré Alta", "Ana Prado", "Litoral", 214),
    ("Janela Acesa", "Os Vizinhos", "Rua de Baixo", 187),
    ("Trem das Seis e Pouco", "Caio Lemos", "Estação", 243),
    ("Luz de Poste", "Marina Teles", "Noite Curta", 201),
    ("Café sem Pressa", "Trio Varanda", "Domingo", 168),
    ("Quase Setembro", "Ana Prado", "Litoral", 229),
    ("Antena", "Satélite Clube", "Frequência", 195),
    ("Desvio", "Caio Lemos", "Estação", 256),
    ("Chuva no Telhado de Zinco", "Marina Teles", "Noite Curta", 312),
    ("Vento Sul", "Os Vizinhos", "Rua de Baixo", 178),
    ("Órbita", "Satélite Clube", "Frequência", 221),
    ("Bicicleta Azul", "Trio Varanda", "Domingo", 154),
    ("Calendário", "Lia Moura", "Doze", 207),
    ("Sinal Verde", "Lia Moura", "Doze", 190),
];
const LISTS: [(&str, &str); 9] = [
    ("Para Dirigir", "Caio • 42 faixas"),
    ("Foco Total", "Caio • 88 faixas"),
    ("Domingo de Manhã", "Caio • 31 faixas"),
    ("Treino Pesado", "Caio • 56 faixas"),
    ("Achados do Mês", "Caio • 24 faixas"),
    ("Clássicos da Casa", "Caio • 120 faixas"),
    ("Baixinho", "Caio • 18 faixas"),
    ("Festa na Varanda", "Caio • 64 faixas"),
    ("Chuva", "Caio • 27 faixas"),
];
struct Now {
    at: usize,
    on: bool,
    c: f64,
    since: std::time::Instant,
    rep: u8,
    mix: u8,
    n: usize,
    film: bool,
}
thread_local!(static NOW: RefCell<Now> = RefCell::new(Now { at: 2, on: false, c: 71.0, since: std::time::Instant::now(), rep: 0, mix: 0, n: 40, film: false }));

fn clock(s: u32) -> String {
    format!("{}:{:02}", s / 60, s % 60)
}
fn films(i: usize) -> u8 {
    [0, 1, 2][i % 3]
}
/// Versos inventados: uma música com tempos, uma sem, uma sem letra.
const VERSES: [&str; 13] = ["O trem das seis e pouco nunca chega às seis", "Mas eu espero na mesma cadeira", "Com o café esfriando devagar", "", "Tem gente que corre, tem gente que lê", "Tem gente que só olha para o relógio e para a porta da estação", "E eu contando as janelas acesas", "", "Volta, volta, estação", "Guarda um lugar do lado da janela", "Que hoje eu não tenho pressa", "Volta, volta, estação", ""];
pub fn words(v: &str) -> Option<Words> {
    let i: usize = v.strip_prefix('v')?.parse().ok()?;
    (i % 3 == 2).then(|| Words { lines: (0..39).map(|n| (12.0 + n as f64 * 5.5, VERSES[n % 13].to_string())).collect(), timed: true, from: "LRCLIB".into(), len: SONGS[i % SONGS.len()].3 as f64 })
}
fn song(i: usize, list: &str) -> String {
    let (t, a, al, s) = SONGS[i % SONGS.len()];
    let e = quote(&format!("{{\"watchEndpoint\":{{\"videoId\":\"v{i}\",\"playlistId\":\"{list}\",\"index\":{i}}}}}"));
    format!(r#"{{"t":"{t}","s":"{a}","s2":"{al}","i":"cor:{}","v":"v{i}","e":{e},"d":"{}","ar":"UC{i}","al":"MPRE{i}","by":"{a}","f":{},"l":{}}}"#, i % SONGS.len(), clock(s), films(i), (i % 5 == 0) as u8)
}
fn card(t: &str, s: &str, i: usize, b: &str, kind: &str) -> String {
    let e = quote(&format!("{{\"watchPlaylistEndpoint\":{{\"playlistId\":\"PL{i}\"}}}}"));
    format!(r#"{{"t":"{t}","s":"{s}","i":"cor:{}","e":{e},"b":"{b}","bk":"{kind}","c":1}}"#, i + 3)
}
fn part(t: &str, items: Vec<String>) -> String {
    format!(r#"{{"t":"{t}","it":[{}]}}"#, items.join(","))
}
fn page(id: u32, head: &str, parts: &[String], chips: &str, more: &str) -> String {
    format!(r#"{{"k":"page","id":{id},"head":{head},"parts":[{}],"chips":[{chips}],"more":"{more}"}}"#, parts.join(","))
}
fn lists(n: usize) -> Vec<String> {
    LISTS.iter().enumerate().take(n).map(|(i, l)| card(l.0, l.1, i, &format!("VLPL{i}"), "MUSIC_PAGE_TYPE_PLAYLIST")).collect()
}
fn albums() -> Vec<String> {
    [0, 1, 2, 3, 4, 6, 12].iter().map(|i| card(SONGS[*i].2, &format!("Álbum • {}", SONGS[*i].1), *i + 4, &format!("MPRE{i}"), "MUSIC_PAGE_TYPE_ALBUM")).collect()
}
fn artists() -> Vec<String> {
    [0, 1, 2, 3, 4, 6, 12].iter().map(|i| format!(r#"{{"t":"{}","s":"{} músicas","i":"cor:{}","b":"UC{i}","bk":"MUSIC_PAGE_TYPE_ARTIST"}}"#, SONGS[*i].1, i + 3, i + 7)).collect()
}
fn chips(all: &[&str], on: &str) -> String {
    all.iter().map(|c| format!(r#"{{"t":"{c}","p":"{c}","b":"","on":{}}}"#, (*c == on) as u8)).collect::<Vec<_>>().join(",")
}
fn state() -> Vec<String> {
    NOW.with(|n| {
        let mut n = n.borrow_mut();
        if n.on {
            n.c += n.since.elapsed().as_secs_f64();
        }
        n.since = std::time::Instant::now();
        let len = SONGS[n.at % SONGS.len()].3;
        vec![
            format!(r#"{{"k":"at","at":{},"rep":{},"mix":{}}}"#, n.at, n.rep, n.mix),
            format!(r#"{{"k":"st","on":{},"wait":0,"c":{},"d":{len},"v":"v{}","f":{},"ad":0}}"#, n.on as u8, n.c, n.at, (films(n.at) == 1 || films(n.at) == 2 && n.film) as u8),
            format!(r#"{{"k":"like","v":"v{}","on":{}}}"#, n.at, (n.at % 5 == 0) as u8),
        ]
    })
}
fn queue() -> String {
    let n = NOW.with(|n| n.borrow().n);
    format!(r#"{{"k":"queue","it":[{}]}}"#, (0..n).map(|i| song(i, "PL1")).collect::<Vec<_>>().join(","))
}
fn go(at: usize) -> Vec<String> {
    NOW.with(|n| {
        let mut n = n.borrow_mut();
        (n.at, n.on, n.c, n.since) = (at.min(n.n - 1), true, 0.0, std::time::Instant::now());
    });
    let mut v = vec![queue()];
    v.extend(state());
    v.push(r#"{"k":"run"}"#.into());
    v
}
pub fn answer(a: &Do) -> Vec<String> {
    match a {
        Do::Browse(id, b, p) => {
            let one = match b.as_str() {
                "FEmusic_home" => {
                    let c = chips(&["Energia", "Relaxar", "Treino", "Foco", "Festa", "No caminho"], p);
                    let quick = (0..12).map(|i| card(SONGS[i].0, SONGS[i].1, i, "", "")).collect();
                    let mut v = vec![page(*id, "null", &[part("Ouvir de novo", quick), part("Suas playlists", lists(9)), part("Álbuns para você", albums())], &c, "")];
                    if *id == 3 {
                        v.push(queue());
                        v.extend(state());
                    }
                    return v;
                }
                "FEmusic_liked_playlists" => page(*id, "null", &[part("", lists(9))], "", ""),
                "FEmusic_liked_albums" => page(*id, "null", &[part("", albums())], "", ""),
                "FEmusic_library_corpus_track_artists" => page(*id, "null", &[part("", artists())], "", ""),
                b if b.starts_with("UC") => page(
                    *id,
                    r#"{"t":"Ana Prado","s":"1,2 mi de inscritos","i":"cor:7","e":"{\"watchPlaylistEndpoint\":{\"playlistId\":\"PLA\"}}","ra":"{\"watchPlaylistEndpoint\":{\"playlistId\":\"RDA\"}}","ar":1}"#,
                    &[part("Músicas mais ouvidas", (0..5).map(|i| song(i, "PLA")).collect()), part("Álbuns", albums()), part("Quem gosta também ouve", artists().into_iter().map(|a| a.replace(r#""bk""#, r#""c":1,"bk""#)).collect())],
                    "",
                    "",
                ),
                b if b.starts_with("MPRE") => page(*id, r#"{"t":"Litoral","s":"Ana Prado\nÁlbum • 2024\n9 músicas • 34 minutos","i":"cor:4","e":"{\"watchPlaylistEndpoint\":{\"playlistId\":\"OLAK\"}}"}"#, &[part("", (0..9).map(|i| song(i, "OLAK").replace(&format!(r#""i":"cor:{i}""#), r#""i":"""#)).collect())], "", ""),
                b => {
                    let n = if b == "VLLM" { "Músicas curtidas" } else { "Para Dirigir" };
                    page(*id, &format!(r#"{{"t":"{n}","s":"Caio • 2026\nPlaylist\n100 faixas • mais de 5 horas","i":"cor:3","e":""}}"#), &[part("", (0..100).map(|i| song(i, "PL1")).collect())], "", "mais")
                }
            };
            vec![one]
        }
        Do::More(id, _) => vec![page(*id, "null", &[part("", (100..160).map(|i| song(i, "PL1")).collect())], "", "")],
        Do::Search(id, _, p) => {
            let top = r#"{"t":"Ana Prado","s":"Artista • 1,2 mi de inscritos","i":"cor:7","b":"UC0","bk":"MUSIC_PAGE_TYPE_ARTIST"}"#.to_string();
            let c = chips(&["Músicas", "Artistas", "Álbuns", "Vídeos", "Playlists da comunidade"], p);
            vec![page(*id, "null", &[part("top", vec![top]), part("", (0..14).map(|i| song(i, "").replace(r#""s":""#, r#""s":"Música • "#)).collect())], &c, "")]
        }
        Do::Hint(id, q) => vec![format!(r#"{{"k":"page","id":{id},"parts":[],"hint":[{},{},{}]}}"#, quote(q), quote(&format!("{q} ao vivo")), quote(&format!("{q} acústico")))],
        Do::Go(e) => {
            let at = e.split("\"index\":").nth(1).and_then(|s| s.trim_end_matches('}').parse().ok()).unwrap_or(0);
            go(at)
        }
        Do::Pick(i) => go(*i),
        Do::Next => go(NOW.with(|n| n.borrow().at) + 1),
        Do::Back => go(NOW.with(|n| n.borrow().at).saturating_sub(1)),
        Do::Play(on) => {
            state();
            NOW.with(|n| n.borrow_mut().on = *on);
            state()
        }
        Do::Seek(t) => {
            state();
            NOW.with(|n| n.borrow_mut().c = *t);
            state()
        }
        Do::Repeat => {
            NOW.with(|n| {
                let mut n = n.borrow_mut();
                n.rep = (n.rep + 1) % 3;
            });
            state()
        }
        Do::Mix => {
            NOW.with(|n| n.borrow_mut().mix ^= 1);
            state()
        }
        Do::Drop(_) => {
            NOW.with(|n| n.borrow_mut().n -= 1);
            let mut v = vec![queue()];
            v.extend(state());
            v
        }
        Do::Add(_, soon) => vec![format!(r#"{{"k":"added","soon":{}}}"#, *soon as u8)],
        Do::Like(v, on) => vec![format!(r#"{{"k":"like","v":"{v}","on":{}}}"#, *on as u8)],
        Do::Film(on) => {
            NOW.with(|n| n.borrow_mut().film = *on);
            state()
        }
        Do::Words(v) => {
            let one = v.trim_start_matches('v').parse().is_ok_and(|i: usize| i % 3 == 1);
            vec![format!(r#"{{"k":"words","v":"{v}","w":{},"src":"Fonte: Musixmatch"}}"#, quote(&if one { VERSES.join("\n") } else { String::new() }))]
        }
        Do::Volume(..) => vec![],
    }
}
/// Uma capa de duas cores com um círculo, diferente para cada número.
pub fn cover(url: &str, n: u32) -> Option<Image> {
    let i: u32 = url.strip_prefix("cor:")?.parse().ok()?;
    let tone = |h: f32, v: f32| {
        let f = |o: f32| ((((h + o) * std::f32::consts::TAU).cos() * 0.5 + 0.5) * 200.0 * v + 40.0 * v) as u8;
        [f(0.66), f(0.33), f(0.0)]
    };
    let (a, b) = (tone(i as f32 * 0.137, 0.55), tone(i as f32 * 0.137 + 0.12, 1.0));
    let mut o = Image::new(n, n, [0, 0, 0, 255]);
    for y in 0..n {
        for x in 0..n {
            let (u, v) = (x as f32 / n as f32, y as f32 / n as f32);
            let c = if (u - 0.68).hypot(v - 0.36) < 0.24 { b } else { [0, 1, 2].map(|k| (a[k] as f32 + (b[k] as f32 - a[k] as f32) * (v * 0.45 + u * 0.1)) as u8) };
            let p = ((y * n + x) * 4) as usize;
            o.px[p..p + 3].copy_from_slice(&c);
        }
    }
    Some(o)
}
