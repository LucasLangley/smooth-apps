//! O que se fala com o servidor para enviar: SMTP (RFC 5321), sempre cifrado antes da senha.
use crate::mime::base64;
use crate::wire::{Oops, Said, Wire};

fn hear(w: &mut Wire) -> Said<(u16, Vec<String>)> {
    let mut all = vec![];
    loop {
        let l = String::from_utf8_lossy(&w.line()?).into_owned();
        let code = l.get(..3).and_then(|c| c.parse().ok()).ok_or(Oops::Odd)?;
        all.push(l.get(4..).unwrap_or("").to_string());
        if l.as_bytes().get(3) != Some(&b'-') {
            return Ok((code, all));
        }
        if all.len() > 200 {
            return Err(Oops::Odd);
        }
    }
}
fn say(w: &mut Wire, s: &str, want: u16) -> Said<Vec<String>> {
    w.send(format!("{s}\r\n").as_bytes())?;
    let (code, all) = hear(w)?;
    if code / 100 == want { Ok(all) } else { Err(Oops::No(all.join(" "))) }
}
/// Um endereço que não consegue pôr outro comando na conversa.
pub fn plain(a: &str) -> bool {
    a.contains('@') && !a.chars().any(|c| c.is_whitespace() || c.is_control() || matches!(c, '<' | '>' | '"' | ',')) && a.len() < 320
}
/// O corpo vai linha por linha; uma que comece com ponto ganha outro, para não parecer o fim.
pub fn stuff(b: &[u8]) -> Vec<u8> {
    let mut o = Vec::with_capacity(b.len() + 64);
    for l in b.split(|c| *c == b'\n') {
        let l = l.strip_suffix(b"\r").unwrap_or(l);
        if l.first() == Some(&b'.') {
            o.push(b'.');
        }
        o.extend(l);
        o.extend(b"\r\n");
    }
    o.extend(b".\r\n");
    o
}
pub fn send(host: &str, port: u16, user: &str, word: &str, from: &str, to: &[String], letter: &[u8]) -> Said<()> {
    if !plain(from) || to.is_empty() || to.iter().any(|t| !plain(t)) {
        return Err(Oops::Odd);
    }
    let late = port != 465;
    let mut w = Wire::open(host, port, late)?;
    if hear(&mut w)?.0 != 220 {
        return Err(Oops::Net);
    }
    // Um endereço neutro: o nome deste computador não vai junto.
    let hi = "EHLO [127.0.0.1]";
    let mut can = say(&mut w, hi, 2)?;
    if late {
        say(&mut w, "STARTTLS", 2)?;
        w.safe()?;
        can = say(&mut w, hi, 2)?;
    }
    let auth = can.iter().find(|l| l.to_uppercase().starts_with("AUTH")).map(|l| l.to_uppercase()).unwrap_or_default();
    let r = if auth.contains("PLAIN") || !auth.contains("LOGIN") {
        say(&mut w, &format!("AUTH PLAIN {}", base64(format!("\0{user}\0{word}").as_bytes())), 2)
    } else {
        say(&mut w, "AUTH LOGIN", 3).and_then(|_| say(&mut w, &base64(user.as_bytes()), 3)).and_then(|_| say(&mut w, &base64(word.as_bytes()), 2))
    };
    r.map_err(|e| if let Oops::No(s) = e { Oops::Login(s) } else { e })?;
    say(&mut w, &format!("MAIL FROM:<{from}>"), 2)?;
    for t in to {
        say(&mut w, &format!("RCPT TO:<{t}>"), 2)?;
    }
    say(&mut w, "DATA", 3)?;
    w.send(&stuff(letter))?;
    let (code, all) = hear(&mut w)?;
    if code / 100 != 2 {
        return Err(Oops::No(all.join(" ")));
    }
    let _ = w.send(b"QUIT\r\n");
    Ok(())
}
