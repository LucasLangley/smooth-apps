//! O desenho: a lista da esquerda, a conversa, o tópico e as telas de editar.
use crate::store::{Agent, Brain, Chat, Kind, Leave, Msg, Room, State, Step, ME};
use crate::text::{Page, Types};
use crate::when::{clock, date, day, time};
use crate::*;
use smooth_base::style;
use smooth_compose::{Align, TextStyle};
use smooth_shapes::color::{rgb, Color, Palette};
use smooth_shapes::rect;

pub const SIDE: f32 = 236.0;
const THREAD: f32 = 372.0;
const HEAD: f32 = 58.0;
const ROW: f32 = 46.0;
/// Mais que isto numa linha cansa de ler.
const WIDE: f32 = 760.0;
/// Numa janela enorme, os dois lados da conversa não se afastam mais que isto.
const COLUMN: f32 = 1120.0;
/// A folga do texto dentro do balão.
const GAP: (f32, f32) = (14.0, 9.0);
/// Como `n` trechos citados cabem em cima do que se escreve, numa conversa de altura `h`: quantos ficam de fora, a altura de cada um e a de todos.
fn stack(n: usize, h: f32) -> (usize, f32, f32) {
    // De três em diante cada um ocupa uma linha só, para sobrar conversa à vista.
    let each = if n > 2 { 28.0 } else { 42.0 };
    let skip = n.saturating_sub(((h * 0.4 / (each + 4.0)) as usize).max(1));
    let high = if n == 0 { 0.0 } else { (n - skip) as f32 * (each + 4.0) + 4.0 + if skip > 0 { ABOVE } else { 0.0 } };
    (skip, each, high)
}
/// A linha que diz quantos trechos não couberam.
const ABOVE: f32 = 20.0;
/// Quantas linhas de um pedido aparecem antes de pedir para ver tudo.
const LINES: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum On {
    /// O título de uma parte: canais, agentes, rotinas.
    Head(u8),
    Room(u32),
    Routine(u32),
    Bring,
    /// Que espaço está à vista.
    Space,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum What {
    More,
    Day(i64),
    Msg(usize),
    /// Alguém trabalhando agora.
    Live(usize),
    Wait(u32),
}
#[derive(Clone, Copy, Debug)]
pub struct Row {
    pub what: What,
    pub y: f32,
    pub h: f32,
    /// Com o nome e o rosto: o de cima é de outra pessoa, ou de outra hora.
    head: bool,
}
/// A página de quem ainda escreve não pode ter o número de uma mensagem.
/// A barra do endereço, em cima da página.
const ADDRESS: f32 = 30.0;
/// O tamanho em que a página de um agente aparece na conversa.
fn window(r: &Run, w: f32) -> Option<(f32, f32)> {
    let v = r.view.as_ref()?;
    let w = if r.big { w } else { w.min(460.0) };
    Some((w, ADDRESS + ((w - 2.0) * v.pic.h as f32 / v.pic.w.max(1) as f32).round() + 1.0))
}
/// A faixa de cima do navegador que está com a pessoa.
const STRIP: f32 = 46.0;
/// A altura do aviso de que o navegador está com a pessoa.
const HANDS: f32 = 50.0;
pub fn live(run: usize) -> u64 {
    run as u64 | 1 << 63
}
/// O texto `n` do que se falou com colegas numa mensagem: ele tem uma página só dele.
fn piece(id: u64, n: usize) -> u64 {
    id | 1 << 62 | (n as u64) << 40
}
/// A mensagem e o número de um texto desses.
pub fn part(key: u64) -> Option<(u64, usize)> {
    (key & 1 << 62 != 0).then_some((key & (1 << 63 | (1 << 40) - 1), (key >> 40 & 0x3f_ffff) as usize))
}
/// Os colegas com quem se falou, na ordem.
fn mates(v: &[Chat]) -> Vec<u32> {
    v.iter().fold(vec![], |mut a, c| {
        if !a.contains(&c.with) {
            a.push(c.with);
        }
        a
    })
}
/// A linha que diz com quem ele falou, e o que se leu abrindo ela.
const PILL: f32 = 34.0;
const TOLD: f32 = 620.0;
/// O vão entre as imagens de um grupo, e quantas aparecem antes de abrir.
const SLIT: f32 = 4.0;
const FEW: usize = 4;

/// O que tem um nome só, sem número, ganha sempre a mesma cor.
fn hash(name: &str) -> u32 {
    name.to_lowercase().bytes().fold(7u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32))
}
fn face(p: &Painter, r: Rect, name: &str, n: u32) {
    p.fill(r, r.w * 0.34, rgb([0x5b8def, 0x9b6cf0, 0xd9608c, 0xdb7a45, 0x4aa672, 0x3b9fb8, 0xb08b2e, 0x7a86a8][n as usize % 8]));
    let c: String = name.chars().find(|c| c.is_alphanumeric()).map_or("?".into(), |c| c.to_uppercase().collect());
    p.text(&c, r, style(r.w * 0.44, 700, Color::WHITE, Align::Center));
}
fn glyph(k: Kind) -> char {
    match k {
        Kind::Say => '\u{E8BD}',
        Kind::Read => '\u{E8A5}',
        Kind::Edit => '\u{E70F}',
        Kind::Run => '\u{E756}',
        Kind::Web => '\u{E774}',
        Kind::Pic => '\u{EB9F}',
        Kind::Mind => '\u{E82D}',
        Kind::Other => '\u{E90F}',
    }
}
fn wants(a: &Ask) -> &'static str {
    match a.kind {
        Kind::Web if a.tool.starts_with(web::NAME) => tr!("quer usar o navegador"),
        Kind::Run => tr!("quer rodar um comando"),
        Kind::Edit => tr!("quer mudar um arquivo"),
        Kind::Read => tr!("quer ler fora da pasta dele"),
        Kind::Web => tr!("quer abrir a internet"),
        _ => tr!("quer usar uma ferramenta"),
    }
}
pub fn brain_name(b: Brain) -> &'static str {
    if b == Brain::Claude { "Claude Code" } else { "Codex" }
}
fn model(a: &Agent) -> String {
    // "claude-opus-5-6" aparece como Opus 5.6.
    let m = if a.brain == Brain::Claude { model::name(&a.model, &a.used) } else if a.model.is_empty() { a.used.clone() } else { a.model.clone() };
    let s = if m.is_empty() { brain_name(a.brain).to_string() } else { format!("{} · {m}", brain_name(a.brain)) };
    // Quem age sem perguntar aparece assim em toda conversa.
    if a.leave == Leave::All { format!("{s} · {}", tr!("Acesso total")) } else { s }
}
const MODELS: [(&str, &str); 5] = [("", "Padrão"), ("fable", "Fable"), ("opus", "Opus"), ("sonnet", "Sonnet"), ("haiku", "Haiku")];
/// Só o que está à vista se clica: no tópico, o que rolou para fora não conta.
fn seen(view: Option<Rect>, r: Rect) -> bool {
    view.is_none_or(|v| r.cy() > v.y && r.cy() < v.bottom())
}

impl Crew {
    fn face_of(&self, p: &Painter, r: Rect, id: u32) {
        face(p, r, &self.name(id), id);
    }
    fn main(&self, (w, h): (f32, f32)) -> Rect {
        let x = PAD + SIDE + 12.0;
        let right = if self.thread.is_some() && !self.shut(w) { THREAD + 12.0 } else { 0.0 };
        rect(x, BAR + 4.0, w - x - PAD - right, h - BAR - 4.0 - PAD)
    }
    /// Janela estreita: o tópico toma o lugar da conversa.
    pub fn shut(&self, w: f32) -> bool {
        self.thread.is_some() && w < PAD + SIDE + 12.0 + 400.0 + 12.0 + THREAD + PAD
    }
    fn panel(&self, (w, h): (f32, f32)) -> Rect {
        let y = BAR + 4.0;
        if self.shut(w) { self.main((w, h)) } else { rect(w - PAD - THREAD, y, THREAD, h - y - PAD) }
    }
    /// Onde fica o navegador de um agente, quando está com a pessoa.
    pub fn pit(&self, size: (f32, f32)) -> Rect {
        let m = self.main(size);
        rect(m.x + 6.0, m.y + HEAD + STRIP, m.w - 12.0, m.h - HEAD - STRIP - 8.0)
    }
    fn draw_stage(&self, p: &Painter, ui: &mut Ui<Act>, m: Rect, s: &Stage) {
        let pal = ui.pal;
        let r = rect(m.x + 12.0, m.y + HEAD, m.w - 24.0, STRIP);
        let own = self.lent(s.agent);
        let mut all = vec![];
        if let Some(l) = own.filter(|l| !l.hand.1.is_empty()) {
            all.push((tr!("O captcha não passa?"), Tone::Plain, Act::Hand(l.id, web::Order::Plain), tr!("Reabre a página num navegador comum. O que não foi salvo nela se perde.")));
        }
        all.push(if own.is_some() { (tr!("Devolver o controle"), Tone::Accent, Act::Fold, tr!("Ele continua desta página")) } else { (tr!("Fechar o navegador"), Tone::Plain, Act::Fold, tr!("As contas em que você entrou ficam guardadas")) });
        let mut x = r.right();
        for (t, tone, act, tip) in all.into_iter().rev() {
            let w = p.measure(t, 13.0, 600) + 26.0;
            x -= w;
            let c = rect(x, r.y + 7.0, w, 32.0);
            ui.button(p, c, t, tone, act.clone());
            ui.push_tip(c, act, tip);
            x -= 6.0;
        }
        let name = self.name(s.agent);
        let t = if own.is_some() { tr!("O navegador está com você, e {} espera", name) } else { tr!("O navegador de {}", name) };
        p.text(&t, rect(r.x + 4.0, r.y, x - r.x - 8.0, STRIP), style(13.0, 600, if own.is_some() { pal.warn } else { pal.text }, Align::Left));
        let q = self.pit(ui.size);
        p.fill(q, 8.0, pal.track);
        if s.win.is_some() {
            return;
        }
        p.icon('\u{E774}', rect(q.x, q.cy() - 26.0, q.w, 24.0), 20.0, pal.dim);
        p.text(tr!("Abrindo o navegador…"), rect(q.x, q.cy() + 4.0, q.w, 20.0), style(13.0, 600, pal.dim, Align::Center));
    }
    /// O quanto os trechos citados aumentam a caixa em que se escreve.
    pub fn tower(&self, size: (f32, f32), side: bool) -> f32 {
        let (m, f) = if side { (self.panel(size), REPLY) } else { (self.main(size), SAY) };
        stack(self.quotes(f).len(), m.h).2
    }
    fn chips(&self, f: usize) -> f32 {
        if self.hint(f).is_empty() { 0.0 } else { 38.0 }
    }
    /// Onde rolam as mensagens.
    pub fn feed(&self, size: (f32, f32)) -> Rect {
        let m = self.main(size);
        rect(m.x + 1.0, m.y + HEAD, m.w - 2.0, (m.h - HEAD - self.say_h[0] - 38.0 - self.chips(SAY)).max(40.0))
    }
    pub fn replies(&self, size: (f32, f32)) -> Option<Rect> {
        self.thread.filter(|_| self.look == Look::Chat)?;
        let m = self.panel(size);
        Some(rect(m.x + 1.0, m.y + HEAD, m.w - 2.0, (m.h - HEAD - self.say_h[1] - 38.0 - self.chips(REPLY)).max(40.0)))
    }
    /// As conversas na ordem em que aparecem: os canais, e depois as diretas.
    pub fn shelf(&self) -> Vec<u32> {
        [false, true].into_iter().flat_map(|direct| self.order(direct)).map(|r| r.id).collect()
    }
    /// Os canais ou as diretas à vista, com as fixadas antes.
    fn order(&self, direct: bool) -> Vec<&Room> {
        let mut v: Vec<&Room> = self.book.rooms.iter().filter(|r| r.direct == direct && self.within(r)).collect();
        v.sort_by_key(|r| !r.fixed);
        v
    }
    /// A parte da lista em que esta conversa está, na ordem em que aparece agora.
    pub fn siblings(&self, room: u32) -> Vec<u32> {
        let direct = self.book.room(room).is_some_and(|r| r.direct);
        self.lines().into_iter().filter_map(|l| match l.0 {
            On::Room(r) if self.book.room(r).is_some_and(|r| r.direct == direct) => Some(r),
            _ => None,
        }).collect()
    }
    /// Onde a linha desta conversa começa, na janela.
    pub fn row(&self, room: u32) -> Option<f32> {
        self.lines().iter().find(|l| l.0 == On::Room(room)).map(|l| BAR + 4.0 + l.1 - self.slide[0])
    }
    /// Cada linha da esquerda, onde começa e a altura dela.
    fn lines(&self) -> Vec<(On, f32, f32)> {
        let (mut v, mut y) = (vec![], 0.0);
        let mut put = |o, h: f32, gap: f32| {
            v.push((o, y, h));
            y += h + gap;
            y
        };
        if !self.book.spaces.is_empty() {
            put(On::Space, 42.0, 0.0);
        }
        for (i, direct) in [false, true].into_iter().enumerate() {
            let y0 = put(On::Head(i as u8), 34.0, 0.0);
            let mut all = self.order(direct);
            if let Some((l, from)) = self.lift.filter(|l| l.moved && !l.off).and_then(|l| Some((l, all.iter().position(|r| r.id == l.room)?))) {
                // A que se arrasta abre lugar onde vai cair: fixada entre as fixadas, e as outras depois.
                let r = all.remove(from);
                let pins = all.iter().filter(|r| r.fixed).count();
                let top = self.lift_top(l) - (BAR + 4.0) + self.slide[0];
                let to = ((top + ROW / 2.0 - y0) / ROW).max(0.0) as usize;
                all.insert(if r.fixed { to.min(pins) } else { to.clamp(pins, all.len()) }, r);
            }
            for r in all {
                put(On::Room(r.id), ROW, 0.0);
            }
            if direct && self.t3 {
                put(On::Bring, 38.0, 0.0);
            }
        }
        if !self.book.rooms.is_empty() {
            put(On::Head(2), 34.0, 0.0);
            self.book.routines.iter().filter(|r| self.book.room(r.room).is_none_or(|r| self.within(r))).for_each(|r| {
                put(On::Routine(r.id), ROW, 0.0);
            });
        }
        v
    }
    fn lift_top(&self, l: Lift) -> f32 {
        l.at.1 - l.grab
    }
    pub fn shelf_rect(&self, (_, h): (f32, f32)) -> Rect {
        rect(PAD, BAR + 4.0, SIDE, h - BAR - 4.0 - PAD)
    }
    pub fn shelf_at(&self, size: (f32, f32), (x, y): (f32, f32)) -> Option<On> {
        let s = self.shelf_rect(size);
        let y = s.contains(x, y).then(|| y - s.y + self.slide[0])?;
        self.lines().into_iter().find(|l| y >= l.1 && y < l.1 + l.2).map(|l| l.0)
    }

    pub fn paint(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        if self.types.is_none() {
            self.types = Types::new(p);
        }
        self.draw_side(p, ui);
        let m = self.main(ui.size);
        if self.look == Look::Agent {
            ui.card(p, m);
            return self.draw_agent(p, ui, m);
        }
        if self.look == Look::Room {
            ui.card(p, m);
            return self.draw_place(p, ui, m);
        }
        if self.look == Look::Routine {
            ui.card(p, m);
            return self.draw_routine(p, ui, m);
        }
        if self.look == Look::Mind {
            ui.card(p, m);
            return self.draw_mind(p, ui, m);
        }
        if self.look == Look::Space {
            ui.card(p, m);
            return self.draw_space(p, ui, m);
        }
        if self.look == Look::Bring {
            ui.card(p, m);
            return self.draw_bring(p, ui, m);
        }
        let Some(room) = self.here().cloned() else {
            ui.card(p, m);
            return self.draw_empty(p, ui, m);
        };
        if !self.shut(ui.size.0) {
            ui.card(p, m);
            self.draw_head(p, ui, m, &room);
            if let Some(s) = self.staged() {
                self.draw_stage(p, ui, m, s);
            } else {
                self.draw_say(p, ui, m, SAY, &room);
                let w = self.feed(ui.size).w;
                self.lay(p, false, w);
            }
        }
        if self.thread.is_some() {
            let m = self.panel(ui.size);
            ui.card(p, m);
            p.text(tr!("Tópico"), rect(m.x + 18.0, m.y + 10.0, m.w - 70.0, 20.0), style(15.0, 700, ui.pal.text, Align::Left));
            p.text(&self.title(&room), rect(m.x + 18.0, m.y + 30.0, m.w - 70.0, 17.0), style(12.0, 450, ui.pal.dim, Align::Left));
            ui.icon(p, rect(m.right() - 46.0, m.y + 12.0, 34.0, 34.0), '\u{E711}', false, tr!("Fechar (Esc)"), Act::CloseThread);
            p.fill(rect(m.x, m.y + HEAD - 1.0, m.w, 1.0), 0.0, ui.pal.line);
            self.draw_say(p, ui, m, REPLY, &room);
            let Some(v) = self.replies(ui.size) else { return };
            self.lay(p, true, v.w);
            self.slack[1] = (self.tall[1] - v.h).max(0.0);
            self.slide[1] = self.slide[1].clamp(0.0, self.slack[1]);
            p.clip(v);
            self.paint_feed(p, ui, true, (v.x, v.y - self.slide[1]), Some(v));
            p.unclip();
        }
    }
    fn draw_side(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        let s = self.shelf_rect(ui.size);
        let v = self.lines();
        let tall = v.last().map_or(0.0, |l| l.1 + l.2);
        self.slack[0] = (tall - s.h).max(0.0);
        self.slide[0] = self.slide[0].clamp(0.0, self.slack[0]);
        let held = self.lift.filter(|l| l.moved && !l.off);
        p.clip(s);
        for (line, y, h) in v {
            let r = rect(s.x, s.y + y - self.slide[0], s.w, h);
            if r.bottom() < s.y || r.y > s.bottom() {
                continue;
            }
            let ok = seen(Some(s), r);
            let q = rect(r.x, r.y + 1.0, r.w, h - 3.0);
            match line {
                On::Head(i) => {
                    let i = i as usize;
                    p.text([tr!("Canais"), tr!("Agentes"), tr!("Rotinas")][i], rect(r.x + 10.0, r.y + 6.0, 150.0, 24.0), style(12.0, 650, pal.dim, Align::Left));
                    if ok && (i == 1 || !self.book.agents.is_empty()) {
                        let tip = [tr!("Novo canal (Ctrl+Shift+N)"), tr!("Novo agente (Ctrl+N)"), tr!("Nova rotina (Ctrl+Shift+R)")][i];
                        ui.icon(p, rect(r.right() - 32.0, r.y + 4.0, 28.0, 28.0), '\u{E710}', false, tip, [Act::NewRoom, Act::NewAgent, Act::NewRoutine][i]);
                    }
                    continue;
                }
                On::Space => {
                    p.fill(q, 11.0, pal.well);
                    p.stroke(q, 11.0, 1.0, pal.line);
                    let s = if self.space.is_empty() { tr!("Todos os espaços") } else { &self.space };
                    p.text(s, rect(q.x + 12.0, q.y, q.w - 60.0, q.h), style(13.0, 650, pal.text, Align::Left));
                    p.icon('\u{E70D}', rect(q.right() - 30.0, q.y, 20.0, q.h), 10.0, pal.dim);
                    // Alguém chama de um espaço que não se vê.
                    if self.book.rooms.iter().any(|r| !self.within(r) && (r.unread > 0 || self.runs.iter().any(|x| x.room == r.id && !x.asks.is_empty()))) {
                        p.circle(q.right() - 40.0, q.cy(), 4.0, pal.accent);
                    }
                    if ok {
                        ui.round(q, 11.0, Act::Spaces);
                    }
                    continue;
                }
                On::Bring => {
                    p.icon('\u{E8B5}', rect(q.x + 8.0, q.y, 30.0, q.h), 13.0, pal.dim);
                    p.text(tr!("Trazer do T3 Code"), rect(q.x + 46.0, q.y, q.w - 50.0, q.h), style(12.5, 550, pal.dim, Align::Left));
                    if ok {
                        ui.hit(q, Act::Bring);
                    }
                    continue;
                }
                On::Routine(id) => {
                    let Some(t) = self.book.routines.iter().find(|t| t.id == id) else { continue };
                    if self.look == Look::Routine && self.routine.id == id {
                        p.fill(q, 12.0, pal.raised);
                    }
                    let c = rect(q.x + 8.0, q.cy() - 15.0, 30.0, 30.0);
                    p.fill(c, 10.0, pal.track);
                    p.icon('\u{E823}', c, 14.0, if t.on { pal.accent } else { pal.faint });
                    p.text(&t.name, rect(q.x + 46.0, q.y + 4.0, q.w - 54.0, 19.0), style(13.5, 550, if t.on { pal.text } else { pal.dim }, Align::Left));
                    let s = when::next(t).filter(|_| t.on).map_or(tr!("desligada").to_string(), |n| format!("{}, {}", date(n, store::now()), clock(n)));
                    let s = if t.on && t.calm > 0 && t.calm >= t.last { format!("{s} · {}", tr!("sem novidade")) } else { s };
                    p.text(&s, rect(q.x + 46.0, q.y + 22.0, q.w - 54.0, 16.0), style(11.5, 450, pal.dim, Align::Left));
                    if ok {
                        ui.hit(q, Act::EditRoutine(id));
                    }
                    continue;
                }
                On::Room(i) if held.is_some_and(|l| l.room == i) => p.fill(q, 12.0, pal.track.alpha(pal.track.a * 0.5)),
                On::Room(i) => {
                    if let Some(r) = self.book.room(i) {
                        self.draw_room(p, ui, r, q, ok);
                    }
                }
            }
        }
        // A que se arrasta vai com o ponteiro, por cima das outras.
        if let Some((l, r)) = held.and_then(|l| Some((l, self.book.room(l.room)?))) {
            let q = rect(s.x, self.lift_top(l).clamp(s.y, (s.bottom() - ROW).max(s.y)) + 1.0, s.w, ROW - 3.0);
            p.fill(q, 12.0, pal.solid);
            self.draw_room(p, ui, r, q, false);
            p.stroke(q, 12.0, 1.2, pal.accent.alpha(0.7));
        }
        p.unclip();
    }
    /// Uma conversa na lista; `ok` se dá para clicar nela.
    fn draw_room(&self, p: &Painter, ui: &mut Ui<Act>, room: &Room, q: Rect, ok: bool) {
        let pal = ui.pal;
        let direct = room.direct;
        let on = room.id == self.room && self.look == Look::Chat;
        if on {
            p.fill(q, 12.0, pal.raised);
        }
        let name = self.title(room);
        let c = rect(q.x + 8.0, q.cy() - 15.0, 30.0, 30.0);
        if direct {
            self.face_of(p, c, room.who.first().copied().unwrap_or(0));
        } else {
            p.fill(c, 10.0, pal.track);
            p.text("#", c, style(15.0, 650, if on { pal.accent } else { pal.dim }, Align::Center));
        }
        let run = self.runs.iter().find(|x| x.room == room.id && !x.ended);
        let asks = self.runs.iter().any(|x| x.room == room.id && !x.asks.is_empty());
        // À direita: quem pede algo vem antes de quem trabalha, e de quantas não se leu.
        let end = if asks || room.unread > 0 { 30.0 } else if run.is_some() { 24.0 } else { 8.0 };
        let end = if room.fixed {
            p.icon('\u{E718}', rect(q.right() - end - 16.0, q.cy() - 9.0, 16.0, 18.0), 10.5, pal.dim);
            end + 20.0
        } else {
            end
        };
        let w = q.w - 46.0 - end;
        let role = room.who.first().and_then(|a| self.book.agent(*a)).filter(|_| direct).map_or("", |a| if room.name.is_empty() { a.role.as_str() } else { a.name.as_str() });
        let calls = self.runs.iter().any(|x| x.room == room.id && !x.ended && x.hand.0 == web::Hand::Call);
        let sub = if asks { tr!("pede a sua permissão") } else if calls { tr!("precisa de você no navegador") } else if run.is_some() { tr!("trabalhando…") } else if !role.is_empty() { role } else { room.last.as_str() };
        let bold = if room.unread > 0 || on { 650 } else { 550 };
        if sub.is_empty() {
            p.text(&name, rect(q.x + 46.0, q.y, w, q.h), style(13.5, bold, pal.text, Align::Left));
        } else {
            p.text(&name, rect(q.x + 46.0, q.y + 4.0, w, 19.0), style(13.5, bold, pal.text, Align::Left));
            p.text(sub, rect(q.x + 46.0, q.y + 22.0, w, 16.0), style(11.5, 450, if asks || calls { pal.warn } else { pal.dim }, Align::Left));
        }
        let b = rect(q.right() - 28.0, q.cy() - 9.0, 18.0, 18.0);
        if asks {
            p.circle(b.cx(), b.cy(), 9.0, pal.warn);
            p.text("!", b, style(12.0, 800, pal.solid.alpha(1.0), Align::Center));
        } else if room.unread > 0 {
            p.fill(b, 9.0, pal.accent);
            p.text(&room.unread.min(99).to_string(), b.inset(-6.0, 0.0), style(11.0, 700, pal.on_accent, Align::Center));
        } else if run.is_some() {
            p.circle(b.cx(), b.cy(), 4.0, pal.good);
        }
        if ok {
            ui.pull(q, 10.0, Act::Room(room.id));
        }
    }
    fn draw_head(&mut self, p: &mut Painter, ui: &mut Ui<Act>, m: Rect, room: &Room) {
        let pal = ui.pal;
        let name = self.title(room);
        let c = rect(m.x + 16.0, m.y + 11.0, 36.0, 36.0);
        let mut x = m.right() - 48.0;
        let edit = |ui: &mut Ui<Act>, x: f32, g, tip, a| ui.icon(p, rect(x, m.y + 12.0, 34.0, 34.0), g, false, tip, a);
        let sub = if let Some(a) = room.who.first().and_then(|a| self.book.agent(*a)).filter(|_| room.direct) {
            face(p, c, &a.name, a.id);
            edit(ui, x, '\u{E70F}', tr!("Editar o agente"), Act::EditAgent(a.id));
            x -= 36.0;
            edit(ui, x, '\u{E8B7}', tr!("Abrir a pasta dele"), Act::OpenFolder(a.id));
            x -= 36.0;
            edit(ui, x, '\u{E82D}', tr!("Ver a memória dele"), Act::Mind(a.id));
            if self.t3 {
                x -= 36.0;
                edit(ui, x, '\u{E8A7}', tr!("Abrir no T3 Code"), Act::ToT3(a.id));
            }
            if a.web != Web::Off {
                x -= 36.0;
                edit(ui, x, '\u{E774}', if self.staged().is_some() { "" } else { tr!("Abrir o navegador dele") }, Act::Browser(a.id));
            }
            let s = [if room.name.is_empty() { &a.role } else { &a.name }, &model(a)].into_iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(" · ");
            if room.link.is_empty() { s } else { format!("{s} · {}", tr!("veio do T3 Code")) }
        } else {
            p.fill(c, 12.0, pal.track);
            p.text("#", c, style(18.0, 650, pal.accent, Align::Center));
            edit(ui, x, '\u{E716}', tr!("Quem está no canal"), Act::EditRoom(room.id));
            self.team(room).iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", ")
        };
        let w = x - m.x - 76.0;
        p.text(&name, rect(m.x + 62.0, m.y + 10.0, w, 21.0), style(15.0, 700, pal.text, Align::Left));
        p.text(&sub, rect(m.x + 62.0, m.y + 31.0, w, 17.0), style(12.0, 450, pal.dim, Align::Left));
        p.fill(rect(m.x, m.y + HEAD - 1.0, m.w, 1.0), 0.0, pal.line);
    }
    /// Onde se escreve, com quem vai responder logo abaixo.
    fn draw_say(&mut self, p: &mut Painter, ui: &mut Ui<Act>, m: Rect, f: usize, room: &Room) {
        let pal = ui.pal;
        let i = (f == REPLY) as usize;
        let s = self.fields[f].string();
        let w = m.w - 24.0 - 14.0 - 82.0;
        let rows = p.shared().kind("", 13.0, 450, true, 20.0).and_then(|k| p.shared().para(&k, &s, w, 0.0)).map_or(1, |l| l.rows + s.ends_with('\n') as usize);
        // Os anexos ficam dentro da caixa, em cima do que se escreve.
        let names: Vec<String> = self.clips(f).iter().map(|p| p.file_name().unwrap_or_default().to_string_lossy().into_owned()).collect();
        let (mut spots, mut at) = (vec![], (0.0f32, 0.0f32));
        for n in &names {
            let q = (p.measure(n, 12.5, 550) + 74.0).min(240.0);
            if at.0 > 0.0 && at.0 + q > m.w - 24.0 - 20.0 {
                at = (0.0, at.1 + 36.0);
            }
            spots.push(rect(at.0, at.1, q, 30.0));
            at.0 += q + 6.0;
        }
        let (skip, each, high) = stack(self.quotes(f).len(), m.h);
        let top = high + if names.is_empty() { 0.0 } else { at.1 + 38.0 };
        self.say_h[i] = rows.clamp(1, 8) as f32 * 20.0 + 22.0 + top;
        let r = rect(m.x + 12.0, m.bottom() - self.say_h[i] - 30.0, m.w - 24.0, self.say_h[i]);
        let on = self.focus == f;
        p.fill(r, 14.0, pal.well);
        p.stroke(r, 14.0, if on { 1.4 } else { 1.0 }, if on { pal.accent.alpha(0.85) } else { pal.line });
        let t = rect(r.x + 14.0, r.y + 11.0 + top, w, r.h - 22.0 - top);
        if s.is_empty() {
            let who = if room.direct { room.who.first().map_or(String::new(), |a| self.name(*a)) } else { self.title(room) };
            let hint = if f == REPLY { tr!("Responder no tópico").to_string() } else if room.direct { if self.book.agents.len() > 1 { tr!("Mensagem para {}, use @ para citar outro agente", who) } else { tr!("Mensagem para {}", who) } } else { tr!("Mensagem em #{}, use @ para chamar alguém", who) };
            p.text(&hint, rect(t.x, t.y, t.w, 20.0), style(13.0, 450, pal.faint, Align::Left));
        }
        let caret = self.areas[f].draw(p, &pal, t, &self.fields[f], on);
        if on {
            ui.caret = caret;
        }
        ui.text(rect(r.x, r.y + top, r.w - 80.0, r.h - top), Act::Field(f));
        for (n, (q, name)) in spots.iter().zip(&names).enumerate() {
            let q = rect(r.x + 10.0 + q.x, r.y + 9.0 + high + q.y, q.w, q.h);
            draw_file(p, &pal, rect(q.x, q.y, q.w, q.h), name);
            ui.icon(p, rect(q.right() - 27.0, q.y + 3.0, 24.0, 24.0), '\u{E711}', false, tr!("Tirar"), Act::Unclip(f, n));
        }
        let mut y = r.y + 9.0;
        if skip > 0 {
            p.text(&tr!("Mais {} acima", skip), rect(r.x + 14.0, y - 2.0, r.w - 28.0, 18.0), style(11.5, 550, pal.dim, Align::Left));
            y += ABOVE;
        }
        for (n, (from, s)) in self.quotes(f).iter().enumerate().skip(skip) {
            let q = rect(r.x + 10.0, y, r.w - 20.0, each);
            y += each + 4.0;
            p.fill(q, 10.0, pal.track);
            p.fill(rect(q.x + 9.0, q.y + 7.0, 3.0, q.h - 14.0), 1.5, pal.accent);
            let (name, w) = (self.name(*from), q.w - 60.0);
            // Num só andar, o trecho vem depois do nome; em dois, embaixo dele.
            let (a, b) = if each < 40.0 {
                let n = (p.measure(&name, 12.0, 650) + 10.0).min(w * 0.35);
                (rect(q.x + 21.0, q.y + 5.0, n - 8.0, 18.0), rect(q.x + 21.0 + n, q.y + 5.0, w - n, 18.0))
            } else {
                (rect(q.x + 21.0, q.y + 3.0, w, 18.0), rect(q.x + 21.0, q.y + 20.0, w, 18.0))
            };
            p.text(&name, a, style(12.0, 650, pal.accent, Align::Left));
            p.text(&trim(s, 240), b, style(12.5, 450, pal.dim, Align::Left));
            ui.icon(p, rect(q.right() - 31.0, q.cy() - 12.0, 24.0, 24.0), '\u{E711}', false, tr!("Não citar"), Act::Unquote(f, n));
        }
        ui.icon(p, rect(r.right() - 72.0, r.bottom() - 36.0, 30.0, 30.0), '\u{E723}', false, tr!("Anexar arquivos (ou arraste e cole aqui)"), Act::Clip(f));
        let b = rect(r.right() - 38.0, r.bottom() - 36.0, 30.0, 30.0);
        let ready = !s.trim().is_empty() || !names.is_empty();
        p.fill(b, 10.0, if ready { pal.accent } else { pal.track });
        p.icon('\u{E74A}', b, 13.0, if ready { pal.on_accent } else { pal.faint });
        ui.push_tip(b, Act::Send(f), tr!("Enviar (Enter)"));
        let thread = if f == REPLY { self.thread.unwrap_or(0) } else { 0 };
        let who = self.aims(f, &s, thread).iter().map(|a| self.name(*a)).collect::<Vec<_>>().join(", ");
        let (mates, far) = self.cited(room, &s);
        let mut notes = vec![];
        if !mates.is_empty() {
            notes.push(tr!("{} fala com: {}", self.title(room), mates.join(", ")));
        }
        notes.extend(far.first().map(|n| tr!("{} é de outro espaço: só o principal fala com ele", n)));
        let note = if !notes.is_empty() { notes.join(" · ") } else if who.is_empty() { tr!("Ninguém neste canal ainda").to_string() } else if room.direct && f == SAY { tr!("Shift+Enter pula a linha").to_string() } else { tr!("Quem responde: {}", who) };
        p.text(&note, rect(r.x + 14.0, r.bottom() + 5.0, r.w - 28.0, 18.0), style(11.5, 450, pal.dim, Align::Left));
        let mut x = r.x;
        for id in self.hint(f) {
            let n = self.name(id);
            let q = rect(x, r.y - 36.0, p.measure(&n, 12.5, 600) + 44.0, 30.0);
            if q.right() > r.right() {
                break;
            }
            p.fill(q, 10.0, if x == r.x { pal.accent.alpha(0.22) } else { pal.track });
            face(p, rect(q.x + 5.0, q.y + 5.0, 20.0, 20.0), &n, id);
            p.text(&n, rect(q.x + 32.0, q.y, q.w - 36.0, q.h), style(12.5, 600, pal.text, Align::Left));
            ui.hit(q, Act::Mention(id));
            x += q.w + 6.0;
        }
    }

    /// Onde começam os balões dos agentes, e a largura do texto nos deles e nos da pessoa.
    fn inner(&self, w: f32, side: bool) -> (f32, f32, f32) {
        let (w, x) = (w.min(COLUMN), if side { 46.0 } else { 58.0 });
        let room = w - x - GAP.0 * 2.0;
        (x, (room - if side { 16.0 } else { 36.0 }).min(WIDE), (room * if side { 0.86 } else { 0.76 }).min(620.0))
    }
    /// Quebra os textos e diz a altura de cada linha da conversa.
    fn lay(&mut self, p: &Painter, side: bool, w: f32) {
        let Some(types) = &self.types else { return };
        let thread = if side { self.thread.unwrap_or(0) } else { 0 };
        let (_, tw, mw) = self.inner(w, side);
        let (mut rows, mut y): (Vec<Row>, f32) = (vec![], 10.0);
        let mut put = |what, h: f32, head| {
            rows.push(Row { what, y, h, head });
            y += h;
        };
        if self.more && !side {
            put(What::More, 44.0, false);
        }
        let (mut pages, mut paras) = (std::mem::take(&mut self.pages), std::mem::take(&mut self.paras));
        let mut page = |key: u64, s: &str, tw: f32| {
            let e = pages.entry((key, side)).or_insert_with(|| Page::new(p, types, s, tw));
            if e.w != tw || e.of != s.len() {
                *e = Page::new(p, types, s, tw);
            }
            e.h
        };
        let mut last: Option<&Msg> = None;
        for (i, m) in self.msgs.iter().enumerate() {
            if !(if side { m.id == thread || m.thread == thread } else { m.thread == 0 }) {
                continue;
            }
            if !side && last.is_none_or(|l| day(l.at) != day(m.at)) {
                put(What::Day(m.at), 38.0, false);
                last = None;
            }
            let head = last.is_none_or(|l| l.from != m.from || m.at - l.at > 300) || m.from != ME || !m.by.is_empty();
            let tw = if m.from == ME { mw } else { tw };
            let body = if m.text.is_empty() { 0.0 } else { page(m.id, &m.text, tw) } + self.group(m.id, &self.shown(m), tw).1.1 + others(m).count() as f32 * FILE;
            let mut h = if head { 30.0 } else { 2.0 } + if body > 0.0 { body + GAP.1 * 2.0 } else { 0.0 };
            if !m.steps.is_empty() {
                h += 26.0 + if self.open.contains(&m.id) { m.steps.iter().map(|s| step_h(p, s, tw)).sum::<f32>() + 4.0 } else { 0.0 };
            }
            h += self.told_h(m.id, &m.chats, tw, &mut page);
            if !side && self.msgs.iter().any(|r| r.thread == m.id) {
                h += 34.0;
            }
            put(What::Msg(i), h + 6.0, head);
            last = Some(m);
        }
        for (i, r) in self.runs.iter().enumerate().filter(|(_, r)| r.room == self.room && r.thread == thread && !r.ended) {
            let mut h = 34.0 + 30.0 + r.steps.iter().rev().take(4).map(|s| step_h(p, &s.1, tw)).sum::<f32>();
            if !r.text.trim().is_empty() {
                h += page(live(r.id), &r.text, tw);
            }
            h += self.told_h(live(r.id), &r.chats, tw, &mut page);
            let pics = self.group(live(r.id), &self.made(r), tw).1.1;
            h += pics + if pics > 0.0 || !r.text.trim().is_empty() { GAP.1 * 2.0 + 4.0 } else { 0.0 };
            h += window(r, tw).map_or(0.0, |v| v.1 + 8.0) + if r.hand.0 == web::Hand::Agent { 0.0 } else { HANDS + 8.0 };
            if let Some(a) = r.asks.first() {
                let e = paras.entry(r.id);
                let made = match e {
                    std::collections::hash_map::Entry::Occupied(o) if o.get().0 == tw => o.into_mut(),
                    e => {
                        let Ok(l) = p.shared().para(&types.code, &a.detail, tw - 48.0, 0.0) else { continue };
                        e.insert_entry((tw, l.rows > LINES, l)).into_mut()
                    }
                };
                let shown = if made.1 && !r.wide { LINES } else { made.2.rows };
                h += 14.0 + 40.0 + if a.why.is_empty() { 0.0 } else { 20.0 } + shown as f32 * 18.0 + 20.0 + if made.1 { 30.0 } else { 0.0 } + 54.0;
            }
            put(What::Live(i), h + 8.0, true);
        }
        for w in self.waits.iter().filter(|w| w.room == self.room && w.thread == thread) {
            put(What::Wait(w.agent), 34.0, false);
        }
        (self.pages, self.paras) = (pages, paras);
        self.rows[side as usize] = rows;
        self.tall[side as usize] = if self.rows[side as usize].is_empty() { 160.0 } else { y + 10.0 };
    }
    /// O tamanho em que uma imagem aparece, sem abrir ela inteira.
    fn pic_size(&self, p: &Path, w: f32) -> (f32, f32) {
        let (a, b) = *self.sizes.borrow_mut().entry(p.into()).or_insert_with(|| {
            let mut h = [0u8; 24];
            let png = std::fs::File::open(p).and_then(|mut f| std::io::Read::read_exact(&mut f, &mut h)).is_ok() && h[1..4] == *b"PNG";
            let n = |i: usize| u32::from_be_bytes([h[i], h[i + 1], h[i + 2], h[i + 3]]).clamp(1, 1 << 16) as f32;
            if png { (n(16), n(20)) } else { Image::load(p).map_or((0.0, 0.0), |i| (i.w as f32, i.h as f32)) }
        });
        if a * b == 0.0 {
            return (w.min(280.0), 44.0);
        }
        let k = (PIC / a.max(b)).min(w / a).min(1.0);
        ((a * k).max(24.0), (b * k).max(24.0))
    }
    fn made(&self, r: &Run) -> Vec<PathBuf> {
        r.pics.iter().map(|n| store::pic(&self.dir, n)).collect()
    }
    /// Onde fica cada imagem de uma mensagem, e o tamanho do grupo. Uma aparece inteira; várias dividem
    /// um quadro, e o que passa de quatro espera a pessoa abrir.
    fn group(&self, id: u64, v: &[PathBuf], w: f32) -> (Vec<Rect>, (f32, f32)) {
        if v.len() < 2 {
            let Some((a, b)) = v.first().map(|n| self.pic_size(n, w)) else { return Default::default() };
            return (vec![rect(0.0, 6.0, a, b)], (a, b + 10.0));
        }
        let w = w.min(PIC);
        let all = v.len() > FEW && self.spread.contains(&id);
        let cols = if all { 3 } else { 2 };
        let cell = |cols: usize| (w - SLIT * (cols - 1) as f32) / cols as f32;
        let (a, b) = (cell(cols), (cell(cols) * 0.7).round());
        // Três: a primeira em cima, de ponta a ponta.
        let lead = v.len() == 3;
        let first = if lead { (w * 0.56).round() + SLIT } else { 0.0 };
        let n = if all { v.len() } else { v.len().min(FEW) };
        let at = |i: usize| match i.checked_sub(lead as usize) {
            None => rect(0.0, 6.0, w, first - SLIT),
            Some(i) => rect((i % cols) as f32 * (a + SLIT), 6.0 + first + (i / cols) as f32 * (b + SLIT), a, b),
        };
        let spots: Vec<Rect> = (0..n).map(at).collect();
        let end = spots.last().map_or(0.0, |r| r.bottom());
        (spots, (w, end + 4.0 + if all { 30.0 } else { 0.0 }))
    }
    #[allow(clippy::too_many_arguments)]
    fn draw_pics(&self, p: &Painter, ui: &mut Ui<Act>, id: u64, v: &[PathBuf], x: f32, y: f32, w: f32, view: Option<Rect>) {
        let (spots, (wide, high)) = self.group(id, v, w);
        let q = if v.len() > 1 { 9.0 } else { 14.0 };
        let rest = v.len() - spots.len();
        for (i, (n, at)) in v.iter().zip(&spots).enumerate() {
            let r = rect(x + at.x, y + at.y, at.w, at.h);
            if !p.sees(r) {
                continue;
            }
            let (w, h) = ((r.w * p.scale).round().max(1.0) as u32, (r.h * p.scale).round().max(1.0) as u32);
            let key = (n.clone(), w, h);
            let mut all = self.pics.borrow_mut();
            if all.len() > 60 && !all.contains_key(&key) {
                // Só as que estão por perto ficam na memória.
                all.clear();
            }
            let pic = all.entry(key).or_insert_with(|| {
                let i = Image::load(n).ok()?;
                // Num grupo, o que sobra da imagem fica de fora do quadro dela.
                let (iw, ih) = (i.w as f32, i.h as f32);
                let k = (iw / r.w).min(ih / r.h);
                let (cw, ch) = ((r.w * k).round().clamp(1.0, iw), (r.h * k).round().clamp(1.0, ih));
                let i = if v.len() > 1 { i.crop(((iw - cw) / 2.0) as i32, ((ih - ch) / 3.0) as i32, cw as i32, ch as i32)? } else { i };
                Some(if w < i.w { i.resize(w, h).ok()? } else { i }.bitmap())
            });
            let more = rest > 0 && i + 1 == spots.len();
            match pic {
                Some(m) => {
                    p.image(m, r, q, 1.0);
                    p.stroke(r, q, 1.0, ui.pal.line);
                    if !more && seen(view, r) {
                        ui.round(r, q, Act::Pic(id, i as u8));
                    }
                }
                None => {
                    p.fill(r, 12.0, ui.pal.track);
                    p.icon('\u{EB9F}', rect(r.x + 10.0, r.y, 24.0, r.h), 14.0, ui.pal.dim);
                    p.text(tr!("A imagem não está mais aqui"), rect(r.x + 42.0, r.y, r.w - 48.0, r.h), style(12.5, 500, ui.pal.dim, Align::Left));
                }
            }
            if more {
                // A que está embaixo do número também conta: ela mal se vê.
                p.fill(r, q, rgb(0).alpha(0.58));
                p.text(&format!("+{}", rest + 1), r, style(26.0, 650, Color::WHITE, Align::Center));
                if seen(view, r) {
                    ui.round(r, q, Act::Spread(id));
                }
            }
            self.spots.borrow_mut().push((view.is_some(), id, i as u8, r));
        }
        if v.len() > FEW && rest == 0 {
            let c = rect(x, y + high - 28.0, wide, 26.0);
            p.text(tr!("Mostrar menos"), c, style(12.5, 600, ui.pal.accent, Align::Center));
            if seen(view, c) {
                ui.round(c, 8.0, Act::Spread(id));
            }
        }
    }
    /// A altura das conversas com colegas de uma mensagem, fechadas ou abertas.
    fn told_h(&self, id: u64, v: &[Chat], tw: f32, page: &mut impl FnMut(u64, &str, f32) -> f32) -> f32 {
        let w = tw.min(TOLD) - 56.0;
        mates(v).into_iter().map(|a| {
            if !self.told.contains(&(id, a)) {
                return PILL;
            }
            let each = v.iter().enumerate().filter(|(_, c)| c.with == a).map(|(i, c)| {
                let said = if c.said.is_empty() { 20.0 } else { page(piece(id, i * 2 + 1), &c.said, w) };
                page(piece(id, i * 2), &c.sent, w) + said + 60.0
            });
            PILL + 12.0 + each.sum::<f32>() + 34.0 + 8.0
        }).sum()
    }
    /// Com quem ele falou enquanto respondia; aberta, mostra o que se disse. Devolve a altura.
    #[allow(clippy::too_many_arguments)]
    fn draw_told(&self, p: &mut Painter, ui: &mut Ui<Act>, (id, from): (u64, u32), v: &[Chat], (x, top, tw): (f32, f32, f32), side: bool, view: Option<Rect>) -> f32 {
        let (pal, mut y) = (ui.pal, top);
        let now = id >> 63 == 1;
        for a in mates(v) {
            let open = self.told.contains(&(id, a));
            let (me, mate) = (self.name(from), self.name(a));
            let silent = v.iter().any(|c| c.with == a && c.said.is_empty());
            let s = match (silent, now) {
                (true, true) => tr!("{} está falando com {}", me, mate),
                (true, false) => tr!("{} escreveu para {}", me, mate),
                _ => tr!("{} conversou com {}", me, mate),
            };
            let c = rect(x, y + 2.0, (p.measure(&s, 12.5, 600) + 74.0).min(tw), PILL - 6.0);
            p.fill(c, 14.0, pal.accent.alpha(if pal.dark { 0.2 } else { 0.13 }));
            face(p, rect(c.x + 21.0, c.y + 5.0, 18.0, 18.0), &mate, a);
            face(p, rect(c.x + 7.0, c.y + 5.0, 18.0, 18.0), &me, from);
            p.text(&s, rect(c.x + 46.0, c.y, c.w - 68.0, c.h), style(12.5, 600, pal.text, Align::Left));
            p.icon(if open { '\u{E70D}' } else { '\u{E76C}' }, rect(c.right() - 23.0, c.y, 16.0, c.h), 9.0, pal.dim);
            if seen(view, c) {
                ui.round(c, 14.0, Act::Told(id, a));
            }
            y += PILL;
            if !open {
                continue;
            }
            let w = tw.min(TOLD);
            let get = |n: usize| self.pages.get(&(piece(id, n), side));
            let mine: Vec<(usize, &Chat)> = v.iter().enumerate().filter(|(_, c)| c.with == a).collect();
            let h = 12.0 + 34.0 + mine.iter().map(|(i, c)| get(i * 2).map_or(0.0, |g| g.h) + if c.said.is_empty() { 20.0 } else { get(i * 2 + 1).map_or(0.0, |g| g.h) } + 60.0).sum::<f32>();
            let b = rect(x, y, w, h);
            p.fill(b, 15.0, pal.track);
            p.stroke(b, 15.0, 1.0, pal.line);
            y += 12.0;
            for (i, c) in mine {
                for (n, who, name, s) in [(i * 2, from, &me, &c.sent), (i * 2 + 1, a, &mate, &c.said)] {
                    face(p, rect(x + 12.0, y, 20.0, 20.0), name, who);
                    p.text(name, rect(x + 42.0, y, w - 56.0, 20.0), style(12.5, 700, pal.text, Align::Left));
                    y += 21.0;
                    let g = get(n).filter(|_| !s.is_empty());
                    if let Some(g) = g {
                        self.wordy(ui, side, piece(id, n), g, (x + 42.0, y), view);
                        g.draw(p, &pal, x + 42.0, y, self.marks(piece(id, n), side), |r, c| if seen(view, r) { ui.round(r, 7.0, Act::Click(piece(id, n), side, c)) });
                    } else {
                        p.text(tr!("Ainda não respondeu"), rect(x + 42.0, y, w - 56.0, 20.0), style(12.5, 450, pal.dim, Align::Left));
                    }
                    y += g.map_or(20.0, |g| g.h) + 9.0;
                }
            }
            if let Some(r) = v.iter().find(|c| c.with == a).map(|c| c.room).filter(|r| self.book.room(*r).is_some()) {
                let s = tr!("Abrir a conversa com {}", mate);
                let c = rect(x + 34.0, y - 1.0, (p.measure(&s, 12.5, 600) + 16.0).min(w - 40.0), 26.0);
                p.text(&s, c, style(12.5, 600, pal.accent, Align::Center));
                if seen(view, c) {
                    ui.round(c, 8.0, Act::Room(r));
                }
            }
            y = b.bottom() + 8.0;
        }
        y - top
    }
    pub fn paint_feed(&self, p: &mut Painter, ui: &mut Ui<Act>, side: bool, (x, y): (f32, f32), view: Option<Rect>) {
        let pal = ui.pal;
        let w = view.map_or(ui.size.0, |v| v.w);
        let (bx, tw, _) = self.inner(w, side);
        let shift = ((w - COLUMN) / 2.0).max(0.0);
        self.spots.borrow_mut().retain(|s| s.0 != side);
        self.words.borrow_mut().retain(|s| s.0 != side);
        if self.rows[side as usize].is_empty() {
            let c = view.unwrap_or(rect(0.0, 0.0, w, 200.0));
            p.icon('\u{E8BD}', rect(c.x, c.y + 60.0, c.w, 40.0), 30.0, pal.faint);
            p.text(tr!("Diga o que precisa, e quem estiver aqui começa"), rect(c.x, c.y + 108.0, c.w, 24.0), style(14.0, 550, pal.dim, Align::Center));
        }
        for r in &self.rows[side as usize] {
            let q = rect(x, y + r.y, w, r.h);
            if !p.sees(q) {
                continue;
            }
            // As conversas ficam numa coluna; o resto vai de ponta a ponta.
            let c = rect(q.x + shift, q.y, q.w - shift * 2.0, q.h);
            match r.what {
                What::More => ui.button(p, rect(q.cx() - 100.0, q.y + 4.0, 200.0, 32.0), tr!("Mostrar as mais antigas"), Tone::Plain, Act::Older),
                What::Day(at) => {
                    let s = date(at, store::now());
                    let t = p.measure(&s, 11.5, 600) + 22.0;
                    p.fill(rect(q.x + 18.0, q.cy(), q.w - 36.0, 1.0), 0.0, pal.line);
                    p.fill(rect(q.cx() - t / 2.0, q.cy() - 11.0, t, 22.0), 11.0, pal.track);
                    p.text(&s, rect(q.cx() - t / 2.0, q.cy() - 11.0, t, 22.0), style(11.5, 600, pal.dim, Align::Center));
                }
                What::Msg(i) => {
                    if let Some(m) = self.msgs.get(i) {
                        self.draw_msg(p, ui, m, r, c, (bx, tw), side, view);
                    }
                }
                What::Live(i) => {
                    if let Some(l) = self.runs.get(i) {
                        self.draw_live(p, ui, l, c, (bx, tw), side, view);
                    }
                }
                What::Wait(a) => {
                    let n = self.name(a);
                    face(p, rect(c.x + bx - 30.0, q.y + 7.0, 20.0, 20.0), &n, a);
                    p.text(&tr!("{} lê isto assim que terminar", n), rect(c.x + bx + 2.0, q.y, tw, q.h), style(12.5, 450, pal.dim, Align::Left));
                }
            }
        }
        self.draw_mark(p, ui, side, w, view);
    }
    /// O texto de um balão se marca com o ponteiro.
    fn wordy(&self, ui: &mut Ui<Act>, side: bool, id: u64, g: &Page, (x, y): (f32, f32), view: Option<Rect>) {
        self.words.borrow_mut().push((side, id, x, y));
        let r = rect(x - GAP.0, y - GAP.1, g.wide + GAP.0 * 2.0, g.h + GAP.1 * 2.0);
        let (top, end) = view.map_or((r.y, r.bottom()), |v| (r.y.max(v.y), r.bottom().min(v.bottom())));
        if end > top {
            ui.text(rect(r.x, top, r.w, end - top), Act::Words(id, side));
        }
    }
    /// O que fazer com o trecho marcado, perto de onde o ponteiro o largou.
    fn draw_mark(&self, p: &Painter, ui: &mut Ui<Act>, side: bool, w: f32, view: Option<Rect>) {
        let Some(m) = self.mark.filter(|m| m.side == side && !self.held && m.from != m.to) else { return };
        let Some((x, y)) = self.words.borrow().iter().find(|s| (s.0, s.1) == (side, m.id)).map(|s| (s.2, s.3)) else { return };
        let Some(g) = self.pages.get(&(m.id, side)) else { return };
        let (Some(a), Some(b)) = (g.line(m.from.min(m.to)), g.line(m.from.max(m.to))) else { return };
        let v = [('\u{E8C8}', tr!("Copiar"), Act::CopyMark), ('\u{E97A}', tr!("Citar"), Act::QuoteMark)];
        let wide: Vec<f32> = v.iter().map(|v| p.measure(v.1, 12.5, 600) + 42.0).collect();
        let all = wide.iter().sum::<f32>() + 8.0;
        let most = view.map_or(self.tall[0], |v| v.bottom());
        // Embaixo de quem marcou descendo; se não cabe, em cima do começo.
        let (at, low) = if m.to > m.from && y + b.bottom() + 40.0 < most { (b, true) } else { (a, false) };
        let left = view.map_or(0.0, |v| v.x);
        let r = rect((x + at.x - all / 2.0).clamp(left + 8.0, (left + w - all - 14.0).max(left + 8.0)), y + if low { at.bottom() + 5.0 } else { at.y - 39.0 }, all, 34.0);
        if !seen(view, r) {
            return;
        }
        p.fill(r, 11.0, ui.pal.solid);
        p.stroke(r, 11.0, 1.0, ui.pal.line);
        let mut x = r.x + 4.0;
        for ((icon, s, a), w) in v.into_iter().zip(wide) {
            let c = rect(x, r.y + 4.0, w, 26.0);
            p.icon(icon, rect(c.x + 8.0, c.y, 18.0, c.h), 12.0, ui.pal.accent);
            p.text(s, rect(c.x + 31.0, c.y, w - 32.0, c.h), style(12.5, 600, ui.pal.text, Align::Left));
            ui.round(c, 8.0, a);
            x += w;
        }
    }
    /// O rosto, o nome e a hora de um agente. Devolve onde a linha acaba.
    fn draw_name(&self, p: &Painter, pal: &Palette, q: Rect, bx: f32, from: u32, right: &str) -> f32 {
        let n = self.name(from);
        let s = bx - 24.0;
        face(p, rect(q.x + bx - s - 10.0, q.y + 8.0, s, s), &n, from);
        let x = q.x + bx + 3.0;
        let (t, w) = (p.measure(&n, 13.0, 700), p.measure(right, 11.5, 450) + 4.0);
        p.text(&n, rect(x, q.y + 6.0, t + 4.0, 20.0), style(13.0, 700, pal.text, Align::Left));
        p.text(right, rect(x + t + 9.0, q.y + 7.0, w, 19.0), style(11.5, 450, pal.dim, Align::Left));
        x + t + 9.0 + w
    }
    #[allow(clippy::too_many_arguments)]
    fn draw_msg(&self, p: &mut Painter, ui: &mut Ui<Act>, m: &Msg, r: &Row, q: Rect, (bx, tw): (f32, f32), side: bool, view: Option<Rect>) {
        let pal = ui.pal;
        let own = m.from == ME;
        let page = self.pages.get(&(m.id, side)).filter(|_| !m.text.is_empty());
        let pics = self.shown(m);
        // O balão tem a largura do que há de mais largo nele.
        let tw = if own { self.inner(q.w, side).2 } else { tw };
        let file = |p: &Painter, n: &str| (p.measure(n, 13.0, 550) + 58.0).min(tw);
        let (_, (pw, ph)) = self.group(m.id, &pics, tw);
        let wide = std::iter::once(pw).chain(others(m).map(|x| file(p, x.1))).fold(page.map_or(0.0, |g| g.wide), f32::max);
        let high = page.map_or(0.0, |g| g.h) + ph + others(m).count() as f32 * FILE;
        let left = if own { q.right() - if side { 14.0 } else { 22.0 } - wide - GAP.0 * 2.0 } else { q.x + bx };
        let right = left + wide + GAP.0 * 2.0;
        let mut y = q.y + if r.head { 30.0 } else { 2.0 };
        let mut end = 0.0;
        if r.head {
            let mut s = if m.by.is_empty() { clock(m.at) } else { format!("{} · {}", clock(m.at), tr!("rotina “{}”", m.by)) };
            if m.state == State::Stopped {
                s += &format!(" · {}", tr!("parado por você"));
            }
            if own {
                p.text(&s, rect(right - 304.0, q.y + 8.0, 300.0, 19.0), style(11.5, 450, pal.dim, Align::Right));
            } else {
                end = self.draw_name(p, &pal, q, bx, m.from, &s);
            }
        }
        if !m.steps.is_empty() {
            let open = self.open.contains(&m.id);
            let n = m.steps.len();
            let mut s = if n == 1 { tr!("1 passo").to_string() } else { tr!("{} passos", n) };
            if m.secs > 0 {
                s += &format!(" · {}", time(m.secs));
            }
            let c = rect(left, y - 1.0, p.measure(&s, 12.0, 550) + 32.0, 22.0);
            p.icon(if open { '\u{E70D}' } else { '\u{E76C}' }, rect(c.x + 1.0, c.y, 16.0, c.h), 9.0, pal.dim);
            p.text(&s, rect(c.x + 20.0, c.y, c.w - 22.0, c.h), style(12.0, 550, pal.dim, Align::Left));
            if seen(view, c) {
                ui.round(c, 8.0, Act::Steps(m.id));
            }
            y += 26.0;
            if open {
                for s in &m.steps {
                    y += draw_step(p, &pal, s, left + 4.0, y, tw);
                }
                y += 4.0;
            }
        }
        y += self.draw_told(p, ui, (m.id, m.from), &m.chats, (left, y, tw), side, view);
        let b = rect(left, y, right - left, high + GAP.1 * 2.0);
        if high > 0.0 {
            p.fill(b, 16.0, if m.state == State::Failed { pal.warn.alpha(0.13) } else if own { pal.accent.alpha(if pal.dark { 0.34 } else { 0.2 }) } else { pal.track });
            let (x, mut y) = (b.x + GAP.0, b.y + GAP.1);
            if let Some(g) = page {
                self.wordy(ui, side, m.id, g, (x, y), view);
                g.draw(p, &pal, x, y, self.marks(m.id, side), |r, c| if seen(view, r) { ui.round(r, 7.0, Act::Click(m.id, side, c)) });
                y += g.h;
            }
            self.draw_pics(p, ui, m.id, &pics, x, y, tw, view);
            y += ph;
            for (i, n) in others(m) {
                let c = rect(x, y + 4.0, file(p, n), FILE - 8.0);
                draw_file(p, &pal, c, n);
                if seen(view, c) {
                    ui.round(c, 11.0, Act::OpenFile(m.id, i as u8));
                }
                y += FILE;
            }
        }
        let all = if side { 0 } else { self.msgs.iter().filter(|r| r.thread == m.id).count() };
        if all > 0 {
            let s = if all == 1 { tr!("1 resposta no tópico").to_string() } else { tr!("{} respostas no tópico", all) };
            let w = p.measure(&s, 12.5, 600) + 44.0;
            let c = rect(if own { right - w } else { left }, b.y + if high > 0.0 { b.h } else { 0.0 } + 5.0, w, 27.0);
            p.fill(c, 9.0, pal.track);
            p.icon('\u{E8BD}', rect(c.x + 8.0, c.y, 18.0, c.h), 12.0, pal.accent);
            p.text(&s, rect(c.x + 32.0, c.y, c.w - 34.0, c.h), style(12.5, 600, pal.accent, Align::Left));
            ui.round(c, 9.0, Act::Thread(m.id));
        }
        if self.over == Some((side, m.id)) {
            // Ao lado da hora de um agente, ou do balão da pessoa.
            let n = if side { 1.0 } else { 2.0 };
            let (x, y) = if own { (left - 30.0 * n - 4.0, b.y + 5.0) } else { (end + 4.0, q.y + 3.0) };
            let c = rect(x + 30.0 * (n - 1.0), y, 28.0, 26.0);
            if seen(view, c) {
                ui.icon(p, c, '\u{E712}', false, tr!("Mais"), Act::MsgMenu(m.id));
                if !side {
                    ui.icon(p, rect(x, y, 28.0, 26.0), '\u{E8BD}', false, tr!("Responder no tópico"), Act::Thread(m.id));
                }
            }
        }
    }
    /// O navegador de quem está trabalhando: o endereço, e a página como ele a vê.
    fn draw_view(&self, p: &Painter, ui: &mut Ui<Act>, l: &Run, r: Rect, view: Option<Rect>) {
        let (Some(v), pal) = (&l.view, ui.pal) else { return };
        if !p.sees(r) {
            return;
        }
        p.fill(r, 12.0, pal.track);
        p.icon('\u{E774}', rect(r.x + 10.0, r.y, 18.0, ADDRESS), 12.0, pal.dim);
        let url = v.url.split_once("://").map_or(v.url.as_str(), |x| x.1).trim_start_matches("www.").trim_end_matches('/');
        let mine = l.hand.0 != web::Hand::Agent;
        let take = tr!("Assumir o controle");
        let tw = if mine { 0.0 } else { p.measure(take, 11.5, 600) + 20.0 };
        p.text(url, rect(r.x + 34.0, r.y, r.w - 78.0 - tw, ADDRESS), style(12.0, 500, pal.text, Align::Left));
        p.icon(if l.big { '\u{E73F}' } else { '\u{E740}' }, rect(r.right() - 32.0, r.y, 24.0, ADDRESS), 11.0, pal.dim);
        let q = rect(r.x + 1.0, r.y + ADDRESS, r.w - 2.0, r.h - ADDRESS - 1.0);
        let (w, h) = ((q.w * p.scale).round() as u32, (q.h * p.scale).round() as u32);
        let mut lens = l.lens.borrow_mut();
        if lens.as_ref().is_none_or(|x| x.0 != w) {
            *lens = Some((w, if w < v.pic.w { v.pic.resize(w.max(1), h.max(1)).map_or_else(|_| v.pic.bitmap(), |i| i.bitmap()) } else { v.pic.bitmap() }));
        }
        if matches!(l.hand.0, web::Hand::Loose | web::Hand::Person) {
            // A última foto não mostra mais onde a página está.
            p.icon('\u{E77B}', rect(q.x, q.cy() - 26.0, q.w, 24.0), 20.0, pal.dim);
            p.text(tr!("O navegador está com você"), rect(q.x, q.cy() + 4.0, q.w, 20.0), style(13.0, 600, pal.dim, Align::Center));
        } else if let Some((_, b)) = &*lens {
            p.image(b, q, 11.0, 1.0);
        }
        p.stroke(r, 12.0, 1.0, pal.line);
        if let Some((x, y)) = v.mark.filter(|_| !mine) {
            // Onde ele clicou.
            let k = q.w / web::SIZE.0;
            let (x, y) = (q.x + x * k, q.y + y * k);
            if q.contains(x, y) {
                p.circle(x, y, 11.0, pal.accent.alpha(0.35));
                p.circle(x, y, 4.0, pal.accent);
            }
        }
        if seen(view, r) {
            ui.push_tip(r, Act::Zoom(l.id), if l.big { tr!("Diminuir") } else { tr!("Aumentar") });
        }
        if !mine {
            let c = rect(r.right() - 38.0 - tw, r.y + (ADDRESS - 22.0) / 2.0, tw, 22.0);
            p.fill(c, 7.0, pal.accent.alpha(0.18));
            p.text(take, c, style(11.5, 600, pal.accent, Align::Center));
            if seen(view, c) {
                ui.round(c, 7.0, Act::Hand(l.id, web::Order::Take));
            }
        }
    }
    /// O aviso de que ele espera a pessoa no navegador, com o que ela pode fazer.
    fn draw_hands(&self, p: &Painter, ui: &mut Ui<Act>, l: &Run, r: Rect, view: Option<Rect>) {
        let pal = ui.pal;
        p.fill(r, 13.0, pal.warn.alpha(0.09));
        p.stroke(r, 13.0, 1.2, pal.warn.alpha(0.55));
        let call = l.hand.0 == web::Hand::Call;
        let all: &[(&str, Tone, web::Order)] = if call { &[(tr!("Agora não"), Tone::Plain, web::Order::No), (tr!("Assumir o controle"), Tone::Accent, web::Order::Take)] } else { &[(tr!("Ver a janela"), Tone::Plain, web::Order::Take), (tr!("Devolver o controle"), Tone::Accent, web::Order::Give)] };
        let w: Vec<f32> = all.iter().map(|b| p.measure(b.0, 13.0, 600) + 26.0).collect();
        let mut x = r.right() - 9.0 - w.iter().sum::<f32>() - 6.0;
        let s = match (&l.hand, call) {
            ((_, why), true) if !why.is_empty() => why.as_str(),
            (_, true) => tr!("Ele precisa de você"),
            _ => tr!("Ele espera você devolver"),
        };
        let tw = x - r.x - 24.0;
        let h = if p.measure(s, 12.5, 550) > tw { 36.0 } else { 18.0 };
        p.text(s, rect(r.x + 14.0, r.cy() - h / 2.0, tw, h), TextStyle { wrap: true, ..style(12.5, 550, pal.text, Align::Left) });
        for ((s, tone, o), w) in all.iter().zip(w) {
            let c = rect(x, r.y + 9.0, w, 32.0);
            if seen(view, c) {
                ui.button(p, c, s, *tone, Act::Hand(l.id, *o));
            }
            x += w + 6.0;
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn draw_live(&self, p: &mut Painter, ui: &mut Ui<Act>, l: &Run, q: Rect, (bx, tw): (f32, f32), side: bool, view: Option<Rect>) {
        let pal = ui.pal;
        self.draw_name(p, &pal, q, bx, l.agent, tr!("agora"));
        let x = q.x + bx;
        let mut y = q.y + 30.0;
        let from = l.steps.len().saturating_sub(4);
        for s in &l.steps[from..] {
            y += draw_step(p, &pal, &s.1, x + 4.0, y, tw);
        }
        let page = self.pages.get(&(live(l.id), side)).filter(|_| !l.text.trim().is_empty());
        let pics = self.made(l);
        let (_, (pw, ph)) = self.group(live(l.id), &pics, tw);
        let high = page.map_or(0.0, |g| g.h) + ph;
        y += self.draw_told(p, ui, (live(l.id), l.agent), &l.chats, (x, y, tw), side, view);
        if high > 0.0 {
            y += 2.0;
            let wide = page.map_or(0.0, |g| g.wide).max(pw);
            p.fill(rect(x, y, wide + GAP.0 * 2.0, high + GAP.1 * 2.0), 16.0, pal.track);
            if let Some(g) = page {
                self.wordy(ui, side, live(l.id), g, (x + GAP.0, y + GAP.1), view);
                g.draw(p, &pal, x + GAP.0, y + GAP.1, self.marks(live(l.id), side), |r, c| if seen(view, r) { ui.round(r, 7.0, Act::Click(live(l.id), side, c)) });
            }
            self.draw_pics(p, ui, live(l.id), &pics, x + GAP.0, y + GAP.1 + page.map_or(0.0, |g| g.h), tw, view);
            y += high + GAP.1 * 2.0 + 2.0;
        }
        if let Some((w, h)) = window(l, tw) {
            self.draw_view(p, ui, l, rect(x, y + 6.0, w, h), view);
            y += h + 8.0;
        }
        if l.hand.0 != web::Hand::Agent {
            self.draw_hands(p, ui, l, rect(x, y + 6.0, tw, HANDS), view);
            y += HANDS + 8.0;
        }
        if let (Some(a), Some((_, long, para))) = (l.asks.first(), self.paras.get(&l.id)) {
            let cut = *long && !l.wide;
            let shown = if cut { LINES as f32 * 18.0 } else { para.height };
            let r = rect(x, y + 6.0, tw, 40.0 + if a.why.is_empty() { 0.0 } else { 20.0 } + shown + 20.0 + if *long { 30.0 } else { 0.0 } + 54.0);
            p.fill(r, 15.0, pal.warn.alpha(0.09));
            p.stroke(r, 15.0, 1.2, pal.warn.alpha(0.55));
            p.icon(glyph(a.kind), rect(r.x + 14.0, r.y + 11.0, 20.0, 20.0), 14.0, pal.warn);
            p.text(&format!("{} {}", self.name(l.agent), wants(a)), rect(r.x + 42.0, r.y + 10.0, r.w - 130.0, 22.0), style(13.5, 650, pal.text, Align::Left));
            if l.asks.len() > 1 {
                p.text(&tr!("e mais {}", l.asks.len() - 1), rect(r.right() - 90.0, r.y + 10.0, 76.0, 22.0), style(12.0, 500, pal.dim, Align::Right));
            }
            let mut cy = r.y + 36.0;
            if !a.why.is_empty() {
                p.text(&a.why, rect(r.x + 42.0, cy - 3.0, r.w - 56.0, 18.0), style(12.5, 450, pal.dim, Align::Left));
                cy += 20.0;
            }
            let b = rect(r.x + 12.0, cy, r.w - 24.0, shown + 20.0);
            p.fill(b, 10.0, pal.well);
            p.clip(rect(b.x, b.y + 10.0, b.w, shown));
            p.para(para, b.x + 12.0, b.y + 10.0, pal.text);
            p.unclip();
            cy = b.bottom() + 6.0;
            if *long {
                let s = if l.wide { tr!("Mostrar menos").to_string() } else { tr!("Há mais: ver as {} linhas", para.rows) };
                let c = rect(b.x, cy, p.measure(&s, 12.5, 600) + 20.0, 24.0);
                p.text(&s, c, style(12.5, 600, pal.accent, Align::Center));
                if seen(view, c) {
                    ui.round(c, 8.0, Act::Wide(l.id));
                }
                cy += 30.0;
            }
            // Quem aprova sem ter visto o fim não sabe o que aprovou.
            let mut bx = r.x + 12.0;
            let lasts = self.book.agent(l.agent).is_some_and(|g| lasting(a, g.leave));
            let edit = lasts || habit(a).is_some();
            let narrow = r.w < 400.0;
            for (s, tone, say) in [(tr!("Permitir"), Tone::Accent, Say::Yes), (match (lasts, narrow) { (true, false) => tr!("Permitir sempre esta ferramenta"), (true, true) => tr!("Sempre esta"), (_, true) => tr!("Sempre aqui"), _ => tr!("Permitir sempre aqui") }, Tone::Plain, Say::Always), (tr!("Negar"), Tone::Plain, Say::No)] {
                if say == Say::Always && !edit {
                    continue;
                }
                let c = rect(bx, cy + 4.0, p.measure(s, 13.0, 600) + 34.0, 34.0);
                if seen(view, c) {
                    ui.button(p, c, s, tone, Act::Answer(l.id, say));
                }
                bx += c.w + 8.0;
            }
            y = r.bottom();
        }
        y += 6.0;
        let free = l.asks.is_empty() && l.hand.0 == web::Hand::Agent;
        let s = if free { tr!("Trabalhando há {}", time(l.start.elapsed().as_secs() as u32)) } else { tr!("Esperando você").to_string() };
        p.circle(x + 5.0, y + 11.0, 4.0, if free { pal.good } else { pal.warn });
        let t = p.measure(&s, 12.0, 500);
        p.text(&s, rect(x + 16.0, y, t + 6.0, 22.0), style(12.0, 500, pal.dim, Align::Left));
        let c = rect(x + t + 30.0, y, p.measure(tr!("Parar"), 12.0, 600) + 20.0, 22.0);
        p.fill(c, 8.0, pal.track);
        p.text(tr!("Parar"), c, style(12.0, 600, pal.text, Align::Center));
        if seen(view, c) {
            ui.round(c, 8.0, Act::Stop(l.id));
        }
    }

    fn draw_empty(&mut self, p: &mut Painter, ui: &mut Ui<Act>, m: Rect) {
        let pal = ui.pal;
        let y = m.cy() - 130.0;
        p.fill(rect(m.cx() - 32.0, y, 64.0, 64.0), 21.0, pal.accent.alpha(0.16));
        p.icon('\u{E902}', rect(m.cx() - 32.0, y, 64.0, 64.0), 27.0, pal.accent);
        p.text(tr!("Monte a sua equipe"), rect(m.x, y + 76.0, m.w, 28.0), style(20.0, 700, pal.text, Align::Center));
        let s = tr!("Cada agente usa o Claude Code ou o Codex que já está neste computador, com a sua conta. As conversas ficam só aqui.");
        p.text(s, rect(m.cx() - 220.0, y + 108.0, 440.0, 44.0), TextStyle { wrap: true, ..style(13.5, 450, pal.dim, Align::Center) });
        ui.button(p, rect(m.cx() - 95.0, y + 168.0, 190.0, 40.0), tr!("Criar o primeiro agente"), Tone::Accent, Act::NewAgent);
        if self.t3 {
            ui.button(p, rect(m.cx() - 95.0, y + 216.0, 190.0, 36.0), tr!("Trazer do T3 Code"), Tone::Plain, Act::Bring);
        }
        if self.have == [false, false] {
            p.text(tr!("Nenhum dos dois está instalado: instale um deles antes."), rect(m.x, y + 262.0, m.w, 20.0), style(12.5, 500, pal.warn, Align::Center));
        }
    }
    fn label(p: &Painter, pal: &Palette, x: f32, y: f32, w: f32, s: &str) {
        p.text(s, rect(x + 3.0, y, w, 17.0), style(12.0, 550, pal.dim, Align::Left));
    }
    fn draw_text(&mut self, p: &mut Painter, ui: &mut Ui<Act>, r: Rect, name: &str, hint: &str) {
        let pal = ui.pal;
        Self::label(p, &pal, r.x, r.y, r.w, name);
        let r = rect(r.x, r.y + 20.0, r.w, r.h - 20.0);
        let on = self.focus == TEXT;
        p.fill(r, 11.0, pal.well);
        p.stroke(r, 11.0, if on { 1.4 } else { 1.0 }, if on { pal.accent.alpha(0.85) } else { pal.line });
        let t = r.inset(12.0, 10.0);
        if self.fields[TEXT].is_empty() {
            p.text(hint, rect(t.x, t.y, t.w, 60.0), TextStyle { wrap: true, ..style(13.0, 450, pal.faint, Align::Left) });
        }
        let caret = self.areas[TEXT].draw(p, &pal, t, &self.fields[TEXT], on);
        if on {
            ui.caret = caret;
        }
        ui.text(r, Act::Field(TEXT));
    }
    fn draw_agent(&mut self, p: &mut Painter, ui: &mut Ui<Act>, m: Rect) {
        let pal = ui.pal;
        let new = self.agent.id == 0;
        p.text(if new { tr!("Novo agente") } else { tr!("Editar o agente") }, rect(m.x + 22.0, m.y + 16.0, 300.0, 28.0), style(19.0, 700, pal.text, Align::Left));
        ui.icon(p, rect(m.right() - 50.0, m.y + 14.0, 34.0, 34.0), '\u{E711}', false, tr!("Fechar (Esc)"), Act::Cancel);
        let gap = 26.0;
        let w = (m.w - 44.0 - gap) / 2.0;
        let (a, b) = (m.x + 22.0, m.x + 22.0 + w + gap);
        let end = m.bottom() - 66.0;
        let mut y = m.y + 62.0;
        for (i, s, hint) in [(NAME, tr!("Nome"), tr!("Como você vai chamar com @")), (ROLE, tr!("O que ele faz"), tr!("Ex.: cuida do site"))] {
            Self::label(p, &pal, a, y, w, s);
            self.left[i] = ui.field(p, rect(a, y + 20.0, w, 38.0), '\0', hint, &self.fields[i], self.focus == i, Act::Field(i));
            y += 70.0;
        }
        self.draw_text(p, ui, rect(a, y, w, end - y - 92.0), tr!("Instruções"), tr!("Como ele deve trabalhar, o que pode decidir e o que deve perguntar antes."));

        let g = &self.agent;
        let y = end - 78.0;
        Self::label(p, &pal, a, y, w, tr!("Navegador próprio"));
        ui.choice(p, rect(a, y + 20.0, w, 36.0), &[(tr!("Sem"), Act::Web(Web::Off)), (tr!("Perguntar"), Act::Web(Web::Ask)), (tr!("Usar sozinho"), Act::Web(Web::Free))], if g.leave == Leave::All && g.web != Web::Off { Web::Free } else { g.web } as usize);
        let s = match g.web {
            Web::Off => tr!("Não abre páginas."),
            _ if g.leave == Leave::Read => tr!("Só abre e lê páginas, como o resto."),
            _ if g.leave == Leave::All => tr!("Usa sem perguntar, como o resto."),
            Web::Ask => tr!("Pergunta antes de clicar ou escrever."),
            Web::Free => tr!("Clica sem perguntar. Bom para rotinas."),
        };
        p.text(s, rect(a + 3.0, y + 59.0, w, 18.0), style(11.5, 450, pal.dim, Align::Left));
        let mut y = m.y + 62.0;
        Self::label(p, &pal, b, y, w, tr!("Programa"));
        let miss = |h: bool, s: &str| if h { s.to_string() } else { format!("{s} ({})", tr!("falta")) };
        let (c, x) = (miss(self.have[0], "Claude Code"), miss(self.have[1], "Codex"));
        ui.choice(p, rect(b, y + 20.0, w, 36.0), &[(&c, Act::Brain(Brain::Claude)), (&x, Act::Brain(Brain::Codex))], (g.brain == Brain::Codex) as usize);
        y += 66.0;
        Self::label(p, &pal, b, y, w, tr!("Modelo"));
        if g.brain == Brain::Claude {
            let v: Vec<(&str, Act)> = MODELS.iter().map(|(k, s)| (if k.is_empty() { tr!("Padrão") } else { *s }, Act::Model(k))).collect();
            ui.choice(p, rect(b, y + 20.0, w, 36.0), &v, MODELS.iter().rposition(|x| g.model.contains(x.0)).unwrap_or(0));
            let fixed = model::version(&g.model);
            let s = match model::family(&g.model) {
                Some(f) if fixed.is_empty() => tr!("Sempre a versão mais nova, hoje a {}", self.versions(f).first().map_or("", |v| v)),
                Some(_) => tr!("Fica na {}, mesmo que saia outra", fixed),
                None if g.used.is_empty() => tr!("O Claude Code escolhe").to_string(),
                None => tr!("O Claude Code escolhe; usou o {}", model::name("", &g.used)),
            };
            let t = p.measure(&s, 11.5, 450) + 8.0;
            p.text(&s, rect(b + 3.0, y + 59.0, w, 18.0), style(11.5, 450, pal.dim, Align::Left));
            if model::family(&g.model).is_some() {
                let c = rect(b + 3.0 + t, y + 56.5, p.measure(tr!("Trocar"), 11.5, 600) + 16.0, 23.0);
                p.text(tr!("Trocar"), c, style(11.5, 600, pal.accent, Align::Center));
                ui.round(c, 8.0, Act::Versions);
            }
        } else {
            let s = if g.model.is_empty() { tr!("O que estiver escolhido no Codex") } else { &g.model };
            p.text(s, rect(b + 3.0, y + 20.0, w, 36.0), style(13.0, 450, pal.text, Align::Left));
            if g.model.is_empty() && !g.used.is_empty() {
                p.text(&tr!("Usou o {}", g.used), rect(b + 3.0, y + 52.0, w, 18.0), style(11.5, 450, pal.dim, Align::Left));
            }
        }
        y += 82.0;
        Self::label(p, &pal, b, y, w, tr!("Quanto ele pensa"));
        let all = ["", "low", "medium", "high"];
        ui.choice(p, rect(b, y + 20.0, w, 36.0), &[(tr!("Padrão"), Act::Effort("")), (tr!("Pouco"), Act::Effort("low")), (tr!("Médio"), Act::Effort("medium")), (tr!("Muito"), Act::Effort("high"))], all.iter().position(|x| *x == g.effort).unwrap_or(0));
        y += 66.0;
        Self::label(p, &pal, b, y, w, tr!("O que ele pode fazer"));
        ui.choice(p, rect(b, y + 20.0, w, 36.0), &[(tr!("Só ler"), Act::Leave(Leave::Read)), (tr!("Perguntar"), Act::Leave(Leave::Ask)), (tr!("Editar"), Act::Leave(Leave::Edit)), (if w < 300.0 { tr!("Tudo") } else { tr!("Acesso total") }, Act::Leave(Leave::All))], g.leave as usize);
        let s = match g.leave {
            Leave::Read => tr!("Lê a pasta e conversa. Não muda nada."),
            Leave::Ask => tr!("Pergunta antes de mudar ou rodar algo."),
            Leave::Edit => tr!("Muda a pasta sozinho; o resto, pergunta."),
            Leave::All => tr!("Faz tudo sem perguntar, até apagar e publicar."),
        };
        p.text(s, rect(b + 3.0, y + 59.0, w, 18.0), style(11.5, 450, if g.leave == Leave::All { pal.warn } else { pal.dim }, Align::Left));
        y += 86.0;
        Self::label(p, &pal, b, y, w, tr!("Pasta em que trabalha"));
        let f = rect(b, y + 20.0, w, 36.0);
        p.fill(f, 11.0, pal.well);
        p.stroke(f, 11.0, 1.0, pal.line);
        p.icon('\u{E8B7}', rect(f.x + 9.0, f.y, 20.0, f.h), 13.0, pal.accent);
        let s = if g.folder.is_empty() { tr!("Uma nova, só dele") } else { &g.folder };
        p.text(s, rect(f.x + 36.0, f.y, f.w - 46.0, f.h), style(12.5, 500, if g.folder.is_empty() { pal.dim } else { pal.text }, Align::Left));
        ui.hit(f, Act::Folder);
        y += 66.0;
        ui.switch(p, b, y + 4.0, g.full, Act::Full);
        p.text(tr!("Usar as suas regras e conectores"), rect(b + 56.0, y - 2.0, w - 56.0, 19.0), style(13.0, 550, pal.text, Align::Left));
        let c = rect(b + 56.0, y + 17.0, w - 56.0, 17.0);
        if g.full && !g.trust.is_empty() {
            let n = g.trust.len();
            let s = if n == 1 { tr!("1 ferramenta sem perguntar").to_string() } else { tr!("{} ferramentas sem perguntar", n) };
            let t = p.measure(&s, 11.5, 450) + 8.0;
            p.text(&s, c, style(11.5, 450, pal.dim, Align::Left));
            let c = rect(c.x + t, c.y - 3.0, p.measure(tr!("Rever"), 11.5, 600) + 16.0, 23.0);
            p.text(tr!("Rever"), c, style(11.5, 600, pal.accent, Align::Center));
            ui.round(c, 8.0, Act::Trusted);
        } else {
            p.text(tr!("Sabe mais, mas gasta mais memória"), c, style(11.5, 450, pal.dim, Align::Left));
        }

        self.draw_end(p, ui, m, new, if new { tr!("Criar agente") } else { tr!("Guardar") }, Act::DropAgent(self.agent.id));
    }
    fn draw_title(&self, p: &Painter, ui: &mut Ui<Act>, m: Rect, s: &str) {
        p.text(s, rect(m.x + 22.0, m.y + 16.0, m.w - 90.0, 28.0), style(19.0, 700, ui.pal.text, Align::Left));
        ui.icon(p, rect(m.right() - 50.0, m.y + 14.0, 34.0, 34.0), '\u{E711}', false, tr!("Fechar (Esc)"), Act::Cancel);
    }
    fn draw_routine(&mut self, p: &mut Painter, ui: &mut Ui<Act>, m: Rect) {
        let pal = ui.pal;
        let new = self.routine.id == 0;
        self.draw_title(p, ui, m, if new { tr!("Nova rotina") } else { tr!("Editar a rotina") });
        let gap = 26.0;
        let w = (m.w - 44.0 - gap) / 2.0;
        let (a, b) = (m.x + 22.0, m.x + 22.0 + w + gap);
        let end = m.bottom() - 66.0;
        let y = m.y + 62.0;
        Self::label(p, &pal, a, y, w, tr!("Nome"));
        self.left[NAME] = ui.field(p, rect(a, y + 20.0, w, 38.0), '\0', tr!("Ex.: resumo da manhã"), &self.fields[NAME], self.focus == NAME, Act::Field(NAME));
        self.draw_text(p, ui, rect(a, y + 70.0, w, end - y - 70.0), tr!("O que fazer"), tr!("O pedido que será mandado na hora marcada. Num canal, use @ para escolher quem faz."));

        let mut y = m.y + 62.0;
        Self::label(p, &pal, b, y, w, tr!("Quando"));
        ui.choice(p, rect(b, y + 20.0, w, 36.0), &[(tr!("Na hora marcada"), Act::Every(0)), (tr!("De tempos em tempos"), Act::Every(60))], (self.routine.every > 0) as usize);
        y += 66.0;
        if self.routine.every == 0 {
            Self::label(p, &pal, b, y, w, tr!("Que horas"));
            self.left[ROLE] = ui.field(p, rect(b, y + 20.0, w, 38.0), '\0', tr!("09:00, ou várias: 09:00, 18:00"), &self.fields[ROLE], self.focus == ROLE, Act::Field(ROLE));
        } else {
            Self::label(p, &pal, b, y, w, tr!("A cada"));
            let all = [(15, "15 min"), (30, "30 min"), (60, "1 h"), (180, "3 h"), (360, "6 h"), (720, "12 h")];
            let v: Vec<(&str, Act)> = all.iter().map(|x| (x.1, Act::Every(x.0))).collect();
            ui.choice(p, rect(b, y + 20.0, w, 36.0), &v, all.iter().position(|x| x.0 == self.routine.every).unwrap_or(2));
        }
        y += 70.0;
        Self::label(p, &pal, b, y, w, tr!("Dias"));
        let names = [tr!("dom"), tr!("seg"), tr!("ter"), tr!("qua"), tr!("qui"), tr!("sex"), tr!("sáb")];
        let step = w / 7.0;
        for (i, n) in names.into_iter().enumerate() {
            let c = rect(b + i as f32 * step, y + 20.0, step - 5.0, 34.0);
            let on = self.routine.days >> i & 1 == 1;
            p.fill(c, 10.0, if on { pal.accent } else { pal.track });
            p.text(n, c, style(12.0, 600, if on { pal.on_accent } else { pal.dim }, Align::Center));
            ui.round(c, 10.0, Act::Day(i as u8));
        }
        y += 66.0;
        Self::label(p, &pal, b, y, w, tr!("Em que conversa"));
        let v = rect(b, y + 20.0, w, end - y - 20.0 - 104.0);
        self.slack[2] = (self.shelf().len() as f32 * 38.0 - v.h).max(0.0);
        self.slide[2] = self.slide[2].clamp(0.0, self.slack[2]);
        p.clip(v);
        for (i, id) in self.shelf().into_iter().enumerate() {
            let q = rect(v.x, v.y + i as f32 * 38.0 - self.slide[2], v.w, 35.0);
            let Some(room) = self.book.room(id).filter(|_| q.bottom() > v.y && q.y < v.bottom()) else { continue };
            let on = self.routine.room == id;
            p.fill(q, 10.0, if on { pal.accent.alpha(0.16) } else { pal.well });
            let c = rect(q.x + 7.0, q.y + 6.0, 23.0, 23.0);
            if room.direct {
                self.face_of(p, c, room.who.first().copied().unwrap_or(0));
            } else {
                p.text("#", c, style(14.0, 650, pal.dim, Align::Center));
            }
            p.text(&self.title(room), rect(q.x + 40.0, q.y, q.w - 76.0, q.h), style(13.0, 550, pal.text, Align::Left));
            if on {
                p.icon('\u{E73E}', rect(q.right() - 32.0, q.y, 24.0, q.h), 12.0, pal.accent);
            }
            if seen(Some(v), q) {
                ui.round(q, 10.0, Act::Place(id));
            }
        }
        p.unclip();
        let y = end - 90.0;
        ui.switch(p, b, y + 4.0, self.routine.quiet, Act::Quiet);
        p.text(tr!("Só falar quando houver novidade"), rect(b + 56.0, y - 2.0, w - 56.0, 19.0), style(13.0, 550, pal.text, Align::Left));
        p.text(tr!("Sem nada novo, ela não aparece na conversa"), rect(b + 56.0, y + 17.0, w - 56.0, 17.0), style(11.5, 450, pal.dim, Align::Left));
        let y = end - 44.0;
        ui.switch(p, b, y + 4.0, boot::on(Self::ABOUT.folder), Act::Boot);
        p.text(tr!("Abrir escondido com o Windows"), rect(b + 56.0, y - 2.0, w - 56.0, 19.0), style(13.0, 550, pal.text, Align::Left));
        p.text(tr!("As rotinas só rodam com o programa aberto"), rect(b + 56.0, y + 17.0, w - 56.0, 17.0), style(11.5, 450, pal.dim, Align::Left));
        self.draw_end(p, ui, m, new, if new { tr!("Criar rotina") } else { tr!("Guardar") }, Act::DropRoutine(self.routine.id));
    }
    fn draw_bring(&mut self, p: &mut Painter, ui: &mut Ui<Act>, m: Rect) {
        let pal = ui.pal;
        self.draw_title(p, ui, m, tr!("Trazer do T3 Code"));
        let (x, w) = (m.x + 22.0, m.w - 44.0);
        p.text(tr!("A conversa continua daqui com a mesma memória. Nada muda no T3 Code."), rect(x, m.y + 44.0, w, 20.0), style(12.5, 450, pal.dim, Align::Left));
        self.left[NAME] = ui.field(p, rect(x, m.y + 74.0, w, 38.0), '\u{E721}', tr!("Procurar por título ou projeto"), &self.fields[NAME], self.focus == NAME, Act::Field(NAME));
        let v = rect(x, m.y + 124.0, w, m.h - 124.0 - 14.0);
        let q = files::plain(&self.fields[NAME].string());
        let all: Vec<usize> = (0..self.talks.len()).filter(|i| files::plain(&format!("{} {}", self.talks[*i].title, self.talks[*i].project)).contains(&q)).collect();
        if all.is_empty() {
            let s = if self.talks.is_empty() { tr!("Nenhuma conversa do Claude Code ou do Codex por lá") } else { tr!("Nada encontrado") };
            p.text(s, rect(v.x, v.y + 40.0, v.w, 24.0), style(13.5, 500, pal.dim, Align::Center));
        }
        self.slack[2] = (all.len() as f32 * 54.0 - v.h).max(0.0);
        self.slide[2] = self.slide[2].clamp(0.0, self.slack[2]);
        p.clip(v);
        for (n, i) in all.into_iter().enumerate() {
            let q = rect(v.x, v.y + n as f32 * 54.0 - self.slide[2], v.w, 50.0);
            if q.bottom() < v.y || q.y > v.bottom() {
                continue;
            }
            let t = &self.talks[i];
            let here = self.book.rooms.iter().any(|r| r.link == t.id);
            p.fill(q, 12.0, pal.well);
            face(p, rect(q.x + 10.0, q.y + 10.0, 30.0, 30.0), &t.project, hash(&t.project));
            p.text(&t.title, rect(q.x + 52.0, q.y + 6.0, q.w - 200.0, 20.0), style(13.5, 600, pal.text, Align::Left));
            p.text(&format!("{} · {}", t.project, brain_name(t.brain)), rect(q.x + 52.0, q.y + 26.0, q.w - 200.0, 17.0), style(11.5, 450, pal.dim, Align::Left));
            let s = if here { tr!("já está aqui").to_string() } else { date(t.at, store::now()) };
            p.text(&s, rect(q.right() - 142.0, q.y, 128.0, q.h), style(12.0, 500, if here { pal.accent } else { pal.dim }, Align::Right));
            if seen(Some(v), q) {
                ui.round(q, 12.0, Act::Talk(i));
            }
        }
        p.unclip();
    }
    /// O que ele guardou: as notas e, depois, as habilidades.
    fn draw_mind(&mut self, p: &mut Painter, ui: &mut Ui<Act>, m: Rect) {
        let pal = ui.pal;
        self.draw_title(p, ui, m, &tr!("Memória de {}", self.name(self.mind.0)));
        let (x, w) = (m.x + 22.0, m.w - 44.0);
        p.text(tr!("Vale em todas as conversas dele. Ele guarda sozinho, e você apaga o que quiser."), rect(x, m.y + 44.0, w, 20.0), style(12.5, 450, pal.dim, Align::Left));
        self.left[NAME] = ui.field(p, rect(x, m.y + 74.0, w, 38.0), '\u{E721}', tr!("Procurar na memória"), &self.fields[NAME], self.focus == NAME, Act::Field(NAME));
        let v = rect(x, m.y + 124.0, w, m.h - 124.0 - 14.0);
        let (notes, skills) = (&self.mind.1, &self.mind.2);
        let text = |i: usize| if i < notes.len() { &notes[i].text } else { &skills[i - notes.len()].when };
        let tw = w - 74.0;
        if self.mind_h.0 != tw {
            self.mind_h = (tw, (0..notes.len() + skills.len()).map(|i| p.height(text(i), 13.0, 450, tw).ceil() + 42.0).collect());
        }
        let q = files::plain(&self.fields[NAME].string());
        let name = |i: usize| if i < notes.len() { kind(&notes[i].kind) } else { &skills[i - notes.len()].name };
        let all: Vec<usize> = (0..self.mind_h.1.len()).filter(|i| q.is_empty() || files::plain(&format!("{} {}", name(*i), text(*i))).contains(&q)).collect();
        if all.is_empty() {
            let s = if self.mind_h.1.is_empty() { tr!("Nada guardado ainda") } else { tr!("Nada encontrado") };
            p.text(s, rect(v.x, v.y + 40.0, v.w, 24.0), style(13.5, 500, pal.dim, Align::Center));
        }
        self.slack[2] = (all.iter().map(|i| self.mind_h.1[*i] + 6.0).sum::<f32>() - v.h).max(0.0);
        self.slide[2] = self.slide[2].clamp(0.0, self.slack[2]);
        p.clip(v);
        let mut y = v.y - self.slide[2];
        for i in all {
            let q = rect(v.x, y, v.w, self.mind_h.1[i]);
            y = q.bottom() + 6.0;
            if q.bottom() < v.y || q.y > v.bottom() {
                continue;
            }
            p.fill(q, 12.0, pal.well);
            let (skill, tip) = (i >= notes.len(), i.wrapping_sub(notes.len()));
            let (head, more) = if skill { (tr!("habilidade · {}", skills[tip].name), String::new()) } else { (kind(&notes[i].kind).to_string(), if notes[i].sure { date(notes[i].at, store::now()) } else { format!("{} · {}", date(notes[i].at, store::now()), tr!("ele concluiu sozinho")) }) };
            p.text(&head, rect(q.x + 14.0, q.y + 9.0, tw, 17.0), style(12.0, 650, pal.accent, Align::Left));
            p.text(&more, rect(q.x + 14.0, q.y + 9.0, tw, 17.0), style(11.5, 450, pal.dim, Align::Right));
            p.text(text(i), rect(q.x + 14.0, q.y + 29.0, tw, q.h - 40.0), TextStyle { wrap: true, ..style(13.0, 450, pal.text, Align::Left) });
            let c = rect(q.right() - 42.0, q.y + 6.0, 32.0, 32.0);
            if seen(Some(v), rect(q.x, q.y + 6.0, q.w, 32.0)) {
                if skill {
                    ui.round(q, 12.0, Act::OpenSkill(tip));
                }
                ui.icon(p, c, '\u{E74D}', false, tr!("Apagar"), if skill { Act::DropSkill(tip) } else { Act::DropNote(notes[i].id) });
            }
        }
        p.unclip();
    }
    fn draw_space(&mut self, p: &mut Painter, ui: &mut Ui<Act>, m: Rect) {
        let new = self.naming.0.is_empty();
        self.draw_title(p, ui, m, if new { tr!("Novo espaço") } else { tr!("Renomear o espaço") });
        let (x, w) = (m.x + 22.0, (m.w - 44.0).min(520.0));
        Self::label(p, &ui.pal, x, m.y + 62.0, w, tr!("Nome do espaço"));
        self.left[NAME] = ui.field(p, rect(x, m.y + 82.0, w, 38.0), '\0', tr!("Ex.: Trabalho"), &self.fields[NAME], self.focus == NAME, Act::Field(NAME));
        p.text(tr!("Cada espaço mostra só os canais, os agentes e as rotinas dele."), rect(x + 3.0, m.y + 128.0, w, 20.0), style(12.5, 450, ui.pal.dim, Align::Left));
        self.draw_end(p, ui, m, true, if new { tr!("Criar espaço") } else { tr!("Guardar") }, Act::Cancel);
    }
    fn draw_end(&self, p: &Painter, ui: &mut Ui<Act>, m: Rect, new: bool, save: &str, drop: Act) {
        let y = m.bottom() - 52.0;
        ui.button(p, rect(m.right() - 22.0 - 140.0, y, 140.0, 38.0), save, Tone::Accent, Act::Save);
        ui.button(p, rect(m.right() - 22.0 - 140.0 - 118.0, y, 110.0, 38.0), tr!("Cancelar"), Tone::Plain, Act::Cancel);
        if !new {
            ui.button(p, rect(m.x + 22.0, y, 110.0, 38.0), tr!("Apagar…"), Tone::Plain, drop);
        }
    }
    fn draw_place(&mut self, p: &mut Painter, ui: &mut Ui<Act>, m: Rect) {
        let pal = ui.pal;
        let new = self.place.id == 0;
        p.text(if new { tr!("Novo canal") } else { tr!("Editar o canal") }, rect(m.x + 22.0, m.y + 16.0, 300.0, 28.0), style(19.0, 700, pal.text, Align::Left));
        ui.icon(p, rect(m.right() - 50.0, m.y + 14.0, 34.0, 34.0), '\u{E711}', false, tr!("Fechar (Esc)"), Act::Cancel);
        let w = (m.w - 44.0).min(520.0);
        let x = m.x + 22.0;
        Self::label(p, &pal, x, m.y + 62.0, w, tr!("Nome do canal"));
        self.left[NAME] = ui.field(p, rect(x, m.y + 82.0, w, 38.0), '\0', tr!("Ex.: site-da-padaria"), &self.fields[NAME], self.focus == NAME, Act::Field(NAME));
        Self::label(p, &pal, x, m.y + 136.0, w, tr!("Quem participa"));
        let v = rect(x, m.y + 158.0, w, m.bottom() - 66.0 - m.y - 158.0);
        self.slack[2] = (self.book.agents.len() as f32 * 50.0 - v.h).max(0.0);
        self.slide[2] = self.slide[2].clamp(0.0, self.slack[2]);
        p.clip(v);
        for (i, a) in self.book.agents.iter().enumerate() {
            let q = rect(v.x, v.y + i as f32 * 50.0 - self.slide[2], v.w, 46.0);
            if q.bottom() < v.y || q.y > v.bottom() {
                continue;
            }
            let on = self.place.who.contains(&a.id);
            p.fill(q, 12.0, if on { pal.accent.alpha(0.14) } else { pal.well });
            face(p, rect(q.x + 9.0, q.y + 8.0, 30.0, 30.0), &a.name, a.id);
            p.text(&a.name, rect(q.x + 50.0, q.y + 5.0, q.w - 100.0, 19.0), style(13.5, 600, pal.text, Align::Left));
            p.text(if a.role.is_empty() { brain_name(a.brain) } else { &a.role }, rect(q.x + 50.0, q.y + 23.0, q.w - 100.0, 17.0), style(11.5, 450, pal.dim, Align::Left));
            let c = rect(q.right() - 36.0, q.cy() - 11.0, 22.0, 22.0);
            p.fill(c, 7.0, if on { pal.accent } else { pal.track });
            if on {
                p.icon('\u{E73E}', c, 12.0, pal.on_accent);
            }
            if seen(Some(v), q) {
                ui.round(q, 12.0, Act::Member(a.id));
            }
        }
        p.unclip();
        self.draw_end(p, ui, m, new, if new { tr!("Criar canal") } else { tr!("Guardar") }, Act::DropRoom(self.place.id));
    }
}
/// O tipo de uma nota, na língua da pessoa.
fn kind(k: &str) -> &str {
    match k {
        "regra" => tr!("regra"),
        "preferência" => tr!("preferência"),
        "decisão" => tr!("decisão"),
        "aprendizado" => tr!("aprendizado"),
        "fato" => tr!("fato"),
        _ => tr!("nota"),
    }
}
/// A altura da linha de um arquivo numa mensagem.
const FILE: f32 = 44.0;
/// Os anexos que não são imagens, com o lugar deles na lista.
fn others(m: &Msg) -> impl Iterator<Item = (usize, &String)> {
    m.files.iter().enumerate().filter(|(_, n)| !store::is_pic(n))
}
fn draw_file(p: &mut Painter, pal: &Palette, r: Rect, name: &str) {
    p.fill(r, 10.0, pal.track);
    p.icon(if store::is_pic(name) { '\u{EB9F}' } else { '\u{E8A5}' }, rect(r.x + 8.0, r.y, 22.0, r.h), 13.0, pal.accent);
    // O fim do nome diz o tipo, então é o meio que some.
    let most = r.w - 44.0 - if r.h < 32.0 { 24.0 } else { 0.0 };
    let mut s = name.to_string();
    let v: Vec<char> = name.chars().collect();
    let mut n = v.len();
    while p.measure(&s, 12.5, 550) > most && n > 12 {
        n -= 1;
        s = v[..n - 9].iter().collect::<String>() + "…" + &v[v.len() - 8..].iter().collect::<String>();
    }
    p.text(&s, rect(r.x + 36.0, r.y, most + 4.0, r.h), style(12.5, 550, pal.text, Align::Left));
}
fn step_h(p: &Painter, s: &Step, w: f32) -> f32 {
    if s.kind == Kind::Say { p.height(&s.text, 12.5, 450, w - 26.0).ceil() + 6.0 } else { 22.0 }
}
fn draw_step(p: &Painter, pal: &Palette, s: &Step, x: f32, y: f32, w: f32) -> f32 {
    let h = step_h(p, s, w);
    p.icon(if s.bad { '\u{E783}' } else { glyph(s.kind) }, rect(x, y, 18.0, 20.0), 11.5, if s.bad { pal.warn } else { pal.dim });
    let t = if s.kind == Kind::Pic && s.text.is_empty() { tr!("Fazendo uma imagem") } else { &s.text };
    p.text(t, rect(x + 26.0, y + 1.0, w - 26.0, h - 2.0), TextStyle { wrap: s.kind == Kind::Say, ..style(12.5, 450, pal.dim, Align::Left) });
    h
}
