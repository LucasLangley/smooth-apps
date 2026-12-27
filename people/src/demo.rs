//! Gente inventada, para olhar as telas: `--exemplo`, só na versão de teste.
use crate::card::{fresh_id, Card, Entry, CITY, COUNTRY, STATE, STREET, ZIP};
use crate::time::{civil, day, Born};
use smooth_base::pic::{Format, Image};
use std::rc::Rc;
use std::sync::Arc;

/// Um rosto de mentira: um fundo, uma cabeça e os ombros.
fn portrait(back: [u8; 3], skin: [u8; 3], hair: [u8; 3], shirt: [u8; 3]) -> Option<Arc<Vec<u8>>> {
    const N: i32 = 256;
    let mut px = Vec::with_capacity((N * N * 4) as usize);
    for y in 0..N {
        for x in 0..N {
            let inside = |cx: i32, cy: i32, rx: i32, ry: i32| ((x - cx) as f32 / rx as f32).powi(2) + ((y - cy) as f32 / ry as f32).powi(2) < 1.0;
            let c = if inside(128, 122, 45, 56) && y > 88 {
                skin
            } else if inside(128, 106, 60, 64) {
                hair
            } else if inside(128, 262, 92, 78) {
                shirt
            } else {
                back
            };
            px.extend([c[2], c[1], c[0], 255]);
        }
    }
    Image { w: N as u32, h: N as u32, px }.encode(Format::Jpeg).ok().map(Arc::new)
}
pub fn cards(today: i64) -> Vec<Rc<Card>> {
    let one = |given: &str, family: &str, org: &str, role: &str, phone: &str, mail: &str| {
        let mut c = Card { id: fresh_id(), name: [family, given, "", "", ""].map(String::from), org: org.into(), role: role.into(), ..Default::default() };
        if !phone.is_empty() {
            c.phones.push(Entry::new("CELL", phone));
        }
        if !mail.is_empty() {
            c.mails.push(Entry::new("HOME", &format!("{mail}@example.com")));
        }
        c.full = c.compose();
        c
    };
    // Aniversários perto de hoje, em qualquer dia em que se olhe.
    let born = |n: i64, year: Option<i32>| {
        let (_, m, d) = civil(today + n);
        Born::new(year, m, d.min(28))
    };
    let mut v = vec![
        one("Ana", "Souza", "Padaria Sol", "Gerente", "(11) 95555-0101", "ana.souza"),
        one("Bruno", "Lima", "Clínica Central", "Médico", "(11) 95555-0102", "bruno.lima"),
        one("Beatriz", "Reis", "Escola do Parque", "Professora", "(19) 95555-0103", "bia.reis"),
        one("Caio", "Martins", "", "", "(21) 95555-0104", "caio"),
        one("Camila", "Rocha", "Estúdio Norte", "Arquiteta", "(11) 95555-0105", "camila.rocha"),
        one("Daniel", "Alves", "Oficina Lua", "Mecânico", "(31) 95555-0106", ""),
        one("Elisa", "Moreira", "", "", "(41) 95555-0107", "elisa.moreira"),
        one("Fábio", "Nunes", "Mercado Bom Dia", "Compras", "(11) 95555-0108", "fabio.nunes"),
        one("Helena", "Castro", "Livraria Azul", "", "(48) 95555-0109", "helena"),
        one("José", "Conceição", "", "", "(71) 95555-0110", "jose.conceicao"),
        one("Júlia", "Teixeira", "Agência Vento", "Fotógrafa", "(11) 95555-0111", "julia.t"),
        one("Marcos", "Pereira", "", "", "(11) 95555-0112", "marcos.pereira"),
        one("Otávio", "Dias", "Transportes Dias", "Diretor", "(62) 95555-0113", "otavio"),
        one("Rita", "Barros", "", "", "(85) 95555-0114", "rita.barros"),
        one("", "", "Pizzaria da Esquina", "", "(11) 5555-0115", "pedidos"),
        one("Beatriz", "Reis", "", "", "019 95555-0103", "beatriz.reis"),
        one("Marcos", "", "Banco Exemplo", "Gerente de contas", "+55 11 95555-0112", ""),
    ];
    let c = &mut v[0];
    c.star = true;
    c.photo = portrait([0xf3, 0xc9, 0xa5], [0xe8, 0xb1, 0x8c], [0x4a, 0x2c, 0x22], [0x3b, 0x8f, 0x8a]);
    c.phones.push(Entry::new("WORK", "(11) 5555-0120"));
    c.mails.push(Entry::new("WORK", "gerencia@padaria.example"));
    c.sites.push(Entry::new("WORK", "https://padaria.example"));
    let mut p = Entry::place("HOME");
    for (i, s) in [(STREET, "Rua das Flores, 120, apto 34"), (CITY, "Campinas"), (STATE, "SP"), (ZIP, "13000-000"), (COUNTRY, "Brasil")] {
        p.parts[i] = s.into();
    }
    c.places.push(p);
    c.born = born(12, Some(1988));
    c.groups = vec!["Família".into(), "Clube do livro".into()];
    c.note = "Prefere mensagem de manhã.\nAlérgica a amendoim.".into();
    v[4].star = true;
    v[4].photo = portrait([0xa9, 0xc7, 0xe8], [0xc9, 0x8a, 0x64], [0x1f, 0x1b, 0x24], [0xd9, 0x60, 0x8c]);
    v[4].born = born(0, Some(1992));
    v[1].born = born(1, Some(1979));
    v[2].born = born(40, None);
    v[9].born = born(75, Some(1950));
    v[10].born = born(200, Some(1995));
    v[10].photo = portrait([0xc8, 0xdf, 0xb8], [0xf0, 0xc4, 0xa0], [0xb5, 0x6a, 0x2c], [0x7a, 0x5a, 0xc8]);
    for i in [1, 5, 7, 12] {
        v[i].groups = vec!["Trabalho".into()];
    }
    for i in [2, 9] {
        v[i].groups = vec!["Família".into()];
    }
    v[2].phones.push(Entry::new("HOME", "(19) 5555-0121"));
    let mut gone = one("Teresa", "Prado", "", "", "(11) 95555-0116", "");
    gone.gone = Some(today - 9);
    v.push(gone);
    debug_assert!(day(1970, 1, 1) == 0);
    v.into_iter().map(Rc::new).collect()
}
