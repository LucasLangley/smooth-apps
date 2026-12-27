//! As contas e a última lista vista, cifradas com a chave desta pessoa no Windows (DPAPI): em outro
//! computador, ou noutro usuário, os arquivos não abrem.
use crate::imap::{Folder, Head, Role};
use crate::mime::Who;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{LocalFree, HLOCAL};
use windows::Win32::Security::Cryptography::*;

fn blob(b: &[u8]) -> CRYPT_INTEGER_BLOB {
    CRYPT_INTEGER_BLOB { cbData: b.len() as u32, pbData: b.as_ptr() as *mut u8 }
}
fn turn(b: &[u8], shut: bool) -> Option<Vec<u8>> {
    let mut o = CRYPT_INTEGER_BLOB::default();
    let salt = blob(b"Smooth Mail");
    unsafe {
        if shut { CryptProtectData(&blob(b), None, Some(&salt), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut o) } else { CryptUnprotectData(&blob(b), None, Some(&salt), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut o) }.ok()?;
        let s = std::slice::from_raw_parts_mut(o.pbData, o.cbData as usize);
        let v = s.to_vec();
        s.fill(0);
        LocalFree(Some(HLOCAL(o.pbData as _)));
        Some(v)
    }
}
pub fn save(p: &Path, b: &[u8]) -> bool {
    let go = || {
        std::fs::create_dir_all(p.parent()?).ok()?;
        // Primeiro ao lado: uma queda de luz no meio não leva as contas.
        let new = p.with_extension("novo");
        std::fs::write(&new, turn(b, true)?).ok()?;
        std::fs::rename(&new, p).ok()
    };
    go().is_some()
}
pub fn load(p: &Path) -> Option<Vec<u8>> {
    turn(&std::fs::read(p).ok()?, false)
}
/// Pedaços com o tamanho na frente.
#[derive(Default)]
pub struct Pack(pub Vec<u8>);
impl Pack {
    pub fn put(&mut self, b: impl AsRef<[u8]>) -> &mut Self {
        let b = b.as_ref();
        self.0.extend((b.len() as u32).to_le_bytes());
        self.0.extend(b);
        self
    }
    pub fn num(&mut self, n: u32) -> &mut Self {
        self.put(n.to_le_bytes())
    }
}
pub struct Open<'a>(pub &'a [u8]);
impl<'a> Open<'a> {
    pub fn take(&mut self) -> Option<&'a [u8]> {
        let n = u32::from_le_bytes(self.0.get(..4)?.try_into().ok()?) as usize;
        let b = self.0.get(4..4usize.checked_add(n)?)?;
        self.0 = &self.0[4 + n..];
        Some(b)
    }
    pub fn str(&mut self) -> Option<String> {
        String::from_utf8(self.take()?.to_vec()).ok()
    }
    pub fn num(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take()?.try_into().ok()?))
    }
}

#[derive(Clone, Default, PartialEq)]
pub struct Account {
    pub name: String,
    pub mail: String,
    pub word: String,
    pub imap: String,
    pub smtp: String,
    pub port: u16,
}
impl Account {
    pub fn who(&self) -> Who {
        Who { name: self.name.clone(), mail: self.mail.clone() }
    }
    /// "servidor" ou "servidor:porta".
    pub fn gate(&self) -> (String, u16) {
        let (h, p) = self.imap.split_once(':').unwrap_or((&self.imap, "993"));
        (h.into(), p.parse().unwrap_or(993))
    }
    /// O Gmail guarda sozinho uma cópia do que se envia.
    pub fn keeps(&self) -> bool {
        self.smtp.ends_with(".gmail.com")
    }
    /// O arquivo da última lista; o nome não diz de quem é.
    pub fn file(&self, dir: &Path) -> PathBuf {
        let h = smooth_base::net::sha256(self.mail.to_lowercase().as_bytes()).unwrap_or_default();
        dir.join(format!("lista-{}.bin", h.get(..12).unwrap_or("x")))
    }
}
pub fn write_accounts(all: &[Account]) -> Vec<u8> {
    let mut p = Pack::default();
    p.num(all.len() as u32);
    for a in all {
        p.put(&a.name).put(&a.mail).put(&a.word).put(&a.imap).put(&a.smtp).num(a.port as u32);
    }
    p.0
}
pub fn read_accounts(b: &[u8]) -> Option<Vec<Account>> {
    let mut o = Open(b);
    (0..o.num()?.min(100)).map(|_| Some(Account { name: o.str()?, mail: o.str()?, word: o.str()?, imap: o.str()?, smtp: o.str()?, port: o.num()? as u16 })).collect()
}
const ROLES: [Role; 8] = [Role::Inbox, Role::Flagged, Role::Sent, Role::Drafts, Role::All, Role::Junk, Role::Trash, Role::Plain];
pub fn write_list(folders: &[Folder], heads: &[Head]) -> Vec<u8> {
    let mut p = Pack::default();
    p.num(folders.len() as u32);
    for f in folders {
        p.put(&f.raw).put(&f.name).num(f.role as u32);
    }
    p.num(heads.len() as u32);
    for h in heads {
        p.num(h.uid).num(h.seen as u32 | (h.star as u32) << 1 | (h.answered as u32) << 2).num(h.size).put(&h.raw);
    }
    p.0
}
pub fn read_list(b: &[u8]) -> Option<(Vec<Folder>, Vec<Head>)> {
    let mut o = Open(b);
    let f = (0..o.num()?.min(10_000)).map(|_| Some(Folder { raw: o.str()?, name: o.str()?, role: *ROLES.get(o.num()? as usize)? })).collect::<Option<_>>()?;
    let h = (0..o.num()?.min(100_000))
        .map(|_| {
            let (uid, m) = (o.num()?, o.num()?);
            Some(Head { uid, seen: m & 1 > 0, star: m & 2 > 0, answered: m & 4 > 0, size: o.num()?, raw: o.take()?.to_vec() })
        })
        .collect::<Option<_>>()?;
    Some((f, h))
}

/// O que se sabe de um provedor pelo endereço.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Help {
    /// A senha comum serve.
    None,
    /// Pede uma senha só para programas, que se cria nesta página.
    App(&'static str),
    /// Só deixa entrar programas registrados com a empresa.
    Shut,
}
pub fn guess(mail: &str) -> (String, String, u16, Help) {
    let d = mail.rsplit('@').next().unwrap_or("").trim().to_lowercase();
    let s = |i: &str, o: &str, p: u16, h: Help| (i.to_string(), o.to_string(), p, h);
    let base = d.split('.').next().unwrap_or("");
    match base {
        "gmail" | "googlemail" => s("imap.gmail.com", "smtp.gmail.com", 465, Help::App("https://myaccount.google.com/apppasswords")),
        "icloud" | "me" | "mac" if d.ends_with(".com") => s("imap.mail.me.com", "smtp.mail.me.com", 587, Help::App("https://account.apple.com/account/manage")),
        "yahoo" | "ymail" | "rocketmail" => s("imap.mail.yahoo.com", "smtp.mail.yahoo.com", 465, Help::App("https://login.yahoo.com/account/security")),
        "aol" => s("imap.aol.com", "smtp.aol.com", 465, Help::App("https://login.aol.com/account/security")),
        "outlook" | "hotmail" | "live" | "msn" => s("outlook.office365.com", "smtp-mail.outlook.com", 587, Help::Shut),
        "uol" => s("imap.uol.com.br", "smtps.uol.com.br", 465, Help::None),
        "bol" => s("imap.bol.com.br", "smtps.bol.com.br", 465, Help::None),
        "zoho" | "zohomail" => s("imap.zoho.com", "smtp.zoho.com", 465, Help::None),
        "fastmail" => s("imap.fastmail.com", "smtp.fastmail.com", 465, Help::App("https://app.fastmail.com/settings/security")),
        "gmx" if d == "gmx.com" => s("imap.gmx.com", "mail.gmx.com", 465, Help::None),
        _ if d.contains('.') => (format!("imap.{d}"), format!("smtp.{d}"), 465, Help::None),
        _ => s("", "", 465, Help::None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn guarda_cifrado() {
        let d = std::env::temp_dir().join(format!("smooth-mail-{}", std::process::id()));
        let a = Account { name: "Ana Ção".into(), mail: "ana@x.com".into(), word: "segredo-de-teste".into(), imap: "imap.x.com:1993".into(), smtp: "smtp.x.com".into(), port: 465 };
        let p = d.join("contas.bin");
        assert!(save(&p, &write_accounts(&[a.clone(), Account::default()])));
        let raw = std::fs::read(&p).unwrap();
        assert!(!raw.windows(7).any(|w| w == b"segredo" || w == b"ana@x.c"));
        let all = read_accounts(&load(&p).unwrap()).unwrap();
        assert!(all.len() == 2 && all[0] == a && a.gate() == ("imap.x.com".into(), 1993));
        let mut bad = raw.clone();
        let n = bad.len();
        bad[n - 30] ^= 1;
        std::fs::write(&p, bad).unwrap();
        assert!(load(&p).is_none());
        std::fs::remove_dir_all(&d).unwrap();
        let (f, h) = (vec![Folder { raw: "A/&AMk-".into(), name: "É".into(), role: Role::Trash }], vec![Head { uid: 9, star: true, answered: true, size: 5, raw: vec![1, 2], seen: false }]);
        let b = write_list(&f, &h);
        assert_eq!(read_list(&b), Some((f, h)));
        assert!((0..b.len()).all(|i| read_list(&b[..i]).is_none()));
    }
    #[test]
    fn provedores() {
        assert_eq!(guess("a@Gmail.com").0, "imap.gmail.com");
        assert_eq!(guess("a@yahoo.com.br").3, Help::App("https://login.yahoo.com/account/security"));
        assert_eq!(guess("a@hotmail.com").3, Help::Shut);
        assert_eq!(guess("a@empresa.com.br").0, "imap.empresa.com.br");
        assert_eq!(guess("a").0, "");
    }
}
