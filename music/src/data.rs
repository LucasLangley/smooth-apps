//! O que a página conta, já em Rust.
use super::lyrics::Words;
use windows::core::HSTRING;
use windows::Data::Json::{JsonArray, JsonObject, JsonValueType};

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Item {
    pub title: String,
    pub sub: String,
    /// A segunda coluna: o álbum, ou quantas vezes tocou.
    pub more: String,
    pub pic: String,
    pub video: String,
    /// Como a página toca isto; volta para ela como veio.
    pub play: String,
    pub len: String,
    pub open: String,
    pub open_with: String,
    pub kind: String,
    pub artist: String,
    pub album: String,
    pub off: bool,
    pub liked: bool,
    pub card: bool,
    /// Os artistas, um a um.
    pub who: Vec<String>,
    /// 2: há a música e o clipe. 1: só o vídeo. 0: só a música.
    pub films: u8,
}
impl Item {
    /// A duração escrita, em segundos.
    pub fn secs(&self) -> f64 {
        self.len.split(':').try_fold(0u32, |a, p| Some(a.checked_mul(60)? + p.trim().parse::<u32>().ok()?)).unwrap_or(0) as f64
    }
    pub fn round(&self) -> bool {
        self.kind.contains("ARTIST") || self.kind.contains("USER_CHANNEL")
    }
}
#[derive(Clone, Default, Debug)]
pub struct Part {
    pub title: String,
    pub open: String,
    pub open_with: String,
    pub items: Vec<Item>,
}
#[derive(Clone, Default, Debug)]
pub struct Head {
    pub title: String,
    pub sub: String,
    pub pic: String,
    pub play: String,
    pub radio: String,
    pub artist: bool,
}
#[derive(Clone, Default, Debug)]
pub struct Chip {
    pub name: String,
    pub params: String,
    pub open: String,
    pub on: bool,
}
#[derive(Clone, Default, Debug)]
pub struct Page {
    pub head: Option<Head>,
    pub parts: Vec<Part>,
    pub chips: Vec<Chip>,
    pub more: String,
}
#[derive(Debug)]
pub enum Say {
    Page(u32, Page),
    Hint(u32, Vec<String>),
    Fail(u32, String),
    Queue(Vec<Item>),
    At { at: Option<usize>, repeat: u8, mix: bool },
    Like(String, bool),
    State { on: bool, wait: bool, at: f64, len: f64, video: String, film: bool, ad: bool },
    /// A letra sem tempos que a página tem, e de quem é.
    Words(String, String, String),
    /// O que o LRCLIB respondeu sobre esta música.
    Found(String, Option<Words>),
    /// A música começou mesmo a andar.
    Run,
    Added(bool),
    /// A página abriu; se há alguém na conta.
    Ready(bool),
    /// Fecharam a janela de entrada.
    Left,
    /// A página caiu ou não abriu.
    Dead(String),
}

fn text(o: &JsonObject, k: &str) -> String {
    let k = HSTRING::from(k);
    match o.GetNamedValue(&k).and_then(|v| v.ValueType()) {
        Ok(JsonValueType::String) => o.GetNamedString(&k).map(|s| s.to_string()).unwrap_or_default(),
        _ => String::new(),
    }
}
fn num(o: &JsonObject, k: &str) -> f64 {
    let k = HSTRING::from(k);
    match o.GetNamedValue(&k).and_then(|v| v.ValueType()) {
        Ok(JsonValueType::Number) => o.GetNamedNumber(&k).unwrap_or(0.0),
        _ => 0.0,
    }
}
fn each<T>(o: &JsonObject, k: &str, f: impl Fn(&JsonObject) -> T) -> Vec<T> {
    let k = HSTRING::from(k);
    let Ok(JsonValueType::Array) = o.GetNamedValue(&k).and_then(|v| v.ValueType()) else { return vec![] };
    let Ok(a): windows::core::Result<JsonArray> = o.GetNamedArray(&k) else { return vec![] };
    (0..a.Size().unwrap_or(0)).filter_map(|i| a.GetObjectAt(i).ok()).map(|o| f(&o)).collect()
}
fn item(o: &JsonObject) -> Item {
    let s = |k| text(o, k);
    Item {
        title: s("t").trim().into(),
        sub: s("s").trim().into(),
        more: s("s2"),
        pic: s("i"),
        video: s("v"),
        play: s("e"),
        len: s("d"),
        open: s("b"),
        open_with: s("bp"),
        kind: s("bk"),
        artist: s("ar"),
        album: s("al"),
        off: num(o, "x") > 0.0,
        liked: num(o, "l") > 0.0,
        card: num(o, "c") > 0.0,
        who: s("by").lines().map(str::to_string).collect(),
        films: num(o, "f") as u8,
    }
}
pub fn read(json: &str) -> Option<Say> {
    let o = JsonObject::Parse(&HSTRING::from(json)).ok()?;
    let id = num(&o, "id") as u32;
    let yes = |k| num(&o, k) > 0.0;
    Some(match text(&o, "k").as_str() {
        "page" if o.HasKey(&HSTRING::from("hint")).unwrap_or(false) => {
            let a = o.GetNamedArray(&HSTRING::from("hint")).ok()?;
            Say::Hint(id, (0..a.Size().ok()?).filter_map(|i| Some(a.GetStringAt(i).ok()?.to_string())).filter(|s| !s.is_empty()).collect())
        }
        "page" => {
            let h = HSTRING::from("head");
            let head = match o.GetNamedValue(&h).and_then(|v| v.ValueType()) {
                Ok(JsonValueType::Object) => o.GetNamedObject(&h).ok().map(|h| Head { title: text(&h, "t"), sub: text(&h, "s"), pic: text(&h, "i"), play: text(&h, "e"), radio: text(&h, "ra"), artist: num(&h, "ar") > 0.0 }),
                _ => None,
            };
            Say::Page(
                id,
                Page {
                    head,
                    parts: each(&o, "parts", |p| Part { title: text(p, "t"), open: text(p, "b"), open_with: text(p, "bp"), items: each(p, "it", item) }),
                    chips: each(&o, "chips", |c| Chip { name: text(c, "t"), params: text(c, "p"), open: text(c, "b"), on: num(c, "on") > 0.0 }),
                    more: text(&o, "more"),
                },
            )
        }
        "fail" => Say::Fail(id, text(&o, "why")),
        "queue" => Say::Queue(each(&o, "it", item)),
        "at" => Say::At { at: (num(&o, "at") >= 0.0).then(|| num(&o, "at") as usize), repeat: num(&o, "rep") as u8, mix: yes("mix") },
        "like" => Say::Like(text(&o, "v"), yes("on")),
        "st" => Say::State { on: yes("on"), wait: yes("wait"), at: num(&o, "c"), len: num(&o, "d"), video: text(&o, "v"), film: yes("f"), ad: yes("ad") },
        "words" => Say::Words(text(&o, "v"), text(&o, "w"), text(&o, "src")),
        "run" => Say::Run,
        "added" => Say::Added(yes("soon")),
        "ready" => Say::Ready(yes("in")),
        _ => return None,
    })
}
/// Um texto do jeito que o JavaScript lê, sem nada que feche as aspas antes da hora.
pub fn quote(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' | '\\' => {
                o.push('\\');
                o.push(c);
            }
            c if (c as u32) < 0x20 || matches!(c, '\u{2028}' | '\u{2029}' | '<') => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o + "\""
}
/// A lista a que este pedido de tocar pertence.
pub fn list_of(play: &str) -> Option<String> {
    let o = JsonObject::Parse(&HSTRING::from(play)).ok()?;
    ["watchEndpoint", "watchPlaylistEndpoint"].iter().find_map(|k| {
        let s = text(&o.GetNamedObject(&HSTRING::from(*k)).ok()?, "playlistId");
        (!s.is_empty()).then_some(s)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn le_o_que_a_pagina_conta() {
        let s = r#"{"k":"page","id":7,"head":{"t":"Disco","s":"Banda\n2020","i":"","e":"","ar":"UC1"},"parts":[{"t":"","it":[{"t":"Uma","s":"Banda","v":"abc","e":"{\"watchEndpoint\":{\"videoId\":\"abc\",\"playlistId\":\"PL1\"}}","d":"3:20","x":0,"l":1},{"t":null}]}],"chips":[{"t":"Músicas","p":"x","b":"","on":1}],"more":""}"#;
        let Some(Say::Page(7, p)) = read(s) else { panic!() };
        assert_eq!((p.parts[0].items.len(), p.parts[0].items[0].liked, p.chips[0].on), (2, true, true));
        // O artista de um álbum vem como texto; só a página de artista marca com número.
        assert!(!p.head.unwrap().artist);
        assert_eq!(list_of(&p.parts[0].items[0].play).as_deref(), Some("PL1"));
        assert!(matches!(read(r#"{"k":"at","at":-1}"#), Some(Say::At { at: None, .. })));
        assert!(matches!(read(r#"{"k":"page","id":2,"parts":[],"hint":["a",""]}"#), Some(Say::Hint(2, h)) if h.len() == 1));
        for s in ["", "[]", "{}", "{\"k\":3}", "null"] {
            assert!(read(s).is_none(), "{s}");
        }
        assert_eq!(list_of("lixo"), None);
        for (s, n) in [("3:20", 200.0), ("1:00:05", 3605.0), ("", 0.0), ("x", 0.0)] {
            assert_eq!(Item { len: s.into(), ..Default::default() }.secs(), n);
        }
    }
    #[test]
    fn texto_nao_escapa_das_aspas() {
        assert_eq!(quote("a\"b\\c\n</script>"), "\"a\\\"b\\\\c\\u000a\\u003c/script>\"");
    }
}
