//! O que se guarda: contas, cartões e anotações, e como viram bytes dentro do cofre.
use crate::safe::Secret;

pub const NAME: usize = 0;
pub const USER: usize = 1;
pub const PASS: usize = 2;
pub const SITE: usize = 3;
pub const CODE: usize = 4;
pub const NOTE: usize = 5;
pub const PARTS: usize = 6;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Kind {
    #[default]
    Login,
    Card,
    Note,
}
/// Num cartão os mesmos lugares são: o nome escrito, o número, a validade e o código de trás.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Item {
    pub id: u64,
    pub kind: Kind,
    pub parts: [String; PARTS],
    pub star: bool,
    /// Na lixeira.
    pub gone: bool,
    /// Quando mudou, e quando a senha mudou, em segundos desde 1970.
    pub at: u64,
    pub fresh: u64,
    /// O que uma versão mais nova guardou e esta não entende: volta como veio.
    pub more: Vec<(u8, Vec<u8>)>,
}
impl Item {
    /// Se este texto, já sem acentos, está em algum lugar que se mostra.
    pub fn has(&self, q: &str) -> bool {
        let all = smooth_base::files::plain(&format!("{} {} {}", self.parts[NAME], if self.kind == Kind::Card { "" } else { &self.parts[USER] }, if self.kind == Kind::Login { &self.parts[SITE] } else { "" }));
        q.split_whitespace().all(|w| all.contains(w))
    }
    /// Guarda a senha de antes, para quem trocou aqui e não conseguiu trocar no site. Ficam as cinco últimas.
    pub fn remember(&mut self, old: &str) {
        if old.is_empty() {
            return;
        }
        self.more.push((OLD, old.as_bytes().to_vec()));
        if self.more.iter().filter(|m| m.0 == OLD).count() > 5 {
            let i = self.more.iter().position(|m| m.0 == OLD).unwrap();
            crate::safe::wipe(&mut self.more.remove(i).1);
        }
    }
    pub fn last(&self) -> Option<String> {
        self.more.iter().rev().find(|m| m.0 == OLD).and_then(|m| String::from_utf8(m.1.clone()).ok())
    }
    pub fn wipe(&mut self) {
        for m in &mut self.more {
            crate::safe::wipe(&mut m.1);
        }
        for p in &mut self.parts {
            // Zeros continuam sendo texto válido.
            crate::safe::wipe(unsafe { p.as_bytes_mut() });
            p.clear();
        }
    }
}

// Cada pedaço é: o que é (u8), tamanho (u32) e os bytes. Um item termina em 0.
const END: u8 = 0;
const ID: u8 = 10;
const KIND: u8 = 11;
const STAR: u8 = 12;
const GONE: u8 = 13;
const AT: u8 = 14;
const FRESH: u8 = 15;
/// Uma senha anterior; mora em `more`, uma por pedaço, da mais velha para a mais nova.
const OLD: u8 = 16;
fn piece(o: &mut Vec<u8>, tag: u8, v: &[u8]) {
    o.push(tag);
    o.extend((v.len() as u32).to_le_bytes());
    o.extend(v);
}
pub fn pack(all: &[Item]) -> Secret {
    // Sem crescer no meio do caminho, para não largar pedaços na memória.
    let size = 4 + all.iter().map(|i| 120 + i.parts.iter().map(|p| p.len() + 5).sum::<usize>() + i.more.iter().map(|m| m.1.len() + 5).sum::<usize>()).sum::<usize>();
    let mut o = Vec::with_capacity(size);
    o.extend((all.len() as u32).to_le_bytes());
    for i in all {
        piece(&mut o, ID, &i.id.to_le_bytes());
        piece(&mut o, KIND, &[i.kind as u8]);
        piece(&mut o, STAR, &[i.star as u8]);
        piece(&mut o, GONE, &[i.gone as u8]);
        piece(&mut o, AT, &i.at.to_le_bytes());
        piece(&mut o, FRESH, &i.fresh.to_le_bytes());
        for (n, p) in i.parts.iter().enumerate().filter(|p| !p.1.is_empty()) {
            piece(&mut o, n as u8 + 1, p.as_bytes());
        }
        for (t, v) in &i.more {
            piece(&mut o, *t, v);
        }
        o.push(END);
    }
    debug_assert!(o.len() <= size);
    Secret(o)
}
pub fn unpack(v: &[u8]) -> Option<Vec<Item>> {
    let mut at = 0usize;
    let mut take = |n: usize| {
        let s = v.get(at..at.checked_add(n)?)?;
        at += n;
        Some(s)
    };
    let n = u32::from_le_bytes(take(4)?.try_into().ok()?) as usize;
    let mut all = Vec::with_capacity(n.min(100_000));
    for _ in 0..n {
        let mut i = Item::default();
        loop {
            let tag = take(1)?[0];
            if tag == END {
                break;
            }
            let size = u32::from_le_bytes(take(4)?.try_into().ok()?) as usize;
            let b = take(size)?;
            let num = || b.try_into().ok().map(u64::from_le_bytes);
            match tag {
                1..=6 => i.parts[tag as usize - 1] = std::str::from_utf8(b).ok()?.to_string(),
                ID => i.id = num()?,
                KIND => {
                    i.kind = match b {
                        [0] => Kind::Login,
                        [1] => Kind::Card,
                        _ => Kind::Note,
                    }
                }
                STAR => i.star = b == [1],
                GONE => i.gone = b == [1],
                AT => i.at = num()?,
                FRESH => i.fresh = num()?,
                _ => i.more.push((tag, b.to_vec())),
            }
        }
        all.push(i);
    }
    Some(all)
}

/// Lê um CSV: aspas, vírgulas e linhas dentro das aspas. O separador também pode ser ponto e vírgula.
pub fn table(s: &str) -> Vec<Vec<String>> {
    let s = s.trim_start_matches('\u{feff}');
    let first = s.lines().next().unwrap_or("");
    let by = if first.matches(';').count() > first.matches(',').count() { ';' } else { ',' };
    let (mut all, mut row, mut cell, mut open) = (vec![], vec![], String::new(), false);
    let mut c = s.chars().peekable();
    while let Some(x) = c.next() {
        match x {
            '"' if open && c.peek() == Some(&'"') => {
                c.next();
                cell.push('"');
            }
            '"' if open => open = false,
            '"' if cell.is_empty() => open = true,
            x if x == by && !open => row.push(std::mem::take(&mut cell)),
            '\r' if !open => {}
            '\n' if !open => {
                row.push(std::mem::take(&mut cell));
                all.push(std::mem::take(&mut row));
            }
            x => cell.push(x),
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        all.push(row);
    }
    all.retain(|r| r.iter().any(|c| !c.trim().is_empty()));
    all
}
/// O CSV que Chrome, Edge, Firefox, Bitwarden, 1Password e outros exportam. `None` se não há coluna de senha.
pub fn import(s: &str, now: u64) -> Option<Vec<Item>> {
    let t = table(s);
    let head: Vec<String> = t.first()?.iter().map(|c| smooth_base::files::plain(c.trim())).collect();
    let col = |names: &[&str]| names.iter().find_map(|n| head.iter().position(|h| h == n));
    let pass = col(&["login_password", "password", "senha"])?;
    let user = col(&["login_username", "username", "usuario", "user", "login", "email"]);
    let site = col(&["login_uri", "url", "website", "site", "web site"]);
    let code = col(&["login_totp", "totp", "otpauth", "otp", "codigo"]);
    let note = col(&["notes", "note", "extra", "anotacao", "notas"]);
    let name = col(&["name", "title", "nome", "titulo", "account"]);
    let kind = col(&["type"]);
    let mut all = vec![];
    for r in &t[1..] {
        let get = |c: Option<usize>| c.and_then(|c| r.get(c)).cloned().unwrap_or_default();
        let mut i = Item { at: now, fresh: now, ..Default::default() };
        i.parts = [get(name), get(user), get(Some(pass)), get(site), get(code), get(note)];
        if i.parts.iter().all(|p| p.is_empty()) {
            continue;
        }
        if get(kind) == "note" {
            i.kind = Kind::Note;
        }
        if i.parts[NAME].trim().is_empty() {
            i.parts[NAME] = host(&i.parts[SITE]).unwrap_or_else(|| i.parts[USER].clone());
        }
        all.push(i);
    }
    Some(all)
}
fn cell(s: &str) -> String {
    if s.contains(['"', ',', ';', '\n', '\r']) || s.trim() != s { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.into() }
}
/// No formato que os navegadores leem de volta. Cartões e anotações vão no campo das notas.
pub fn export(all: &[Item]) -> Secret {
    let mut o = String::from("name,url,username,password,totp,note\r\n");
    for i in all.iter().filter(|i| !i.gone) {
        let p = &i.parts;
        let row = match i.kind {
            Kind::Login => [p[NAME].clone(), p[SITE].clone(), p[USER].clone(), p[PASS].clone(), p[CODE].clone(), p[NOTE].clone()],
            _ => {
                let rest: Vec<&str> = [USER, PASS, SITE, CODE, NOTE].iter().map(|n| p[*n].as_str()).filter(|s| !s.is_empty()).collect();
                [p[NAME].clone(), String::new(), String::new(), String::new(), String::new(), rest.join("\n")]
            }
        };
        o.push_str(&row.map(|c| cell(&c)).join(","));
        o.push_str("\r\n");
    }
    Secret(o.into_bytes())
}

/// "https://www.exemplo.com/entrar" → "exemplo.com".
pub fn host(s: &str) -> Option<String> {
    let s = s.trim();
    let s = s.split_once("://").map_or(s, |x| x.1);
    let h = s.split(['/', '?', '#']).next()?.rsplit('@').next()?.split(':').next()?;
    let h = h.strip_prefix("www.").unwrap_or(h).to_lowercase();
    (!h.is_empty()).then_some(h)
}
/// O endereço que dá para abrir: só da internet, e com https quando não diz.
pub fn link(s: &str) -> Option<String> {
    let s = s.trim();
    if s.is_empty() || s.contains(|c: char| c.is_whitespace() || c.is_control() || c == '"') {
        return None;
    }
    match s.split_once("://") {
        Some((a, b)) if ["http", "https"].contains(&&*a.to_lowercase()) && !b.is_empty() => Some(s.into()),
        Some(_) => None,
        None if s.contains('.') && !s.starts_with(['.', '/', '\\']) && !s.contains('\\') => Some(format!("https://{s}")),
        None => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn login(name: &str, user: &str, pass: &str, site: &str) -> Item {
        Item { id: 7, at: 5, fresh: 4, parts: [name, user, pass, site, "", "duas\nlinhas"].map(String::from), ..Default::default() }
    }
    #[test]
    fn vai_e_volta() {
        let mut v = vec![login("Loja", "eu@exemplo.com", "ção\"1,2", "https://loja.example"), Item { kind: Kind::Card, star: true, gone: true, ..Default::default() }];
        v[1].more.push((77, vec![1, 2, 3]));
        let b = pack(&v);
        assert_eq!(unpack(&b.0).unwrap(), v);
        assert_eq!(unpack(&pack(&[]).0).unwrap(), vec![]);
        // As senhas de antes vão junto, e só as cinco últimas.
        let mut i = v[0].clone();
        (0..7).for_each(|n| i.remember(&format!("velha{n}")));
        i.remember("");
        let i = unpack(&pack(&[i]).0).unwrap().remove(0);
        assert_eq!((i.last().as_deref(), i.more.len()), (Some("velha6"), 5));
        // Cortado em qualquer ponto, ou com um tamanho absurdo, não vira item nem derruba nada.
        for n in 0..b.0.len() {
            assert!(unpack(&b.0[..n]).is_none());
        }
        assert!(unpack(&[1, 0, 0, 0, 1, 255, 255, 255, 255]).is_none());
        assert!(unpack(&[255; 4]).is_none());
    }
    #[test]
    fn csv_dos_navegadores() {
        let chrome = "name,url,username,password,note\r\nloja.example,https://www.loja.example/entrar,ana,\"a,\"\"b\"\"\nc\",\r\n,https://www.banco.example/,bia,123,oi\r\n";
        let v = import(chrome, 9).unwrap();
        assert_eq!(v.len(), 2);
        assert_eq!((v[0].parts[PASS].as_str(), v[0].parts[USER].as_str()), ("a,\"b\"\nc", "ana"));
        assert_eq!(v[1].parts[NAME], "banco.example");
        let warden = "folder,favorite,type,name,notes,fields,reprompt,login_uri,login_username,login_password,login_totp\n,,login,Loja,,,0,loja.example,ana,s3,JBSWY3DPEHPK3PXP\n,,note,Chave,texto,,0,,,,\n";
        let v = import(warden, 9).unwrap();
        assert_eq!((v[0].parts[PASS].as_str(), v[0].parts[CODE].as_str(), v[1].kind), ("s3", "JBSWY3DPEHPK3PXP", Kind::Note));
        assert_eq!(import("\u{feff}\"url\";\"username\";\"password\"\nhttp://a.example;b;c\n", 1).unwrap()[0].parts[NAME], "a.example");
        assert!(import("a,b\n1,2\n", 1).is_none() && import("", 1).is_none());
        // O que sai daqui entra de volta igual.
        let one = login("Loja, a", "x", "\" ;,\n", "https://a.example");
        let back = import(std::str::from_utf8(&export(&[one.clone()]).0).unwrap(), 4).unwrap();
        assert_eq!(back[0].parts, one.parts);
    }
    #[test]
    fn enderecos() {
        assert_eq!(host("https://www.Exemplo.com:8080/a?b").as_deref(), Some("exemplo.com"));
        assert_eq!(link("exemplo.com/a").as_deref(), Some("https://exemplo.com/a"));
        assert_eq!(link("http://192.168.0.1").as_deref(), Some("http://192.168.0.1"));
        for bad in ["", "file:///c:/windows/system32/calc.exe", "javascript://a.b", "C:\\a.exe", "\\\\servidor\\a.b", "ms-settings:x", "a b.com", "exemplo"] {
            assert_eq!(link(bad), None, "{bad}");
        }
    }
}
