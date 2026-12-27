//! A conversa com o servidor, linha por linha, sobre uma conexão cifrada.
use crate::tls::Tls;
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

#[derive(Clone, Debug, PartialEq)]
pub enum Oops {
    /// Sem internet, servidor fora do ar ou certificado que não confere.
    Net,
    /// O servidor recusou a senha.
    Login(String),
    /// O servidor respondeu que não.
    No(String),
    /// Respondeu algo que não se entende, ou grande demais.
    Odd,
}
pub type Said<T> = Result<T, Oops>;
const WAIT: Duration = Duration::from_secs(40);

enum Sock {
    Safe(Tls),
    Bare(TcpStream),
    /// No meio da troca de uma para a outra.
    Gone,
}
pub struct Wire {
    sock: Sock,
    host: String,
    held: VecDeque<u8>,
}
fn dial(host: &str, port: u16) -> Said<TcpStream> {
    for a in (host, port).to_socket_addrs().map_err(|_| Oops::Net)? {
        if let Ok(s) = TcpStream::connect_timeout(&a, Duration::from_secs(12)) {
            let ok = s.set_read_timeout(Some(WAIT)).and(s.set_write_timeout(Some(WAIT))).and(s.set_nodelay(true));
            return ok.map(|_| s).map_err(|_| Oops::Net);
        }
    }
    Err(Oops::Net)
}
impl Wire {
    /// `late`: começa aberto e só cifra depois, com `safe`. Nada de segredo passa antes disso.
    pub fn open(host: &str, port: u16, late: bool) -> Said<Wire> {
        let s = dial(host, port)?;
        // Nas versões de teste, um servidor deste mesmo computador fala sem cifra.
        let test = cfg!(debug_assertions) && host == "127.0.0.1";
        let sock = if late || test { Sock::Bare(s) } else { Sock::Safe(Tls::new(s, host)?) };
        Ok(Wire { sock, host: host.into(), held: VecDeque::new() })
    }
    pub fn safe(&mut self) -> Said<()> {
        // O que chegou aberto antes da cifra pode ser de um intrometido.
        if !self.held.is_empty() {
            return Err(Oops::Odd);
        }
        if cfg!(debug_assertions) && self.host == "127.0.0.1" {
            return Ok(());
        }
        if let Sock::Bare(s) = std::mem::replace(&mut self.sock, Sock::Gone) {
            self.sock = Sock::Safe(Tls::new(s, &self.host)?);
        }
        Ok(())
    }
    pub fn send(&mut self, b: &[u8]) -> Said<()> {
        match &mut self.sock {
            Sock::Safe(s) => s.send(b),
            Sock::Bare(s) => s.write_all(b).map_err(|_| Oops::Net),
            Sock::Gone => Err(Oops::Net),
        }
    }
    fn more(&mut self) -> Said<()> {
        match &mut self.sock {
            Sock::Safe(s) => self.held.extend(s.read()?),
            Sock::Bare(s) => {
                let mut b = [0; 4096];
                match s.read(&mut b) {
                    Ok(n) if n > 0 => self.held.extend(&b[..n]),
                    _ => return Err(Oops::Net),
                }
            }
            Sock::Gone => return Err(Oops::Net),
        }
        Ok(())
    }
    /// Uma linha, sem a quebra.
    pub fn line(&mut self) -> Said<Vec<u8>> {
        let mut seen = 0;
        loop {
            if let Some(i) = self.held.iter().skip(seen).position(|b| *b == b'\n') {
                let mut l: Vec<u8> = self.held.drain(..=seen + i).collect();
                l.pop();
                if l.last() == Some(&b'\r') {
                    l.pop();
                }
                return Ok(l);
            }
            seen = self.held.len();
            if seen > 4 << 20 {
                return Err(Oops::Odd);
            }
            self.more()?;
        }
    }
    pub fn take(&mut self, n: usize) -> Said<Vec<u8>> {
        while self.held.len() < n {
            self.more()?;
        }
        Ok(self.held.drain(..n).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Só abre a conexão e lê a saudação; não entra em conta nenhuma.
    #[test]
    #[ignore = "usa a internet"]
    fn servidores_de_verdade() {
        std::thread::scope(|s| {
            for (h, p, late) in [("imap.gmail.com", 993, false), ("smtp.gmail.com", 465, false), ("imap.mail.me.com", 993, false), ("smtp.mail.me.com", 587, true), ("imap.mail.yahoo.com", 993, false), ("smtp.mail.yahoo.com", 465, false), ("imap.uol.com.br", 993, false), ("smtps.uol.com.br", 465, false), ("imap.bol.com.br", 993, false), ("smtps.bol.com.br", 465, false), ("imap.zoho.com", 993, false), ("smtp.zoho.com", 465, false), ("imap.fastmail.com", 993, false), ("smtp.fastmail.com", 465, false), ("imap.gmx.com", 993, false), ("mail.gmx.com", 465, false)] {
                s.spawn(move || {
                    let r = Wire::open(h, p, late).and_then(|mut w| {
                        let l = w.line()?;
                        w.send(if p == 993 { b"a CAPABILITY\r\n" } else { b"EHLO [127.0.0.1]\r\n" })?;
                        let mut two = w.line()?;
                        if late {
                            while two.get(3) == Some(&b'-') {
                                two = w.line()?;
                            }
                            w.send(b"STARTTLS\r\n")?;
                            w.line()?;
                            w.safe()?;
                            w.send(b"EHLO [127.0.0.1]\r\n")?;
                            two = w.line()?;
                        }
                        Ok([l, two].map(|l| String::from_utf8_lossy(&l[..l.len().min(24)]).into_owned()))
                    });
                    println!("{h}:{p} {r:?}");
                    assert!(r.is_ok(), "{h}");
                });
            }
            s.spawn(|| assert!(Wire::open("sha256.badssl.com", 443, false).is_ok()));
            // Certificados que não valem têm de ser recusados.
            for h in ["expired.badssl.com", "wrong.host.badssl.com", "self-signed.badssl.com", "untrusted-root.badssl.com"] {
                s.spawn(move || assert!(matches!(Wire::open(h, 443, false), Err(Oops::Net)), "{h}"));
            }
        });
    }
}
