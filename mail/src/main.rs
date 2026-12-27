//! O e-mail: contas IMAP de qualquer provedor, lidas direto do servidor, sem passar por ninguém.
#![windows_subsystem = "windows"]
#[cfg(debug_assertions)]
mod fake;
mod html;
mod imap;
mod mime;
mod smtp;
mod store;
mod tls;
mod wire;
mod work;

use imap::{Folder, Head, Role};
use mime::{Draft, File, Letter, Who};
use smooth_base::area::Area;
use smooth_base::field::{Did, Field};
use smooth_base::menu::{Item, Row};
use smooth_base::shell::{self, About, Desk, Program, Reply, Tone, Ui, BAR, MINE, PAD};
use smooth_base::win::{self, Ev};
use smooth_base::{files, lang, ops, pick, style, tr};
use smooth_compose::{Align, Painter, TextStyle};
use smooth_shapes::color::{rgb, Color};
use smooth_shapes::{rect, Rect};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{SystemTime, UNIX_EPOCH};
use store::{Account, Help, Open, Pack};
use windows::core::Result;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use wire::Oops;
use work::{Cmd, Link, Out};

const SEEK: usize = MINE;
const DRAFT: usize = MINE + 1;
const SIDE: f32 = 196.0;
const LIST: f32 = 332.0;
const ROW: f32 = 64.0;
const DIR: f32 = 34.0;
/// Os provedores param em 25 MB, contando o terço a mais que um anexo ocupa no caminho.
const MOST: usize = 18 << 20;

const FIND: usize = 0;
const NAME: usize = 1;
const MAIL: usize = 2;
const WORD: usize = 3;
const IMAP: usize = 4;
const SMTP: usize = 5;
const TO: usize = 6;
const CC: usize = 7;
const BCC: usize = 8;
const SUBJECT: usize = 9;
const TEXT: usize = 10;
const FIELDS: usize = 11;

#[derive(Clone, Copy, PartialEq)]
enum Act {
    Field(usize),
    Eye,
    Enter,
    Help,
    Servers,
    Write,
    Dir(usize, usize),
    Pick(u32),
    Older,
    Refresh,
    Accounts,
    Add,
    Drop(usize),
    DropNow(usize),
    Fix(usize),
    Close,
    Words,
    Answer(bool),
    Forward,
    Trash,
    TrashNow,
    Star,
    Unread,
    More,
    Site(bool),
    MoveMenu,
    Move(usize),
    File(usize),
    FileOpen(usize),
    FileSave(usize),
    SaveAll,
    Follow(usize),
    Copies,
    Attach,
    Loose(usize),
    Send,
    SendNow,
    Discard,
    Gone,
    Suggest(usize),
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum Page {
    /// Entrar numa conta.
    Setup,
    Accounts,
    Read,
    Write,
}
struct Post {
    acc: Account,
    /// Diz de quem é cada resposta, mesmo depois de tirar uma conta do meio.
    id: usize,
    tx: Sender<Cmd>,
    link: Link,
    folders: Vec<Folder>,
    unread: u32,
}
struct Line {
    head: Head,
    l: Letter,
}
struct Mail {
    dir: PathBuf,
    posts: Vec<Post>,
    ids: usize,
    /// A conta que ainda não provou que entra.
    trial: Option<Post>,
    cur: usize,
    folder: String,
    lines: Vec<Line>,
    total: u32,
    many: u32,
    found: Option<String>,
    loading: bool,
    sel: Vec<u32>,
    one: Option<u32>,
    /// De onde o Shift estende.
    from: u32,
    letter: Option<Rc<Letter>>,
    trouble: bool,
    kept: HashMap<(usize, String, u32), Rc<Letter>>,
    page: html::Page,
    view: Area,
    words: Field,
    over: Option<usize>,
    at: Page,
    fields: [Field; FIELDS],
    left: [f32; FIELDS],
    focus: usize,
    held: bool,
    eye: bool,
    servers: bool,
    wrong: String,
    text: Area,
    copies: bool,
    reply: Option<(String, u32)>,
    refs: (String, String),
    files: Vec<File>,
    sending: bool,
    known: Vec<Who>,
    hints: Vec<Who>,
    side: f32,
    tx: Sender<(usize, Out)>,
    rx: Receiver<(usize, Out)>,
    #[cfg(debug_assertions)]
    fake: Option<fake::Fake>,
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}
fn chance() -> String {
    let mut b = [0u8; 12];
    let _ = unsafe { windows::Win32::Security::Cryptography::BCryptGenRandom(None, &mut b, windows::Win32::Security::Cryptography::BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
    b.iter().map(|b| format!("{b:02x}")).collect()
}
fn row(icon: char, text: &'static str, keys: &'static str, act: Act) -> Row<Act> {
    Row::Item(Item { icon, text, keys, act, on: true, red: false })
}
const MONTHS: [&str; 12] = ["janeiro", "fevereiro", "março", "abril", "maio", "junho", "julho", "agosto", "setembro", "outubro", "novembro", "dezembro"];
fn month(m: u16) -> &'static str {
    lang::t(MONTHS[(m as usize).clamp(1, 12) - 1])
}
/// Na lista: a hora de hoje, "ontem", ou o dia.
fn short(t: i64) -> String {
    if t <= 0 {
        return String::new();
    }
    let ((d, _), (n, _), (y, _)) = (mime::local(t), mime::local(now()), mime::local(now() - 86400));
    let day = |s: &windows::Win32::Foundation::SYSTEMTIME| (s.wYear, s.wMonth, s.wDay);
    if day(&d) == day(&n) {
        format!("{:02}:{:02}", d.wHour, d.wMinute)
    } else if day(&d) == day(&y) {
        tr!("ontem").into()
    } else if d.wYear == n.wYear {
        tr!("{} {}", d.wDay, month(d.wMonth).chars().take(3).collect::<String>())
    } else {
        tr!("{}/{}/{}", format_args!("{:02}", d.wDay), format_args!("{:02}", d.wMonth), d.wYear)
    }
}
fn long(t: i64) -> String {
    if t <= 0 {
        return String::new();
    }
    let (d, _) = mime::local(t);
    format!("{}, {:02}:{:02}", tr!("{} de {} de {}", d.wDay, month(d.wMonth), d.wYear), d.wHour, d.wMinute)
}
fn title(f: &Folder) -> &str {
    match f.role {
        Role::Inbox => tr!("Caixa de entrada"),
        Role::Flagged => tr!("Com estrela"),
        Role::Sent => tr!("Enviados"),
        Role::Drafts => tr!("Rascunhos"),
        Role::All => tr!("Todas as mensagens"),
        Role::Junk => tr!("Spam"),
        // Em inglês, a do Windows e a do e-mail têm nomes diferentes.
        Role::Trash if lang::english() => "Trash",
        Role::Trash => tr!("Lixeira"),
        Role::Plain => &f.name,
    }
}
fn glyph(r: Role) -> char {
    match r {
        Role::Inbox => '\u{E715}',
        Role::Flagged => '\u{E734}',
        Role::Sent => '\u{E724}',
        Role::Drafts => '\u{E70F}',
        Role::All => '\u{E8F1}',
        Role::Junk => '\u{E7BA}',
        Role::Trash => '\u{E74D}',
        Role::Plain => '\u{E8B7}',
    }
}
fn face(p: &Painter, r: Rect, w: &Who) {
    let s = w.short();
    let n = w.mail.to_lowercase().bytes().fold(7u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32));
    p.fill(r, r.w / 2.0, rgb([0x5b8def, 0x9b6cf0, 0xd9608c, 0xdb7a45, 0x4aa672, 0x3b9fb8, 0xb08b2e, 0x7a86a8][n as usize % 8]));
    let c: String = s.chars().find(|c| c.is_alphanumeric()).map_or("?".into(), |c| c.to_uppercase().collect());
    p.text(&c, r, style(r.w * 0.42, 700, Color::WHITE, Align::Center));
}
/// Nomes de pasta num menu, que só aceita textos que duram para sempre: cada um é guardado uma vez.
fn forever(s: &str) -> &'static str {
    thread_local!(static ALL: std::cell::RefCell<std::collections::HashSet<&'static str>> = Default::default());
    ALL.with_borrow_mut(|a| match a.get(s) {
        Some(s) => s,
        None => {
            let s: &'static str = Box::leak(s.to_string().into_boxed_str());
            a.insert(s);
            s
        }
    })
}
/// O que se abre com um clique não pode ser um programa.
fn risky(name: &str) -> bool {
    let e = name.rsplit('.').next().unwrap_or("").to_lowercase();
    ["exe", "msi", "msix", "appx", "bat", "cmd", "com", "ps1", "psm1", "vbs", "vbe", "js", "jse", "wsf", "wsh", "hta", "scr", "pif", "lnk", "url", "reg", "jar", "cpl", "dll", "chm", "iso", "img", "vhd", "vhdx", "one", "application", "appref-ms", "msc", "scf", "inf", "html", "htm", "svg", "docm", "xlsm", "pptm"].contains(&e.as_str())
}
/// Grava com a marca de "veio da internet", para o Windows e o Office desconfiarem.
fn put(p: &std::path::Path, b: &[u8]) -> bool {
    let ok = p.parent().is_some_and(|d| std::fs::create_dir_all(d).is_ok()) && std::fs::write(p, b).is_ok();
    if ok {
        let _ = std::fs::write(format!("{}:Zone.Identifier", p.display()), "[ZoneTransfer]\r\nZoneId=3\r\n");
    }
    ok
}
/// Os endereços de um campo, ou o pedaço que não é endereço.
fn addresses(s: &str) -> std::result::Result<Vec<Who>, String> {
    let v = mime::people(s);
    if let Some(b) = v.iter().find(|w| !smtp::plain(&w.mail)) {
        return Err(b.mail.clone());
    }
    if !s.contains('"') {
        if let Some(b) = s.split([',', ';']).map(str::trim).find(|p| !p.is_empty() && !p.contains('@')) {
            return Err(b.into());
        }
    }
    Ok(v)
}
fn list(v: &[Who]) -> String {
    v.iter().map(|w| if w.name.contains([',', ';', '<', ':', '(']) { format!("\"{}\" <{}>", w.name.replace('"', ""), w.mail) } else { w.full() }).collect::<Vec<_>>().join(", ")
}
fn quoted(s: &str) -> String {
    s.lines().map(|l| if l.starts_with('>') { format!(">{l}") } else { format!("> {l}") }.trim_end().to_string()).collect::<Vec<_>>().join("\n")
}

impl Mail {
    fn s(&self, i: usize) -> String {
        self.fields[i].string()
    }
    fn set(&mut self, i: usize, s: &str) {
        self.fields[i] = Field::new(s);
    }
    fn post(&self) -> Option<&Post> {
        self.posts.get(self.cur)
    }
    fn ask(&self, c: Cmd) {
        if let Some(p) = self.post() {
            let _ = p.tx.send(c);
        }
    }
    fn role(&self) -> Role {
        self.post().and_then(|p| p.folders.iter().find(|f| f.raw == self.folder)).map_or(Role::Plain, |f| f.role)
    }
    fn start(&mut self, d: &Desk<Self>, acc: Account) -> Post {
        self.ids += 1;
        let (id, tx, bell) = (self.ids, self.tx.clone(), d.bell());
        let go = work::start(acc.clone(), move |o| {
            let _ = tx.send((id, o));
            bell();
        });
        Post { acc, id, tx: go, link: Link::Calling, folders: vec![], unread: 0 }
    }
    fn save(&self) -> bool {
        store::save(&self.dir.join("contas.bin"), &store::write_accounts(&self.posts.iter().map(|p| p.acc.clone()).collect::<Vec<_>>()))
    }
    fn show(&mut self, heads: Vec<Head>) {
        self.lines = heads.into_iter().map(|h| Line { l: Letter::heads(&h.raw), head: h }).collect();
        for l in &self.lines {
            for w in std::iter::once(&l.l.from).chain(&l.l.to).chain(&l.l.cc) {
                if !w.mail.is_empty() && self.known.len() < 2000 && !self.known.iter().any(|k| k.mail.eq_ignore_ascii_case(&w.mail)) {
                    self.known.push(w.clone());
                }
            }
        }
        let has = |id: &u32| self.lines.iter().any(|l| l.head.uid == *id);
        self.sel.retain(has);
        if self.one.is_some_and(|o| !has(&o)) {
            self.shut();
        }
    }
    /// Muda para uma pasta; a lista guardada aparece enquanto a de agora não vem.
    fn go(&mut self, d: &mut Desk<Self>, acc: usize, folder: &str) {
        (self.cur, self.folder, self.many, self.found) = (acc, folder.into(), 100, None);
        self.fields[FIND] = Field::default();
        self.lines.clear();
        self.sel.clear();
        self.shut();
        self.total = 0;
        self.loading = true;
        if folder == "INBOX" {
            if let Some((f, h)) = self.post().and_then(|p| store::load(&p.acc.file(&self.dir))).and_then(|b| store::read_list(&b)) {
                self.total = h.len() as u32;
                if self.posts[acc].folders.is_empty() {
                    self.posts[acc].folders = f;
                }
                self.show(h);
            }
        }
        self.ask(Cmd::Open(folder.into(), self.many));
        d.jump(0.0);
        self.name(d);
    }
    fn name(&self, d: &mut Desk<Self>) {
        let n: u32 = self.posts.iter().map(|p| p.unread).sum();
        d.title = if n > 0 { format!("{} ({n})", tr!("E-mail")) } else { tr!("E-mail").into() };
    }
    fn shut(&mut self) {
        (self.one, self.letter, self.trouble, self.over) = (None, None, false, None);
        self.page = html::Page::default();
        self.view = Area::default();
        self.words = Field::default();
    }
    fn pick(&mut self, d: &mut Desk<Self>, id: u32) {
        self.shut();
        (self.one, self.from, self.at) = (Some(id), id, Page::Read);
        self.sel = vec![id];
        let key = (self.post().map_or(0, |p| p.id), self.folder.clone(), id);
        match self.kept.get(&key).cloned() {
            Some(l) => self.open(d, l),
            None => self.ask(Cmd::Read(self.folder.clone(), id)),
        }
        d.paint();
    }
    fn open(&mut self, d: &mut Desk<Self>, l: Rc<Letter>) {
        self.page = if l.text.trim().is_empty() || l.html.len() > 40 && l.text.trim().len() < 20 { html::read(&l.html) } else { html::bare(&l.text) };
        if self.page.text.trim().is_empty() && l.html.is_empty() {
            self.page.text = String::new();
        }
        // Um texto sem fim deixaria a janela lenta; inteiro, ele se vê no navegador.
        if let Some((n, _)) = self.page.text.char_indices().nth(200_000) {
            self.page.text.truncate(n);
            let most = self.page.text.encode_utf16().count();
            self.page.links.retain(|l| l.1 <= most);
            self.page.bold.retain(|b| b.1 <= most);
            self.page.text.push('…');
        }
        self.view = Area::page(self.page.bold.clone(), self.page.links.iter().map(|l| (l.0, l.1)).collect());
        self.words = Field::new(&self.page.text);
        self.words.mark(0, 0);
        self.letter = Some(l);
        // Quem abriu, leu.
        if let Some(id) = self.one {
            self.flag(&[id], "\\Seen", true);
            self.name(d);
        }
    }
    fn flag(&mut self, ids: &[u32], flag: &'static str, on: bool) {
        let mut go = vec![];
        for l in self.lines.iter_mut().filter(|l| ids.contains(&l.head.uid)) {
            let now = if flag == "\\Seen" { &mut l.head.seen } else { &mut l.head.star };
            if std::mem::replace(now, on) != on {
                go.push(l.head.uid);
            }
        }
        if go.is_empty() {
            return;
        }
        if flag == "\\Seen" && self.folder == "INBOX" {
            let p = &mut self.posts[self.cur];
            p.unread = if on { p.unread.saturating_sub(go.len() as u32) } else { p.unread + go.len() as u32 };
        }
        self.ask(Cmd::Flag(self.folder.clone(), go, flag, on));
    }
    /// Tira da lista já, sem esperar o servidor, e mostra a seguinte.
    fn take(&mut self, d: &mut Desk<Self>, ids: &[u32]) {
        let next = self.lines.iter().position(|l| ids.contains(&l.head.uid)).and_then(|i| self.lines[i..].iter().find(|l| !ids.contains(&l.head.uid)).or(self.lines[..i].last())).map(|l| l.head.uid);
        let gone = self.lines.iter().filter(|l| ids.contains(&l.head.uid));
        let new = gone.clone().filter(|l| !l.head.seen).count() as u32;
        self.total = self.total.saturating_sub(gone.count() as u32);
        if self.folder == "INBOX" {
            self.posts[self.cur].unread = self.posts[self.cur].unread.saturating_sub(new);
        }
        self.lines.retain(|l| !ids.contains(&l.head.uid));
        self.sel.clear();
        let open = self.one.is_some();
        self.shut();
        // Só segue lendo quem estava lendo uma de cada vez.
        if let (Some(n), true) = (next, open && ids.len() == 1) {
            self.pick(d, n);
        }
        self.name(d);
    }
    fn trash(&mut self, d: &mut Desk<Self>, sure: bool) -> Result<()> {
        let ids = self.sel.clone();
        if ids.is_empty() {
            return Ok(());
        }
        let to = self.post().and_then(|p| p.folders.iter().find(|f| f.role == Role::Trash)).map(|f| f.raw.clone());
        let last = self.role() == Role::Trash || to.is_none();
        if last && !sure {
            let t = if ids.len() == 1 { tr!("Apagar de vez?").to_string() } else { tr!("Apagar {} mensagens de vez?", ids.len()) };
            return d.ask(t, tr!("Não dá para trazer de volta."), vec![Reply { text: tr!("Apagar"), tone: Tone::Red, act: Some(Act::TrashNow) }, Reply { text: tr!("Cancelar"), tone: Tone::Plain, act: None }]);
        }
        self.ask(match to {
            Some(to) if !last => Cmd::Move(self.folder.clone(), ids.clone(), to),
            _ => Cmd::Erase(self.folder.clone(), ids.clone()),
        });
        d.say(match (last, ids.len()) {
            (true, _) => tr!("Apagada").to_string(),
            (_, 1) => tr!("Na Lixeira").to_string(),
            (_, n) => tr!("{} mensagens na Lixeira", n),
        });
        self.take(d, &ids);
        Ok(())
    }

    fn write(&mut self, to: &str, cc: &str, subject: &str, text: &str) {
        for i in [TO, CC, BCC, SUBJECT, TEXT] {
            self.set(i, "");
        }
        self.set(TO, to);
        self.set(CC, cc);
        self.set(SUBJECT, subject);
        self.set(TEXT, text);
        self.fields[TEXT].mark(0, 0);
        self.text = Area::default();
        (self.at, self.copies, self.files, self.reply, self.refs, self.wrong) = (Page::Write, !cc.is_empty(), vec![], None, Default::default(), String::new());
        self.hints.clear();
        self.focus = if to.is_empty() { TO } else { TEXT };
    }
    fn answer(&mut self, all: bool) {
        let (Some(l), Some(id)) = (self.letter.clone(), self.one) else { return };
        let me = self.post().map(|p| p.acc.mail.to_lowercase()).unwrap_or_default();
        let mine = l.from.mail.eq_ignore_ascii_case(&me);
        let mut to = if mine { l.to.clone() } else if l.back.is_empty() { vec![l.from.clone()] } else { l.back.clone() };
        let mut cc = vec![];
        if all {
            let has = |v: &[Who], w: &Who| v.iter().any(|x| x.mail.eq_ignore_ascii_case(&w.mail));
            for w in l.to.iter().chain(&l.cc) {
                if w.mail.to_lowercase() != me && !has(&to, w) && !has(&cc, w) {
                    cc.push(w.clone());
                }
            }
        }
        to.dedup_by(|a, b| a.mail.eq_ignore_ascii_case(&b.mail));
        let subject = if l.subject.to_lowercase().starts_with("re:") { l.subject.clone() } else { format!("Re: {}", l.subject) };
        let text = format!("\n\n{}\n{}", tr!("Em {}, {} escreveu:", long(l.at), l.from.short()), quoted(&self.page.text));
        self.write(&list(&to), &list(&cc), &subject, &text);
        (self.reply, self.refs) = (Some((self.folder.clone(), id)), (l.id.clone(), l.refs.clone()));
    }
    fn forward(&mut self) {
        let Some(l) = self.letter.clone() else { return };
        let text = format!("\n\n{}\n{} {}\n{} {}\n{} {}\n\n{}", tr!("---------- Mensagem encaminhada ----------"), tr!("De:"), l.from.full(), tr!("Data:"), long(l.at), tr!("Assunto:"), l.subject, self.page.text);
        self.write("", "", &format!("{} {}", tr!("Enc:"), l.subject), &text);
        self.files = l.files.iter().filter(|f| f.id.is_empty()).cloned().collect();
    }
    fn blank(&self) -> bool {
        self.files.is_empty() && [TO, CC, BCC, SUBJECT].iter().all(|i| self.fields[*i].is_empty()) && self.s(TEXT).trim().is_empty()
    }
    fn attach(&mut self, d: &mut Desk<Self>, v: Vec<PathBuf>) {
        for p in v {
            let have: usize = self.files.iter().map(|f| f.data.len()).sum();
            let size = std::fs::metadata(&p).map_or(usize::MAX, |m| if m.is_file() { m.len() as usize } else { usize::MAX });
            if size == usize::MAX {
                d.say(tr!("Pastas não vão anexadas. Compacte antes."));
            } else if have + size > MOST {
                d.say(tr!("Passa de 18 MB, e a maioria dos provedores não aceita"));
            } else if let Ok(data) = std::fs::read(&p) {
                let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                self.files.push(File { kind: mime::sort(&name).into(), name, data, id: String::new() });
            } else {
                d.say(tr!("Não foi possível ler o arquivo"));
            }
        }
        d.paint();
    }
    fn send(&mut self, d: &mut Desk<Self>, sure: bool) -> Result<()> {
        if self.sending || self.post().is_none() {
            return Ok(());
        }
        let mut all = vec![];
        for i in [TO, CC, BCC] {
            match addresses(&self.s(i)) {
                Ok(v) => all.push(v),
                Err(b) => {
                    (self.wrong, self.focus, self.copies) = (tr!("“{}” não é um endereço", b), i, self.copies || i != TO);
                    return Ok(());
                }
            }
        }
        if all.iter().all(|v| v.is_empty()) {
            (self.wrong, self.focus) = (tr!("Diga para quem vai").into(), TO);
            return Ok(());
        }
        let text = self.s(TEXT);
        // O que é citado de outra pessoa não conta.
        let mine: String = text.lines().take_while(|l| !l.starts_with('>') && !l.starts_with("-----")).collect::<Vec<_>>().join(" ").to_lowercase();
        if !sure && self.files.is_empty() && ["anexo", "anexei", "anexado", "attached", "attachment"].iter().any(|w| mine.contains(w)) {
            return d.ask(tr!("Enviar sem anexo?"), tr!("O texto fala em anexo, mas não há nenhum."), vec![Reply { text: tr!("Voltar"), tone: Tone::Accent, act: None }, Reply { text: tr!("Enviar assim"), tone: Tone::Plain, act: Some(Act::SendNow) }]);
        }
        let mut to: Vec<String> = all.iter().flatten().map(|w| w.mail.clone()).collect();
        to.sort_by_key(|m| m.to_lowercase());
        to.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        let draft = Draft { from: self.posts[self.cur].acc.who(), cc: std::mem::take(&mut all[1]), to: std::mem::take(&mut all[0]), subject: self.s(SUBJECT).trim().into(), text, reply: self.refs.0.clone(), refs: self.refs.1.clone(), files: self.files.clone() };
        // Com a senha recusada, a conexão desta conta já se encerrou.
        if self.posts[self.cur].tx.send(Cmd::Send(to, draft.write(now(), &chance()), self.reply.clone())).is_err() {
            self.wrong = tr!("A senha desta conta não vale mais").into();
            return Ok(());
        }
        (self.sending, self.wrong) = (true, String::new());
        d.paint();
        Ok(())
    }
    fn hint(&mut self) {
        self.hints.clear();
        if self.at != Page::Write || ![TO, CC, BCC].contains(&self.focus) {
            return;
        }
        let s = self.s(self.focus);
        let last = files::plain(s.rsplit([',', ';']).next().unwrap_or("").trim());
        if last.len() < 2 {
            return;
        }
        let near = |w: &&Who| {
            let (n, m) = (files::plain(&w.name), w.mail.to_lowercase());
            m != last && (m.starts_with(&last) || n.split(' ').any(|p| p.starts_with(&last)) || n.starts_with(&last))
        };
        self.hints = self.known.iter().filter(near).filter(|w| !s.contains(&w.mail)).take(4).cloned().collect();
    }
    fn accept(&mut self, i: usize) {
        if let Some(w) = self.hints.get(i).cloned() {
            let s = self.s(self.focus);
            let head = s.rfind([',', ';']).map_or(String::new(), |i| format!("{} ", &s[..=i]));
            let f = self.focus;
            self.set(f, &format!("{head}{}, ", list(&[w])));
            self.hints.clear();
        }
    }
    fn order(&self) -> Vec<usize> {
        match self.at {
            Page::Setup if self.servers => vec![NAME, MAIL, WORD, IMAP, SMTP],
            Page::Setup => vec![NAME, MAIL, WORD],
            Page::Write if self.copies => vec![TO, CC, BCC, SUBJECT, TEXT],
            Page::Write => vec![TO, SUBJECT, TEXT],
            _ => vec![FIND],
        }
    }
    fn setup(&mut self) {
        for i in [NAME, MAIL, WORD, IMAP, SMTP] {
            self.set(i, "");
        }
        (self.at, self.focus, self.wrong, self.eye, self.servers, self.trial) = (Page::Setup, NAME, String::new(), false, false, None);
    }
    fn enter(&mut self, d: &mut Desk<Self>) {
        let mail = self.s(MAIL).trim().to_string();
        if self.trial.is_some() {
            return;
        }
        if !smtp::plain(&mail) || !mail.rsplit('@').next().is_some_and(|h| h.contains('.')) {
            (self.wrong, self.focus) = (tr!("Escreva o endereço inteiro, como ana@exemplo.com").into(), MAIL);
            return;
        }
        let (imap, smtp, port, help) = store::guess(&mail);
        if help == Help::Shut {
            self.wrong = tr!("A Microsoft só deixa entrar programas registrados com ela, e este ainda não é.").into();
            return;
        }
        // O Google mostra a senha de app em grupos de quatro letras.
        let word = if matches!(help, Help::App(_)) { self.s(WORD).replace(' ', "") } else { self.s(WORD) };
        if word.is_empty() {
            self.focus = WORD;
            return;
        }
        let mut a = Account { name: self.s(NAME).trim().into(), word, imap, smtp, port, mail };
        if self.servers {
            let (i, s) = (self.s(IMAP).trim().to_string(), self.s(SMTP).trim().to_string());
            if !i.is_empty() {
                a.imap = i;
            }
            if !s.is_empty() {
                let (h, p) = s.split_once(':').unwrap_or((&s, "465"));
                (a.smtp, a.port) = (h.into(), p.parse().unwrap_or(465));
            }
        }
        #[cfg(debug_assertions)]
        if let Some(f) = &self.fake {
            let t = f.account();
            (a.imap, a.smtp, a.port) = (t.imap, t.smtp, t.port);
        }
        self.wrong.clear();
        let p = self.start(d, a);
        let _ = p.tx.send(Cmd::Open("INBOX".into(), 100));
        self.trial = Some(p);
    }

    fn heard(&mut self, d: &mut Desk<Self>, id: usize, o: Out) {
        if self.trial.as_ref().is_some_and(|t| t.id == id) {
            match o {
                Out::Link(Link::On) => {
                    let mut p = self.trial.take().unwrap();
                    p.link = Link::On;
                    for i in [NAME, MAIL, WORD, IMAP, SMTP] {
                        self.fields[i].wipe();
                    }
                    // A mesma conta outra vez é a mesma conta com a senha nova.
                    let at = match self.posts.iter().position(|q| q.acc.mail.eq_ignore_ascii_case(&p.acc.mail)) {
                        Some(i) => {
                            self.posts[i] = p;
                            i
                        }
                        None => {
                            self.posts.push(p);
                            self.posts.len() - 1
                        }
                    };
                    if !self.save() {
                        d.say(tr!("Não foi possível guardar a conta neste computador"));
                    }
                    (self.at, self.focus) = (Page::Read, FIND);
                    self.go(d, at, "INBOX");
                }
                Out::Link(Link::Refused(_)) => {
                    self.trial = None;
                    self.focus = WORD;
                    self.fields[WORD].mark_all();
                    self.wrong = match store::guess(&self.s(MAIL)).3 {
                        Help::App(_) => tr!("O provedor recusou. Aqui a senha comum não vale: use uma senha de app."),
                        _ => tr!("O provedor recusou o endereço ou a senha."),
                    }
                    .into();
                }
                Out::Link(Link::Off) => {
                    self.trial = None;
                    self.wrong = tr!("O servidor não respondeu. Confira a internet e o nome dos servidores.").into();
                    self.reveal();
                }
                _ => {}
            }
            return;
        }
        let Some(i) = self.posts.iter().position(|p| p.id == id) else { return };
        let here = i == self.cur;
        match o {
            Out::Link(l) => {
                if here && matches!(l, Link::Off | Link::Refused(_)) {
                    self.loading = false;
                    self.trouble = self.one.is_some() && self.letter.is_none();
                }
                self.posts[i].link = l;
            }
            Out::Folders(f) => self.posts[i].folders = f,
            Out::Unread(n) => {
                self.posts[i].unread = n;
                self.name(d);
            }
            Out::List(f, h, total, what) => {
                if what.is_none() && f == "INBOX" {
                    let _ = store::save(&self.posts[i].acc.file(&self.dir), &store::write_list(&self.posts[i].folders, &h));
                }
                // Uma resposta atrasada, de outra pasta ou de outra busca, não entra na frente.
                if here && f == self.folder && what == self.found {
                    (self.total, self.loading) = (total, false);
                    self.show(h);
                }
            }
            Out::Letter(f, uid, r) => {
                if let Ok(l) = &r {
                    if self.kept.len() > 40 {
                        self.kept.clear();
                    }
                    self.kept.insert((id, f.clone(), uid), Rc::new((**l).clone()));
                }
                if here && f == self.folder && self.one == Some(uid) && self.letter.is_none() {
                    match r {
                        Ok(l) => self.open(d, Rc::new(*l)),
                        Err(_) => self.trouble = true,
                    }
                }
            }
            Out::Sent(r) => {
                self.sending = false;
                match r {
                    Ok(()) => {
                        if let (Some((f, id)), true) = (&self.reply, here) {
                            if *f == self.folder {
                                self.lines.iter_mut().filter(|l| l.head.uid == *id).for_each(|l| l.head.answered = true);
                            }
                        }
                        self.done(d);
                        d.say(tr!("Mensagem enviada"));
                    }
                    Err(e) => {
                        self.wrong = match e {
                            Oops::Net => tr!("A conexão caiu. Olhe em Enviados antes de mandar de novo.").into(),
                            Oops::Login(_) => tr!("O provedor não aceitou a senha para enviar.").into(),
                            Oops::No(s) => tr!("O servidor recusou: {}", s.chars().take(160).collect::<String>()),
                            Oops::Odd => tr!("O servidor respondeu algo que não entendi.").into(),
                        }
                    }
                }
            }
            Out::Failed(s) => d.say(s),
        }
    }
    fn reveal(&mut self) {
        if !self.servers {
            let (i, s, p, _) = store::guess(&self.s(MAIL));
            self.set(IMAP, &i);
            self.set(SMTP, &format!("{s}:{p}"));
            self.servers = true;
        }
    }
    /// Sai do que se escrevia, sem deixar resto.
    fn done(&mut self, d: &mut Desk<Self>) {
        for i in [TO, CC, BCC, SUBJECT, TEXT] {
            self.set(i, "");
        }
        (self.at, self.files, self.reply, self.wrong, self.focus) = (Page::Read, vec![], None, String::new(), FIND);
        self.hints.clear();
        let _ = std::fs::remove_file(self.dir.join("rascunho.bin"));
        d.paint();
    }
    fn follow(&mut self, d: &mut Desk<Self>, i: usize, sure: bool) -> Result<()> {
        let Some(l) = self.page.links.get(i).cloned() else { return Ok(()) };
        if let Some(m) = l.2.strip_prefix("mailto:") {
            let (to, rest) = m.split_once('?').unwrap_or((m, ""));
            let un = |s: &str| {
                let (mut o, mut b) = (vec![], s.bytes());
                while let Some(c) = b.next() {
                    match (c, b.pair()) {
                        (b'%', Some(n)) => {
                            o.push(n);
                            b.nth(1);
                        }
                        _ => o.push(c),
                    }
                }
                String::from_utf8_lossy(&o).into_owned()
            };
            let subject = rest.split('&').find_map(|p| p.strip_prefix("subject=")).map(un).unwrap_or_default();
            self.write(&un(to), "", &subject, "");
            d.paint();
            return Ok(());
        }
        let shown = String::from_utf16_lossy(&self.page.text.encode_utf16().collect::<Vec<_>>()[l.0..l.1]);
        if !sure && html::lies(&shown, &l.2) {
            return d.ask(tr!("Este link leva a outro lugar"), tr!("O texto diz “{}”, mas ele abre {}. Golpes fazem isso.", shown.trim(), html::host(&l.2)), vec![Reply { text: tr!("Não abrir"), tone: Tone::Accent, act: None }, Reply { text: tr!("Abrir assim mesmo"), tone: Tone::Plain, act: Some(Act::Follow(i)) }]);
        }
        ops::browse(&l.2);
        Ok(())
    }
    fn site(&mut self, d: &mut Desk<Self>, images: bool) {
        let Some(l) = &self.letter else { return };
        let p = self.dir.join("ver").join(format!("{}.html", chance()));
        let _ = std::fs::create_dir_all(self.dir.join("ver"));
        // Sem a marca da internet: com ela o navegador perguntaria antes. O arquivo já está preso por dentro.
        if std::fs::write(&p, html::cage(&l.html, &l.files, images)).is_err() || !cfg!(debug_assertions) && !files::open(&p) {
            d.say(tr!("Não foi possível abrir o navegador"));
        }
    }

    fn reader(&self, (w, h): (f32, f32)) -> Rect {
        let x = PAD + SIDE + 12.0 + if self.at == Page::Read { LIST + 12.0 } else { 0.0 };
        rect(x, BAR + 4.0, w - x - PAD, h - BAR - 4.0 - PAD)
    }
    fn dirs(&self, (_, h): (f32, f32)) -> Rect {
        rect(PAD, BAR + 54.0, SIDE, h - BAR - 54.0 - PAD)
    }
    fn input(&mut self, p: &mut Painter, ui: &mut Ui<Act>, r: Rect, label: &str, hint: &str, i: usize) {
        p.text(label, rect(r.x + 4.0, r.y - 20.0, r.w, 16.0), style(12.0, 500, ui.pal.dim, Align::Left));
        let f = if i == WORD && !self.eye { self.fields[i].dots() } else { self.fields[i].clone() };
        self.left[i] = ui.field(p, r, '\0', hint, &f, self.focus == i && self.trial.is_none(), Act::Field(i));
    }
    fn wrapped(p: &Painter, s: &str, r: Rect, size: f32, c: Color, a: Align) -> f32 {
        let t = p.height(s, size, 450, r.w).ceil() + 2.0;
        p.text(s, rect(r.x, r.y, r.w, t), TextStyle { wrap: true, ..style(size, 450, c, a) });
        t
    }
    fn draw_setup(&mut self, p: &mut Painter, ui: &mut Ui<Act>, c: Rect) {
        let pal = ui.pal;
        let w = 380.0_f32.min(c.w - 40.0);
        let x = c.cx() - w / 2.0;
        let help = store::guess(&self.s(MAIL)).3;
        let tall = 400.0 + if self.servers { 66.0 } else { 0.0 };
        let mut y = (c.cy() - tall / 2.0).max(c.y + 10.0);
        p.fill(rect(c.cx() - 30.0, y, 60.0, 60.0), 20.0, pal.accent.alpha(0.16));
        p.icon('\u{E715}', rect(c.cx() - 30.0, y, 60.0, 60.0), 25.0, pal.accent);
        y += 72.0;
        p.text(tr!("Entrar no e-mail"), rect(c.x, y, c.w, 28.0), style(20.0, 700, pal.text, Align::Center));
        y += 30.0;
        y += Self::wrapped(p, tr!("A senha fica cifrada neste computador e só vai para o seu provedor."), rect(x, y, w, 0.0), 13.0, pal.dim, Align::Center) + 34.0;
        self.input(p, ui, rect(x, y, w, 38.0), tr!("Seu nome"), tr!("Como aparece para quem recebe"), NAME);
        y += 62.0;
        self.input(p, ui, rect(x, y, w, 38.0), tr!("E-mail"), "ana@exemplo.com", MAIL);
        y += 62.0;
        let app = matches!(help, Help::App(_));
        self.input(p, ui, rect(x, y, w - 42.0, 38.0), if app { tr!("Senha de app") } else { tr!("Senha") }, "", WORD);
        ui.icon(p, rect(x + w - 36.0, y + 1.0, 36.0, 36.0), if self.eye { '\u{ED1A}' } else { '\u{E7B3}' }, false, if self.eye { tr!("Esconder") } else { tr!("Mostrar") }, Act::Eye);
        y += 46.0;
        if self.servers {
            y += 16.0;
            let half = (w - 10.0) / 2.0;
            self.input(p, ui, rect(x, y, half, 38.0), tr!("Servidor de entrada (IMAP)"), "", IMAP);
            self.input(p, ui, rect(x + half + 10.0, y, half, 38.0), tr!("Servidor de saída (SMTP)"), "", SMTP);
            y += 50.0;
        }
        let say = if self.wrong.is_empty() && app { tr!("Este provedor pede uma senha só para programas, criada na página da sua conta.") } else { &self.wrong };
        if !say.is_empty() {
            let warn = !self.wrong.is_empty();
            y += Self::wrapped(p, say, rect(x + 4.0, y, w - 8.0, 0.0), 12.5, if warn { pal.warn } else { pal.dim }, Align::Left) + 8.0;
        }
        ui.button(p, rect(x, y, w, 40.0), if self.trial.is_some() { tr!("Entrando…") } else { tr!("Entrar na conta") }, if self.trial.is_some() || help == Help::Shut { Tone::Plain } else { Tone::Accent }, Act::Enter);
        y += 48.0;
        let half = (w - 8.0) / 2.0;
        if app {
            ui.button(p, rect(x, y, half, 36.0), tr!("Criar senha de app"), Tone::Plain, Act::Help);
        }
        if !self.servers {
            ui.button(p, if app { rect(x + half + 8.0, y, half, 36.0) } else { rect(x, y, w, 36.0) }, tr!("Outros servidores"), Tone::Plain, Act::Servers);
        }
        if !self.posts.is_empty() {
            ui.icon(p, rect(c.right() - 46.0, c.y + 12.0, 34.0, 34.0), '\u{E711}', false, tr!("Voltar"), Act::Close);
        }
    }
    fn draw_accounts(&mut self, p: &mut Painter, ui: &mut Ui<Act>, c: Rect) {
        let pal = ui.pal;
        p.text(tr!("Contas"), rect(c.x + 20.0, c.y + 16.0, 300.0, 28.0), style(19.0, 700, pal.text, Align::Left));
        ui.icon(p, rect(c.right() - 50.0, c.y + 14.0, 34.0, 34.0), '\u{E711}', false, tr!("Voltar"), Act::Close);
        let mut y = c.y + 60.0;
        for (i, a) in self.posts.iter().enumerate() {
            p.fill(rect(c.x + 20.0, y, c.w - 40.0, 1.0), 0.0, pal.line);
            face(p, rect(c.x + 20.0, y + 12.0, 38.0, 38.0), &a.acc.who());
            p.text(a.acc.who().short(), rect(c.x + 70.0, y + 11.0, c.w - 330.0, 20.0), style(14.0, 600, pal.text, Align::Left));
            let (s, col) = match &a.link {
                Link::On => (a.acc.mail.clone(), pal.dim),
                Link::Calling => (format!("{} · {}", a.acc.mail, tr!("ligando…")), pal.dim),
                Link::Off => (format!("{} · {}", a.acc.mail, tr!("sem conexão")), pal.warn),
                Link::Refused(_) => (format!("{} · {}", a.acc.mail, tr!("a senha não vale mais")), pal.warn),
            };
            p.text(&s, rect(c.x + 70.0, y + 31.0, c.w - 330.0, 18.0), style(12.5, 450, col, Align::Left));
            if matches!(a.link, Link::Refused(_)) {
                ui.button(p, rect(c.right() - 250.0, y + 13.0, 112.0, 36.0), tr!("Nova senha"), Tone::Accent, Act::Fix(i));
            }
            ui.button(p, rect(c.right() - 130.0, y + 13.0, 110.0, 36.0), tr!("Tirar"), Tone::Plain, Act::Drop(i));
            y += 62.0;
        }
        p.fill(rect(c.x + 20.0, y, c.w - 40.0, 1.0), 0.0, pal.line);
        ui.button(p, rect(c.x + 20.0, y + 16.0, 170.0, 38.0), tr!("Juntar outra conta"), Tone::Accent, Act::Add);
    }
    fn draw_side(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        ui.button(p, rect(PAD, BAR + 4.0, SIDE, 40.0), tr!("Escrever"), Tone::Accent, Act::Write);
        let r = self.dirs(ui.size);
        let many = self.posts.len() > 1;
        let tall: f32 = self.posts.iter().map(|a| a.folders.len() as f32 * DIR + if many { 34.0 } else { 0.0 }).sum();
        self.side = self.side.clamp(0.0, (tall - r.h).max(0.0));
        p.clip(r);
        let mut y = r.y - self.side;
        for (n, a) in self.posts.iter().enumerate() {
            if many {
                p.text(&a.acc.mail, rect(r.x + 10.0, y + 10.0, r.w - 20.0, 18.0), style(11.5, 600, if matches!(a.link, Link::Off | Link::Refused(_)) { pal.warn } else { pal.dim }, Align::Left));
                y += 34.0;
            }
            for (i, f) in a.folders.iter().enumerate() {
                let q = rect(r.x, y, r.w, DIR - 2.0);
                y += DIR;
                if q.bottom() < r.y || q.y > r.bottom() {
                    continue;
                }
                let on = n == self.cur && f.raw == self.folder;
                if on {
                    p.fill(q, 10.0, pal.raised);
                }
                p.icon(glyph(f.role), rect(q.x + 8.0, q.y, 22.0, q.h), 14.0, if on { pal.accent } else { pal.dim });
                let count = f.role == Role::Inbox && a.unread > 0;
                p.text(title(f), rect(q.x + 38.0, q.y, q.w - 46.0 - if count { 36.0 } else { 0.0 }, q.h), style(13.0, if on { 600 } else { 500 }, pal.text, Align::Left));
                if count {
                    p.text(&a.unread.to_string(), rect(q.right() - 46.0, q.y, 36.0, q.h), style(12.0, 700, pal.accent, Align::Right));
                }
                let (top, end) = (q.y.max(r.y), q.bottom().min(r.bottom()));
                ui.hit(rect(q.x, top, q.w, end - top), Act::Dir(n, i));
            }
        }
        p.unclip();
    }
    fn draw_letter(&mut self, p: &mut Painter, ui: &mut Ui<Act>, c: Rect) {
        let pal = ui.pal;
        let line = self.one.and_then(|id| self.lines.iter().find(|l| l.head.uid == id));
        let (Some(line), true) = (line, self.sel.len() < 2) else {
            let (g, t) = if self.sel.len() > 1 { ('\u{E762}', tr!("{} mensagens escolhidas", self.sel.len())) } else { ('\u{E715}', tr!("Escolha uma mensagem").to_string()) };
            p.icon(g, rect(c.x, c.cy() - 56.0, c.w, 44.0), 34.0, pal.faint);
            p.text(&t, rect(c.x, c.cy() - 4.0, c.w, 24.0), style(15.0, 600, pal.dim, Align::Center));
            if self.sel.len() > 1 {
                let x = c.cx() - 160.0;
                ui.button(p, rect(x, c.cy() + 36.0, 156.0, 38.0), tr!("Apagar"), Tone::Red, Act::Trash);
                ui.button(p, rect(x + 164.0, c.cy() + 36.0, 156.0, 38.0), tr!("Mover para…"), Tone::Plain, Act::MoveMenu);
            }
            return;
        };
        let l = self.letter.as_deref().unwrap_or(&line.l);
        let ready = self.letter.is_some();
        let mut x = c.right() - 12.0;
        for (g, on, tip, a) in [('\u{E712}', false, tr!("Mais"), Act::More), ('\u{E74D}', false, tr!("Apagar (Del)"), Act::Trash), (if line.head.star { '\u{E735}' } else { '\u{E734}' }, line.head.star, tr!("Estrela"), Act::Star), ('\u{E72A}', false, tr!("Encaminhar"), Act::Forward), ('\u{E8C2}', false, tr!("Responder a todos"), Act::Answer(true)), ('\u{E97A}', false, tr!("Responder (Ctrl+R)"), Act::Answer(false))] {
            if matches!(a, Act::Answer(true)) && l.to.len() + l.cc.len() < 2 {
                continue;
            }
            x -= 37.0;
            ui.icon(p, rect(x, c.y + 12.0, 35.0, 35.0), g, on, tip, a);
        }
        face(p, rect(c.x + 20.0, c.y + 14.0, 36.0, 36.0), &l.from);
        let w = x - c.x - 76.0;
        p.text(l.from.short(), rect(c.x + 66.0, c.y + 13.0, w, 20.0), style(14.0, 650, pal.text, Align::Left));
        p.text(if l.from.name.is_empty() { "" } else { &l.from.mail }, rect(c.x + 66.0, c.y + 32.0, w, 17.0), style(12.0, 450, pal.dim, Align::Left));
        let mut y = c.y + 64.0;
        let s = if l.subject.trim().is_empty() { tr!("(sem assunto)") } else { &l.subject };
        let h = p.height(s, 20.0, 700, c.w - 40.0).ceil().min(56.0) + 2.0;
        p.text(s, rect(c.x + 20.0, y, c.w - 40.0, h), TextStyle { wrap: true, ..style(20.0, 700, pal.text, Align::Left) });
        y += h + 4.0;
        let to = l.to.iter().chain(&l.cc).map(|w| w.short()).collect::<Vec<_>>().join(", ");
        p.text(&if to.is_empty() { long(l.at) } else { format!("{} · {} {to}", long(l.at), tr!("para")) }, rect(c.x + 20.0, y, c.w - 40.0, 18.0), style(12.0, 450, pal.dim, Align::Left));
        y += 28.0;
        let files: Vec<(usize, &File)> = l.files.iter().enumerate().filter(|f| f.1.id.is_empty()).collect();
        if !files.is_empty() {
            let mut fx = c.x + 20.0;
            for (i, f) in &files {
                let t = p.measure(&f.name, 12.5, 550).min(210.0);
                let s = files::size(f.data.len() as u64);
                let q = rect(fx, y, t + p.measure(&s, 11.5, 450) + 54.0, 34.0);
                if q.right() > c.right() - 20.0 && fx > c.x + 20.0 {
                    fx = c.x + 20.0;
                    y += 40.0;
                }
                let q = rect(fx, y, q.w.min(c.w - 40.0), 34.0);
                p.fill(q, 11.0, pal.well);
                p.stroke(q, 11.0, 1.0, pal.line);
                p.icon('\u{E723}', rect(q.x + 8.0, q.y, 20.0, q.h), 13.0, pal.accent);
                p.text(&f.name, rect(q.x + 32.0, q.y, t + 2.0, q.h), style(12.5, 550, pal.text, Align::Left));
                p.text(&s, rect(q.x + 40.0 + t, q.y, q.w - 48.0 - t, q.h), style(11.5, 450, pal.dim, Align::Left));
                ui.hit(q, Act::File(*i));
                fx += q.w + 8.0;
            }
            y += 34.0 + 12.0;
            if files.len() > 1 {
                ui.button(p, rect(c.x + 20.0, y - 4.0, 130.0, 32.0), tr!("Salvar todos"), Tone::Plain, Act::SaveAll);
                y += 38.0;
            }
        }
        p.fill(rect(c.x + 20.0, y, c.w - 40.0, 1.0), 0.0, pal.line);
        let r = rect(c.x + 20.0, y + 14.0, c.w - 34.0, c.bottom() - y - 26.0);
        if !ready {
            let (t, a) = if self.trouble { (tr!("Não foi possível baixar esta mensagem"), true) } else { (tr!("Baixando…"), false) };
            p.text(t, rect(r.x, r.y + 20.0, r.w, 24.0), style(13.5, 500, pal.dim, Align::Center));
            if a {
                ui.button(p, rect(r.cx() - 70.0, r.y + 56.0, 140.0, 36.0), tr!("Tentar de novo"), Tone::Plain, Act::Refresh);
            }
            return;
        }
        if self.page.text.is_empty() {
            p.text(if l.html.is_empty() { tr!("Mensagem sem texto") } else { tr!("Esta mensagem só tem imagens") }, rect(r.x, r.y + 20.0, r.w, 24.0), style(13.5, 500, pal.dim, Align::Center));
            if !l.html.is_empty() {
                ui.button(p, rect(r.cx() - 110.0, r.y + 56.0, 220.0, 36.0), tr!("Ver no navegador com imagens"), Tone::Plain, Act::Site(true));
            }
            return;
        }
        let words = self.words.clone();
        self.view.draw(p, &pal, rect(r.x, r.y, r.w - 14.0, r.h), &words, false);
        ui.text(rect(r.x, r.y, r.w - 10.0, r.h), Act::Words);
        rail(p, &self.view, r, pal.faint);
        // Para onde o link leva mesmo, como no canto de um navegador.
        if let Some(l) = self.over.and_then(|i| self.page.links.get(i)) {
            let t: String = l.2.chars().take(90).collect();
            let w = (p.measure(&t, 12.0, 500) + 24.0).min(c.w - 24.0);
            let q = rect(c.x + 12.0, c.bottom() - 40.0, w, 28.0);
            p.fill(q, 9.0, pal.solid);
            p.stroke(q, 9.0, 1.0, pal.line);
            p.text(&t, rect(q.x + 12.0, q.y, q.w - 20.0, q.h), style(12.0, 500, pal.text, Align::Left));
        }
    }
    fn draw_write(&mut self, p: &mut Painter, ui: &mut Ui<Act>, c: Rect) {
        let pal = ui.pal;
        let mut y = c.y + 14.0;
        let name = 74.0;
        let rows: &[(usize, &str)] = if self.copies { &[(TO, tr!("Para")), (CC, tr!("Cópia")), (BCC, tr!("Oculta")), (SUBJECT, tr!("Assunto"))] } else { &[(TO, tr!("Para")), (SUBJECT, tr!("Assunto"))] };
        let mut under = 0.0;
        for (i, t) in rows {
            p.text(t, rect(c.x + 20.0, y, name, 38.0), style(13.0, 500, pal.dim, Align::Left));
            let room = c.w - 40.0 - name - if *i == TO && !self.copies { 84.0 } else { 0.0 };
            let r = rect(c.x + 20.0 + name, y, room, 38.0);
            let f = self.fields[*i].clone();
            self.left[*i] = ui.field(p, r, '\0', "", &f, self.focus == *i && !self.sending, Act::Field(*i));
            if *i == TO && !self.copies {
                ui.button(p, rect(c.right() - 96.0, y, 76.0, 38.0), tr!("Cópia"), Tone::Plain, Act::Copies);
            }
            if self.focus == *i {
                under = r.bottom() + 4.0;
            }
            y += 45.0;
        }
        let foot = c.bottom() - 54.0;
        let mut low = foot - 10.0;
        if !self.files.is_empty() {
            // Os anexos numa linha só; os que não cabem viram uma conta.
            low -= 42.0;
            let mut fx = c.x + 20.0;
            for (i, f) in self.files.iter().enumerate() {
                let t = p.measure(&f.name, 12.5, 550).min(160.0);
                let w = t + 70.0;
                if fx + w > c.right() - 90.0 && i + 1 < self.files.len() || fx + w > c.right() - 20.0 {
                    p.text(&tr!("e mais {}", self.files.len() - i), rect(fx + 4.0, low + 6.0, 80.0, 34.0), style(12.5, 500, pal.dim, Align::Left));
                    break;
                }
                let q = rect(fx, low + 6.0, w, 34.0);
                p.fill(q, 11.0, pal.well);
                p.stroke(q, 11.0, 1.0, pal.line);
                p.icon('\u{E723}', rect(q.x + 8.0, q.y, 20.0, q.h), 13.0, pal.accent);
                p.text(&f.name, rect(q.x + 32.0, q.y, t + 2.0, q.h), style(12.5, 550, pal.text, Align::Left));
                ui.icon(p, rect(q.right() - 32.0, q.y + 3.0, 28.0, 28.0), '\u{E711}', false, tr!("Tirar"), Act::Loose(i));
                fx += w + 8.0;
            }
        }
        let r = rect(c.x + 20.0, y + 2.0, c.w - 40.0, low - y - 2.0);
        let on = self.focus == TEXT && !self.sending;
        p.fill(r, 13.0, pal.well);
        p.stroke(r, 13.0, if on { 1.4 } else { 1.0 }, if on { pal.accent.alpha(0.85) } else { pal.line });
        let f = self.fields[TEXT].clone();
        let caret = self.text.draw(p, &pal, rect(r.x + 14.0, r.y + 12.0, r.w - 30.0, r.h - 22.0), &f, true);
        if on {
            ui.caret = caret;
        }
        ui.text(r, Act::Field(TEXT));
        rail(p, &self.text, rect(r.x, r.y + 12.0, r.w - 5.0, r.h - 22.0), pal.faint);
        ui.button(p, rect(c.x + 20.0, foot, 108.0, 38.0), tr!("Anexar"), Tone::Plain, Act::Attach);
        ui.button(p, rect(c.right() - 140.0, foot, 120.0, 38.0), if self.sending { tr!("Enviando…") } else { tr!("Enviar") }, if self.sending { Tone::Plain } else { Tone::Accent }, Act::Send);
        ui.button(p, rect(c.right() - 256.0, foot, 108.0, 38.0), tr!("Descartar"), Tone::Plain, Act::Discard);
        let from = if self.posts.len() > 1 { tr!("De: {}", self.posts[self.cur].acc.mail) } else { String::new() };
        let (s, col) = if self.wrong.is_empty() { (&from, pal.dim) } else { (&self.wrong, pal.warn) };
        let h = p.height(s, 12.5, 500, c.w - 410.0).ceil().min(38.0) + 2.0;
        p.text(s, rect(c.x + 140.0, foot + (38.0 - h) / 2.0, c.w - 410.0, h), TextStyle { wrap: true, ..style(12.5, 500, col, Align::Left) });
        if !self.hints.is_empty() && under > 0.0 {
            let q = rect(c.x + 20.0 + name, under, 360.0_f32.min(c.w - 120.0), self.hints.len() as f32 * 40.0 + 8.0);
            p.fill(q, 13.0, pal.solid);
            p.stroke(q, 13.0, 1.0, pal.line);
            for (i, w) in self.hints.iter().enumerate() {
                let r = rect(q.x + 4.0, q.y + 4.0 + i as f32 * 40.0, q.w - 8.0, 40.0);
                face(p, rect(r.x + 8.0, r.y + 7.0, 26.0, 26.0), w);
                p.text(w.short(), rect(r.x + 44.0, r.y + 4.0, r.w - 50.0, 17.0), style(12.5, 600, pal.text, Align::Left));
                p.text(&w.mail, rect(r.x + 44.0, r.y + 20.0, r.w - 50.0, 16.0), style(11.5, 450, pal.dim, Align::Left));
                ui.hit(r, Act::Suggest(i));
            }
        }
    }
}
trait Pair {
    fn pair(&self) -> Option<u8>;
}
impl Pair for std::str::Bytes<'_> {
    /// Os dois dígitos que vêm depois de um "%".
    fn pair(&self) -> Option<u8> {
        let mut b = self.clone();
        let mut n = || b.next().and_then(|c| (c as char).to_digit(16));
        Some((n()? << 4 | n()?) as u8)
    }
}
/// Um fio na beira que mostra quanto do texto se vê.
fn rail(p: &Painter, a: &Area, r: Rect, c: Color) {
    let (most, at) = a.slack();
    if most > 0.0 {
        let h = (r.h * r.h / (r.h + most)).max(28.0);
        p.fill(rect(r.right() - 4.0, r.y + (r.h - h) * at / most, 4.0, h), 2.0, c);
    }
}

impl Program for Mail {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothMail", name: "E-mail", folder: "Smooth Mail", icon: '\u{E715}', size: (1180.0, 760.0), min: (940.0, 600.0) };
    fn new(d: &mut Desk<Self>) -> Result<Self> {
        let dir = shell::folder(Self::ABOUT.folder).unwrap_or_default();
        for f in ["ver", "abertos"] {
            let _ = std::fs::remove_dir_all(dir.join(f));
        }
        let (tx, rx) = channel();
        let mut s = Mail {
            posts: vec![],
            ids: 0,
            trial: None,
            cur: 0,
            folder: "INBOX".into(),
            lines: vec![],
            total: 0,
            many: 100,
            found: None,
            loading: false,
            sel: vec![],
            one: None,
            from: 0,
            letter: None,
            trouble: false,
            kept: HashMap::new(),
            page: html::Page::default(),
            view: Area::default(),
            words: Field::default(),
            over: None,
            at: Page::Read,
            fields: Default::default(),
            left: [0.0; FIELDS],
            focus: FIND,
            held: false,
            eye: false,
            servers: false,
            wrong: String::new(),
            text: Area::default(),
            copies: false,
            reply: None,
            refs: Default::default(),
            files: vec![],
            sending: false,
            known: vec![],
            hints: vec![],
            side: 0.0,
            tx,
            rx,
            dir,
            #[cfg(debug_assertions)]
            fake: None,
        };
        #[cfg_attr(debug_assertions, allow(unused_assignments, unused_mut))]
        let mut all = store::load(&s.dir.join("contas.bin")).and_then(|b| store::read_accounts(&b)).unwrap_or_default();
        // Nas versões de teste só se fala com o servidor de mentira.
        #[cfg(debug_assertions)]
        {
            let f = fake::Fake::start();
            all = std::env::var("SMOOTH_MAIL_CONTAS").ok().and_then(|n| n.parse().ok()).map_or(vec![], |n: usize| (0..n).map(|i| if i == 0 { f.account() } else { Account { mail: "trabalho@exemplo.com".into(), word: "outra".into(), ..f.account() } }).collect());
            s.fake = Some(f);
        }
        for a in all {
            let p = s.start(d, a);
            s.posts.push(p);
        }
        for p in &s.posts[1.min(s.posts.len())..] {
            let _ = p.tx.send(Cmd::Open("INBOX".into(), 100));
        }
        if s.posts.is_empty() {
            s.setup();
        } else {
            s.go(d, 0, "INBOX");
        }
        // O que se escrevia quando a janela fechou.
        if let Some(b) = store::load(&s.dir.join("rascunho.bin")).filter(|_| !s.posts.is_empty()) {
            let mut o = Open(&b);
            let v: Vec<String> = std::iter::from_fn(|| o.str()).take(8).collect();
            if let [mail, to, cc, bcc, subject, text, id, refs] = &v[..] {
                s.cur = s.posts.iter().position(|p| p.acc.mail == *mail).unwrap_or(0);
                s.write(to, cc, subject, text);
                s.set(BCC, bcc);
                s.copies = !cc.is_empty() || !bcc.is_empty();
                s.refs = (id.clone(), refs.clone());
                while let (Some(name), Some(data)) = (o.str(), o.take()) {
                    s.files.push(File { kind: mime::sort(&name).into(), name, data: data.to_vec(), id: String::new() });
                }
            }
        }
        win::accept(d.hwnd);
        Ok(s)
    }
    fn placed(&mut self, d: &mut Desk<Self>, _: bool) -> Result<()> {
        d.free = 100.0;
        Ok(())
    }
    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (pal, size) = (ui.pal, ui.size);
        if self.posts.is_empty() {
            return self.draw_setup(p, ui, rect(0.0, BAR, size.0, size.1 - BAR));
        }
        let b = ui.bar;
        let y = b.cy() - 17.0;
        ui.icon(p, rect(b.right() - 36.0, y, 34.0, 34.0), '\u{E77B}', matches!(self.at, Page::Accounts | Page::Setup), tr!("Contas"), Act::Accounts);
        ui.icon(p, rect(b.right() - 74.0, y, 34.0, 34.0), '\u{E72C}', false, tr!("Buscar novas (F5)"), Act::Refresh);
        self.draw_side(p, ui);
        if self.at == Page::Read {
            let x = PAD + SIDE + 12.0;
            let f = self.fields[FIND].clone();
            self.left[FIND] = ui.field(p, rect(x, BAR + 4.0, LIST, 40.0), '\u{E721}', tr!("Buscar nesta pasta"), &f, self.focus == FIND, Act::Field(FIND));
            if self.lines.is_empty() {
                let bad = match self.post().map(|p| &p.link) {
                    Some(Link::Off) => Some(tr!("Sem conexão com o provedor")),
                    Some(Link::Refused(_)) => Some(tr!("A senha desta conta não vale mais")),
                    _ => None,
                };
                let t = if let Some(b) = bad { b } else if self.loading { tr!("Buscando…") } else if self.found.is_some() { tr!("Nada encontrado") } else { tr!("Nenhuma mensagem") };
                p.text(t, rect(x, BAR + 100.0, LIST, 24.0), style(13.5, 500, pal.dim, Align::Center));
            }
        }
        let c = self.reader(size);
        ui.card(p, c);
        match self.at {
            Page::Setup => self.draw_setup(p, ui, c),
            Page::Accounts => self.draw_accounts(p, ui, c),
            Page::Read => self.draw_letter(p, ui, c),
            Page::Write => self.draw_write(p, ui, c),
        }
    }
    fn body(&mut self, size: (f32, f32)) -> Option<(Rect, f32)> {
        if self.posts.is_empty() || self.at != Page::Read || self.lines.is_empty() {
            return None;
        }
        let more = self.found.is_none() && self.total > self.lines.len() as u32;
        Some((rect(PAD + SIDE + 12.0, BAR + 54.0, LIST, size.1 - BAR - 54.0 - PAD), self.lines.len() as f32 * ROW + if more { 50.0 } else { 0.0 }))
    }
    fn draw_body(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        let out = matches!(self.role(), Role::Sent | Role::Drafts);
        for (n, l) in self.lines.iter().enumerate() {
            let r = rect(0.0, n as f32 * ROW, ui.size.0 - 8.0, ROW - 4.0);
            if !p.sees(r) {
                continue;
            }
            if self.sel.contains(&l.head.uid) {
                p.fill(r, 13.0, pal.raised);
            }
            if !l.head.seen {
                p.circle(r.x + 9.0, r.y + 20.0, 4.0, pal.accent);
            }
            let bold = if l.head.seen { 500 } else { 700 };
            let when = short(l.l.at);
            let wide = p.measure(&when, 11.5, 500) + 4.0;
            let who = if out { l.l.to.first().map(|w| tr!("Para: {}", w.short())).unwrap_or_else(|| tr!("Sem destinatário").into()) } else { l.l.from.short().to_string() };
            p.text(&who, rect(r.x + 20.0, r.y + 10.0, r.w - 40.0 - wide, 20.0), style(13.5, bold, pal.text, Align::Left));
            p.text(&when, rect(r.right() - 10.0 - wide, r.y + 10.0, wide, 20.0), style(11.5, 500, if l.head.seen { pal.dim } else { pal.accent }, Align::Right));
            let mut x = r.right() - 10.0;
            for (on, g, c) in [(l.head.star, '\u{E735}', pal.accent), (l.l.clip, '\u{E723}', pal.dim), (l.head.answered, '\u{E97A}', pal.dim)] {
                if on {
                    x -= 18.0;
                    p.icon(g, rect(x, r.y + 31.0, 18.0, 20.0), 11.5, c);
                }
            }
            let s = if l.l.subject.trim().is_empty() { tr!("(sem assunto)") } else { &l.l.subject };
            p.text(s, rect(r.x + 20.0, r.y + 31.0, x - r.x - 26.0, 20.0), style(12.5, if l.head.seen { 450 } else { 550 }, if l.head.seen { pal.dim } else { pal.text }, Align::Left));
            ui.hit(r, Act::Pick(l.head.uid));
        }
        if self.found.is_none() && self.total > self.lines.len() as u32 {
            ui.button(p, rect(0.0, self.lines.len() as f32 * ROW + 6.0, ui.size.0 - 8.0, 36.0), if self.loading { tr!("Buscando…") } else { tr!("Mostrar mais antigas") }, Tone::Plain, Act::Older);
        }
    }
    fn drag(&mut self, d: &mut Desk<Self>, a: Act, at: (f32, f32), end: bool) -> Result<()> {
        match a {
            Act::Words => {
                let n = self.view.at(at, &self.words);
                if self.held { self.words.caret = n } else { self.words.mark(n, n) }
                self.held = !end;
                if end && self.words.marked().is_empty() {
                    if let Some(i) = self.view.link(at) {
                        return self.follow(d, i, false);
                    }
                }
            }
            Act::Field(i) if self.trial.is_none() && !self.sending => {
                let n = if i == TEXT {
                    self.text.at(at, &self.fields[TEXT])
                } else {
                    let f = if i == WORD && !self.eye { self.fields[i].dots() } else { self.fields[i].clone() };
                    d.gfx.shared.char_at(&f.string(), 13.0, 400, at.0 - self.left[i])
                };
                if self.held { self.fields[i].caret = n } else { self.fields[i].mark(n, n) }
                (self.focus, self.held) = (i, !end);
                self.hint();
            }
            _ => {}
        }
        d.paint();
        Ok(())
    }
    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        d.paint();
        // Sair do meio de uma mensagem não pode perdê-la.
        if self.at == Page::Write && matches!(a, Act::Dir(..) | Act::Accounts | Act::Write) {
            if self.sending {
                return Ok(());
            }
            if !self.blank() {
                return self.act(d, Act::Discard);
            }
        }
        match a {
            Act::Field(i) => self.focus = i,
            Act::Eye => self.eye = !self.eye,
            Act::Enter => self.enter(d),
            Act::Help => {
                if let Help::App(u) = store::guess(&self.s(MAIL)).3 {
                    ops::browse(u);
                }
            }
            Act::Servers => self.reveal(),
            Act::Write => self.write("", "", "", ""),
            Act::Dir(n, i) => {
                if let Some(f) = self.posts.get(n).and_then(|p| p.folders.get(i)).map(|f| f.raw.clone()) {
                    self.at = Page::Read;
                    self.go(d, n, &f);
                }
            }
            Act::Pick(id) => {
                self.focus = FIND;
                let place = |s: &Self, id: u32| s.lines.iter().position(|l| l.head.uid == id);
                if win::held(VK_CONTROL) {
                    if self.sel.contains(&id) { self.sel.retain(|s| *s != id) } else { self.sel.push(id) }
                    self.from = id;
                } else if let (true, Some(a), Some(b)) = (win::held(VK_SHIFT), place(self, self.from), place(self, id)) {
                    self.sel = self.lines[a.min(b)..=a.max(b)].iter().map(|l| l.head.uid).collect();
                } else {
                    self.pick(d, id);
                }
                if let ([only], false) = (&self.sel[..], self.one == self.sel.first().copied()) {
                    let only = *only;
                    self.pick(d, only);
                }
            }
            Act::Older => {
                self.many += 200;
                self.loading = true;
                self.ask(Cmd::Open(self.folder.clone(), self.many));
            }
            Act::Refresh => {
                self.loading = true;
                if let (Some(id), None) = (self.one, &self.letter) {
                    self.trouble = false;
                    self.ask(Cmd::Read(self.folder.clone(), id));
                }
                match self.found.clone() {
                    Some(w) => self.ask(Cmd::Find(self.folder.clone(), w)),
                    None => self.ask(Cmd::Open(self.folder.clone(), self.many)),
                }
                if self.post().is_some_and(|p| matches!(p.link, Link::Refused(_))) {
                    self.at = Page::Accounts;
                }
            }
            Act::Accounts => self.at = if self.at == Page::Accounts { Page::Read } else { Page::Accounts },
            Act::Add => self.setup(),
            Act::Fix(i) => {
                let a = self.posts[i].acc.clone();
                self.setup();
                self.set(NAME, &a.name);
                self.set(MAIL, &a.mail);
                if store::guess(&a.mail).0 != a.imap {
                    self.set(IMAP, &a.imap);
                    self.set(SMTP, &format!("{}:{}", a.smtp, a.port));
                    self.servers = true;
                }
                self.focus = WORD;
            }
            Act::Drop(i) => {
                let m = self.posts[i].acc.mail.clone();
                return d.ask(tr!("Tirar esta conta daqui?"), tr!("{} sai deste programa. As mensagens continuam no provedor.", m), vec![Reply { text: tr!("Tirar"), tone: Tone::Red, act: Some(Act::DropNow(i)) }, Reply { text: tr!("Cancelar"), tone: Tone::Plain, act: None }]);
            }
            Act::DropNow(i) if i < self.posts.len() => {
                let p = self.posts.remove(i);
                let _ = std::fs::remove_file(p.acc.file(&self.dir));
                if !self.save() {
                    d.say(tr!("Não foi possível gravar as contas"));
                }
                if self.posts.is_empty() {
                    self.setup();
                } else {
                    self.go(d, 0, "INBOX");
                    self.at = Page::Accounts;
                }
                self.name(d);
            }
            Act::Close => (self.at, self.focus, self.trial) = (Page::Read, FIND, None),
            Act::Answer(all) => self.answer(all),
            Act::Forward => self.forward(),
            Act::Trash => return self.trash(d, false),
            Act::TrashNow => return self.trash(d, true),
            Act::Star => {
                let ids = self.sel.clone();
                let on = !self.lines.iter().any(|l| ids.contains(&l.head.uid) && l.head.star);
                self.flag(&ids, "\\Flagged", on);
            }
            Act::Unread => {
                let ids = self.sel.clone();
                self.flag(&ids, "\\Seen", false);
                self.name(d);
            }
            Act::More => {
                let mut v = vec![row('\u{E8DE}', tr!("Mover para…"), "", Act::MoveMenu), row('\u{E715}', tr!("Marcar como não lida"), "Ctrl+U", Act::Unread)];
                if self.letter.as_ref().is_some_and(|l| !l.html.is_empty()) {
                    v.extend([Row::Line, row('\u{E774}', tr!("Ver no navegador"), "", Act::Site(false)), row('\u{E8B9}', tr!("Ver no navegador com imagens"), "", Act::Site(true))]);
                }
                return d.menu((d.size.0 - 300.0, BAR + 54.0), &v);
            }
            Act::MoveMenu => {
                let v: Vec<Row<Act>> = self.post().map_or(vec![], |p| p.folders.iter().enumerate().filter(|(_, f)| f.raw != self.folder && !matches!(f.role, Role::Flagged | Role::All | Role::Drafts | Role::Sent)).take(16).map(|(i, f)| row(glyph(f.role), forever(title(f)), "", Act::Move(i))).collect());
                return d.menu((d.size.0 - 300.0, BAR + 54.0), &v);
            }
            Act::Move(i) => {
                let Some(f) = self.post().and_then(|p| p.folders.get(i)).cloned() else { return Ok(()) };
                let ids = self.sel.clone();
                self.ask(Cmd::Move(self.folder.clone(), ids.clone(), f.raw.clone()));
                d.say(tr!("Movida para {}", title(&f)));
                self.take(d, &ids);
            }
            Act::Site(images) => self.site(d, images),
            Act::File(i) => {
                let Some(f) = self.letter.as_ref().and_then(|l| l.files.get(i)) else { return Ok(()) };
                let mut v = vec![];
                if !risky(&f.name) {
                    v.push(row('\u{E8A7}', tr!("Abrir"), "", Act::FileOpen(i)));
                }
                v.push(row('\u{E74E}', tr!("Salvar como…"), "", Act::FileSave(i)));
                let at = d.mouse.unwrap_or((d.size.0 / 2.0, BAR + 150.0));
                return d.menu(at, &v);
            }
            Act::FileOpen(i) => {
                if let Some(f) = self.letter.as_ref().and_then(|l| l.files.get(i)) {
                    let p = self.dir.join("abertos").join(chance()).join(mime::tidy(&f.name));
                    if !put(&p, &f.data) || !cfg!(debug_assertions) && !files::open(&p) {
                        d.say(tr!("Não foi possível abrir o anexo"));
                    }
                }
            }
            Act::FileSave(i) => {
                let Some(l) = self.letter.clone().filter(|l| i < l.files.len()) else { return Ok(()) };
                let name = mime::tidy(&l.files[i].name);
                let ext = name.rsplit_once('.').map_or(String::new(), |x| x.1.to_string());
                d.modal(
                    move |h| {
                        let kind = format!("*.{ext}");
                        pick::save(h, &[(tr!("Anexo"), if ext.is_empty() { "*.*" } else { &kind }), (tr!("Todos os arquivos"), "*.*")], &ext, &name)
                    },
                    move |_, d, p| {
                        if let Some(p) = p {
                            d.say(if put(&p, &l.files[i].data) { tr!("Anexo salvo") } else { tr!("Não foi possível gravar o arquivo") });
                        }
                        Ok(())
                    },
                );
            }
            Act::SaveAll => {
                let Some(l) = self.letter.clone() else { return Ok(()) };
                d.modal(pick::dir, move |_, d, p| {
                    if let Some(dir) = p {
                        let mut ok = true;
                        for f in l.files.iter().filter(|f| f.id.is_empty()) {
                            let name = mime::tidy(&f.name);
                            let (stem, ext) = name.rsplit_once('.').unwrap_or((&name, ""));
                            ok &= put(&ops::free(&dir, stem, ext), &f.data);
                        }
                        d.say(if ok { tr!("Anexos salvos") } else { tr!("Não foi possível gravar todos os anexos") });
                    }
                    Ok(())
                });
            }
            Act::Follow(i) => return self.follow(d, i, true),
            Act::Copies => (self.copies, self.focus) = (true, CC),
            Act::Attach => d.modal(
                |h| pick::open(h, &[(tr!("Todos os arquivos"), "*.*")]),
                |s, d, v| {
                    s.attach(d, v);
                    Ok(())
                },
            ),
            Act::Loose(i) if i < self.files.len() => {
                self.files.remove(i);
            }
            Act::Send => return self.send(d, false),
            Act::SendNow => return self.send(d, true),
            Act::Discard => {
                if self.sending {
                    return Ok(());
                }
                if self.blank() {
                    self.done(d);
                    return Ok(());
                }
                self.wrong.clear();
                return d.ask(tr!("Descartar esta mensagem?"), tr!("O que você escreveu se perde."), vec![Reply { text: tr!("Descartar"), tone: Tone::Red, act: Some(Act::Gone) }, Reply { text: tr!("Continuar escrevendo"), tone: Tone::Plain, act: None }]);
            }
            Act::Gone => self.done(d),
            Act::Suggest(i) => self.accept(i),
            Act::Loose(_) | Act::DropNow(_) | Act::Words => {}
        }
        Ok(())
    }
    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        match e {
            Ev::Wake => {
                while let Ok((id, o)) = self.rx.try_recv() {
                    self.heard(d, id, o);
                }
                d.paint();
                return Ok(());
            }
            Ev::Timer(SEEK) => {
                d.stop(SEEK);
                let w = self.s(FIND).trim().to_string();
                let w = (w.chars().count() > 1).then_some(w);
                if w != self.found {
                    self.found = w.clone();
                    self.loading = true;
                    self.shut();
                    self.sel.clear();
                    match w {
                        Some(w) => self.ask(Cmd::Find(self.folder.clone(), w)),
                        None => self.ask(Cmd::Open(self.folder.clone(), self.many)),
                    }
                    d.jump(0.0);
                    d.paint();
                }
                return Ok(());
            }
            Ev::Timer(DRAFT) => {
                d.stop(DRAFT);
                self.draft();
                return Ok(());
            }
            Ev::Move(..) => {
                let over = d.mouse.filter(|_| self.at == Page::Read && self.letter.is_some()).and_then(|m| self.view.link(m));
                if over != self.over {
                    self.over = over;
                    d.paint();
                }
                return Ok(());
            }
            Ev::Wheel(n, _, _) => {
                let m = d.mouse.unwrap_or_default();
                if self.dirs(d.size).contains(m.0, m.1) {
                    self.side -= n as f32 / 120.0 * 60.0;
                } else {
                    let v = if self.at == Page::Write { &mut self.text } else { &mut self.view };
                    v.wheel(n);
                }
                d.paint();
                return Ok(());
            }
            Ev::Drop => {
                let v = win::dropped();
                if self.at == Page::Write && !self.sending {
                    self.attach(d, v);
                }
                return Ok(());
            }
            Ev::Key(_) | Ev::Char(_) | Ev::Double(..) => {}
            _ => return Ok(()),
        }
        let (ctrl, shift) = (win::held(VK_CONTROL), win::held(VK_SHIFT));
        let (order, at) = (self.order(), self.focus);
        let open = order.contains(&at) && self.trial.is_none() && !self.sending;
        let multi = at == TEXT;
        match e {
            Ev::Char(c) if open && !(ctrl && !win::held(VK_MENU)) && (!c.is_control() || c == '\r' && multi) => {
                self.fields[at].insert(&if c == '\r' { '\n' } else { c }.to_string());
                self.text.follow = multi;
                self.wrong.clear();
                self.changed(d, at);
            }
            Ev::Double(..) if self.at == Page::Read && self.view.link(d.mouse.unwrap_or_default()).is_none() && d.mouse.is_some_and(|m| self.view.room().contains(m.0, m.1)) => self.words.mark_all(),
            Ev::Double(..) if open => self.fields[at].mark_all(),
            Ev::Key(k) => {
                let k = VIRTUAL_KEY(k);
                let read = self.at == Page::Read;
                match k {
                    VK_N if ctrl && !self.posts.is_empty() => return self.act(d, Act::Write),
                    VK_RETURN if ctrl && self.at == Page::Write => return self.act(d, Act::Send),
                    VK_F5 if !self.posts.is_empty() => return self.act(d, Act::Refresh),
                    VK_R if ctrl && read => return self.act(d, Act::Answer(shift)),
                    VK_U if ctrl && read => return self.act(d, Act::Unread),
                    VK_F if ctrl && read => self.fields[FIND].mark_all(),
                    VK_ESCAPE => match self.at {
                        _ if !self.hints.is_empty() => self.hints.clear(),
                        Page::Write => return self.act(d, Act::Discard),
                        Page::Setup if self.trial.is_some() => self.trial = None,
                        Page::Setup if self.posts.is_empty() => return Ok(()),
                        Page::Setup | Page::Accounts => return self.act(d, Act::Close),
                        Page::Read if !self.fields[FIND].is_empty() => {
                            self.fields[FIND] = Field::default();
                            self.changed(d, FIND);
                        }
                        Page::Read => {
                            self.sel.clear();
                            self.shut();
                        }
                    },
                    VK_TAB | VK_RETURN if !self.hints.is_empty() => self.accept(0),
                    VK_TAB if order.len() > 1 => {
                        let i = order.iter().position(|i| *i == at).unwrap_or(0);
                        self.focus = order[(i + if shift { order.len() - 1 } else { 1 }) % order.len()];
                        if self.focus != TEXT {
                            let f = self.focus;
                            self.fields[f].mark_all();
                        }
                    }
                    VK_RETURN if self.at == Page::Setup => {
                        let i = order.iter().position(|i| *i == at).unwrap_or(0);
                        if at < WORD { self.focus = order[i + 1] } else { return self.act(d, Act::Enter) }
                    }
                    VK_UP | VK_DOWN if read => {
                        let i = self.one.and_then(|s| self.lines.iter().position(|l| l.head.uid == s));
                        let i = match i {
                            None => 0,
                            Some(i) if k == VK_UP => i.saturating_sub(1),
                            Some(i) => (i + 1).min(self.lines.len().saturating_sub(1)),
                        };
                        if let Some(id) = self.lines.get(i).map(|l| l.head.uid) {
                            self.pick(d, id);
                            let (y, h) = (i as f32 * ROW, d.size.1 - BAR - 54.0 - PAD);
                            let now = d.unrolled();
                            if y < now {
                                d.jump(y);
                            } else if y + ROW > now + h {
                                d.jump(y + ROW - h);
                            }
                        }
                    }
                    VK_DELETE if read && self.fields[FIND].is_empty() => return self.act(d, Act::Trash),
                    VK_A if ctrl && read && self.fields[FIND].is_empty() => {
                        self.sel = self.lines.iter().map(|l| l.head.uid).collect();
                    }
                    VK_C if ctrl && read && self.fields[FIND].marked().is_empty() => {
                        let t = self.words.marked();
                        if !t.is_empty() && ops::put_text(d.hwnd, &t).is_ok() {
                            d.say(tr!("Copiado"));
                        }
                    }
                    VK_PRIOR | VK_NEXT | VK_SPACE if read && self.fields[FIND].is_empty() => {
                        self.view.wheel(if k == VK_PRIOR { 600 } else { -600 });
                    }
                    _ if !open => return Ok(()),
                    VK_V if ctrl => {
                        let t = ops::text().unwrap_or_default();
                        let t: String = if multi { t.replace("\r\n", "\n").chars().filter(|c| matches!(c, '\n' | '\t') || !c.is_control()).take(500_000).collect() } else { t.chars().map(|c| if c.is_control() { ' ' } else { c }).take(4000).collect::<String>().trim().into() };
                        self.fields[at].insert(&t);
                        self.text.follow = multi;
                        self.changed(d, at);
                    }
                    VK_C | VK_X if ctrl => {
                        let t = self.fields[at].marked();
                        if t.is_empty() || at == WORD {
                            return Ok(());
                        }
                        let _ = ops::put_text(d.hwnd, &t);
                        if k == VK_X {
                            self.fields[at].insert("");
                            self.changed(d, at);
                        }
                    }
                    VK_UP | VK_DOWN | VK_HOME | VK_END if multi && !ctrl => self.text.step(&mut self.fields[TEXT], k, shift),
                    _ => match self.fields[at].key(k, ctrl, shift) {
                        Did::Nothing => return Ok(()),
                        did => {
                            self.text.follow = multi;
                            if did == Did::Changed {
                                self.changed(d, at);
                            }
                        }
                    },
                }
            }
            _ => return Ok(()),
        }
        d.paint();
        Ok(())
    }
    fn closing(&mut self, d: &mut Desk<Self>) -> bool {
        if self.sending {
            d.say(tr!("Espere a mensagem terminar de sair"));
            return false;
        }
        self.draft();
        for f in ["ver", "abertos"] {
            let _ = std::fs::remove_dir_all(self.dir.join(f));
        }
        true
    }
}
impl Mail {
    /// O que se escreve fica guardado: ao fechar, e a cada pausa.
    fn draft(&self) {
        let p = self.dir.join("rascunho.bin");
        if self.at == Page::Write && !self.blank() {
            let mut b = Pack::default();
            b.put(&self.posts[self.cur].acc.mail);
            for i in [TO, CC, BCC, SUBJECT, TEXT] {
                b.put(self.s(i));
            }
            b.put(&self.refs.0).put(&self.refs.1);
            for f in &self.files {
                b.put(&f.name).put(&f.data);
            }
            store::save(&p, &b.0);
        }
    }
    fn changed(&mut self, d: &mut Desk<Self>, i: usize) {
        if i == FIND {
            d.timer(SEEK, 450);
        } else if i >= TO {
            d.timer(DRAFT, 3000);
        }
        self.hint();
    }
}

fn main() {
    // Uma janela só: duas falariam com o servidor ao mesmo tempo.
    if win::hand_over(Mail::ABOUT.class, None) {
        return;
    }
    shell::run::<Mail>();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn enderecos_de_um_campo() {
        assert_eq!(addresses("Ana <a@x.com>, b@y.com; ").unwrap().len(), 2);
        assert_eq!(addresses("a@x.com, beto"), Err("beto".into()));
        assert_eq!(addresses("").unwrap(), vec![]);
        assert!(addresses("a b@x.com\r\nBcc: z@z").is_err() || addresses("a b@x.com\r\nBcc: z@z").unwrap().iter().all(|w| smtp::plain(&w.mail)));
        let w = [Who { name: "Silva, Ana".into(), mail: "a@x.com".into() }, Who { name: "Beto".into(), mail: "b@y.com".into() }];
        assert_eq!(addresses(&list(&w)).unwrap(), w);
        assert_eq!(quoted("a\n\n> b"), "> a\n>\n>> b");
        assert!(risky("nota.pdf.EXE") && risky("x.html") && !risky("nota.pdf") && !risky("foto"));
    }
}
