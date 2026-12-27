//! As agendas em CSV: lê o do Google (o de antes e o de agora), o do Outlook, em inglês ou em
//! português, e uma planilha simples; escreve o do Google, que os outros também leem.
use crate::card::{Card, Entry, CITY, COUNTRY, STATE, STREET, ZIP};
use crate::time::Born;
use smooth_base::files::plain;
use std::rc::Rc;

/// Aspas, separadores e linhas dentro das aspas.
fn table(s: &str) -> Vec<Vec<String>> {
    let first = s.lines().next().unwrap_or("");
    let by = [',', ';', '\t'].into_iter().max_by_key(|c| (first.matches(*c).count(), *c == ',')).unwrap_or(',');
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
            '\r' if !open || c.peek() == Some(&'\n') => {}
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

#[derive(Clone, Debug, PartialEq)]
enum Col {
    Full,
    Name(usize),
    Org,
    Unit,
    Role,
    Born,
    Note,
    Groups,
    Phone(String),
    Mail,
    Site,
    /// De um endereço do Outlook: o rótulo e a parte.
    Place(&'static str, usize),
    /// Do Google: o quê, qual deles e que parte. O rótulo é a parte `LABEL`; o texto inteiro, `WHOLE`.
    Many(Kind, usize, usize),
    /// Não diz nada que valha guardar.
    Skip,
    Other,
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Phone,
    Mail,
    Site,
    Place,
}
const LABEL: usize = 100;
const WHOLE: usize = 101;

fn google(h: &str) -> Option<Col> {
    let (a, sub) = h.split_once(" - ")?;
    let (kind, n) = a.rsplit_once(' ')?;
    let n: usize = n.parse().ok().filter(|n| (1..1000).contains(n))?;
    if kind == "organization" {
        return Some(match sub {
            "name" => Col::Org,
            "title" => Col::Role,
            "department" => Col::Unit,
            "type" | "label" => Col::Skip,
            _ => Col::Other,
        });
    }
    let kind = match kind {
        "phone" => Kind::Phone,
        "e-mail" | "email" => Kind::Mail,
        "website" => Kind::Site,
        "address" => Kind::Place,
        _ => return None,
    };
    let part = match sub {
        "type" | "label" => LABEL,
        "value" => 0,
        "formatted" => WHOLE,
        "po box" => 0,
        "extended address" => 1,
        "street" => STREET,
        "city" => CITY,
        "region" => STATE,
        "postal code" => ZIP,
        "country" => COUNTRY,
        _ => return None,
    };
    Some(Col::Many(kind, n, part))
}
fn place(h: &str) -> Option<Col> {
    let has = |v: &[&str]| v.iter().any(|s| h.contains(s));
    let label = if has(&["business", "comercial"]) {
        "WORK"
    } else if has(&["home", "residencial"]) {
        "HOME"
    } else if has(&["other", "outro"]) {
        "OTHER"
    } else {
        ""
    };
    let starts = |v: &[&str]| v.iter().any(|s| h.trim_start_matches("business ").trim_start_matches("home ").trim_start_matches("other ").starts_with(s));
    let part = if starts(&["street", "rua", "logradouro"]) || h == "endereco" || h == "address" {
        STREET
    } else if starts(&["city", "cidade"]) {
        CITY
    } else if starts(&["state", "estado"]) {
        STATE
    } else if starts(&["postal code", "zip", "cep", "codigo postal"]) {
        ZIP
    } else if starts(&["country", "pais"]) {
        COUNTRY
    } else if starts(&["po box", "address po box", "caixa postal"]) {
        0
    } else {
        return None;
    };
    Some(Col::Place(label, part))
}
/// O que cada coluna é. `all` são todas: "nome" é o primeiro nome quando há uma de sobrenome.
fn col(h: &str, own: &str, all: &[String]) -> Col {
    if let Some(c) = google(h) {
        return c;
    }
    let digits = h.trim_end_matches(|c: char| c.is_ascii_digit()).trim();
    match digits {
        "name" => Col::Full,
        "nome" => if all.iter().any(|x| x == "sobrenome") { Col::Name(1) } else { Col::Full },
        "full name" | "nome completo" | "file as" | "display name" => Col::Full,
        "first name" | "given name" | "primeiro nome" => Col::Name(1),
        "middle name" | "additional name" | "nome do meio" | "segundo nome" => Col::Name(2),
        "last name" | "family name" | "sobrenome" | "ultimo nome" => Col::Name(0),
        "title" | "titulo" | "name prefix" => Col::Name(3),
        "suffix" | "sufixo" | "name suffix" => Col::Name(4),
        "company" | "empresa" | "organization name" | "organizacao" => Col::Org,
        "department" | "departamento" | "organization department" => Col::Unit,
        "job title" | "cargo" | "organization title" => Col::Role,
        "birthday" | "aniversario" | "data de nascimento" | "nascimento" => Col::Born,
        "notes" | "anotacoes" | "observacoes" | "notas" => Col::Note,
        "categories" | "categorias" | "labels" | "group membership" | "grupos" => Col::Groups,
        "web page" | "personal web page" | "pagina da web" | "pagina pessoal na web" | "website" | "site" => Col::Site,
        "mobile phone" | "mobile" | "celular" | "telefone celular" => Col::Phone("CELL".into()),
        "business phone" | "work phone" | "telefone comercial" => Col::Phone("WORK".into()),
        "home phone" | "telefone residencial" => Col::Phone("HOME".into()),
        "business fax" | "home fax" | "other fax" | "fax" | "fax comercial" | "fax residencial" | "outro fax" => Col::Phone("FAX".into()),
        "other phone" | "outro telefone" => Col::Phone("OTHER".into()),
        "primary phone" | "telefone principal" | "phone" | "telefone" | "phone number" => Col::Phone(String::new()),
        "priority" | "private" | "sensitivity" | "gender" | "initials" | "prioridade" | "particular" | "confidencialidade" | "sexo" | "iniciais" => Col::Skip,
        _ if h.contains("mail") => if ["type", "tipo", "display", "exibicao"].iter().any(|s| h.contains(s)) { Col::Skip } else { Col::Mail },
        _ if h.ends_with(" phone") || h.starts_with("telefone ") => Col::Phone(own.trim().into()),
        _ => place(h).unwrap_or(Col::Other),
    }
}
fn label(s: &str) -> String {
    let s = s.trim().trim_start_matches("* ").trim();
    match plain(s).as_str() {
        "mobile" | "celular" => "CELL",
        "home" | "casa" => "HOME",
        "work" | "trabalho" => "WORK",
        "home fax" | "work fax" | "fax" => "FAX",
        "other" | "outro" => "OTHER",
        _ => s,
    }
    .into()
}
fn split(s: &str) -> impl Iterator<Item = &str> {
    s.split(" ::: ").map(str::trim).filter(|s| !s.is_empty())
}
/// `None` se nenhuma coluna parece ser de uma agenda.
pub fn read(s: &str) -> Option<Vec<Card>> {
    let t = table(s.trim_start_matches('\u{feff}'));
    let own = t.first()?;
    let heads: Vec<String> = own.iter().map(|c| plain(c.trim())).collect();
    let cols: Vec<Col> = heads.iter().zip(own).map(|(h, o)| col(h, o, &heads)).collect();
    if !cols.iter().any(|c| matches!(c, Col::Full | Col::Name(0 | 1) | Col::Mail | Col::Phone(_) | Col::Many(..))) {
        return None;
    }
    // O Outlook escreve a data do jeito do país: as que não deixam dúvida dizem qual é.
    let dates: Vec<&str> = cols.iter().enumerate().filter(|c| *c.1 == Col::Born).flat_map(|(i, _)| t[1..].iter().filter_map(move |r| r.get(i))).map(|s| s.trim()).collect();
    let over = |i: usize| dates.iter().any(|d| d.split('/').nth(i).and_then(|n| n.parse::<u32>().ok()).is_some_and(|n| (13..32).contains(&n)));
    let english = heads.iter().any(|h| h == "first name" || h == "birthday");
    let flip = if over(0) == over(1) { english } else { over(1) };
    let mut all = vec![];
    for r in &t[1..] {
        let mut c = Card::default();
        let mut many: Vec<(Kind, usize, String, Vec<String>)> = vec![];
        for (i, k) in cols.iter().enumerate() {
            let v = r.get(i).map_or("", |s| s.trim());
            if v.is_empty() {
                continue;
            }
            match k {
                Col::Full => c.full = v.into(),
                Col::Name(i) => c.name[*i] = v.into(),
                Col::Org if c.org.is_empty() => c.org = v.into(),
                Col::Role if c.role.is_empty() => c.role = v.into(),
                Col::Unit if c.unit.is_empty() => c.unit = vec![v.into()],
                Col::Born => match Born::typed(v.trim_start_matches("--"), flip && v.contains('/')).filter(|_| !v.starts_with("--")).or_else(|| Born::typed(v.trim_start_matches("--"), true)) {
                    Some(b) => c.born = Some(b),
                    // "0/0/00" é como o Outlook diz que não há.
                    None if v.starts_with("0/0") => {}
                    None => c.rest.push(kept(&own[i], v)),
                },
                Col::Note => c.note = v.replace("\r\n", "\n"),
                Col::Groups => {
                    let v = v.replace(" ::: ", ";");
                    for g in v.split([';', ',']).map(|g| g.trim()) {
                        match g.trim_start_matches("* ").to_lowercase().as_str() {
                            "" | "mycontacts" => {}
                            "starred" => c.star = true,
                            _ => c.groups.push(g.trim_start_matches("* ").into()),
                        }
                    }
                }
                Col::Phone(l) => c.phones.push(Entry::new(l, v)),
                Col::Mail => c.mails.push(Entry::new("", v)),
                Col::Site => c.sites.push(Entry::new("", v)),
                Col::Place(l, p) => {
                    let i = c.places.iter().position(|e| e.label() == *l).unwrap_or_else(|| {
                        c.places.push(Entry::place(l));
                        c.places.len() - 1
                    });
                    let p = &mut c.places[i].parts[*p];
                    *p = if p.is_empty() { v.into() } else { format!("{p}\n{v}") };
                }
                Col::Many(k, n, p) => {
                    let i = many.iter().position(|m| (m.0, m.1) == (*k, *n)).unwrap_or_else(|| {
                        many.push((*k, *n, String::new(), vec![String::new(); 8]));
                        many.len() - 1
                    });
                    match *p {
                        LABEL => many[i].2 = label(v),
                        WHOLE => many[i].3[7] = v.into(),
                        p => many[i].3[p] = v.into(),
                    }
                }
                Col::Skip => {}
                _ => c.rest.push(kept(&own[i], v)),
            }
        }
        many.sort_by_key(|m| m.1);
        for (k, _, l, mut p) in many {
            let whole = p.pop().unwrap_or_default();
            match k {
                Kind::Place => {
                    if p.iter().all(|s| s.is_empty()) {
                        p[STREET] = whole;
                    }
                    if p.iter().any(|s| !s.is_empty()) {
                        c.places.push(Entry { parts: p, ..Entry::new(&l, "") });
                    }
                }
                _ => {
                    let to = match k {
                        Kind::Phone => &mut c.phones,
                        Kind::Mail => &mut c.mails,
                        _ => &mut c.sites,
                    };
                    to.extend(split(&p[0]).map(|v| Entry::new(&l, v)));
                }
            }
        }
        if c.name.iter().all(|s| s.is_empty()) && !c.full.is_empty() && c.full != c.org {
            let (a, b) = c.full.split_once(' ').unwrap_or((&c.full, ""));
            (c.name[0], c.name[1]) = (b.trim().into(), a.into());
        }
        if c.full.is_empty() {
            c.full = c.compose();
        }
        if !c.blank() {
            all.push(c);
        }
    }
    Some(all)
}
/// Uma coluna que não é nossa, numa linha que o arquivo de contatos aceita.
fn kept(name: &str, v: &str) -> String {
    let name: String = name.chars().filter(|c| *c != '"' && !c.is_control()).collect();
    let v = v.replace('\\', "\\\\").replace(';', "\\;").replace(',', "\\,").replace('\r', "").replace('\n', "\\n");
    format!("X-SMOOTH-COLUMN;NAME=\"{}\":{v}", name.trim())
}

pub fn write(all: &[Rc<Card>]) -> String {
    let all: Vec<&Rc<Card>> = all.iter().filter(|c| c.gone.is_none()).collect();
    let most = |f: fn(&Card) -> usize| all.iter().map(|c| f(c)).max().unwrap_or(0);
    let (mails, phones, places, sites) = (most(|c| c.mails.len()), most(|c| c.phones.len()), most(|c| c.places.len()), most(|c| c.sites.len()));
    let mut head: Vec<String> = ["Name Prefix", "First Name", "Middle Name", "Last Name", "Name Suffix", "File As", "Organization Name", "Organization Title", "Organization Department", "Birthday", "Notes", "Labels"].map(String::from).to_vec();
    for (name, n) in [("E-mail", mails), ("Phone", phones), ("Website", sites)] {
        head.extend((1..=n).flat_map(|i| [format!("{name} {i} - Label"), format!("{name} {i} - Value")]));
    }
    const PARTS: [(&str, usize); 7] = [("Street", STREET), ("City", CITY), ("Region", STATE), ("Postal Code", ZIP), ("Country", COUNTRY), ("PO Box", 0), ("Extended Address", 1)];
    head.extend((1..=places).flat_map(|i| std::iter::once(format!("Address {i} - Label")).chain(PARTS.map(|p| format!("Address {i} - {}", p.0)))));
    let cell = |s: &str| if s.contains(['"', ',', ';', '\n', '\r']) || s.trim() != s { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.to_string() };
    let label = |e: &Entry| match e.label() {
        "CELL" => "Mobile".to_string(),
        "HOME" => "Home".into(),
        "WORK" => "Work".into(),
        "FAX" => "Work Fax".into(),
        "OTHER" => "Other".into(),
        l => l.into(),
    };
    let mut o = head.join(",") + "\r\n";
    for c in all {
        let n = &c.name;
        let mut r: Vec<String> = [3, 1, 2, 0, 4].map(|i| n[i].clone()).to_vec();
        r.push(if c.full != c.compose() { c.full.clone() } else { String::new() });
        r.extend([c.org.clone(), c.role.clone(), c.unit.iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(", ")]);
        r.push(c.born.map_or(String::new(), |b| match b.year {
            Some(y) => format!("{y:04}-{:02}-{:02}", b.month, b.day),
            None => format!("--{:02}-{:02}", b.month, b.day),
        }));
        r.push(c.note.clone());
        r.push(c.groups.iter().map(|s| s.as_str()).chain(c.star.then_some("* starred")).collect::<Vec<_>>().join(" ::: "));
        for (v, n) in [(&c.mails, mails), (&c.phones, phones), (&c.sites, sites)] {
            r.extend((0..n).flat_map(|i| v.get(i).map_or_else(Default::default, |e| [label(e), e.text().to_string()])));
        }
        r.extend((0..places).flat_map(|i| {
            let e = c.places.get(i);
            std::iter::once(e.map_or(String::new(), label)).chain(PARTS.map(|p| e.and_then(|e| e.parts.get(p.1)).cloned().unwrap_or_default()))
        }));
        o += &r.iter().map(|s| cell(s)).collect::<Vec<_>>().join(",");
        o += "\r\n";
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    fn texts(v: &[Entry]) -> Vec<(&str, &str)> {
        v.iter().map(|e| (e.label(), e.text())).collect()
    }
    #[test]
    fn google_de_antes_e_de_agora() {
        let old = "Name,Given Name,Additional Name,Family Name,Birthday,Notes,Group Membership,E-mail 1 - Type,E-mail 1 - Value,Phone 1 - Type,Phone 1 - Value,Phone 2 - Type,Phone 2 - Value,Address 1 - Type,Address 1 - Formatted,Address 1 - Street,Address 1 - City,Organization 1 - Name,Organization 1 - Title,Relation 1 - Value\nAna Souza,Ana,,Souza,1985-04-12,\"um\ndois\",* myContacts ::: Família ::: * starred,* Home,ana@example.com ::: a.souza@example.com,Mobile,+55 11 95555-0101,Praia,5555-0102,Home,\"Rua A, 1\nCampinas\",\"Rua A, 1\",Campinas,Padaria Sol,Gerente,Bia\n";
        let v = read(old).unwrap();
        let c = &v[0];
        assert_eq!((v.len(), c.full.as_str(), c.name[0].as_str(), c.note.as_str(), c.star), (1, "Ana Souza", "Souza", "um\ndois", true));
        assert_eq!(texts(&c.mails), [("HOME", "ana@example.com"), ("HOME", "a.souza@example.com")]);
        assert_eq!(texts(&c.phones), [("CELL", "+55 11 95555-0101"), ("Praia", "5555-0102")]);
        assert_eq!((c.groups.clone(), c.born, c.places.len(), c.places[0].parts[CITY].as_str()), (vec!["Família".to_string()], Born::new(Some(1985), 4, 12), 1, "Campinas"));
        assert_eq!(c.rest, ["X-SMOOTH-COLUMN;NAME=\"Relation 1 - Value\":Bia"]);
        let new = "First Name,Middle Name,Last Name,File As,Organization Name,Birthday,Labels,Phone 1 - Label,Phone 1 - Value\n,,,,Oficina Lua,,* myContacts,Work,5555-0103\nBruno,,Lima,,, --04-12,,,\n";
        let v = read(new).unwrap();
        assert_eq!((v[0].full.as_str(), v[0].org.as_str(), v[0].name[1].as_str()), ("Oficina Lua", "Oficina Lua", ""));
        assert_eq!((v[1].full.as_str(), v[1].born), ("Bruno Lima", Born::new(None, 4, 12)));
    }
    #[test]
    fn outlook() {
        let en = "Title,First Name,Middle Name,Last Name,Suffix,Company,Department,Job Title,Business Street,Business City,Business Country/Region,Home Postal Code,Business Phone,Business Phone 2,Mobile Phone,Car Phone,Birthday,Categories,E-mail Address,E-mail Type,E-mail Display Name,E-mail 2 Address,Gender,Priority,Web Page\r\nDr.,Bruno,,Lima,,Clínica,,Médico,Rua B,Santos,Brasil,11000,5555-0104,5555-0105,95555-0106,5555-0107,4/12/1985,Trabalho;Futebol,bruno@example.com,SMTP,Bruno,b2@example.com,Unspecified,Normal,example.com\r\nCaio,,,,,,,,,,,,,,,,0/0/00,,,,,,,,\r\n";
        let v = read(en).unwrap();
        let c = &v[0];
        assert_eq!((c.full.as_str(), c.role.as_str(), c.born), ("Dr. Bruno Lima", "Médico", Born::new(Some(1985), 4, 12)));
        assert_eq!(texts(&c.phones), [("WORK", "5555-0104"), ("WORK", "5555-0105"), ("CELL", "95555-0106"), ("Car Phone", "5555-0107")]);
        assert_eq!((c.mails.len(), c.sites.len(), c.groups.len(), c.rest.len()), (2, 1, 2, 0));
        assert_eq!((c.places.len(), c.places[0].label(), c.places[1].parts[ZIP].as_str()), (2, "WORK", "11000"));
        assert_eq!((v[1].born, v[1].rest.len()), (None, 0));
        let pt = "Nome;Nome do meio;Sobrenome;Empresa;Cargo;Rua do endereço comercial;Cidade do endereço comercial;CEP do endereço comercial;Telefone comercial;Telefone residencial;Celular;Aniversário;Endereço de email;Anotações;Categorias\nBia;;Reis;Escola;Professora;Rua C;Recife;50000;5555-0108;5555-0109;95555-0110;3/2/1991;bia@example.com;oi;Família\n";
        let v = read(pt).unwrap();
        let c = &v[0];
        assert_eq!((c.full.as_str(), c.born, c.places[0].line().as_str()), ("Bia Reis", Born::new(Some(1991), 2, 3), "Rua C, Recife, 50000"));
        assert_eq!((c.phones.len(), c.mails.len(), c.note.as_str(), c.groups.len()), (3, 1, "oi", 1));
        // Um dia maior que 12 diz em que ordem estão todas.
        let v = read("First Name,Birthday\nA,3/2/1991\nB,25/2/1991\n").unwrap();
        assert_eq!(v[0].born, Born::new(Some(1991), 2, 3));
        assert!(read("").is_none() && read("cor,peso\nazul,3\n").is_none() && read("Nome,Telefone\n").unwrap().is_empty());
        assert_eq!(read("Nome\tTelefone\nAna Reis\t5555-0111\n").unwrap()[0].name[0], "Reis");
    }
    #[test]
    fn vai_e_volta() {
        let c = Card {
            full: "Dra. Ana \"Naná\" Souza".into(),
            name: ["Souza", "Ana \"Naná\"", "", "Dra.", ""].map(String::from),
            org: "Sol, Lua; e cia".into(),
            unit: vec!["Vendas".into()],
            role: "Gerente".into(),
            phones: vec![Entry::new("CELL", "+55 11 95555-0101"), Entry::new("Praia", "5555-0102"), Entry::new("FAX", "3")],
            mails: vec![Entry::new("WORK", "ana@example.com")],
            places: vec![Entry { parts: ["9", "ap 1", "Rua A\nfundos", "Campinas", "SP", "13000", "Brasil"].map(String::from).to_vec(), ..Entry::place("HOME") }],
            sites: vec![Entry::new("", "https://example.com")],
            born: Born::new(None, 2, 29),
            note: "um\n\"dois\"".into(),
            groups: vec!["Família".into(), "Clube".into()],
            star: true,
            ..Default::default()
        };
        let firm = Card { full: "Oficina Lua".into(), org: "Oficina Lua".into(), ..Default::default() };
        let v = [c.clone(), firm.clone()].map(Rc::new);
        assert_eq!(read(&write(&v)).unwrap(), [c.clone(), firm]);
        assert_eq!(read(&write(&[Rc::new(Card { gone: Some(1), ..c })])).unwrap(), []);
    }
}
