//! Uma conta, a sua conexão e a fila do que pedir: tudo fora da janela, que só recebe os resultados.
use crate::imap::{Folder, Head, Here, Imap, Role};
use crate::mime::Letter;
use crate::smtp;
use crate::store::Account;
use crate::wire::{Oops, Said};
use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

pub enum Cmd {
    /// Mostrar esta pasta, com as tantas mais novas.
    Open(String, u32),
    Read(String, u32),
    Flag(String, Vec<u32>, &'static str, bool),
    Move(String, Vec<u32>, String),
    Erase(String, Vec<u32>),
    Find(String, String),
    /// Para quem, a mensagem pronta, e a que ela responde.
    Send(Vec<String>, Vec<u8>, Option<(String, u32)>),
    Beat,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Link {
    Calling,
    On,
    Off,
    Refused(String),
}
pub enum Out {
    Link(Link),
    Folders(Vec<Folder>),
    /// A pasta, as mensagens da mais nova para a mais velha, quantas há ao todo, e o que se buscou.
    List(String, Vec<Head>, u32, Option<String>),
    Letter(String, u32, Said<Box<Letter>>),
    Unread(u32),
    Sent(Said<()>),
    /// O que não deu certo; a lista volta a ser a do servidor.
    Failed(&'static str),
}
struct Post {
    acc: Account,
    imap: Option<Imap>,
    /// A pasta aberta na conexão, e os cabeçalhos que já se conhecem de cada uma.
    at: String,
    seen: HashMap<String, (Here, HashMap<u32, Head>)>,
    shown: (String, u32),
    folders: Vec<Folder>,
    out: Box<dyn Fn(Out) + Send>,
}
pub fn start(acc: Account, out: impl Fn(Out) + Send + 'static) -> Sender<Cmd> {
    let (tx, rx) = channel();
    std::thread::spawn(move || Post { acc, imap: None, at: String::new(), seen: HashMap::new(), shown: ("INBOX".into(), 100), folders: vec![], out: Box::new(out) }.live(rx));
    tx
}
impl Post {
    fn live(mut self, rx: Receiver<Cmd>) {
        let mut last = Instant::now();
        loop {
            let cmd = match rx.recv_timeout(Duration::from_secs(60)) {
                Ok(c) => c,
                Err(RecvTimeoutError::Timeout) => Cmd::Beat,
                Err(_) => break,
            };
            let quiet = matches!(cmd, Cmd::Beat);
            let r = self.serve(cmd, &mut last);
            if let Err(e) = r {
                self.imap = None;
                self.at.clear();
                match e {
                    Oops::Login(s) => {
                        (self.out)(Out::Link(Link::Refused(s)));
                        // Insistir com a senha errada tranca a conta em alguns provedores.
                        break;
                    }
                    _ if !quiet || self.folders.is_empty() => (self.out)(Out::Link(Link::Off)),
                    _ => (self.out)(Out::Link(Link::Off)),
                }
            }
        }
        if let Some(i) = self.imap.take() {
            i.bye();
        }
    }
    fn call(&mut self) -> Said<()> {
        if self.imap.is_some() {
            return Ok(());
        }
        (self.out)(Out::Link(Link::Calling));
        let (h, p) = self.acc.gate();
        let mut i = Imap::open(&h, p, &self.acc.mail, &self.acc.word)?;
        self.folders = i.folders()?;
        (self.imap, self.at) = (Some(i), String::new());
        (self.out)(Out::Link(Link::On));
        (self.out)(Out::Folders(self.folders.clone()));
        Ok(())
    }
    /// Com a conexão de pé e a pasta aberta. Se ela tinha caído, liga de novo e tenta mais uma vez.
    fn with<T>(&mut self, folder: &str, go: impl Fn(&mut Imap) -> Said<T>) -> Said<T> {
        for last in [false, true] {
            let r = self.call().and_then(|_| {
                let i = self.imap.as_mut().ok_or(Oops::Net)?;
                if !folder.is_empty() && self.at != folder {
                    self.at.clear();
                    let here = i.select(folder)?;
                    self.at = folder.into();
                    let s = self.seen.entry(folder.into()).or_default();
                    if s.0.valid != here.valid {
                        s.1.clear();
                    }
                    s.0 = here;
                }
                go(i)
            });
            match r {
                Err(Oops::Net) if !last => (self.imap, self.at) = (None, String::new()),
                r => return r,
            }
        }
        Err(Oops::Net)
    }
    /// Os cabeçalhos destes números: os que faltam vêm do servidor.
    fn heads(&mut self, folder: &str, now: Vec<Head>) -> Said<Vec<Head>> {
        let known = self.seen.entry(folder.into()).or_default().1.clone();
        let need: Vec<u32> = now.iter().filter(|h| !known.contains_key(&h.uid)).map(|h| h.uid).collect();
        let got = if need.is_empty() { vec![] } else { self.with(folder, |i| i.heads(&need))? };
        let s = &mut self.seen.entry(folder.into()).or_default().1;
        s.extend(got.into_iter().map(|h| (h.uid, h)));
        let mut all: Vec<Head> = vec![];
        for n in now {
            if let Some(h) = s.get_mut(&n.uid) {
                (h.seen, h.star, h.answered) = (n.seen, n.star, n.answered);
                all.push(h.clone());
            }
        }
        all.sort_by_key(|h| std::cmp::Reverse(h.uid));
        Ok(all)
    }
    fn list(&mut self) -> Said<()> {
        let (f, n) = self.shown.clone();
        let now = self.with(&f, |i| {
            i.beat()?;
            i.newest(n)
        })?;
        let all = self.heads(&f, now)?;
        let total = self.imap.as_ref().map_or(0, |i| i.here.count);
        (self.out)(Out::List(f, all, total, None));
        let n = self.with("", |i| i.unread("INBOX"))?;
        (self.out)(Out::Unread(n));
        Ok(())
    }
    /// Um pedido que o servidor pode negar sem que a conexão tenha caído.
    fn soft(&mut self, r: Said<()>, why: &'static str) -> Said<()> {
        match r {
            Err(Oops::No(_) | Oops::Odd) => {
                (self.out)(Out::Failed(why));
                self.list()
            }
            r => r,
        }
    }
    fn serve(&mut self, c: Cmd, last: &mut Instant) -> Said<()> {
        use smooth_base::tr;
        match c {
            Cmd::Open(f, n) => {
                self.shown = (f, n);
                let r = self.list();
                *last = Instant::now();
                if let Err(Oops::No(_)) = r {
                    (self.out)(Out::Failed(tr!("O servidor não abriu esta pasta")));
                    return Ok(());
                }
                r
            }
            Cmd::Beat => {
                let was = self.imap.as_ref().map(|i| i.here.count);
                let f = self.shown.0.clone();
                let now = self.with(&f, |i| i.beat())?;
                // De tempos em tempos, também o que foi lido ou apagado em outro aparelho.
                if was != Some(now) || last.elapsed() > Duration::from_secs(280) {
                    *last = Instant::now();
                    self.list()?;
                }
                Ok(())
            }
            Cmd::Read(f, id) => {
                let r = self.with(&f, |i| i.whole(id));
                let fell = matches!(r, Err(Oops::Net | Oops::Login(_)));
                let again = r.clone();
                (self.out)(Out::Letter(f, id, r.map(|b| Box::new(Letter::read(&b)))));
                if fell { again.map(|_| ()) } else { Ok(()) }
            }
            Cmd::Flag(f, ids, flag, on) => {
                let r = self.with(&f, |i| i.flag(&ids, flag, on));
                self.soft(r, tr!("O servidor não aceitou a mudança"))
            }
            Cmd::Move(f, ids, to) => {
                let r = self.with(&f, |i| i.send_to(&ids, &to));
                self.soft(r, tr!("O servidor não moveu a mensagem"))
            }
            Cmd::Erase(f, ids) => {
                let r = self.with(&f, |i| i.erase(&ids));
                self.soft(r, tr!("O servidor não apagou a mensagem"))
            }
            Cmd::Find(f, what) => {
                let ids = match self.with(&f, |i| i.search(&what)) {
                    Err(Oops::No(_)) => vec![],
                    r => r?,
                };
                let total = ids.len() as u32;
                let some: Vec<u32> = ids.into_iter().rev().take(200).collect();
                // As marcas de lida podem ter mudado: pede todas de novo, são poucas.
                let now = if some.is_empty() { vec![] } else { self.with(&f, |i| i.heads(&some))? };
                let all = self.heads(&f, now)?;
                (self.out)(Out::List(f, all, total, Some(what)));
                Ok(())
            }
            Cmd::Send(to, letter, reply) => {
                let a = self.acc.clone();
                // Uma vez só: se a conexão cair no fim, ela pode já ter ido.
                let r = smtp::send(&a.smtp, a.port, &a.mail, &a.word, &a.mail, &to, &letter);
                let ok = r.is_ok();
                (self.out)(Out::Sent(r));
                if !ok {
                    return Ok(());
                }
                if let Some((f, id)) = reply {
                    let _ = self.with(&f, |i| i.flag(&[id], "\\Answered", true));
                }
                if !a.keeps() {
                    if let Some(f) = self.folders.iter().find(|f| f.role == Role::Sent).map(|f| f.raw.clone()) {
                        if self.call().and_then(|_| self.imap.as_mut().ok_or(Oops::Net)?.put(&f, "\\Seen", &letter)).is_err() {
                            (self.out)(Out::Failed(tr!("Enviada, mas a cópia não ficou em Enviados")));
                            (self.imap, self.at) = (None, String::new());
                        }
                    }
                }
                self.list()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::Fake;
    use crate::mime::{Draft, Who};
    fn next<T>(rx: &Receiver<Out>, mut want: impl FnMut(Out) -> Option<T>) -> T {
        let end = Instant::now() + Duration::from_secs(8);
        while let Ok(o) = rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
            if let Some(t) = want(o) {
                return t;
            }
        }
        panic!("não veio");
    }
    fn list(rx: &Receiver<Out>) -> (Vec<u32>, u32, Vec<Head>) {
        next(rx, |o| if let Out::List(_, h, n, _) = o { Some((h.iter().map(|h| h.uid).collect(), n, h)) } else { None })
    }
    #[test]
    fn do_comeco_ao_fim() {
        let f = Fake::start();
        let (tx, rx) = channel();
        let go = start(f.account(), move |o| {
            let _ = tx.send(o);
        });
        go.send(Cmd::Open("INBOX".into(), 3)).unwrap();
        let dirs = next(&rx, |o| if let Out::Folders(f) = o { Some(f) } else { None });
        assert!(dirs[0].role == Role::Inbox && dirs.iter().any(|f| f.name == "Notas & Ações") && dirs.iter().any(|f| f.role == Role::Trash));
        let (ids, total, heads) = list(&rx);
        assert!(ids.len() == 3 && total > 3 && ids.is_sorted_by(|a, b| a > b));
        assert_eq!(next(&rx, |o| if let Out::Unread(n) = o { Some(n) } else { None }), 3);
        assert!(!Letter::heads(&heads[0].raw).subject.is_empty());
        // Ler não marca; marcar aparece na lista seguinte.
        go.send(Cmd::Read("INBOX".into(), ids[0])).unwrap();
        let l = next(&rx, |o| if let Out::Letter(_, _, l) = o { Some(l) } else { None }).unwrap();
        assert!(!l.text.is_empty() || !l.html.is_empty());
        go.send(Cmd::Flag("INBOX".into(), vec![ids[0]], "\\Seen", true)).unwrap();
        go.send(Cmd::Move("INBOX".into(), vec![ids[1]], "Lixeira".into())).unwrap();
        go.send(Cmd::Open("INBOX".into(), 100)).unwrap();
        let (now, n, h) = list(&rx);
        assert!(n == total - 1 && !now.contains(&ids[1]) && h[0].seen);
        assert_eq!(f.count("Lixeira"), 1);
        // Buscar com acento.
        go.send(Cmd::Find("INBOX".into(), "violão".into())).unwrap();
        assert_eq!(list(&rx).0.len(), 1);
        // A conexão cai no meio, e ninguém percebe.
        f.cut();
        go.send(Cmd::Open("INBOX".into(), 100)).unwrap();
        assert_eq!(list(&rx).1, n);
        let d = Draft { from: Who { name: "Ana".into(), mail: "ana@exemplo.com".into() }, to: vec![Who { mail: "b@y.com".into(), ..Default::default() }], subject: "Olá".into(), text: ".ponto\nfim".into(), ..Default::default() };
        go.send(Cmd::Send(vec!["b@y.com".into(), "oculto@y.com".into()], d.write(1, "x"), Some(("INBOX".into(), ids[0])))).unwrap();
        next(&rx, |o| if let Out::Sent(r) = o { Some(r) } else { None }).unwrap();
        assert!(list(&rx).2.iter().any(|h| h.uid == ids[0] && h.answered));
        let (to, got) = f.sent().pop().unwrap();
        assert_eq!((to, Letter::read(&got).text.trim_end()), (vec!["b@y.com".to_string(), "oculto@y.com".into()], ".ponto\nfim"));
        assert!(!String::from_utf8_lossy(&got).contains("oculto") && f.count("Enviados") == 1);
        // Uma mensagem nova chega.
        f.arrive();
        go.send(Cmd::Beat).unwrap();
        assert_eq!(list(&rx).1, n + 1);
        // Um destinatário que o servidor recusa não some em silêncio.
        go.send(Cmd::Send(vec!["ninguem@y.com".into()], d.write(1, "x"), None)).unwrap();
        assert!(matches!(next(&rx, |o| if let Out::Sent(r) = o { Some(r) } else { None }), Err(Oops::No(_))));
    }
    #[test]
    fn senha_errada() {
        let f = Fake::start();
        let (tx, rx) = channel();
        let go = start(Account { word: "outra".into(), ..f.account() }, move |o| {
            let _ = tx.send(o);
        });
        go.send(Cmd::Beat).unwrap();
        assert!(next(&rx, |o| if let Out::Link(Link::Refused(s)) = o { Some(s) } else { None }).contains("senha"));
    }
}
