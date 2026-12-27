//! Um servidor de e-mail de mentira, dentro do próprio programa de teste: fala IMAP e SMTP só com este
//! computador, com mensagens inventadas. Não existe na versão de verdade.
#![cfg_attr(not(test), allow(dead_code))]
use crate::mime::{base64, unbase64, Draft, File, Who};
use crate::store::Account;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

pub const WORD: &str = "senha-de-teste";
struct Mail {
    uid: u32,
    flags: Vec<String>,
    body: Vec<u8>,
}
#[derive(Default)]
struct World {
    folders: Vec<(&'static str, &'static str, Vec<Mail>)>,
    next: u32,
    sent: Vec<(Vec<String>, Vec<u8>)>,
    open: Vec<TcpStream>,
}
#[derive(Clone)]
pub struct Fake {
    world: Arc<Mutex<World>>,
    imap: u16,
    smtp: u16,
}
fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}
const SHOP: &str = "<html><head><style>.x{color:red}</style></head><body><div style=\"display:none\">Texto escondido</div><h1>Seu pedido saiu para entrega 🚚</h1><p>Olá, Ana!</p><p>O pedido <b>#10482</b> está a caminho e chega <b>amanhã</b>, entre 9h e 12h.</p><table><tr><td>Vaso de barro</td><td>R$ 48,00</td></tr><tr><td>Samambaia</td><td>R$ 32,00</td></tr></table><p><a href=\"https://www.plantas.example/pedido?id=10482&amp;t=1\">Acompanhar a entrega</a></p><ul><li>Deixe alguém em casa</li><li>Confira a embalagem</li></ul><img src=\"https://rastreio.example/pixel.gif\"><p>Ajuda: <a href=\"https://golpe.example/entrar\">www.plantas.example/ajuda</a></p><p>Obrigado,<br>Loja das Plantas</p></body></html>";
fn letters() -> Vec<(i64, &'static str, &'static str, &'static str, &'static str, Vec<File>, &'static str)> {
    let pdf = File { name: "Orçamento da reforma.pdf".into(), kind: "application/pdf".into(), data: vec![7; 184_000], id: String::new() };
    let jpg = File { name: "planta.png".into(), kind: "image/png".into(), data: vec![9; 52_000], id: String::new() };
    vec![
        (26 * 86400, "Correio Exemplo", "avisos@correio.example", "Boas-vindas à sua caixa de entrada", "Sua conta está pronta.\n\nQualquer dúvida, responda esta mensagem.", vec![], "S"),
        (9 * 86400, "Davi Moreira", "davi@violao.example", "Aula de violão na terça", "Oi, Ana!\n\nNa terça a aula de violão começa às 18h30, meia hora mais cedo.\n\nLeva o afinador?\n\nAbraço,\nDavi", vec![], "SA"),
        (4 * 86400, "Biblioteca Municipal", "nao-responda@biblioteca.example", "Seu livro vence na sexta", "O livro \"Vidas secas\" vence na sexta-feira.\n\nPara renovar: https://biblioteca.example/renovar?livro=2201", vec![], "S"),
        (2 * 86400, "Marina Costa", "marina@reforma.example", "Orçamento da cozinha", "Bom dia, Ana!\n\nSegue o orçamento com as duas opções de bancada. A de granito sai mais em conta e fica pronta antes.\n\nA planta também está em anexo. Se estiver tudo certo, começamos na segunda.\n\nMarina", vec![pdf, jpg], "F"),
        (86400, "Time do Condomínio", "sindico@predio.example", "Reunião na quinta, 19h, no salão de festas do térreo", "Pauta:\n\n1. Pintura da fachada\n2. Bicicletário\n3. Assuntos gerais", vec![], "S"),
        (5 * 3600, "Loja das Plantas", "entregas@plantas.example", "Seu pedido saiu para entrega 🚚", "", vec![], ""),
        (40 * 60, "Pedro Lima", "pedro@exemplo.com", "Almoço no domingo?", "Oi!\n\nA mãe perguntou se vocês vêm almoçar no domingo. Vai ter lasanha.\n\nMe avisa até sábado?\n\nPedro", vec![], ""),
    ]
}
impl World {
    fn add(&mut self, folder: &str, flags: &[&str], body: Vec<u8>) {
        self.next += 1;
        let uid = self.next;
        if let Some(f) = self.folders.iter_mut().find(|f| f.0 == folder) {
            f.2.push(Mail { uid, flags: flags.iter().map(|s| s.to_string()).collect(), body });
        }
    }
}
impl Fake {
    pub fn start() -> Fake {
        let mut w = World { next: 100, ..Default::default() };
        for (raw, flags) in [("INBOX", "\\HasNoChildren"), ("Enviados", "\\Sent"), ("Rascunhos", "\\Drafts"), ("Spam", "\\Junk"), ("Lixeira", "\\Trash"), ("Estrelas", "\\Flagged"), ("Casa/Notas &- A&AOcA9Q-es", ""), ("Recibos", ""), ("Pai", "\\Noselect")] {
            w.folders.push((raw, flags, vec![]));
        }
        let me = Who { name: "Ana Lima".into(), mail: "ana@exemplo.com".into() };
        for (ago, name, mail, subject, text, files, flags) in letters() {
            let d = Draft { from: Who { name: name.into(), mail: mail.into() }, to: vec![me.clone()], subject: subject.into(), text: text.into(), files, ..Default::default() };
            let mut b = d.write(now() - ago, &format!("m{ago}"));
            if text.is_empty() {
                let s = String::from_utf8(b).unwrap();
                b = format!("{}Content-Type: text/html; charset=utf-8\r\nContent-Transfer-Encoding: base64\r\n\r\n{}\r\n", s.split("Content-Type").next().unwrap(), base64(SHOP.as_bytes())).into_bytes();
            }
            let f: Vec<&str> = flags.chars().map(|c| match c { 'S' => "\\Seen", 'F' => "\\Flagged", _ => "\\Answered" }).collect();
            w.add("INBOX", &f, b);
        }
        let world = Arc::new(Mutex::new(w));
        let serve = |go: fn(TcpStream, Arc<Mutex<World>>) -> Option<()>| {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            let (port, world) = (l.local_addr().unwrap().port(), world.clone());
            std::thread::spawn(move || {
                for s in l.incoming().flatten() {
                    let w = world.clone();
                    w.lock().unwrap().open.extend(s.try_clone().ok());
                    std::thread::spawn(move || go(s, w));
                }
            });
            port
        };
        Fake { imap: serve(imap), smtp: serve(smtp), world }
    }
    pub fn account(&self) -> Account {
        Account { name: "Ana Lima".into(), mail: "ana@exemplo.com".into(), word: WORD.into(), imap: format!("127.0.0.1:{}", self.imap), smtp: "127.0.0.1".into(), port: self.smtp }
    }
    pub fn count(&self, folder: &str) -> usize {
        self.world.lock().unwrap().folders.iter().find(|f| f.0 == folder).map_or(0, |f| f.2.len())
    }
    pub fn sent(&self) -> Vec<(Vec<String>, Vec<u8>)> {
        self.world.lock().unwrap().sent.clone()
    }
    pub fn cut(&self) {
        for s in self.world.lock().unwrap().open.drain(..) {
            let _ = s.shutdown(std::net::Shutdown::Both);
        }
    }
    pub fn arrive(&self) {
        let d = Draft { from: Who { name: "Pedro Lima".into(), mail: "pedro@exemplo.com".into() }, subject: "Mais uma coisa".into(), text: "Traz a sobremesa?".into(), ..Default::default() };
        self.world.lock().unwrap().add("INBOX", &[], d.write(now(), "nova"));
    }
}
/// Um comando inteiro, com os pedaços contados que ele traz.
fn command(r: &mut BufReader<TcpStream>, out: &mut TcpStream) -> Option<(String, Vec<Vec<u8>>)> {
    let (mut line, mut raw) = (String::new(), vec![]);
    loop {
        let mut l = String::new();
        if r.read_line(&mut l).ok()? == 0 {
            return None;
        }
        line += l.trim_end();
        let n = line.strip_suffix('}').and_then(|l| l.rsplit_once('{')).and_then(|x| x.1.parse::<usize>().ok());
        let Some(n) = n else { return Some((line, raw)) };
        out.write_all(b"+ pode mandar\r\n").ok()?;
        let mut b = vec![0; n];
        r.read_exact(&mut b).ok()?;
        line.push(' ');
        raw.push(b);
    }
}
fn within(set: &str, n: u32, last: u32) -> bool {
    let v = |s: &str| if s == "*" { last } else { s.parse().unwrap_or(0) };
    set.split(',').any(|p| p.split_once(':').map_or(v(p) == n, |(a, b)| (v(a)..=v(b)).contains(&n)))
}
fn good(t: &str) -> bool {
    unbase64(t.as_bytes()) == format!("\0ana@exemplo.com\0{WORD}").as_bytes()
}
fn imap(s: TcpStream, w: Arc<Mutex<World>>) -> Option<()> {
    let mut out = s.try_clone().ok()?;
    let mut r = BufReader::new(s);
    out.write_all(b"* OK de mentira\r\n").ok()?;
    let mut at = String::new();
    loop {
        let (line, raw) = command(&mut r, &mut out)?;
        let mut p = line.split_whitespace();
        let tag = p.next().unwrap_or("").to_string();
        let mut word = p.next().unwrap_or("").to_uppercase();
        let by_uid = word == "UID";
        if by_uid {
            word = p.next().unwrap_or("").to_uppercase();
        }
        let rest = line.split_once(&word).or_else(|| line.split_once(' ')).map_or("", |x| x.1).trim().to_string();
        let named = |s: &str| s.split('"').nth(1).unwrap_or(s).to_string();
        let mut say: Vec<u8> = vec![];
        let mut end = "OK feito".to_string();
        if word == "AUTHENTICATE" {
            out.write_all(b"+ \r\n").ok()?;
            let mut l = String::new();
            r.read_line(&mut l).ok()?;
            if !good(l.trim()) {
                end = "NO [AUTHENTICATIONFAILED] senha errada".into();
            }
            out.write_all(format!("{tag} {end}\r\n").as_bytes()).ok()?;
            continue;
        }
        let mut w = w.lock().unwrap();
        match word.as_str() {
            "CAPABILITY" => say.extend(b"* CAPABILITY IMAP4rev1 AUTH=PLAIN MOVE UIDPLUS SPECIAL-USE\r\n"),
            "LIST" => {
                for f in &w.folders {
                    say.extend(format!("* LIST ({}) \"/\" \"{}\"\r\n", f.1, f.0).bytes());
                }
            }
            "STATUS" => {
                let n = named(&rest);
                let f = w.folders.iter().find(|f| f.0 == n)?;
                say.extend(format!("* STATUS \"{n}\" (UNSEEN {})\r\n", f.2.iter().filter(|m| !m.flags.iter().any(|f| f == "\\Seen")).count()).bytes());
            }
            "SELECT" => {
                at = named(&rest);
                match w.folders.iter().find(|f| f.0 == at) {
                    Some(f) => say.extend(format!("* {} EXISTS\r\n* OK [UIDVALIDITY 7] vale\r\n", f.2.len()).bytes()),
                    None => end = "NO não existe".into(),
                }
            }
            "NOOP" => {
                if let Some(f) = w.folders.iter().find(|f| f.0 == at) {
                    say.extend(format!("* {} EXISTS\r\n", f.2.len()).bytes());
                }
            }
            "FETCH" => {
                let set = rest.split(' ').next().unwrap_or("");
                let f = w.folders.iter().find(|f| f.0 == at)?;
                for (n, m) in f.2.iter().enumerate() {
                    if !within(set, if by_uid { m.uid } else { n as u32 + 1 }, u32::MAX) {
                        continue;
                    }
                    say.extend(format!("* {} FETCH (UID {} FLAGS ({}) RFC822.SIZE {}", n + 1, m.uid, m.flags.join(" "), m.body.len()).bytes());
                    if let Some(i) = rest.find("BODY.PEEK[") {
                        let what = rest[i + 10..].split(']').next().unwrap_or("");
                        let b = if what.is_empty() { &m.body[..] } else { &m.body[..m.body.windows(4).position(|w| w == b"\r\n\r\n").unwrap_or(0) + 4] };
                        say.extend(format!(" BODY[{what}] {{{}}}\r\n", b.len()).bytes());
                        say.extend(b);
                    }
                    say.extend(b")\r\n");
                }
            }
            "STORE" => {
                let set = rest.split(' ').next().unwrap_or("").to_string();
                let flag = rest.split('(').nth(1).unwrap_or("").trim_end_matches(')').to_string();
                let f = w.folders.iter_mut().find(|f| f.0 == at)?;
                for m in f.2.iter_mut().filter(|m| within(&set, m.uid, u32::MAX)) {
                    m.flags.retain(|x| *x != flag);
                    if rest.contains("+FLAGS") {
                        m.flags.push(flag.clone());
                    }
                }
            }
            "MOVE" => {
                let set = rest.split(' ').next().unwrap_or("").to_string();
                let to = named(&rest);
                let f = w.folders.iter_mut().find(|f| f.0 == at)?;
                let (go, stay): (Vec<_>, Vec<_>) = std::mem::take(&mut f.2).into_iter().partition(|m| within(&set, m.uid, u32::MAX));
                f.2 = stay;
                for m in go {
                    let fl: Vec<&str> = m.flags.iter().map(|s| s.as_str()).collect();
                    w.add(&to, &fl, m.body);
                }
            }
            "EXPUNGE" => {
                let f = w.folders.iter_mut().find(|f| f.0 == at)?;
                f.2.retain(|m| !(within(&rest, m.uid, u32::MAX) && m.flags.iter().any(|f| f == "\\Deleted")));
            }
            "SEARCH" => {
                let what = String::from_utf8_lossy(raw.first()?).to_lowercase();
                let f = w.folders.iter().find(|f| f.0 == at)?;
                let ids: Vec<String> = f.2.iter().filter(|m| {
                    let l = crate::mime::Letter::read(&m.body);
                    format!("{} {} {} {}", l.subject, l.from.full(), l.text, l.html).to_lowercase().contains(&what)
                }).map(|m| m.uid.to_string()).collect();
                say.extend(format!("* SEARCH {}\r\n", ids.join(" ")).bytes());
            }
            "APPEND" => w.add(&named(&rest), &["\\Seen"], raw.into_iter().next()?),
            "LOGOUT" => return None,
            _ => end = "BAD".into(),
        }
        drop(w);
        say.extend(format!("{tag} {end}\r\n").bytes());
        out.write_all(&say).ok()?;
    }
}
fn smtp(s: TcpStream, w: Arc<Mutex<World>>) -> Option<()> {
    let mut out = s.try_clone().ok()?;
    let mut r = BufReader::new(s);
    let mut say = |s: &str| out.write_all(format!("{s}\r\n").as_bytes()).ok();
    say("220 de mentira")?;
    let mut to = vec![];
    loop {
        let mut l = String::new();
        if r.read_line(&mut l).ok()? == 0 {
            return None;
        }
        let up = l.trim().to_uppercase();
        if up.starts_with("EHLO") {
            say("250-oi\r\n250-STARTTLS\r\n250 AUTH LOGIN PLAIN")?;
        } else if let Some(t) = l.trim().strip_prefix("AUTH PLAIN ") {
            say(if good(t) { "235 entrou" } else { "535 senha errada" })?;
        } else if up.starts_with("RCPT") {
            let a = l.split(['<', '>']).nth(1)?.to_string();
            if a.starts_with("ninguem") {
                say("550 esse endereço não existe")?;
                continue;
            }
            to.push(a);
            say("250 ok")?;
        } else if up == "DATA" {
            say("354 manda")?;
            let mut b = vec![];
            loop {
                let mut l = vec![];
                r.read_until(b'\n', &mut l).ok()?;
                if l == b".\r\n" {
                    break;
                }
                b.extend(l.strip_prefix(b".").unwrap_or(&l));
            }
            w.lock().unwrap().sent.push((std::mem::take(&mut to), b));
            say("250 guardada")?;
        } else if up == "QUIT" {
            return say("221 tchau");
        } else {
            say("220 ok")?;
            if up.starts_with("MAIL") {
                to.clear();
            }
        }
    }
}
