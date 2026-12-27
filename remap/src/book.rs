//! O que a pessoa pediu: as trocas, os atalhos e os textos, e o arquivo de texto em que ficam.
use crate::engine::{Rule, Scope, To};
use crate::key::*;
use smooth_base::{lock, tr};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub struct Swap {
    pub on: bool,
    pub rule: Rule,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Deed {
    /// Um programa, uma pasta, um arquivo ou um endereço.
    Open(String),
    Write(String),
}
#[derive(Clone, Debug, PartialEq)]
pub struct Hot {
    pub on: bool,
    pub keys: Chord,
    pub deed: Deed,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Snip {
    pub on: bool,
    pub short: String,
    pub text: String,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Book {
    /// Desligado, nada disto vale.
    pub on: bool,
    /// O atalho que prende a janela à frente, se está ligado.
    pub pin: Chord,
    pub pinning: bool,
    pub swaps: Vec<Swap>,
    pub hots: Vec<Hot>,
    pub snips: Vec<Snip>,
}
pub const PIN: Chord = Chord::new(WIN | CTRL, 0x54);
impl Default for Book {
    fn default() -> Book {
        Book { on: true, pin: PIN, pinning: false, swaps: vec![], hots: vec![], snips: vec![] }
    }
}
/// O arquivo de uma versão mais nova pode ter o que esta não entende.
const VERSION: u32 = 1;
const HEAD: &str = "# Teclas e atalhos. Pode ser editado com o programa fechado.\n";
pub const MOST: usize = 200;
pub const LONG: usize = 4000;

fn safe(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\n', "\\n").replace('\r', "")
}
fn plain(s: &str) -> Option<String> {
    let (mut o, mut c) = (String::with_capacity(s.len()), s.chars());
    while let Some(x) = c.next() {
        o.push(match x {
            '\\' => match c.next()? {
                'n' => '\n',
                '\\' => '\\',
                _ => return None,
            },
            x => x,
        });
    }
    Some(o)
}
fn bool_of(s: &str) -> Option<bool> {
    match s {
        "1" => Some(true),
        "0" => Some(false),
        _ => None,
    }
}
/// Os nomes de programas que a pessoa escreveu, separados por vírgula ou ponto e vírgula.
pub fn names(s: &str) -> Vec<String> {
    let mut v: Vec<String> = vec![];
    for n in s.split([',', ';', '\n']) {
        // De um caminho inteiro só interessa o arquivo.
        let n = n.trim().trim_matches('"').rsplit(['\\', '/']).next().unwrap_or("").to_lowercase();
        if !n.is_empty() {
            let n = if n.ends_with(".exe") { n } else { n + ".exe" };
            if !v.contains(&n) {
                v.push(n);
            }
        }
    }
    v
}

impl Book {
    pub fn text(&self) -> String {
        let n = |b: bool| b as u8;
        let mut s = format!("{HEAD}versao={VERSION}\nligado={}\nprender={}\nprender_ligado={}\n", n(self.on), self.pin.text(), n(self.pinning));
        for x in &self.swaps {
            let to = match x.rule.to {
                To::Off => "nada".into(),
                To::Press(c) => c.text(),
            };
            let at = match &x.rule.scope {
                Scope::All => String::new(),
                Scope::Only(v) => format!("so={}\n", v.join(";")),
                Scope::Except(v) => format!("menos={}\n", v.join(";")),
            };
            s += &format!("\n[troca]\nde={}\npara={to}\n{at}ligada={}\n", x.rule.from.text(), n(x.on));
        }
        for x in &self.hots {
            let (k, v) = match &x.deed {
                Deed::Open(p) => ("abre", p),
                Deed::Write(t) => ("escreve", t),
            };
            s += &format!("\n[atalho]\nteclas={}\n{k}={}\nligada={}\n", x.keys.text(), safe(v), n(x.on));
        }
        for x in &self.snips {
            s += &format!("\n[texto]\nabreviacao={}\nescreve={}\nligada={}\n", x.short, safe(&x.text), n(x.on));
        }
        s
    }
    /// O que deu para ler, e se foi tudo. `None`: é de uma versão mais nova.
    pub fn read(s: &str) -> Option<(Book, bool)> {
        let (mut b, mut whole) = (Book::default(), true);
        let mut parts: Vec<(&str, Vec<(&str, &str)>)> = vec![("", vec![])];
        for l in s.trim_start_matches('\u{feff}').lines().map(|l| l.trim_end_matches('\r')).filter(|l| !l.trim().is_empty() && !l.starts_with('#')) {
            if let Some(n) = l.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                parts.push((n, vec![]));
            } else if let (Some(kv), Some(p)) = (l.split_once('='), parts.last_mut()) {
                p.1.push(kv);
            } else {
                whole = false;
            }
        }
        for (i, (name, all)) in parts.iter().enumerate() {
            let get = |k: &str| all.iter().find(|x| x.0 == k).map(|x| x.1);
            let on = get("ligada").and_then(bool_of);
            let good = match *name {
                "" if i == 0 => {
                    match get("versao").and_then(|v| v.parse::<u32>().ok()) {
                        Some(v) if v > VERSION => return None,
                        Some(_) => {}
                        None => whole = false,
                    }
                    let mut set = |k: &str, to: &mut bool| match get(k).and_then(bool_of) {
                        Some(v) => *to = v,
                        None => whole = false,
                    };
                    set("ligado", &mut b.on);
                    set("prender_ligado", &mut b.pinning);
                    get("prender").and_then(Chord::read).filter(|c| hot_error(*c).is_none()).map(|c| b.pin = c)
                }
                "troca" => (|| {
                    let from = Chord::read(get("de")?)?;
                    let to = match get("para")? {
                        "nada" => To::Off,
                        c => To::Press(Chord::read(c)?),
                    };
                    let scope = match (get("so"), get("menos")) {
                        (None, None) => Scope::All,
                        (Some(v), None) => Scope::Only(Some(names(v)).filter(|v| !v.is_empty())?),
                        (None, Some(v)) => Scope::Except(Some(names(v)).filter(|v| !v.is_empty())?),
                        _ => return None,
                    };
                    let rule = Rule { from, to, scope };
                    // Escrita à mão, passa pela mesma régua da tela.
                    let bad = b.swap_error(&rule, None).is_some() || b.swaps.len() >= MOST;
                    (!bad).then(|| b.swaps.push(Swap { on: on.unwrap_or(false), rule }))
                })(),
                "atalho" => (|| {
                    let keys = Chord::read(get("teclas")?)?;
                    let deed = match (get("abre"), get("escreve")) {
                        (Some(p), None) => Deed::Open(plain(p)?),
                        (None, Some(t)) => Deed::Write(plain(t)?),
                        _ => return None,
                    };
                    let bad = hot_error(keys).is_some() || b.hot_taken(keys, None).is_some() || b.hots.len() >= MOST;
                    (!bad).then(|| b.hots.push(Hot { on: on.unwrap_or(false), keys, deed }))
                })(),
                "texto" => (|| {
                    let s = Snip { on: on.unwrap_or(false), short: get("abreviacao")?.into(), text: plain(get("escreve")?)? };
                    let bad = b.short_error(&s.short, None).is_some() || b.snips.len() >= MOST;
                    (!bad).then(|| b.snips.push(s))
                })(),
                _ => None,
            };
            whole &= good.is_some() && (i == 0 || on.is_some());
        }
        // Duas saídas de emergência bastam para voltar atrás, mas ninguém deve começar o dia sem letras.
        if b.stranded() {
            b.on = false;
            whole = false;
        }
        Some((b, whole))
    }

    /// Por que esta troca não pode ser guardada.
    pub fn swap_error(&self, r: &Rule, but: Option<usize>) -> Option<String> {
        if r.from.mods != 0 && bit(r.from.key) != 0 || matches!(r.to, To::Press(c) if c.mods != 0 && bit(c.key) != 0) {
            return Some(tr!("Falta uma tecla além das que se seguram").into());
        }
        if untouchable(r.from) {
            return Some(tr!("O Windows não deixa mudar {}", r.from.shown()));
        }
        if escape_hatch(r.from) {
            return Some(tr!("{} é a saída de emergência", r.from.shown()));
        }
        if r.to == To::Press(r.from) {
            return Some(tr!("As duas são a mesma").into());
        }
        if matches!(r.to, To::Press(c) if untouchable(c)) {
            return Some(tr!("O Windows não deixa um programa apertar isto").into());
        }
        let meet = |a: &Scope, b: &Scope| match (a, b) {
            (Scope::Only(a), Scope::Only(b)) => a.iter().any(|x| b.contains(x)),
            (Scope::Only(a), Scope::Except(b)) | (Scope::Except(b), Scope::Only(a)) => a.iter().any(|x| !b.contains(x)),
            // A de um programa vale mais que a de todos: podem existir juntas.
            (Scope::All, Scope::All) => true,
            (Scope::All, _) | (_, Scope::All) => false,
            _ => true,
        };
        if self.swaps.iter().enumerate().any(|(i, s)| Some(i) != but && s.rule.from == r.from && meet(&s.rule.scope, &r.scope)) {
            return Some(tr!("Já existe uma troca para {}", r.from.shown()));
        }
        if self.pinning && self.pin == r.from || self.hots.iter().any(|h| h.on && h.keys == r.from) {
            return Some(tr!("{} já é um dos seus atalhos", r.from.shown()));
        }
        None
    }
    /// Quem, daqui mesmo, já usa este atalho.
    pub fn hot_taken(&self, c: Chord, but: Option<usize>) -> Option<String> {
        if self.pinning && self.pin == c {
            return Some(tr!("{} já prende a janela à frente", c.shown()));
        }
        if self.hots.iter().enumerate().any(|(i, h)| Some(i) != but && h.keys == c) {
            return Some(tr!("{} já é um dos seus atalhos", c.shown()));
        }
        self.swap_taken(c)
    }
    pub fn swap_taken(&self, c: Chord) -> Option<String> {
        self.swaps.iter().any(|s| s.on && s.rule.from == c).then(|| tr!("Já existe uma troca para {}", c.shown()))
    }
    pub fn short_error(&self, s: &str, but: Option<usize>) -> Option<String> {
        let n = s.chars().count();
        if !(2..=24).contains(&n) {
            return Some(tr!("A abreviação precisa ter de 2 a 24 letras e sinais").into());
        }
        // Os acentos esperam a próxima letra, e no meio disso não há como apagar direito.
        if s.chars().any(|c| !(c.is_ascii_graphic() || "çÇ".contains(c)) || "`^~".contains(c)) {
            return Some(tr!("Sem espaços nem acentos na abreviação").into());
        }
        if s.starts_with(|c: char| c.is_alphanumeric()) {
            return Some(tr!("Comece com um sinal, como ; para não atrapalhar as palavras").into());
        }
        let low = s.to_lowercase();
        self.snips.iter().enumerate().filter(|(i, _)| Some(*i) != but).find_map(|(_, x)| {
            let x = x.short.to_lowercase();
            // A mais curta se completaria antes, também dentro da outra.
            (x.contains(&low) || low.contains(&x)).then(|| tr!("Confunde com {}, que já existe", x))
        })
    }

    /// As teclas que deixam de existir em algum programa: ninguém mais as aperta.
    pub fn lost(&self) -> Vec<Key> {
        let whole: Vec<&Rule> = self.swaps.iter().filter(|s| s.on && s.rule.from.mods == 0).map(|s| &s.rule).collect();
        let made = |k: Key| whole.iter().any(|r| r.scope == Scope::All && r.to == To::Press(Chord::new(0, k)));
        let mut v: Vec<Key> = whole.iter().map(|r| r.from.key).filter(|k| !made(*k)).collect();
        v.dedup();
        v
    }
    /// Sem nenhuma das de segurar, ou sem letra nenhuma, não há como usar o computador.
    pub fn stranded(&self) -> bool {
        let gone = self.lost();
        let all = |mut v: Box<dyn Iterator<Item = Key>>| v.all(|k| gone.contains(&k));
        all(Box::new([LCTRL, RCTRL, LALT, RALT, LWIN, RWIN].into_iter())) || all(Box::new(0x41..=0x5a))
    }
    /// O que o motor precisa saber.
    pub fn rules(&self) -> Vec<Rule> {
        self.swaps.iter().filter(|s| s.on).map(|s| s.rule.clone()).collect()
    }
    pub fn shorts(&self) -> Vec<Snip> {
        self.snips.iter().filter(|s| s.on).cloned().collect()
    }
    /// Se há algo ligado que só funciona escutando o teclado.
    pub fn listens(&self) -> bool {
        self.on && (self.swaps.iter().any(|s| s.on) || self.snips.iter().any(|s| s.on))
    }
}
/// Por que estas teclas não servem de atalho para qualquer lugar.
pub fn hot_error(c: Chord) -> Option<String> {
    let f = (0x70..=0x87).contains(&c.key) || c.key >= 0xa6 && c.key <= 0xb7;
    if bit(c.key) != 0 {
        return Some(tr!("Falta uma tecla além das que se seguram").into());
    }
    if c.mods & GR != 0 {
        return Some(tr!("Use Ctrl, Alt ou Win: o AltGr escreve sinais").into());
    }
    if c.mods & !SHIFT == 0 && !f {
        return Some(tr!("Junte Ctrl, Alt ou Win, para a tecla continuar escrevendo").into());
    }
    if untouchable(c) {
        return Some(tr!("O Windows não deixa mudar {}", c.shown()));
    }
    escape_hatch(c).then(|| tr!("{} é a saída de emergência", c.shown()))
}

/// O arquivo, e se ainda se pode gravar nele.
pub struct Store {
    path: PathBuf,
    shut: bool,
}
#[derive(Debug, PartialEq)]
pub enum Opened {
    Fine,
    /// Uma parte não se leu; o arquivo como estava foi guardado aqui.
    Kept(PathBuf),
    /// Não deu para ler, ou é de uma versão mais nova: nada é gravado por cima.
    Shut,
}
impl Store {
    pub fn open(dir: &Path) -> (Store, Book, Opened) {
        let path = dir.join("teclas.txt");
        let shut = |book| (Store { path: path.clone(), shut: true }, book, Opened::Shut);
        let bytes = match std::fs::read(&path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (Store { path, shut: false }, Book::default(), Opened::Fine),
            Err(_) => return shut(Book::default()),
        };
        let text = String::from_utf8_lossy(&bytes);
        let clean = matches!(text, std::borrow::Cow::Borrowed(_));
        match Book::read(&text) {
            None => shut(Book::default()),
            Some((b, true)) if clean => (Store { path, shut: false }, b, Opened::Fine),
            Some((b, _)) => {
                let aside = (1..1000).map(|n| dir.join(format!("teclas-estragado-{n}.txt"))).find(|p| !p.exists());
                match aside.filter(|p| std::fs::write(p, &bytes).is_ok()) {
                    Some(p) => (Store { path, shut: false }, b, Opened::Kept(p)),
                    None => shut(b),
                }
            }
        }
    }
    pub fn save(&self, b: &Book) -> bool {
        !self.shut && lock::swap(&self.path, b.text().as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn temp(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("smooth-remap-{n}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }
    fn rule(from: &str, to: &str, scope: Scope) -> Rule {
        Rule { from: Chord::read(from).unwrap(), to: if to == "nada" { To::Off } else { To::Press(Chord::read(to).unwrap()) }, scope }
    }
    fn swap(from: &str, to: &str) -> Swap {
        Swap { on: true, rule: rule(from, to, Scope::All) }
    }
    fn full() -> Book {
        Book {
            on: false,
            pin: Chord::read("Ctrl+Alt+F").unwrap(),
            pinning: false,
            swaps: vec![swap("CapsLock", "Esc"), Swap { on: false, rule: rule("Ctrl+J", "nada", Scope::Only(vec!["jogo.exe".into(), "outro.exe".into()])) }, Swap { on: true, rule: rule("F1", "Ctrl+Shift+Esc", Scope::Except(vec!["a.exe".into()])) }],
            hots: vec![Hot { on: true, keys: Chord::read("Ctrl+Alt+N").unwrap(), deed: Deed::Open("C:\\novo\\nota.txt".into()) }, Hot { on: false, keys: Chord::read("F9").unwrap(), deed: Deed::Write("a=b\n[x]\n#c\\n".into()) }],
            snips: vec![Snip { on: true, short: ";fim".into(), text: "Atenciosamente,\n\nEquipe {data}".into() }],
        }
    }
    #[test]
    fn vai_e_volta() {
        for b in [Book::default(), full()] {
            assert_eq!(Book::read(&b.text()), Some((b.clone(), true)), "{}", b.text());
        }
        let crlf = full().text().replace('\n', "\r\n");
        assert_eq!(Book::read(&crlf), Some((full(), true)));
    }
    #[test]
    fn estragado_nao_some() {
        let d = temp("estragado");
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("teclas.txt");
        let bad = full().text().replace("de=F1", "de=Tecla que não existe");
        std::fs::write(&p, &bad).unwrap();
        let (s, b, how) = Store::open(&d);
        // O resto continua valendo, e o de antes fica ao lado.
        assert_eq!((b.swaps.len(), b.hots.len(), b.snips.len()), (2, 2, 1));
        let Opened::Kept(aside) = how else { panic!("{how:?}") };
        assert_eq!(std::fs::read_to_string(&p).unwrap(), bad);
        assert!(s.save(&b));
        assert_eq!(std::fs::read_to_string(&aside).unwrap(), bad);
        assert_eq!(Store::open(&d).2, Opened::Fine);
        // Lixo puro, vazio e cortado ao meio não derrubam.
        for junk in [&b"\xff\xfe\x00\x01[[["[..], b"", b"[texto]\n", b"versao=1\nligado=9", &full().text().as_bytes()[..200]] {
            std::fs::write(&p, junk).unwrap();
            assert!(matches!(Store::open(&d).2, Opened::Kept(_)));
            assert_eq!(std::fs::read(&p).unwrap(), junk);
        }
        // De uma versão mais nova: nem lê nem grava.
        let new = full().text().replace("versao=1", "versao=2");
        std::fs::write(&p, &new).unwrap();
        let (s, b, how) = Store::open(&d);
        assert_eq!((how, s.save(&b)), (Opened::Shut, false));
        assert_eq!(std::fs::read_to_string(&p).unwrap(), new);
        std::fs::remove_dir_all(&d).unwrap();
    }
    #[test]
    fn cortado_em_qualquer_lugar() {
        let t = full().text();
        for i in 0..t.len() {
            if let Some(s) = t.get(..i) {
                let _ = Book::read(s);
            }
        }
    }
    #[test]
    fn primeira_vez() {
        let d = temp("novo");
        let (s, b, how) = Store::open(&d);
        assert_eq!((b, how), (Book::default(), Opened::Fine));
        assert!(s.save(&full()));
        assert_eq!(Store::open(&d).1, full());
        std::fs::remove_dir_all(&d).unwrap();
    }
    #[test]
    fn trocas_que_nao_podem() {
        let mut b = Book { pinning: true, swaps: vec![swap("CapsLock", "Esc")], ..Book::default() };
        let bad = |b: &Book, f: &str, t: &str| b.swap_error(&rule(f, t, Scope::All), None).is_some();
        for (f, t) in [("CapsLock", "A"), ("A", "A"), ("Win+L", "A"), ("A", "Win+L"), ("Ctrl+Alt+Delete", "nada"), ("Ctrl+Alt+Pause", "A"), ("Win+Ctrl+T", "A"), ("Ctrl+AltEsq", "A"), ("A", "Ctrl+ShiftEsq")] {
            assert!(bad(&b, f, t), "{f} {t}");
        }
        assert!(!bad(&b, "A", "B") && !bad(&b, "WinEsq", "nada") && !bad(&b, "Ctrl+J", "Baixo"));
        // Num programa pode ser outra; editar a mesma não é repetir.
        let only = |v: &str| Scope::Only(vec![v.into()]);
        assert!(b.swap_error(&rule("CapsLock", "A", only("a.exe")), None).is_none());
        assert!(b.swap_error(&rule("CapsLock", "A", Scope::All), Some(0)).is_none());
        b.swaps.push(Swap { on: true, rule: rule("CapsLock", "A", only("a.exe")) });
        assert!(b.swap_error(&rule("CapsLock", "B", only("a.exe")), None).is_some());
        assert!(b.swap_error(&rule("CapsLock", "B", only("b.exe")), None).is_none());
        assert!(b.swap_error(&rule("CapsLock", "B", Scope::Except(vec!["a.exe".into()])), None).is_none());
    }
    #[test]
    fn atalhos_que_nao_podem() {
        for (s, ok) in [("Ctrl+Alt+N", true), ("F9", true), ("Shift+F9", true), ("A", false), ("Shift+A", false), ("AltGr+A", false), ("Win+L", false), ("Ctrl+Alt+Pause", false), ("Ctrl+AltEsq", false)] {
            assert_eq!(hot_error(Chord::read(s).unwrap()).is_none(), ok, "{s}");
        }
        let b = full();
        assert!(b.hot_taken(Chord::read("F9").unwrap(), None).is_some() && b.hot_taken(Chord::read("F9").unwrap(), Some(1)).is_none());
        assert!(b.hot_taken(Chord::read("F1").unwrap(), None).is_some() && Book { pinning: true, ..Book::default() }.hot_taken(PIN, None).is_some());
        // De início ninguém pediu nada: o programa pode fechar de vez.
        assert!(Book::default().hot_taken(PIN, None).is_none());
    }
    #[test]
    fn abreviacoes_que_nao_podem() {
        let b = full();
        for (s, ok) in [(";oi", true), ("/end", true), (";", false), ("oi", false), (";o i", false), (";é", false), (";fim", false), (";FI", false), ("..;fim", false), (";a~", false)] {
            assert_eq!(b.short_error(s, None).is_none(), ok, "{s}");
        }
        assert!(b.short_error(";fim2", Some(0)).is_none());
    }
    #[test]
    fn o_que_se_perde() {
        let of = |v: &[(&str, &str)]| Book { swaps: v.iter().map(|(a, b)| swap(a, b)).collect(), ..Book::default() };
        assert_eq!(of(&[("Enter", "nada")]).lost(), [ENTER]);
        // Trocadas entre si, nenhuma some.
        assert!(of(&[("Enter", "Espaco"), ("Espaco", "Enter")]).lost().is_empty());
        assert_eq!(of(&[("Enter", "CapsLock"), ("CapsLock", "Esc")]).lost(), [ENTER]);
        let held = ["CtrlEsq", "CtrlDir", "AltEsq", "AltDir", "WinEsq", "WinDir"];
        assert!(of(&held.map(|k| (k, "nada"))).stranded());
        assert!(!of(&held[1..].iter().map(|k| (*k, "nada")).collect::<Vec<_>>()).stranded());
        let mut b = of(&[]);
        b.swaps = (0x41..=0x5a).map(|k| Swap { on: true, rule: Rule { from: Chord::new(0, k), to: To::Off, scope: Scope::All } }).collect();
        assert!(b.stranded());
        // Escrito assim à mão, o programa abre pausado.
        let (r, whole) = Book::read(&b.text()).unwrap();
        assert!(!r.on && !whole);
        b.swaps.pop();
        assert!(!b.stranded());
    }
    #[test]
    fn nomes_de_programas() {
        assert_eq!(names("Jogo, \"C:\\Meus\\Outro.EXE\"; jogo.exe;;"), ["jogo.exe", "outro.exe"]);
        assert!(names(" ;, ").is_empty());
    }
}
