//! Os passos inventados da versão de teste: ela nunca olha para a tela de ninguém.
use crate::tape::{small, Kind, News, Raw, Role};
use smooth_base::pic::{Format, Image};
use smooth_base::{style, tr};
use smooth_compose::{Align, Gfx, Painter};
use smooth_shapes::color::{rgb, Color};
use smooth_shapes::rect;
use std::sync::Arc;

fn window(p: &mut Painter, title: &str, menu: bool, picked: usize) {
    let (w, h) = p.size;
    p.fill(p.area(), 0.0, rgb(0xf4f6fa));
    p.fill(rect(0.0, 0.0, w, 40.0), 0.0, rgb(0xe3e8f2));
    p.text(title, rect(16.0, 0.0, 400.0, 40.0), style(14.0, 600, rgb(0x2a2f3a), Align::Left));
    for (i, s) in [tr!("Conta"), tr!("Tela"), tr!("Som"), tr!("Rede")].into_iter().enumerate() {
        let r = rect(16.0, 60.0 + i as f32 * 44.0, 190.0, 36.0);
        if i == picked {
            p.fill(r, 8.0, rgb(0xd3defa));
        }
        p.text(s, rect(r.x + 14.0, r.y, r.w, r.h), style(14.0, 500, rgb(0x2a2f3a), Align::Left));
    }
    for i in 0..3 {
        let r = rect(230.0, 60.0 + i as f32 * 92.0, w - 254.0, 78.0);
        p.fill(r, 10.0, Color::WHITE);
        p.fill(rect(r.x + 18.0, r.y + 20.0, 180.0, 11.0), 5.0, rgb(0xb9c1d2));
        p.fill(rect(r.x + 18.0, r.y + 44.0, 300.0, 9.0), 4.0, rgb(0xdde2ec));
    }
    let b = rect(w - 164.0, h - 60.0, 140.0, 38.0);
    p.fill(b, 9.0, rgb(0x4f7be0));
    p.text(tr!("Salvar"), b, style(14.0, 600, Color::WHITE, Align::Center));
    if menu {
        let m = rect(360.0, 150.0, 200.0, 124.0);
        p.fill(m, 10.0, rgb(0xffffff));
        p.stroke(m, 10.0, 1.0, rgb(0xc8cfde));
        for (i, s) in [tr!("Abrir"), tr!("Copiar"), tr!("Trocar a senha")].into_iter().enumerate() {
            p.text(s, rect(m.x + 16.0, m.y + 8.0 + i as f32 * 36.0, m.w, 36.0), style(14.0, 500, rgb(0x2a2f3a), Align::Left));
        }
    }
}
pub fn steps(g: &Gfx) -> Vec<News> {
    let (w, h) = (880u32, 520u32);
    let title = tr!("Ajustes do Exemplo");
    let make = |menu, picked| Image { w, h, px: g.offscreen(w, h, 1.0, |p| window(p, title, menu, picked)).unwrap_or_else(|_| vec![255; (w * h * 4) as usize]) };
    let step = |kind, role, name: &str, at, secret, img: Image| News::Step(Box::new(Raw { kind, role, name: name.into(), window: title.into(), secret, at, png: Arc::new(img.encode(Format::Png).unwrap_or_default()), size: (w, h), thumb: small(&img) }));
    vec![
        step(Kind::Left, Role::Item, tr!("Conta"), Some((60, 78)), false, make(false, 1)),
        step(Kind::Right, Role::Other, tr!("Entrar"), Some((360, 150)), false, make(false, 0)),
        step(Kind::Left, Role::Menu, tr!("Trocar a senha"), Some((430, 248)), false, make(true, 0)),
        step(Kind::Left, Role::Other, "", Some((500, 190)), false, make(false, 0)),
        News::Fix(Kind::Double),
        step(Kind::Typed, Role::Other, "", None, true, make(false, 0)),
        step(Kind::Left, Role::Button, tr!("Salvar"), Some((786, 479)), false, make(false, 0)),
        step(Kind::Keys, Role::Other, "Alt + F4", None, false, make(false, 0)),
    ]
}
