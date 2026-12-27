//! As telas dos contatos.
use crate::card::Card;
use crate::form::{self, Piece, Set, What};
use crate::time::{self, civil, weekday};
use crate::{call, label, same, store, Act, Line, Page, People, Show, FIND, FOOT, HEAD, ROW, TOP};
use smooth_base::field::text_field;
use smooth_base::shell::{Tone, Ui, BAR, PAD};
use smooth_base::{lang, style, tr};
use smooth_compose::{Align, Painter, TextStyle};
use smooth_shapes::color::{rgb, Color, Palette};
use smooth_shapes::{rect, Rect};
use std::rc::Rc;

const MONTHS: [&str; 12] = ["janeiro", "fevereiro", "março", "abril", "maio", "junho", "julho", "agosto", "setembro", "outubro", "novembro", "dezembro"];
const DAYS: [&str; 7] = ["segunda-feira", "terça-feira", "quarta-feira", "quinta-feira", "sexta-feira", "sábado", "domingo"];

fn month(m: u32) -> &'static str {
    lang::t(MONTHS[(m.clamp(1, 12) - 1) as usize])
}
fn long(m: u32, d: u32, y: Option<i32>) -> String {
    match (lang::english(), y) {
        (true, Some(y)) => format!("{} {d}, {y}", month(m)),
        (true, None) => format!("{} {d}", month(m)),
        (_, Some(y)) => format!("{d} de {} de {y}", month(m)),
        _ => format!("{d} de {}", month(m)),
    }
}
fn until(n: i64) -> String {
    match n {
        0 => tr!("hoje").into(),
        1 => tr!("amanhã").into(),
        n => tr!("em {} dias", n),
    }
}
/// Quantos anos faz, e quando.
fn soon(c: &Card, today: i64) -> String {
    let Some(b) = c.born else { return String::new() };
    let when = until(b.next(today) - today);
    match b.turns(today) {
        Some(1) => tr!("faz 1 ano {}", when),
        Some(n) => tr!("faz {} anos {}", n, when),
        None => when,
    }
}
/// Uma cor para cada nome, sempre a mesma.
fn tint(s: &str) -> Color {
    let n = s.bytes().fold(7u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32));
    rgb([0x4f7fd9, 0x8a5fd6, 0xc9527c, 0xc0642f, 0x3b8f5f, 0x2f889f, 0x94741f, 0x68749a][n as usize % 8])
}
fn initials(c: &Card) -> String {
    let first = |s: &str| s.trim().chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().to_string()).unwrap_or_default();
    let s = first(&c.name[1]) + &first(&c.name[0]);
    if s.is_empty() { first(&c.full) } else { s }
}
fn wrap(size: f32, weight: u16, c: Color, a: Align) -> TextStyle {
    TextStyle { wrap: true, ..style(size, weight, c, a) }
}
/// O que há num contato, em linhas curtas.
fn facts(c: &Card) -> Vec<(String, String)> {
    let mut v = vec![];
    if !c.org.is_empty() && c.org != c.full {
        v.push((tr!("Empresa").to_string(), c.org.clone()));
    }
    if !c.role.is_empty() {
        v.push((tr!("Cargo").into(), c.role.clone()));
    }
    for s in form::SETS {
        v.extend(c.list(s).iter().map(|e| (label(e, s), if s == Set::Place { e.line() } else { e.text().into() })));
    }
    if let Some(b) = c.born {
        v.push((tr!("Aniversário").into(), long(b.month, b.day, b.year)));
    }
    if !c.groups.is_empty() {
        v.push((tr!("Grupos").into(), c.groups.join(", ")));
    }
    v.extend(c.note.lines().filter(|l| !l.trim().is_empty()).map(|l| (tr!("Notas").to_string(), l.to_string())));
    v
}
const FACT: f32 = 22.0;
/// Quantas colunas cabem, e a altura das fichas pequenas dos repetidos.
fn columns(w: f32, v: &[Rc<Card>]) -> (usize, f32) {
    let n = ((w - 40.0 + 12.0) / 252.0).floor().clamp(1.0, v.len().max(1) as f32) as usize;
    (n, v.iter().map(|c| facts(c).len()).max().unwrap_or(0) as f32 * FACT + 78.0)
}

impl People {
    fn draw_face(&mut self, p: &Painter, r: Rect, c: &Card) {
        if let Some(b) = self.face(c) {
            return p.image(&b, r, r.w / 2.0, 1.0);
        }
        p.fill(r, r.w / 2.0, tint(&c.full));
        if c.name.iter().all(|s| s.trim().is_empty()) && !c.org.is_empty() {
            return p.icon('\u{E731}', r, r.w * 0.42, Color::WHITE);
        }
        p.text(&initials(c), r, style(r.w * 0.38, 650, Color::WHITE, Align::Center));
    }
    pub fn paint(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (pal, b) = (ui.pal, ui.bar);
        let y = b.cy() - 17.0;
        if !matches!(self.page, Page::Edit | Page::Crop) {
            ui.icon(p, rect(b.right() - 36.0, y, 34.0, 34.0), '\u{E712}', false, tr!("Mais"), Act::Tools);
            ui.icon(p, rect(b.right() - 74.0, y, 34.0, 34.0), '\u{E710}', false, tr!("Novo contato (Ctrl+N)"), Act::Add);
        }
        let c = self.panel(ui.size);
        ui.card(p, c);
        if self.page != Page::View {
            return self.paint_page(p, ui, c);
        }
        let w = Self::side(ui.size.0);
        let f = &self.slots[FIND].field;
        self.slots[FIND].left = ui.field(p, rect(PAD, BAR + 4.0, w, 38.0), '\u{E721}', tr!("Nome, telefone, e-mail"), &f.clone(), self.at == FIND && self.mark.is_none(), Act::Field(FIND));
        let r = rect(PAD, BAR + 48.0, w, 32.0);
        let (icon, name) = match &self.show {
            Show::All => ('\u{E77B}', tr!("Todos os contatos").to_string()),
            Show::Star => ('\u{E734}', tr!("Favoritos").into()),
            Show::Group(g) => ('\u{E902}', g.clone()),
            Show::Trash => ('\u{E74D}', tr!("Lixeira dos contatos").into()),
        };
        p.icon(icon, rect(r.x + 8.0, r.y, 22.0, r.h), 13.0, pal.dim);
        let n = self.count().to_string();
        let end = p.measure(&n, 12.0, 500) + 40.0;
        p.text(&name, rect(r.x + 34.0, r.y, r.w - 38.0 - end, r.h), style(13.0, 600, pal.text, Align::Left));
        p.text(&n, rect(r.right() - end, r.y, end - 32.0, r.h), style(12.0, 500, pal.dim, Align::Right));
        p.icon('\u{E70D}', rect(r.right() - 28.0, r.y, 20.0, r.h), 9.0, pal.dim);
        ui.hit(r, Act::Filter);
        if self.show == Show::Trash && !self.lines.is_empty() {
            ui.button(p, rect(PAD, ui.size.1 - PAD - 36.0, w, 36.0), tr!("Esvaziar a lixeira"), Tone::Plain, Act::Empty);
        }
        match self.one().cloned() {
            Some(one) => self.paint_card(p, ui, c, &one),
            None => self.paint_empty(p, ui, c),
        }
    }
    fn paint_empty(&mut self, p: &mut Painter, ui: &mut Ui<Act>, c: Rect) {
        let pal = ui.pal;
        let query = !self.slots[FIND].field.is_empty();
        let none = self.all.iter().all(|c| c.gone.is_some());
        let (g, t, s) = match &self.show {
            _ if self.busy => ('\u{E8B5}', tr!("Lendo…"), ""),
            _ if query => ('\u{E721}', tr!("Ninguém com esse nome ou número"), tr!("Enter cria um contato com o que você escreveu")),
            Show::Trash => ('\u{E74D}', tr!("Lixeira vazia"), ""),
            Show::Star => ('\u{E734}', tr!("Nenhum favorito"), tr!("A estrela na ficha põe a pessoa aqui")),
            _ if none => ('\u{E77B}', tr!("Nenhum contato ainda"), tr!("Crie um, ou traga os do celular, do Google ou do Outlook num arquivo .vcf ou CSV")),
            _ => ('\u{E77B}', tr!("Ninguém aqui"), ""),
        };
        let w = (c.w - 40.0).min(380.0);
        p.icon(g, rect(c.x, c.cy() - 96.0, c.w, 44.0), 34.0, pal.faint);
        p.text(t, rect(c.x + 16.0, c.cy() - 42.0, c.w - 32.0, 26.0), style(16.0, 650, pal.text, Align::Center));
        let tall = p.height(s, 13.0, 450, w);
        p.text(s, rect(c.cx() - w / 2.0, c.cy() - 12.0, w, tall + 2.0), wrap(13.0, 450, pal.dim, Align::Center));
        let y = c.cy() + tall + 6.0;
        if g == '\u{E77B}' && none {
            ui.button(p, rect(c.cx() - 154.0, y, 150.0, 38.0), tr!("Novo contato"), Tone::Accent, Act::Add);
            ui.button(p, rect(c.cx() + 4.0, y, 150.0, 38.0), tr!("Trazer arquivo"), Tone::Plain, Act::Import);
        } else if query {
            ui.button(p, rect(c.cx() - 80.0, y, 160.0, 38.0), tr!("Criar contato"), Tone::Accent, Act::Add);
        }
    }
    fn paint_card(&mut self, p: &mut Painter, ui: &mut Ui<Act>, c: Rect, one: &Rc<Card>) {
        let pal = ui.pal;
        self.top = self.top.clamp(0.0, (self.high - c.h).max(0.0));
        let today = time::today();
        p.clip(c.inset(1.0, 1.0));
        // Um botão que rolou para fora do cartão não pode ser clicado.
        let seen = |r: Rect| r.y >= c.y && r.bottom() <= c.bottom();
        let icon = |p: &Painter, ui: &mut Ui<Act>, r: Rect, g: char, on: bool, tip: &'static str, a: Act| {
            if seen(r) { ui.icon(p, r, g, on, tip, a) } else { p.icon(g, r, 14.0, if on { pal.accent } else { pal.text }) }
        };
        let (x, w) = (c.x + 22.0, c.w - 44.0);
        let mut y = c.y + 22.0 - self.top;
        self.draw_face(p, rect(x, y, 84.0, 84.0), one);
        let mut tx = c.right() - 14.0;
        let mut tool = |p: &Painter, ui: &mut Ui<Act>, g, on, tip, a| {
            tx -= 36.0;
            icon(p, ui, rect(tx, y - 6.0, 34.0, 34.0), g, on, tip, a);
        };
        if one.gone.is_some() {
            tool(p, ui, '\u{E74D}', false, tr!("Apagar de vez"), Act::Erase);
            tool(p, ui, '\u{E7A7}', false, tr!("Tirar da lixeira"), Act::Back);
        } else {
            tool(p, ui, '\u{E712}', false, tr!("Mais"), Act::More);
            tool(p, ui, '\u{E70F}', false, tr!("Mudar (Ctrl+E)"), Act::Edit);
            tool(p, ui, if one.star { '\u{E735}' } else { '\u{E734}' }, one.star, tr!("Favorito (Ctrl+D)"), Act::Star);
        }
        // O nome fica embaixo dos botões, e assim cabe também numa janela estreita.
        let (nx, nw) = (x + 102.0, w - 102.0);
        p.text(&one.full, rect(nx, y + 28.0, nw, 30.0), style(21.0, 700, pal.text, Align::Left));
        let sub = [one.role.as_str(), if one.org == one.full { "" } else { &one.org }, &one.unit.join(", ")].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join("  ·  ");
        p.text(&sub, rect(nx, y + 58.0, nw, 20.0), style(13.0, 450, pal.dim, Align::Left));
        y += 100.0;
        if let Some(d) = one.gone {
            let r = rect(x, y, w, 36.0);
            p.fill(r, 11.0, pal.warn.alpha(0.14));
            let n = (store::STAY - (today - d)).max(1);
            let s = if n == 1 { tr!("Some de vez amanhã").to_string() } else { tr!("Some de vez em {} dias", n) };
            p.text(&s, rect(r.x + 14.0, r.y, r.w - 28.0, r.h), style(13.0, 550, pal.warn, Align::Left));
            y += 50.0;
        }
        if !one.groups.is_empty() {
            let mut gx = x;
            for g in &one.groups {
                let gw = (p.measure(g, 12.0, 550) + 22.0).min(w);
                if gx + gw > x + w && gx > x {
                    (gx, y) = (x, y + 30.0);
                }
                let r = rect(gx, y, gw, 24.0);
                p.fill(r, 12.0, pal.track);
                p.text(g, rect(r.x + 11.0, r.y, r.w - 20.0, r.h), style(12.0, 550, pal.dim, Align::Left));
                gx += gw + 6.0;
            }
            y += 38.0;
        }
        let mut n = 0;
        for s in form::SETS {
            for (i, e) in one.list(s).iter().enumerate() {
                let r = rect(x, y, w, 56.0);
                p.fill(rect(r.x, r.y, r.w, 1.0), 0.0, pal.line);
                if self.mark == Some(n) {
                    p.fill(rect(r.x - 10.0, r.y + 3.0, r.w + 20.0, r.h - 5.0), 12.0, pal.raised);
                }
                n += 1;
                let mut right = r.right() - 34.0;
                icon(p, ui, rect(right, r.y + 11.0, 34.0, 34.0), '\u{E8C8}', false, tr!("Copiar"), Act::Copy(s, i));
                let go = match s {
                    Set::Phone => Some(('\u{E717}', tr!("Ligar para este número"))),
                    Set::Mail => Some(('\u{E715}', tr!("Escrever e-mail"))),
                    Set::Site => Some(('\u{E774}', tr!("Abrir o site"))),
                    Set::Place => None,
                };
                if let Some((g, tip)) = go.filter(|_| call(s, e.text()).is_some()) {
                    right -= 36.0;
                    icon(p, ui, rect(right, r.y + 11.0, 34.0, 34.0), g, false, tip, Act::Go(s, i));
                }
                p.text(&label(e, s), rect(r.x, r.y + 8.0, right - r.x - 10.0, 17.0), style(12.0, 500, pal.dim, Align::Left));
                let t = if s == Set::Place { e.line() } else { e.text().to_string() };
                p.text(&t, rect(r.x, r.y + 25.0, right - r.x - 10.0, 22.0), style(14.5, 550, pal.text, Align::Left));
                y += 57.0;
            }
        }
        if let Some(b) = one.born {
            let r = rect(x, y, w, 56.0);
            p.fill(rect(r.x, r.y, r.w, 1.0), 0.0, pal.line);
            let s = soon(one, today);
            let sw = p.measure(&s, 12.5, 500) + 4.0;
            p.text(tr!("Aniversário"), rect(r.x, r.y + 8.0, r.w, 17.0), style(12.0, 500, pal.dim, Align::Left));
            p.text(&long(b.month, b.day, b.year), rect(r.x, r.y + 25.0, r.w - sw - 12.0, 22.0), style(14.5, 550, pal.text, Align::Left));
            p.text(&s, rect(r.right() - sw, r.y + 25.0, sw, 22.0), style(12.5, 500, pal.accent, Align::Right));
            y += 57.0;
        }
        if !one.note.is_empty() {
            p.fill(rect(x, y, w, 1.0), 0.0, pal.line);
            p.text(tr!("Notas"), rect(x, y + 8.0, w - 50.0, 17.0), style(12.0, 500, pal.dim, Align::Left));
            icon(p, ui, rect(x + w - 34.0, y + 6.0, 34.0, 34.0), '\u{E8C8}', false, tr!("Copiar"), Act::CopyNote);
            let tall = p.height(&one.note, 13.5, 450, w - 46.0);
            p.text(&one.note, rect(x, y + 28.0, w - 46.0, tall + 2.0), wrap(13.5, 450, pal.text, Align::Left));
            y += tall + 38.0;
        }
        p.unclip();
        self.high = y - c.y + self.top + 14.0;
        if self.high > c.h + 1.0 {
            let h = (c.h / self.high * (c.h - 16.0)).max(30.0);
            let t = self.top.min(self.high - c.h) / (self.high - c.h);
            p.fill(rect(c.right() - 7.0, c.y + 8.0 + (c.h - 16.0 - h) * t, 4.0, h), 2.0, pal.faint.alpha(pal.faint.a * 0.7));
        }
    }
    /// Rola a ficha até o dado escolhido com o Tab.
    pub fn show_mark(&mut self, d: &smooth_base::shell::Desk<Self>) {
        let (Some(m), Some(one)) = (self.mark, self.one()) else { return };
        let y = 122.0 + if one.groups.is_empty() { 0.0 } else { 38.0 } + m as f32 * 57.0;
        let h = self.panel(d.size).h;
        self.top = self.top.clamp((y + 90.0 - h).max(0.0), if m == 0 { 0.0f32.max(y + 90.0 - h) } else { y.max((y + 90.0 - h).max(0.0)) });
    }

    // ---- páginas inteiras --------------------------------------------------------------------

    fn paint_page(&mut self, p: &mut Painter, ui: &mut Ui<Act>, c: Rect) {
        let pal = ui.pal;
        let (title, sub) = match (self.page, &self.bring) {
            (Page::Edit, _) => (if self.was.blank() { tr!("Novo contato").to_string() } else { self.was.full.clone() }, String::new()),
            (Page::Crop, _) => (tr!("Recortar a foto").into(), tr!("Arraste a foto para escolher a parte que aparece").into()),
            (Page::Bring, Some(b)) => (
                if b.cards.len() == 1 { tr!("1 contato no arquivo").into() } else { tr!("{} contatos no arquivo", b.cards.len()) },
                if b.good { b.name.clone() } else { format!("{}  ·  {}", b.name, tr!("uma parte dele não deu para entender")) },
            ),
            (Page::Twins, _) => (tr!("Prováveis repetidos").into(), if self.twins.is_empty() { String::new() } else { tr!("{} de {}", self.turn + 1, self.twins.len()) }),
            _ => (tr!("Aniversários").into(), tr!("Os próximos doze meses").into()),
        };
        let arrows = self.page == Page::Twins && self.twins.len() > 1;
        let room = c.w - 80.0 - if arrows { 76.0 } else { 0.0 };
        p.text(&title, rect(c.x + 20.0, if sub.is_empty() { c.y + 18.0 } else { c.y + 10.0 }, room, 26.0), style(18.0, 700, pal.text, Align::Left));
        p.text(&sub, rect(c.x + 20.0, c.y + 35.0, room, 18.0), style(12.5, 450, pal.dim, Align::Left));
        ui.icon(p, rect(c.right() - 48.0, c.y + 13.0, 34.0, 34.0), '\u{E711}', false, tr!("Voltar (Esc)"), Act::Leave);
        if arrows {
            ui.icon(p, rect(c.right() - 88.0, c.y + 13.0, 34.0, 34.0), '\u{E76C}', false, tr!("Seguinte (→)"), Act::Step(true));
            ui.icon(p, rect(c.right() - 124.0, c.y + 13.0, 34.0, 34.0), '\u{E76B}', false, tr!("Anterior (←)"), Act::Step(false));
        }
        p.fill(rect(c.x + 1.0, c.y + TOP - 1.0, c.w - 2.0, 1.0), 0.0, pal.line);
        let foot = c.bottom() - FOOT;
        if self.footed() {
            p.fill(rect(c.x + 1.0, foot, c.w - 2.0, 1.0), 0.0, pal.line);
        }
        let mut right = c.right() - 14.0;
        let mut button = |p: &Painter, ui: &mut Ui<Act>, t: &str, tone: Tone, a: Act| {
            let w = (p.measure(t, 13.0, 600) + 34.0).max(104.0);
            right -= w;
            ui.button(p, rect(right, foot + 12.0, w, 38.0), t, tone, a);
            right -= 8.0;
        };
        match self.page {
            Page::Edit => {
                button(p, ui, tr!("Guardar"), Tone::Accent, Act::Save);
                button(p, ui, tr!("Cancelar"), Tone::Plain, Act::Leave);
                p.text(&self.wrong, rect(c.x + 20.0, foot + 12.0, right - c.x - 28.0, 38.0), style(13.0, 500, pal.warn, Align::Left));
            }
            Page::Crop => {
                button(p, ui, tr!("Usar esta parte"), Tone::Accent, Act::Cut);
                button(p, ui, tr!("Cancelar"), Tone::Plain, Act::Cancel);
                self.paint_crop(p, ui, rect(c.x, c.y + TOP, c.w, foot - c.y - TOP), rect(c.x + 20.0, foot + 12.0, right - c.x - 34.0, 38.0));
            }
            Page::Bring => {
                let new = self.bring.as_ref().map_or(0, |b| b.have.iter().filter(|h| !**h).count());
                let t = match new {
                    0 => tr!("Fechar").to_string(),
                    1 => tr!("Juntar 1 contato").into(),
                    n => tr!("Juntar {} contatos", n),
                };
                button(p, ui, &t, Tone::Accent, Act::Join);
                if new > 0 {
                    button(p, ui, tr!("Cancelar"), Tone::Plain, Act::Cancel);
                }
                let s = if new == 0 { tr!("Todos já estão na sua agenda") } else { tr!("Nada foi juntado à sua agenda ainda") };
                p.text(s, rect(c.x + 20.0, foot + 12.0, right - c.x - 28.0, 38.0), style(13.0, 450, pal.dim, Align::Left));
            }
            Page::Twins if self.twins.is_empty() => {
                p.icon('\u{E73E}', rect(c.x, c.cy() - 60.0, c.w, 44.0), 34.0, pal.faint);
                p.text(tr!("Ninguém parece repetido"), rect(c.x, c.cy() - 6.0, c.w, 26.0), style(16.0, 650, pal.text, Align::Center));
            }
            Page::Twins => {
                button(p, ui, tr!("Juntar num só"), Tone::Accent, Act::Merge);
                button(p, ui, tr!("Não são a mesma pessoa"), Tone::Plain, Act::Apart);
                p.text(tr!("O que sair fica na lixeira"), rect(c.x + 20.0, foot + 12.0, right - c.x - 28.0, 38.0), style(13.0, 450, pal.dim, Align::Left));
            }
            _ if self.days.is_empty() => {
                p.icon('\u{E787}', rect(c.x, c.cy() - 60.0, c.w, 44.0), 34.0, pal.faint);
                p.text(tr!("Nenhum aniversário anotado"), rect(c.x, c.cy() - 6.0, c.w, 26.0), style(16.0, 650, pal.text, Align::Center));
            }
            _ => {}
        }
    }
    fn paint_crop(&mut self, p: &mut Painter, ui: &mut Ui<Act>, c: Rect, tools: Rect) {
        let pal = ui.pal;
        let Some(k) = &self.crop else { return };
        let side = (c.h.min(c.w) - 40.0).floor();
        let f = c.center(side, side);
        self.frame = f;
        let z = side / k.side;
        let all = rect(f.x - k.x * z, f.y - k.y * z, k.img.w as f32 * z, k.img.h as f32 * z);
        p.clip(c.inset(1.0, 1.0));
        p.image_fit(&k.bmp, all, 0.22);
        p.clip(f);
        p.image_fit(&k.bmp, all, 1.0);
        p.unclip();
        p.unclip();
        // O contorno do redondo que se vê na lista.
        p.oval(f.inset(1.0, 1.0), 2.0, Color::WHITE.alpha(0.85));
        p.stroke(f, 0.0, 1.0, Color::WHITE.alpha(0.5));
        ui.drag(c, Act::Slide);
        ui.icon(p, rect(tools.x - 6.0, tools.y + 2.0, 34.0, 34.0), '\u{E7AD}', false, tr!("Girar (R)"), Act::Turn);
        p.icon('\u{E8A3}', rect(tools.x + 34.0, tools.y, 26.0, tools.h), 13.0, pal.dim);
        self.slide = rect(tools.x + 72.0, tools.y, (tools.w - 84.0).clamp(40.0, 260.0), tools.h);
        ui.slider(p, self.slide, k.zoomed(), Act::Zoom);
    }
    /// A altura da página que rola.
    pub fn tall(&self, w: f32) -> f32 {
        match self.page {
            Page::Bring => self.bring.as_ref().map_or(0, |b| b.cards.len()) as f32 * ROW + 12.0,
            Page::Twins => {
                let v = self.pair();
                if v.is_empty() {
                    return 0.0;
                }
                let (n, h) = columns(w, &v);
                v.len().div_ceil(n) as f32 * (h + 12.0) + 48.0 + 44.0 + 78.0 + facts(&same::join(&v)).len() as f32 * FACT
            }
            Page::Days if !self.days.is_empty() => {
                let r = self.day_row(self.days.len() - 1);
                r.0 + r.1 + 12.0
            }
            _ => 0.0,
        }
    }
    /// Onde começa e quanto mede a linha de um aniversário, com o nome do mês quando ele muda.
    pub fn day_row(&self, n: usize) -> (f32, f32) {
        let m = |i: usize| civil(self.days[i].0).1;
        let fresh = |i: usize| i == 0 || m(i) != m(i - 1);
        let y = (0..n).map(|i| ROW + if fresh(i) { 36.0 } else { 0.0 }).sum();
        (y, ROW + if fresh(n) { 36.0 } else { 0.0 })
    }
    pub fn paint_body(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        match self.page {
            Page::View => self.paint_list(p, ui),
            Page::Edit => self.paint_form(p, ui),
            Page::Bring => {
                let Some(b) = self.bring.take() else { return };
                for (i, (c, have)) in b.cards.iter().zip(&b.have).enumerate() {
                    let r = rect(12.0, 6.0 + i as f32 * ROW, ui.size.0 - 28.0, ROW - 2.0);
                    if p.sees(r) {
                        let s = if *have { tr!("já está na agenda") } else { "" };
                        self.paint_row(p, &ui.pal, r, c, false, s);
                    }
                }
                self.bring = Some(b);
            }
            Page::Twins => self.paint_twins(p, ui),
            Page::Days => self.paint_days(p, ui),
            Page::Crop => {}
        }
    }
    /// Um contato numa linha, com um aviso à direita se houver.
    fn paint_row(&mut self, p: &Painter, pal: &Palette, r: Rect, c: &Card, on: bool, end: &str) {
        if on {
            p.fill(r, 13.0, pal.raised);
        }
        self.draw_face(p, rect(r.x + 9.0, r.cy() - 18.0, 36.0, 36.0), c);
        let mut w = r.w - 66.0;
        if !end.is_empty() {
            let q = p.measure(end, 11.5, 550) + 18.0;
            let q = rect(r.right() - q - 8.0, r.cy() - 11.0, q, 22.0);
            p.fill(q, 11.0, pal.track);
            p.text(end, q, style(11.5, 550, pal.dim, Align::Center));
            w -= q.w + 12.0;
        }
        let first = |s: Set| c.list(s).first().map(|e| e.text().to_string());
        let sub = Some(c.org.clone()).filter(|s| !s.is_empty() && *s != c.full).or_else(|| first(Set::Phone)).or_else(|| first(Set::Mail)).unwrap_or_default();
        let y = if sub.is_empty() { r.cy() - 10.0 } else { r.y + 7.0 };
        p.text(&c.full, rect(r.x + 55.0, y, w, 20.0), style(13.5, 600, pal.text, Align::Left));
        p.text(&sub, rect(r.x + 55.0, r.y + 27.0, w, 17.0), style(12.0, 450, pal.dim, Align::Left));
    }
    fn paint_list(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        let mut y = 0.0;
        for l in std::mem::take(&mut self.lines).iter() {
            let h = if matches!(l, Line::Head(_)) { HEAD } else { ROW };
            let r = rect(0.0, y, ui.size.0 - 9.0, h - 2.0);
            y += h;
            if !p.sees(r) {
                self.lines.push(l.clone());
                continue;
            }
            match l {
                Line::Head(s) => p.text(s, rect(10.0, r.y + 4.0, r.w - 14.0, 22.0), style(12.0, 650, pal.accent, Align::Left)),
                Line::One(i) => {
                    let c = self.all[*i].clone();
                    self.paint_row(p, &pal, r, &c, self.sel.as_ref() == Some(&c.id), "");
                    ui.round(r, 14.0, Act::Pick(*i));
                }
            }
            self.lines.push(l.clone());
        }
    }
    fn paint_days(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (pal, today) = (ui.pal, time::today());
        for n in 0..self.days.len() {
            let (y, h) = self.day_row(n);
            let (at, i) = self.days[n];
            let r = rect(12.0, y + h - ROW, ui.size.0 - 28.0, ROW - 2.0);
            if !p.sees(rect(0.0, y, ui.size.0, h)) {
                continue;
            }
            let (year, m, k) = civil(at);
            if h > ROW {
                let s = month(m);
                let s: String = s.chars().take(1).flat_map(char::to_uppercase).chain(s.chars().skip(1)).collect();
                p.text(&format!("{s} {year}"), rect(20.0, y + 8.0, r.w, 24.0), style(12.5, 650, pal.accent, Align::Left));
            }
            let c = self.all[i].clone();
            if self.mark == Some(n) {
                p.fill(r, 13.0, pal.raised);
            }
            self.draw_face(p, rect(r.x + 9.0, r.cy() - 18.0, 36.0, 36.0), &c);
            let s = soon(&c, today);
            let sw = p.measure(&s, 12.5, 550) + 4.0;
            p.text(&c.full, rect(r.x + 55.0, r.y + 7.0, r.w - sw - 80.0, 20.0), style(13.5, 600, pal.text, Align::Left));
            p.text(&format!("{}, {}", lang::t(DAYS[weekday(at)]), long(m, k, None)), rect(r.x + 55.0, r.y + 27.0, r.w - sw - 80.0, 17.0), style(12.0, 450, pal.dim, Align::Left));
            p.text(&s, rect(r.right() - sw - 12.0, r.y, sw, r.h), style(12.5, 550, if at - today < 7 { pal.accent } else { pal.dim }, Align::Right));
            ui.round(r, 14.0, Act::Pick(i));
        }
    }
    fn paint_twins(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let v = self.pair();
        if v.is_empty() {
            return;
        }
        let (pal, w) = (ui.pal, ui.size.0);
        let (n, h) = columns(w, &v);
        let title = |p: &Painter, y: f32, s: &str| p.text(s, rect(20.0, y, w - 40.0, 22.0), style(13.0, 650, pal.dim, Align::Left));
        title(p, 14.0, tr!("Estão na agenda"));
        let cw = (w - 40.0 - (n as f32 - 1.0) * 12.0) / n as f32;
        for (i, c) in v.iter().enumerate() {
            let r = rect(20.0 + (i % n) as f32 * (cw + 12.0), 44.0 + (i / n) as f32 * (h + 12.0), cw, h);
            self.paint_small(p, &pal, r, c, false);
        }
        let y = 44.0 + v.len().div_ceil(n) as f32 * (h + 12.0) + 6.0;
        title(p, y, tr!("Vai ficar assim"));
        let c = same::join(&v);
        self.paint_small(p, &pal, rect(20.0, y + 30.0, w - 40.0, 78.0 + facts(&c).len() as f32 * FACT), &c, true);
    }
    fn paint_small(&mut self, p: &Painter, pal: &Palette, r: Rect, c: &Card, on: bool) {
        p.fill(r, 14.0, pal.well);
        p.stroke(r, 14.0, if on { 1.4 } else { 1.0 }, if on { pal.accent.alpha(0.8) } else { pal.line });
        self.draw_face(p, rect(r.x + 14.0, r.y + 14.0, 36.0, 36.0), c);
        p.text(&c.full, rect(r.x + 62.0, r.y + 14.0, r.w - 74.0, 36.0), style(14.5, 650, pal.text, Align::Left));
        for (i, (l, t)) in facts(c).iter().enumerate() {
            let y = r.y + 62.0 + i as f32 * FACT;
            p.text(l, rect(r.x + 14.0, y, 82.0, FACT), style(12.0, 450, pal.dim, Align::Left));
            p.text(t, rect(r.x + 100.0, y, r.w - 114.0, FACT), style(13.0, 500, pal.text, Align::Left));
        }
    }
    fn paint_form(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        for (r, k) in form::layout(&self.slots[1..], ui.size.0).0 {
            match k {
                Piece::Photo => {
                    let mut c = form::pull(&self.draft, &self.slots[1..]).0;
                    if c.photo.is_none() && c.full.is_empty() {
                        c.full = String::new();
                        p.fill(r, r.w / 2.0, pal.track);
                        p.icon('\u{E722}', r, 24.0, pal.dim);
                    } else {
                        self.draw_face(p, r, &c);
                        let b = rect(r.right() - 32.0, r.bottom() - 32.0, 30.0, 30.0);
                        p.fill(b, 15.0, pal.solid);
                        p.stroke(b, 15.0, 1.0, pal.line);
                        p.icon('\u{E722}', b, 13.0, pal.text);
                    }
                    ui.push_tip(r, Act::Photo, tr!("Foto"));
                }
                Piece::Title(s) => {
                    let t = [tr!("Telefones"), tr!("E-mails"), tr!("Endereços"), tr!("Sites")][s as usize];
                    p.text(t, r, style(13.0, 650, pal.text, Align::Left));
                }
                Piece::Label(s, i) => {
                    let Some(e) = self.draft.list(s).get(i) else { continue };
                    p.fill(r, 11.0, pal.track);
                    p.text(&label(e, s), rect(r.x + 12.0, r.y, r.w - 34.0, r.h), style(12.5, 550, pal.text, Align::Left));
                    p.icon('\u{E70D}', rect(r.right() - 24.0, r.y, 14.0, r.h), 8.0, pal.dim);
                    ui.hit(r, Act::Label(s, i));
                }
                Piece::Less(s, i) => ui.icon(p, r, '\u{E738}', false, tr!("Tirar"), Act::Less(s, i)),
                Piece::Plus(s) => {
                    let t = [tr!("Mais um telefone"), tr!("Mais um e-mail"), tr!("Mais um endereço"), tr!("Mais um site")][s as usize];
                    let w = p.measure(t, 12.5, 550) + 44.0;
                    p.icon('\u{E710}', rect(r.x + 6.0, r.y, 20.0, r.h), 11.0, pal.accent);
                    p.text(t, rect(r.x + 32.0, r.y, w - 34.0, r.h), style(12.5, 550, pal.accent, Align::Left));
                    ui.hit(rect(r.x, r.y, w, r.h), Act::Plus(s));
                }
                Piece::Field(i, cap) => {
                    let (n, what) = (i + 1, self.slots[i + 1].what);
                    let (caption, hint) = match what {
                        What::Given => (tr!("Nome"), ""),
                        What::Family => (tr!("Sobrenome"), ""),
                        What::Org => (tr!("Empresa"), ""),
                        What::Role => (tr!("Cargo"), ""),
                        What::Born => (tr!("Aniversário"), tr!("dia/mês/ano")),
                        What::Groups => (tr!("Grupos"), tr!("Família, Trabalho")),
                        What::Note => (tr!("Notas"), ""),
                        What::Entry(Set::Phone, ..) => ("", tr!("Número")),
                        What::Entry(Set::Mail, ..) => ("", tr!("nome@exemplo.com")),
                        What::Entry(Set::Site, ..) => ("", "exemplo.com"),
                        What::Entry(Set::Place, _, q) => ("", [tr!("Rua, número e bairro"), tr!("Cidade"), tr!("Estado"), tr!("CEP"), tr!("País")][q.clamp(2, 6) - 2]),
                        What::Find => ("", ""),
                    };
                    if cap {
                        p.text(caption, rect(r.x + 4.0, r.y - 20.0, r.w, 16.0), style(12.0, 500, pal.dim, Align::Left));
                    }
                    let on = self.at == n;
                    if what == What::Note {
                        p.fill(r, 11.0, pal.well);
                        p.stroke(r, 11.0, if on { 1.4 } else { 1.0 }, if on { pal.accent.alpha(0.85) } else { pal.line });
                        let c = self.text.draw(p, &pal, r.inset(12.0, 8.0), &self.slots[n].field, true);
                        if on {
                            ui.caret = c;
                        }
                        ui.text(r, Act::Field(n));
                        continue;
                    }
                    // Nos campos estreitos do endereço, a borda ao lado do texto encolhe.
                    p.fill(r, 11.0, pal.well);
                    p.stroke(r, 11.0, if on { 1.4 } else { 1.0 }, if on { pal.accent.alpha(0.85) } else { pal.line });
                    let t = r.inset(11.0, 0.0);
                    let f = self.slots[n].field.clone();
                    let (mut caret, mut from) = (t.x, t.x);
                    if f.is_empty() {
                        p.text(hint, t, style(13.0, 400, pal.faint, Align::Left));
                    } else {
                        (caret, from) = text_field(p, &f, t, 400, &pal, false);
                    }
                    if on {
                        ui.caret = Some(rect(caret, r.cy() - 9.0, 1.4, 18.0));
                    }
                    self.slots[n].left = from;
                    ui.text(r, Act::Field(n));
                }
            }
        }
    }
}
