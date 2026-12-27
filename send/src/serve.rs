//! O servidor que o celular abre no navegador. Só atende a rede local, só quem leu o código, e só
//! depois que a pessoa permite o aparelho no computador. Tudo o que chega é tratado como suspeito.
use smooth_base::lang;
use smooth_base::tr;
use crate::net::near;
use smooth_base::ops;
use std::fs::File;
use std::io::{Error, ErrorKind, Read, Result, Seek, SeekFrom, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const PORT: u16 = 47810;
const PAGE: &str = include_str!("page.html");
/// A página na língua do computador: cada `[[texto]]` vira a tradução dele.
fn page(nonce: &str) -> String {
    let mut o = String::with_capacity(PAGE.len());
    let mut rest = PAGE;
    while let Some((a, b)) = rest.split_once("[[") {
        let (s, b) = b.split_once("]]").unwrap_or((b, ""));
        o.push_str(a);
        o.push_str(lang::t(s));
        rest = b;
    }
    (o + rest).replace("LOCALE", lang::locale()).replace("NONCE", nonce)
}
/// Conexões ao mesmo tempo, aparelhos esperando, tamanho de um texto e do pedido.
const MOST: usize = 24;
const WAITING: usize = 6;
pub const TEXT: usize = 200_000;
const HEAD: usize = 16 * 1024;

pub struct Guest {
    pub id: u32,
    pub key: String,
    pub ip: IpAddr,
    pub name: &'static str,
    /// `None` enquanto a pessoa não responde.
    pub ok: Option<bool>,
    pub seen: Instant,
}
#[derive(Clone, PartialEq)]
pub enum What {
    File { path: PathBuf, name: String, size: u64 },
    Text(String),
}
#[derive(Clone, PartialEq)]
pub enum Stage {
    Going(u64),
    Done,
    Failed(&'static str),
}
#[derive(Clone, PartialEq)]
pub struct Item {
    pub id: u32,
    /// Vai do computador para o celular.
    pub out: bool,
    pub what: What,
    pub stage: Stage,
    /// De quem veio, ou quem já pegou.
    pub who: &'static str,
}
pub struct Room {
    pub token: String,
    pub guests: Vec<Guest>,
    pub items: Vec<Item>,
    pub folder: PathBuf,
    next: u32,
}
impl Room {
    pub fn new(folder: PathBuf) -> Room {
        Room { token: secret(), guests: vec![], items: vec![], folder, next: 1 }
    }
    pub fn add(&mut self, out: bool, what: What, stage: Stage, who: &'static str) -> u32 {
        let id = self.next;
        self.next += 1;
        self.items.push(Item { id, out, what, stage, who });
        // Os mais velhos que já terminaram saem da lista.
        if self.items.len() > 300 {
            if let Some(i) = self.items.iter().position(|i| !matches!(i.stage, Stage::Going(_))) {
                self.items.remove(i);
            }
        }
        id
    }
    /// Põe um arquivo à disposição do celular.
    pub fn offer(&mut self, p: &Path) -> bool {
        let Some(m) = std::fs::metadata(p).ok().filter(|m| m.is_file()) else { return false };
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        self.add(true, What::File { path: p.to_path_buf(), name, size: m.len() }, Stage::Done, "");
        true
    }
    /// Troca o código: quem tinha o antigo não entra mais, e quem estava dentro sai.
    pub fn renew(&mut self) {
        self.token = secret();
        self.guests.clear();
    }
    fn item(&mut self, id: u32) -> Option<&mut Item> {
        self.items.iter_mut().find(|i| i.id == id)
    }
}
/// 244 bits do gerador do Windows, em letras que cabem num endereço.
fn secret() -> String {
    let n = || windows::core::GUID::new().map(|g| g.to_u128()).expect(tr!("sem gerador de números"));
    format!("{:032x}", n() ^ n().rotate_left(61))
}
/// Compara sem parar na primeira diferença.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |v, (a, b)| v | (a ^ b)) == 0
}
/// Um nome que veio de fora vira um nome de arquivo seguro, sem pastas nem nomes reservados.
pub fn tidy(s: &str) -> (String, String) {
    let s = s.rsplit(['/', '\\']).next().unwrap_or("");
    let s: String = s.chars().map(|c| if ops::allowed(c) && !matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}') { c } else { '_' }).collect();
    let s = s.trim_matches([' ', '.']);
    let (stem, ext) = match s.rfind('.').filter(|i| *i > 0 && s.len() - i <= 16) {
        Some(i) => s.split_at(i),
        None => (s, ""),
    };
    let mut stem: String = stem.trim_end_matches([' ', '.']).chars().take(120).collect();
    let first = stem.split('.').next().unwrap_or("").trim().to_uppercase();
    let odd = ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&&*first) || (first.chars().count() == 4 && (first.starts_with("COM") || first.starts_with("LPT")));
    if stem.is_empty() || odd {
        stem = format!("arquivo{}{stem}", if stem.is_empty() { "" } else { "-" });
    }
    (stem, ext.to_string())
}
fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let (mut v, mut i) = (vec![], 0);
    while i < b.len() {
        let hex = |i: usize| b.get(i).and_then(|c| (*c as char).to_digit(16));
        match (b[i], hex(i + 1), hex(i + 2)) {
            (b'%', Some(x), Some(y)) => {
                v.push((x * 16 + y) as u8);
                i += 3;
            }
            (c, ..) => {
                v.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&v).into_owned()
}
fn encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}
fn json(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o += "\\\"",
            '\\' => o += "\\\\",
            '<' | '>' | '&' | '\u{2028}' | '\u{2029}' | '\0'..='\x1f' => o += &format!("\\u{:04x}", c as u32),
            c => o.push(c),
        }
    }
    o + "\""
}
fn device(agent: &str) -> &'static str {
    let all = [("iPhone", "iPhone"), ("iPad", "iPad"), ("Android", "Android"), ("Windows", tr!("Computador")), ("Macintosh", "Mac"), ("Linux", "Linux")];
    all.iter().find(|a| agent.contains(a.0)).map_or(tr!("Aparelho"), |a| a.1)
}

pub struct Server {
    pub room: Arc<Mutex<Room>>,
    pub at: SocketAddr,
    stop: Arc<AtomicBool>,
}
struct Host {
    room: Arc<Mutex<Room>>,
    at: SocketAddr,
    stop: Arc<AtomicBool>,
    bell: Box<dyn Fn() + Send + Sync>,
    busy: AtomicUsize,
}
struct Asked {
    way: String,
    path: String,
    query: String,
    heads: Vec<(String, String)>,
    /// O começo do corpo, que veio junto com o pedido.
    rest: Vec<u8>,
}
impl Asked {
    fn head(&self, k: &str) -> &str {
        self.heads.iter().find(|h| h.0 == k).map_or("", |h| &h.1)
    }
    fn cookie(&self) -> &str {
        self.head("cookie").split(';').filter_map(|c| c.trim().split_once('=')).find(|c| c.0 == "smooth").map_or("", |c| c.1)
    }
}
impl Server {
    pub fn open(ip: Ipv4Addr, room: Arc<Mutex<Room>>, bell: impl Fn() + Send + Sync + 'static) -> Result<Server> {
        // Escuta só neste endereço. Com a porta de costume ocupada, qualquer outra serve.
        let l = TcpListener::bind((ip, if cfg!(test) { 0 } else { PORT })).or_else(|_| TcpListener::bind((ip, 0)))?;
        let (at, stop) = (l.local_addr()?, Arc::new(AtomicBool::new(false)));
        let h = Arc::new(Host { room: room.clone(), at, stop: stop.clone(), bell: Box::new(bell), busy: AtomicUsize::new(0) });
        std::thread::spawn(move || {
            for s in l.incoming() {
                if h.stop.load(Ordering::Relaxed) {
                    return;
                }
                let Ok(s) = s else {
                    std::thread::sleep(Duration::from_millis(50));
                    continue;
                };
                if !s.peer_addr().is_ok_and(|p| near(p.ip())) || h.busy.fetch_add(1, Ordering::Relaxed) >= MOST {
                    if s.peer_addr().is_ok_and(|p| near(p.ip())) {
                        h.busy.fetch_sub(1, Ordering::Relaxed);
                    }
                    continue;
                }
                let h = h.clone();
                std::thread::spawn(move || {
                    let _ = h.serve(s);
                    h.busy.fetch_sub(1, Ordering::Relaxed);
                });
            }
        });
        Ok(Server { room, at, stop })
    }
    pub fn url(&self) -> String {
        format!("http://{}/{}", self.at, self.room().token)
    }
    pub fn room(&self) -> MutexGuard<'_, Room> {
        self.room.lock().unwrap_or_else(|e| e.into_inner())
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // Acorda quem está esperando a próxima conexão.
        let _ = TcpStream::connect_timeout(&self.at, Duration::from_millis(200));
    }
}
fn reply(s: &mut TcpStream, code: &str, kind: &str, more: &str, body: &[u8]) -> Result<()> {
    let head = format!("HTTP/1.1 {code}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\n{more}\r\n", body.len());
    s.write_all(head.as_bytes())?;
    s.write_all(body)?;
    s.flush()
}
fn plain(s: &mut TcpStream, code: &str, body: &str) -> Result<()> {
    reply(s, code, "text/plain; charset=utf-8", "", body.as_bytes())
}
fn bad(s: &'static str) -> Error {
    Error::new(ErrorKind::InvalidData, s)
}
fn ask(s: &mut TcpStream) -> Result<Asked> {
    let began = Instant::now();
    let mut b: Vec<u8> = vec![];
    let end = loop {
        if let Some(i) = b.windows(4).position(|w| w == b"\r\n\r\n") {
            break i;
        }
        // Um pedido a conta-gotas não segura o lugar dos outros.
        if b.len() > HEAD || began.elapsed() > Duration::from_secs(12) {
            return Err(bad(tr!("pedido grande ou lento demais")));
        }
        let mut c = [0; 4096];
        let n = s.read(&mut c)?;
        if n == 0 {
            return Err(bad("cortado"));
        }
        b.extend(&c[..n]);
    };
    let head = String::from_utf8_lossy(&b[..end]).into_owned();
    let mut l = head.split("\r\n");
    let mut first = l.next().unwrap_or("").split(' ');
    let (way, target) = (first.next().unwrap_or("").to_string(), first.next().unwrap_or("").to_string());
    let (path, query) = target.split_once('?').unwrap_or((&target, ""));
    let heads = l.filter_map(|l| l.split_once(':')).map(|(k, v)| (k.trim().to_lowercase(), v.trim().to_string())).collect();
    Ok(Asked { way, path: path.into(), query: query.into(), heads, rest: b[end + 4..].to_vec() })
}

impl Host {
    fn room(&self) -> MutexGuard<'_, Room> {
        self.room.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn serve(&self, mut s: TcpStream) -> Result<()> {
        let ip = s.peer_addr()?.ip();
        s.set_read_timeout(Some(Duration::from_secs(10)))?;
        s.set_write_timeout(Some(Duration::from_secs(60)))?;
        let _ = s.set_nodelay(true);
        let a = ask(&mut s)?;
        let r = self.answer(&mut s, &a, ip);
        // Espera o outro lado ler a resposta antes de cortar o que ele ainda manda.
        let _ = s.shutdown(Shutdown::Write);
        let _ = s.set_read_timeout(Some(Duration::from_millis(400)));
        let _ = std::io::copy(&mut (&s).take(1 << 20), &mut std::io::sink());
        r
    }
    fn answer(&self, s: &mut TcpStream, a: &Asked, ip: IpAddr) -> Result<()> {
        // Um site qualquer não pode se passar por este endereço nem mandar pedidos no nome da pessoa.
        let host = self.at.to_string();
        if a.head("host") != host {
            return plain(s, "403 Forbidden", "");
        }
        let post = a.way == "POST";
        if !post && a.way != "GET" {
            return plain(s, "405 Method Not Allowed", "");
        }
        if post && (a.head("x-smooth") != "1" || (!a.head("origin").is_empty() && a.head("origin") != format!("http://{host}"))) {
            return plain(s, "403 Forbidden", "");
        }
        if !post && a.path.len() > 1 && same(&a.path[1..], &self.room().token) {
            return self.page(s, a, ip);
        }
        if !a.path.starts_with("/a/") {
            return plain(s, "404 Not Found", tr!("Leia de novo o código que está na tela do computador."));
        }
        let who = {
            let mut r = self.room();
            r.guests.iter_mut().find(|g| g.ip == ip && same(&g.key, a.cookie())).map(|g| {
                g.seen = Instant::now();
                (g.name, g.ok)
            })
        };
        let Some((who, ok)) = who else { return plain(s, "401 Unauthorized", "") };
        if a.path == "/a/state" && !post {
            let body = match ok {
                None => "{\"ok\":0}".into(),
                Some(false) => "{\"ok\":2}".into(),
                Some(true) => self.state(),
            };
            return reply(s, "200 OK", "application/json; charset=utf-8", "", body.as_bytes());
        }
        if ok != Some(true) {
            return plain(s, "403 Forbidden", "");
        }
        match (post, a.path.as_str()) {
            (true, "/a/text") => self.text(s, a, who),
            (true, "/a/file") => self.take(s, a, who),
            (false, p) => match p.strip_prefix("/a/get/").and_then(|n| n.parse().ok()) {
                Some(id) => self.give(s, a, id, who),
                None => plain(s, "404 Not Found", ""),
            },
            _ => plain(s, "404 Not Found", ""),
        }
    }
    fn page(&self, s: &mut TcpStream, a: &Asked, ip: IpAddr) -> Result<()> {
        let mut cookie = String::new();
        {
            let mut r = self.room();
            if !r.guests.iter().any(|g| g.ip == ip && same(&g.key, a.cookie())) {
                r.guests.retain(|g| g.ok == Some(true) || g.seen.elapsed() < Duration::from_secs(120));
                if r.guests.iter().filter(|g| g.ok != Some(true)).count() >= WAITING {
                    drop(r);
                    return plain(s, "429 Too Many Requests", tr!("Há aparelhos demais esperando."));
                }
                let key = secret();
                cookie = format!("Set-Cookie: smooth={key}; Path=/; HttpOnly; SameSite=Strict\r\n");
                r.next += 1;
                let id = r.next;
                r.guests.push(Guest { id, key, ip, name: device(a.head("user-agent")), ok: None, seen: Instant::now() });
            }
        }
        if !cookie.is_empty() {
            (self.bell)();
        }
        let nonce = secret();
        let more = format!("{cookie}Content-Security-Policy: default-src 'none'; style-src 'nonce-{nonce}'; script-src 'nonce-{nonce}'; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'\r\n");
        reply(s, "200 OK", "text/html; charset=utf-8", &more, page(&nonce).as_bytes())
    }
    /// O que está à disposição do celular.
    fn state(&self) -> String {
        let r = self.room();
        let v: Vec<String> = r
            .items
            .iter()
            .filter(|i| i.out)
            .rev()
            .take(100)
            .map(|i| match &i.what {
                What::File { name, size, .. } => format!("{{\"id\":{},\"name\":{},\"size\":{size}}}", i.id, json(name)),
                What::Text(t) => format!("{{\"id\":{},\"text\":{}}}", i.id, json(t)),
            })
            .collect();
        format!("{{\"ok\":1,\"items\":[{}]}}", v.join(","))
    }
    fn text(&self, s: &mut TcpStream, a: &Asked, who: &'static str) -> Result<()> {
        let n: usize = a.head("content-length").parse().map_err(|_| bad(tr!("sem tamanho")))?;
        if n > TEXT {
            return plain(s, "413 Content Too Large", tr!("O texto é grande demais."));
        }
        let mut b = a.rest.clone();
        b.truncate(n);
        let mut more = vec![0; n - b.len()];
        s.read_exact(&mut more)?;
        b.extend(more);
        let t = String::from_utf8_lossy(&b).trim().replace('\0', "");
        if !t.is_empty() {
            self.room().add(false, What::Text(t), Stage::Done, who);
            (self.bell)();
        }
        plain(s, "200 OK", "ok")
    }
    /// Recebe um arquivo. Até chegar inteiro, ele tem outro nome.
    fn take(&self, s: &mut TcpStream, a: &Asked, who: &'static str) -> Result<()> {
        let Ok(size) = a.head("content-length").parse::<u64>() else { return plain(s, "411 Length Required", "") };
        let name = decode(a.query.split('&').find_map(|q| q.strip_prefix("name=")).unwrap_or(""));
        let (stem, ext) = tidy(&name);
        let dir = self.room().folder.clone();
        if std::fs::create_dir_all(&dir).is_err() {
            return plain(s, "500 Internal Server Error", tr!("O computador não conseguiu abrir a pasta dos recebidos."));
        }
        if room_left(&dir).is_some_and(|n| n < size.saturating_add(200 << 20)) {
            return plain(s, "507 Insufficient Storage", tr!("Não cabe no disco do computador."));
        }
        let id = self.room().add(false, What::File { path: PathBuf::new(), name: format!("{stem}{ext}"), size }, Stage::Going(0), who);
        (self.bell)();
        let part = ops::free(&dir, &format!("{stem}{ext}.{id}"), ".parte");
        let r = self.pour(s, a, &part, id, size);
        let mut g = self.room();
        let done = r.and_then(|_| {
            // Com a sala trancada, dois envios não escolhem o mesmo nome.
            let to = ops::free(&dir, &stem, &ext);
            std::fs::rename(&part, &to)?;
            Ok(to)
        });
        let r = match done {
            Ok(to) => {
                // O Windows passa a saber que veio de fora, como faz com um download.
                let _ = std::fs::write(format!("{}:Zone.Identifier", to.display()), "[ZoneTransfer]\r\nZoneId=3\r\n");
                if let Some(i) = g.item(id) {
                    let name = to.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    (i.what, i.stage) = (What::File { path: to, name, size }, Stage::Done);
                }
                Ok(())
            }
            Err(e) => {
                let _ = std::fs::remove_file(&part);
                if let Some(i) = g.item(id) {
                    i.stage = Stage::Failed(if e.kind() == ErrorKind::StorageFull { tr!("Faltou espaço no disco") } else { tr!("Não chegou inteiro") });
                }
                Err(e)
            }
        };
        drop(g);
        (self.bell)();
        match r {
            Ok(()) => plain(s, "200 OK", "ok"),
            Err(_) => plain(s, "500 Internal Server Error", tr!("O arquivo não chegou inteiro.")),
        }
    }
    fn pour(&self, s: &mut TcpStream, a: &Asked, part: &Path, id: u32, size: u64) -> Result<()> {
        s.set_read_timeout(Some(Duration::from_secs(45)))?;
        let mut f = File::options().write(true).create_new(true).open(part)?;
        let mut done = 0u64;
        let mut told = Instant::now();
        let mut b = vec![0u8; 256 << 10];
        let first = &a.rest[..a.rest.len().min(size.min(usize::MAX as u64) as usize)];
        f.write_all(first)?;
        done += first.len() as u64;
        while done < size {
            let n = s.read(&mut b[..(size - done).min(256 << 10) as usize])?;
            if n == 0 {
                return Err(bad("cortado"));
            }
            f.write_all(&b[..n])?;
            done += n as u64;
            if told.elapsed() > Duration::from_millis(80) {
                told = Instant::now();
                if self.stop.load(Ordering::Relaxed) {
                    return Err(bad("parou"));
                }
                // Tirado da lista no computador: a pessoa cancelou.
                match self.room().item(id) {
                    Some(i) => i.stage = Stage::Going(done),
                    None => return Err(bad("cancelado")),
                }
                (self.bell)();
            }
        }
        f.flush()
    }
    fn give(&self, s: &mut TcpStream, a: &Asked, id: u32, who: &'static str) -> Result<()> {
        let Some((path, name)) = self.room().items.iter().find(|i| i.id == id && i.out).and_then(|i| match &i.what {
            What::File { path, name, .. } => Some((path.clone(), name.clone())),
            _ => None,
        }) else {
            return plain(s, "404 Not Found", tr!("O computador já tirou este arquivo da lista."));
        };
        let Ok(mut f) = File::open(&path) else { return plain(s, "410 Gone", tr!("Este arquivo não está mais no computador.")) };
        let size = f.metadata()?.len();
        // Um pedaço só, para continuar um download que parou.
        let part = a.head("range").strip_prefix("bytes=").and_then(|r| r.split_once('-')).and_then(|(x, y)| {
            let from: u64 = x.parse().ok()?;
            let to = if y.is_empty() { size.checked_sub(1)? } else { y.parse::<u64>().ok()?.min(size.checked_sub(1)?) };
            (from <= to).then_some((from, to))
        });
        let (from, to) = part.unwrap_or((0, size.saturating_sub(1)));
        let long = if size == 0 { 0 } else { to - from + 1 };
        let (code, more) = if part.is_some() { ("206 Partial Content", format!("Content-Range: bytes {from}-{to}/{size}\r\n")) } else { ("200 OK", String::new()) };
        let safe: String = name.chars().map(|c| if c.is_ascii_graphic() && c != '"' && c != '\\' || c == ' ' { c } else { '_' }).collect();
        let head = format!("HTTP/1.1 {code}\r\nContent-Type: application/octet-stream\r\nContent-Length: {long}\r\nContent-Disposition: attachment; filename=\"{safe}\"; filename*=UTF-8''{}\r\nAccept-Ranges: bytes\r\nConnection: close\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\n{more}\r\n", encode(&name));
        s.write_all(head.as_bytes())?;
        f.seek(SeekFrom::Start(from))?;
        let mut b = vec![0u8; 256 << 10];
        let mut left = long;
        while left > 0 {
            let n = f.read(&mut b[..left.min(256 << 10) as usize])?;
            if n == 0 || self.stop.load(Ordering::Relaxed) {
                return Err(bad("cortado"));
            }
            s.write_all(&b[..n])?;
            left -= n as u64;
        }
        if to + 1 >= size {
            if let Some(i) = self.room().item(id) {
                i.who = who;
            }
            (self.bell)();
        }
        Ok(())
    }
}
fn room_left(p: &Path) -> Option<u64> {
    let mut n = 0;
    unsafe { windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(&windows::core::HSTRING::from(p), Some(&mut n), None, None) }.ok()?;
    Some(n)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn say(at: SocketAddr, s: &[u8]) -> (String, Vec<u8>) {
        let mut c = TcpStream::connect(at).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        c.write_all(s).unwrap();
        let mut b = vec![];
        let _ = c.read_to_end(&mut b);
        let i = b.windows(4).position(|w| w == b"\r\n\r\n").unwrap_or(b.len());
        (String::from_utf8_lossy(&b[..i]).into_owned(), b.get(i + 4..).unwrap_or(&[]).to_vec())
    }
    #[test]
    fn nomes_que_chegam() {
        let t = |s: &str| {
            let (a, b) = tidy(s);
            a + &b
        };
        assert_eq!(t("Foto de férias.JPG"), "Foto de férias.JPG");
        assert_eq!(t("..\\..\\Windows\\x.exe"), "x.exe");
        assert_eq!(t("/etc/a:b?.txt"), "a_b_.txt");
        assert_eq!(t("CON.txt"), "arquivo-CON.txt");
        assert_eq!(t("com1"), "arquivo-com1");
        assert_eq!(t(" ... "), "arquivo");
        assert_eq!(t("foto\u{202e}gpj.exe"), "foto_gpj.exe");
        assert!(t(&"a".repeat(999)).len() == 120);
    }
    #[test]
    fn so_entra_quem_pode() {
        let dir = std::env::temp_dir().join(format!("smooth-send-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let room = Arc::new(Mutex::new(Room::new(dir.clone())));
        let v = Server::open(Ipv4Addr::LOCALHOST, room.clone(), || {}).unwrap();
        let (at, token) = (v.at, v.room().token.clone());
        let get = |p: &str, more: &str| say(at, format!("GET {p} HTTP/1.1\r\nHost: {at}\r\n{more}\r\n").as_bytes());
        // Sem o código, com o código errado, ou por outro nome.
        assert!(get("/", "").0.contains("404"));
        assert!(get(&format!("/{}", secret()), "").0.contains("404"));
        assert!(get("/a/state", "").0.contains("401"));
        assert!(say(at, format!("GET /{token} HTTP/1.1\r\nHost: site.mau\r\n\r\n").as_bytes()).0.contains("403"));
        assert!(v.room().guests.is_empty());
        // Com o código entra, mas espera.
        let (h, body) = get(&format!("/{token}"), "User-Agent: Mozilla (iPhone; x)\r\n");
        assert!(h.contains("200 OK") && h.contains("frame-ancestors 'none'") && !String::from_utf8_lossy(&body).contains("NONCE"));
        let c = h.split("smooth=").nth(1).unwrap().split(';').next().unwrap().to_string();
        let c = format!("Cookie: a=b; smooth={c}\r\n");
        assert_eq!(v.room().guests[0].name, "iPhone");
        assert_eq!(get("/a/state", &c).1, b"{\"ok\":0}");
        let post = |p: &str, more: &str, body: &[u8]| say(at, &[format!("POST {p} HTTP/1.1\r\nHost: {at}\r\n{c}{more}Content-Length: {}\r\n\r\n", body.len()).as_bytes(), body].concat());
        assert!(post("/a/file?name=a.txt", "X-Smooth: 1\r\n", b"x").0.contains("403"));
        assert!(!dir.exists());
        // Permitido: manda, com o nome em ordem e sem passar por cima.
        v.room().guests[0].ok = Some(true);
        assert!(post("/a/file?name=a.txt", "", b"x").0.contains("403"), "sem a marca que um site não consegue pôr");
        assert!(post("/a/file?name=a.txt", "X-Smooth: 1\r\nOrigin: http://site.mau\r\n", b"x").0.contains("403"));
        let big: Vec<u8> = (0..3_000_000u32).map(|i| (i * 7) as u8).collect();
        assert!(post("/a/file?name=..%2FA%C3%A7%C3%A3o.bin", "X-Smooth: 1\r\n", &big).0.contains("200"));
        assert!(post("/a/file?name=A%C3%A7%C3%A3o.bin", "X-Smooth: 1\r\n", b"").0.contains("200"));
        assert_eq!(std::fs::read(dir.join("Ação.bin")).unwrap(), big);
        assert_eq!(std::fs::read(dir.join("Ação (2).bin")).unwrap(), b"");
        assert!(std::fs::read_to_string(format!("{}:Zone.Identifier", dir.join("Ação.bin").display())).unwrap().contains("ZoneId=3"));
        assert!(post("/a/text", "X-Smooth: 1\r\n", "olá <b>".as_bytes()).0.contains("200"));
        assert!(matches!(&v.room().items.last().unwrap().what, What::Text(t) if t == "olá <b>"));
        // Cortado no meio: some o pedaço.
        let mut s = TcpStream::connect(at).unwrap();
        s.write_all(format!("POST /a/file?name=meio.bin HTTP/1.1\r\nHost: {at}\r\n{c}X-Smooth: 1\r\nContent-Length: 1000\r\n\r\nabc").as_bytes()).unwrap();
        std::thread::sleep(Duration::from_millis(200));
        drop(s);
        std::thread::sleep(Duration::from_millis(500));
        assert!(matches!(v.room().items.last().unwrap().stage, Stage::Failed(_)));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
        // Do computador para o celular, inteiro e em pedaço.
        assert!(v.room().offer(&dir.join("Ação.bin")) && !v.room().offer(&dir));
        let id = v.room().items.last().unwrap().id;
        assert!(String::from_utf8(get("/a/state", &c).1).unwrap().contains("\"name\":\"Ação.bin\",\"size\":3000000"));
        let (h, b) = get(&format!("/a/get/{id}"), &c);
        assert!(h.contains("filename*=UTF-8''A%C3%A7%C3%A3o.bin") && b == big);
        assert_eq!(v.room().items.last().unwrap().who, "iPhone");
        let (h, b) = get(&format!("/a/get/{id}"), &format!("{c}Range: bytes=10-19\r\n"));
        assert!(h.contains("206") && h.contains("bytes 10-19/3000000") && b == big[10..20]);
        // O que o próprio celular mandou não é servido, nem nada fora da lista.
        assert!(get("/a/get/1", &c).0.contains("404") && get("/a/get/..%2Fx", &c).0.contains("404"));
        // Código novo: todo mundo sai.
        v.room().renew();
        assert!(get("/a/state", &c).0.contains("401") && get(&format!("/{token}"), "").0.contains("404"));
        drop(v);
        std::thread::sleep(Duration::from_millis(300));
        assert!(TcpStream::connect_timeout(&at, Duration::from_millis(300)).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
