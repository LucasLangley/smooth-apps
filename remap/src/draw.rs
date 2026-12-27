//! O desenho da janela: as cinco partes ao lado, e a lista, o formulário ou a escolha de teclas.
use crate::awake;
use crate::book::{Deed, Hot, Snip, Swap};
use crate::engine::{Scope, To};
use crate::form::{self, BODY, EXE, PATH, SHORT};
use crate::key::*;
use crate::{Act, App, Page, AWAKE, FROM, HOTKEYS, INTO, PIN, PINS, SNIPS, SWAPS};
use smooth_base::shell::{Desk, Tone, Ui, BAR, PAD};
use smooth_base::{style, tr};
use smooth_compose::{Align, Painter, TextStyle};
use smooth_shapes::color::{Color, Palette};
use smooth_shapes::{rect, Rect};
use windows::core::Result;

const SIDE: f32 = 200.0;
const ROW: f32 = 58.0;
const GAP: f32 = 8.0;

fn wrap(p: &Painter, s: &str, r: Rect, size: f32, col: Color) {
    p.text(s, r, TextStyle { wrap: true, ..style(size, 400, col, Align::Left) });
}
/// Um atalho desenhado como teclas. Devolve onde termina.
fn caps(p: &Painter, pal: &Palette, s: &str, x: f32, cy: f32, most: f32, on: bool) -> f32 {
    let w = (p.measure(s, 12.5, 600) + 20.0).max(34.0).min(most);
    let r = rect(x, cy - 13.0, w, 26.0);
    p.fill(r, 7.0, pal.raised);
    p.stroke(r, 7.0, 1.0, pal.line);
    p.text(s, r.inset(8.0, 0.0), style(12.5, 600, if on { pal.text } else { pal.faint }, Align::Center));
    r.right()
}
fn first(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}
fn where_text(s: &Scope) -> String {
    match s {
        Scope::All => tr!("Em todos os programas").into(),
        Scope::Only(v) => tr!("Só em {}", v.join(", ")),
        Scope::Except(v) => tr!("Em todos, menos {}", v.join(", ")),
    }
}
/// As teclas da lista, arrumadas em linhas para esta largura. O segundo valor é a altura toda.
fn grid(w: f32) -> (Vec<(Rect, Key)>, Vec<(f32, &'static str)>, f32) {
    let (mut keys, mut heads, mut y) = (vec![], vec![], 0.0);
    for (head, all) in crate::key::all() {
        heads.push((y, head));
        y += 26.0;
        let mut x = 0.0;
        for k in all.into_iter().filter(|k| here(*k)) {
            // Pela conta das letras: a mesma medida ao desenhar e ao rolar.
            let kw = (name(k).chars().count() as f32 * 7.4 + 22.0).clamp(38.0, w);
            if x + kw > w {
                (x, y) = (0.0, y + 40.0);
            }
            keys.push((rect(x, y, kw, 34.0), k));
            x += kw + 6.0;
        }
        y += 50.0;
    }
    (keys, heads, y)
}

impl App {
    fn main(&self, (w, h): (f32, f32)) -> Rect {
        rect(SIDE + PAD * 2.0, BAR + 2.0, w - SIDE - PAD * 3.0, h - BAR - 2.0 - PAD)
    }
    fn alarmed(&self) -> f32 {
        if self.alarm.is_some() && self.page == Page::List { 54.0 } else { 0.0 }
    }
    fn foot(&self) -> f32 {
        if self.tab == SNIPS { 38.0 } else { 24.0 }
    }
    /// A parte que rola, e a altura do que há nela.
    pub fn view(&self, size: (f32, f32)) -> Option<(Rect, f32)> {
        let m = self.main(size);
        match self.page {
            Page::Keys(_) => {
                let r = rect(m.x, m.y + 88.0, m.w + 8.0, m.h - 88.0);
                Some((r, grid(r.w - 8.0).2))
            }
            Page::List if self.tab < PINS && self.rows() > 0 => {
                let top = 58.0 + self.alarmed();
                Some((rect(m.x, m.y + top, m.w + 8.0, m.h - top - self.foot()), self.rows() as f32 * (ROW + GAP)))
            }
            _ => None,
        }
    }
    /// A linha da lista neste ponto da janela.
    pub fn row_at(&self, d: &Desk<Self>, at: (f32, f32)) -> Option<usize> {
        let (v, _) = self.view(d.size)?;
        let i = ((at.1 - v.y + d.unrolled()) / (ROW + GAP)) as usize;
        (v.contains(at.0, at.1) && i < self.rows()).then_some(i)
    }
    /// Rola até a linha aparecer.
    pub fn reveal(&mut self, d: &mut Desk<Self>, i: usize) -> Result<()> {
        d.paint();
        let Some((v, _)) = self.view(d.size) else { return Ok(()) };
        let (y, now) = (i as f32 * (ROW + GAP), d.unrolled());
        let to = now.clamp((y + ROW + GAP - v.h).max(0.0), y.max(0.0));
        let on = d.theme.motion.sink();
        if to != now { d.scroll_to(to, on) } else { Ok(()) }
    }

    pub fn draw_side(&self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (pal, h) = (ui.pal, ui.size.1);
        let tabs = [('\u{E8AB}', tr!("Trocar teclas")), ('\u{E945}', tr!("Atalhos")), ('\u{E8D2}', tr!("Textos rápidos")), ('\u{E718}', tr!("Janela à frente")), ('\u{E706}', tr!("Manter acordado"))];
        for (i, (icon, s)) in tabs.into_iter().enumerate() {
            let r = rect(PAD, BAR + 2.0 + i as f32 * 40.0, SIDE, 36.0);
            let on = i == self.tab;
            if on {
                p.fill(r, 10.0, pal.accent.alpha(0.18));
            }
            p.icon(icon, rect(r.x + 8.0, r.y, 26.0, r.h), 14.0, if on { pal.accent } else { pal.dim });
            let count = match i {
                SWAPS => self.book.swaps.len(),
                HOTKEYS => self.book.hots.len(),
                SNIPS => self.book.snips.len(),
                PINS => self.pins.len(),
                _ => 0,
            };
            p.text(s, rect(r.x + 40.0, r.y, r.w - 74.0, r.h), style(13.0, if on { 600 } else { 500 }, pal.text, Align::Left));
            if count > 0 {
                p.text(&count.to_string(), rect(r.right() - 40.0, r.y, 28.0, r.h), style(11.5, 500, pal.faint, Align::Right));
            } else if i == AWAKE && self.awake.on {
                p.circle(r.right() - 17.0, r.cy(), 4.0, pal.good);
            }
            ui.hit(r, Act::Tab(i));
        }
        let c = rect(PAD, h - PAD - 154.0, SIDE, 154.0);
        ui.card(p, c);
        let on = self.book.on;
        p.text(if on { tr!("Valendo") } else { tr!("Pausado") }, rect(c.x + 14.0, c.y + 12.0, 120.0, 24.0), style(13.5, 650, if on { pal.text } else { pal.warn }, Align::Left));
        ui.switch(p, c.right() - 56.0, c.y + 12.0, on, Act::Master);
        p.text(tr!("Abrir com o Windows"), rect(c.x + 14.0, c.y + 44.0, 130.0, 24.0), style(12.0, 450, pal.dim, Align::Left));
        ui.switch(p, c.right() - 56.0, c.y + 44.0, self.boot, Act::Boot);
        p.fill(rect(c.x + 14.0, c.y + 78.0, c.w - 28.0, 1.0), 0.0, pal.line);
        wrap(p, tr!("Teclado estranho? Ctrl + Alt + Pause, ou os dois Shift por 3 segundos, pausa tudo."), rect(c.x + 14.0, c.y + 86.0, c.w - 28.0, 62.0), 11.5, pal.dim);
    }

    pub fn draw_main(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let m = self.main(ui.size);
        match self.page {
            Page::Form => return self.draw_form(p, ui, m),
            Page::Keys(slot) => return self.draw_keys_head(p, ui, m, slot),
            Page::List => {}
        }
        let pal = ui.pal;
        let mut m = m;
        if let Some(s) = &self.alarm {
            let r = rect(m.x, m.y, m.w, 46.0);
            p.fill(r, 12.0, pal.warn.alpha(0.13));
            p.icon('\u{E7BA}', rect(r.x + 8.0, r.y, 30.0, r.h), 15.0, pal.warn);
            wrap(p, s, rect(r.x + 44.0, r.y + 6.0, r.w - 54.0, 36.0), 12.0, pal.text);
            m = rect(m.x, m.y + self.alarmed(), m.w, m.h - self.alarmed());
        }
        let (title, sub, new) = match self.tab {
            SWAPS => (tr!("Trocar teclas"), tr!("Uma tecla faz o papel de outra, ou de um atalho."), tr!("Nova troca")),
            HOTKEYS => (tr!("Atalhos"), tr!("Abra o que quiser de qualquer lugar."), tr!("Novo atalho")),
            SNIPS => (tr!("Textos rápidos"), tr!("Uma abreviação vira um texto inteiro."), tr!("Novo texto")),
            PINS => (tr!("Janela à frente"), tr!("Prenda uma janela por cima das outras."), ""),
            _ => (tr!("Manter acordado"), tr!("O computador não dorme sozinho."), ""),
        };
        let bw = if new.is_empty() { 0.0 } else { (p.measure(new, 13.0, 600) + 32.0).max(104.0) };
        p.text(title, rect(m.x + 4.0, m.y, m.w - bw - 12.0, 26.0), style(18.0, 650, pal.text, Align::Left));
        p.text(sub, rect(m.x + 4.0, m.y + 26.0, m.w - bw - 12.0, 20.0), style(12.5, 400, pal.dim, Align::Left));
        if bw > 0.0 {
            ui.button(p, rect(m.right() - bw, m.y + 5.0, bw, 36.0), new, Tone::Accent, Act::New);
        }
        let room = rect(m.x, m.y + 58.0, m.w, m.h - 58.0);
        match self.tab {
            PINS => return self.draw_pins(p, ui, room),
            AWAKE => return self.draw_awake(p, ui, room),
            _ => {}
        }
        if self.rows() == 0 {
            let (icon, a, b) = match self.tab {
                SWAPS => ('\u{E8AB}', tr!("Nenhuma troca ainda"), tr!("Por exemplo: Caps Lock vira Esc, ou a tecla Win não faz nada durante um jogo.")),
                HOTKEYS => ('\u{E945}', tr!("Nenhum atalho ainda"), tr!("Por exemplo: Ctrl + Alt + D abre a pasta Documentos.")),
                _ => ('\u{E8D2}', tr!("Nenhum texto ainda"), tr!("Por exemplo: escreva ;fim em qualquer programa e apareça a sua despedida.")),
            };
            let c = rect(room.x, room.y, room.w, room.h - self.foot() - 4.0);
            ui.card(p, c);
            let y = c.cy() - 62.0;
            p.icon(icon, rect(c.x, y, c.w, 40.0), 28.0, pal.faint);
            p.text(a, rect(c.x, y + 48.0, c.w, 24.0), style(15.0, 600, pal.text, Align::Center));
            let w = (c.w - 40.0).min(380.0);
            p.text(b, rect(c.cx() - w / 2.0, y + 74.0, w, 40.0), TextStyle { wrap: true, ..style(12.5, 400, pal.dim, Align::Center) });
        }
        let foot = match self.tab {
            SWAPS => tr!("Programas abertos como administrador não recebem as trocas."),
            HOTKEYS => tr!("Os atalhos valem em qualquer programa."),
            _ => tr!("O que você digita fica só na memória, por instantes, e nunca é gravado. Em campos de senha os textos ficam parados."),
        };
        wrap(p, foot, rect(m.x + 4.0, m.bottom() - self.foot() + 5.0, m.w - 8.0, self.foot() - 4.0), 11.5, pal.dim);
    }

    pub fn draw_view(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (pal, w) = (ui.pal, ui.size.0);
        if let Page::Keys(slot) = self.page {
            let now = if slot == PIN { Some(self.book.pin) } else { self.form.keys[slot] };
            let (keys, heads, _) = grid(w - 8.0);
            for (y, s) in heads {
                p.text(s, rect(4.0, y, w, 20.0), style(12.0, 600, pal.dim, Align::Left));
            }
            for (r, k) in keys {
                let on = now.is_some_and(|c| c.key == k);
                p.fill(r, 9.0, if on { pal.accent.alpha(0.22) } else { pal.card });
                p.stroke(r, 9.0, 1.0, if on { pal.accent } else { pal.line });
                p.text(&name(k), r.inset(4.0, 0.0), style(12.5, 500, pal.text, Align::Center));
                ui.hit(r, Act::Pick(k));
            }
            return;
        }
        for i in 0..self.rows() {
            let r = rect(0.0, i as f32 * (ROW + GAP), w - 8.0, ROW);
            if !p.sees(r) {
                continue;
            }
            ui.card(p, r);
            if self.at == Some(i) {
                p.stroke(r, 16.0, 1.4, pal.accent.alpha(0.8));
            }
            ui.round(r, 16.0, Act::Edit(i));
            let on = match self.tab {
                SWAPS => self.book.swaps[i].on,
                HOTKEYS => self.book.hots[i].on,
                _ => self.book.snips[i].on,
            };
            // O texto para antes dos botões.
            let t = rect(r.x + 14.0, r.y, r.w - 14.0 - 100.0, r.h);
            match self.tab {
                SWAPS => draw_swap(p, &pal, &self.book.swaps[i], t),
                HOTKEYS => draw_hot(p, &pal, &self.book.hots[i], t, self.taken.contains(&i)),
                _ => draw_snip(p, &pal, &self.book.snips[i], t),
            }
            ui.switch(p, r.right() - 90.0, r.cy() - 12.0, on, Act::Toggle(i));
            ui.icon(p, rect(r.right() - 40.0, r.cy() - 16.0, 32.0, 32.0), '\u{E712}', false, tr!("Mais"), Act::More(i));
        }
    }

    /// Um lugar para uma tecla: o que está escolhido, e os dois jeitos de escolher.
    fn draw_slot(&self, p: &Painter, ui: &mut Ui<Act>, r: Rect, now: Option<Chord>, slot: usize) {
        let pal = ui.pal;
        let hears = self.ear == Some(slot);
        let press = if hears { tr!("Cancelar") } else { tr!("Aperte a tecla") };
        let bw = p.measure(tr!("Aperte a tecla"), 13.0, 600).max(p.measure(tr!("Cancelar"), 13.0, 600)) + 28.0;
        let c = rect(r.x, r.y, r.w - bw - 44.0 - 6.0, r.h);
        p.fill(c, 11.0, if hears { pal.accent.alpha(0.14) } else { pal.well });
        p.stroke(c, 11.0, if hears { 1.6 } else { 1.0 }, if hears { pal.accent } else { pal.line });
        match now {
            _ if hears => p.text(tr!("Aperte agora…"), c.inset(12.0, 0.0), style(13.0, 600, pal.accent, Align::Left)),
            Some(k) => {
                caps(p, &pal, &k.shown(), c.x + 7.0, c.cy(), c.w - 14.0, true);
            }
            None => p.text(tr!("Nenhuma"), c.inset(12.0, 0.0), style(13.0, 400, pal.faint, Align::Left)),
        }
        ui.button(p, rect(c.right() + 6.0, r.y, bw, r.h), press, if hears { Tone::Accent } else { Tone::Plain }, if hears { Act::Deaf } else { Act::Listen(slot) });
        ui.icon(p, rect(r.right() - 38.0, r.y, 38.0, r.h), '\u{E8FD}', false, tr!("Escolher na lista"), Act::Keys(slot));
    }

    fn draw_pins(&self, p: &mut Painter, ui: &mut Ui<Act>, r: Rect) {
        let pal = ui.pal;
        let c = rect(r.x, r.y, r.w, 122.0);
        ui.card(p, c);
        p.text(tr!("Atalho que prende e solta a janela da frente"), rect(c.x + 14.0, c.y + 12.0, c.w - 80.0, 24.0), style(13.0, 500, pal.text, Align::Left));
        ui.switch(p, c.right() - 58.0, c.y + 12.0, self.book.pinning, Act::Pinning);
        self.draw_slot(p, ui, rect(c.x + 12.0, c.y + 46.0, c.w - 24.0, 38.0), Some(self.book.pin), PIN);
        let uses = windows_uses(self.book.pin);
        let (s, col) = match uses {
            _ if self.pin_taken => (tr!("Outro programa já usa este atalho: escolha outro.").to_string(), pal.warn),
            Some(u) => (tr!("O Windows usa {} para {}.", self.book.pin.shown(), u), pal.warn),
            None => (tr!("Um contorno mostra que ela está presa.").to_string(), pal.dim),
        };
        p.text(&s, rect(c.x + 14.0, c.y + 92.0, c.w - 28.0, 20.0), style(11.5, 400, col, Align::Left));
        let y = c.bottom() + 14.0;
        if self.pins.is_empty() {
            wrap(p, tr!("Nenhuma janela presa agora. Todas são soltas quando o programa pausa ou fecha."), rect(r.x + 4.0, y, r.w - 8.0, 38.0), 12.5, pal.dim);
            return;
        }
        p.text(tr!("Presas agora"), rect(r.x + 4.0, y, 200.0, 30.0), style(13.0, 650, pal.text, Align::Left));
        if self.pins.len() > 1 {
            let bw = p.measure(tr!("Soltar todas"), 13.0, 600) + 28.0;
            ui.button(p, rect(r.right() - bw, y, bw, 30.0), tr!("Soltar todas"), Tone::Plain, Act::FreeAll);
        }
        for (i, (_, s)) in self.pins.iter().enumerate() {
            let q = rect(r.x, y + 38.0 + i as f32 * 48.0, r.w, 42.0);
            if q.bottom() > r.bottom() {
                break;
            }
            ui.card(p, q);
            p.icon('\u{E718}', rect(q.x + 10.0, q.y, 24.0, q.h), 13.0, pal.accent);
            let bw = p.measure(tr!("Soltar"), 13.0, 600) + 28.0;
            p.text(if s.is_empty() { tr!("Sem título") } else { s }, rect(q.x + 42.0, q.y, q.w - 56.0 - bw, q.h), style(13.0, 500, pal.text, Align::Left));
            ui.button(p, rect(q.right() - bw - 6.0, q.y + 6.0, bw, 30.0), tr!("Soltar"), Tone::Plain, Act::Free(i));
        }
    }

    fn draw_awake(&self, p: &mut Painter, ui: &mut Ui<Act>, r: Rect) {
        let pal = ui.pal;
        let c = rect(r.x, r.y, r.w, 112.0);
        ui.card(p, c);
        let (on, left) = (self.awake.on, self.awake.left(awake::secs()));
        p.fill(rect(c.x + 14.0, c.y + 14.0, 44.0, 44.0), 22.0, if on { pal.accent.alpha(0.2) } else { pal.track });
        p.icon(if on { '\u{E706}' } else { '\u{E708}' }, rect(c.x + 14.0, c.y + 14.0, 44.0, 44.0), 19.0, if on { pal.accent } else { pal.dim });
        let (a, b) = match (on, left) {
            (true, Some(m)) => (tr!("Acordado até {}", awake::clock(m)), tr!("Faltam {}", awake::long(m))),
            (true, None) => (tr!("Acordado até você desligar").to_string(), tr!("O tempo todo, enquanto o programa estiver aberto.").to_string()),
            _ => (tr!("Dorme como sempre").to_string(), tr!("Escolha por quanto tempo e comece.").to_string()),
        };
        p.text(&a, rect(c.x + 70.0, c.y + 15.0, c.w - 84.0, 22.0), style(15.0, 650, pal.text, Align::Left));
        p.text(&b, rect(c.x + 70.0, c.y + 37.0, c.w - 84.0, 20.0), style(12.5, 400, pal.dim, Align::Left));
        let bw = 128.0;
        ui.button(p, rect(c.x + 14.0, c.y + 68.0, bw, 34.0), if on { tr!("Deixar dormir") } else { tr!("Começar") }, if on { Tone::Plain } else { Tone::Accent }, Act::Awake);
        let y = c.bottom() + 16.0;
        p.text(tr!("Por quanto tempo"), rect(r.x + 4.0, y, r.w, 20.0), style(12.5, 500, pal.dim, Align::Left));
        let names: Vec<String> = awake::TIMES.iter().map(|m| if *m == 0 { tr!("Até desligar").into() } else { awake::long(*m as u64) }).collect();
        let all: Vec<(&str, Act)> = names.iter().enumerate().map(|(i, s)| (s.as_str(), Act::Minutes(i))).collect();
        ui.choice(p, rect(r.x, y + 24.0, r.w, 36.0), &all, self.minutes);
        let y = y + 76.0;
        p.text(tr!("Deixar a tela apagar"), rect(r.x + 4.0, y, r.w - 70.0, 24.0), style(13.0, 500, pal.text, Align::Left));
        ui.switch(p, r.right() - 48.0, y, !self.awake.screen, Act::Screen);
        wrap(p, tr!("O computador continua trabalhando com a tela apagada. Fechar a tampa ou mandar dormir ainda faz dormir."), rect(r.x + 4.0, y + 28.0, r.w - 70.0, 38.0), 11.5, pal.dim);
    }

    fn head(&self, p: &Painter, ui: &mut Ui<Act>, m: Rect, s: &str) {
        ui.icon(p, rect(m.x, m.y, 34.0, 34.0), '\u{E72B}', false, tr!("Voltar"), Act::Back);
        p.text(s, rect(m.x + 42.0, m.y, m.w - 50.0, 34.0), style(17.0, 650, ui.pal.text, Align::Left));
    }
    fn draw_keys_head(&self, p: &Painter, ui: &mut Ui<Act>, m: Rect, slot: usize) {
        self.head(p, ui, m, tr!("Escolha a tecla"));
        let pal = ui.pal;
        p.text(tr!("Junto com"), rect(m.x + 4.0, m.y + 44.0, 76.0, 32.0), style(12.5, 500, pal.dim, Align::Left));
        let mut x = m.x + 80.0;
        // Um atalho para qualquer lugar não leva o AltGr.
        for (b, s, _) in MODS.iter().filter(|q| q.0 != GR || self.tab == SWAPS && slot != PIN) {
            let w = p.measure(s, 12.5, 600) + 24.0;
            let r = rect(x, m.y + 44.0, w, 32.0);
            let on = self.mods & b != 0;
            p.fill(r, 9.0, if on { pal.accent } else { pal.track });
            p.text(s, r, style(12.5, 600, if on { pal.on_accent } else { pal.text }, Align::Center));
            ui.hit(r, Act::Mod(*b));
            x += w + 6.0;
        }
    }

    fn draw_form(&mut self, p: &mut Painter, ui: &mut Ui<Act>, m: Rect) {
        let pal = ui.pal;
        let title = match (self.tab, self.form.but.is_some()) {
            (SWAPS, false) => tr!("Nova troca"),
            (SWAPS, true) => tr!("Mudar a troca"),
            (HOTKEYS, false) => tr!("Novo atalho"),
            (HOTKEYS, true) => tr!("Mudar o atalho"),
            (_, false) => tr!("Novo texto"),
            _ => tr!("Mudar o texto"),
        };
        self.head(p, ui, m, title);
        let label = |p: &Painter, s: &str, y: f32| p.text(s, rect(m.x + 4.0, y, m.w - 8.0, 18.0), style(12.0, 500, pal.dim, Align::Left));
        // Embaixo de tudo, o que falta e os botões.
        let foot = m.bottom() - 38.0;
        let y = m.y + 42.0;
        match self.tab {
            SWAPS => {
                label(p, tr!("Quando eu apertar"), y);
                self.draw_slot(p, ui, rect(m.x, y + 20.0, m.w, 36.0), self.form.keys[FROM], FROM);
                let y = y + 66.0;
                label(p, tr!("O computador recebe"), y);
                ui.choice(p, rect(m.x, y + 20.0, m.w, 34.0), &[(tr!("Outra tecla"), Act::Off(false)), (tr!("Nada: tecla desligada"), Act::Off(true))], self.form.off as usize);
                if !self.form.off {
                    self.draw_slot(p, ui, rect(m.x, y + 60.0, m.w, 36.0), self.form.keys[INTO], INTO);
                }
                let y = if self.form.off { y + 64.0 } else { y + 106.0 };
                label(p, tr!("Onde vale"), y);
                ui.choice(p, rect(m.x, y + 20.0, m.w, 34.0), &[(tr!("Em todos"), Act::Scope(0)), (tr!("Só nestes"), Act::Scope(1)), (tr!("Menos nestes"), Act::Scope(2))], self.form.scope);
                let y = y + 60.0;
                if self.form.scope > 0 {
                    let bw = p.measure(tr!("Abertos agora"), 13.0, 600) + 28.0;
                    self.form.left[EXE] = ui.field(p, rect(m.x, y, m.w - bw - 6.0, 36.0), '\u{ECAA}', tr!("jogo.exe; outro.exe"), &self.form.fields[EXE], self.form.focus == EXE, Act::Field(EXE));
                    ui.button(p, rect(m.right() - bw, y, bw, 36.0), tr!("Abertos agora"), Tone::Plain, Act::Programs);
                }
            }
            HOTKEYS => {
                label(p, tr!("Quando eu apertar"), y);
                self.draw_slot(p, ui, rect(m.x, y + 20.0, m.w, 36.0), self.form.keys[FROM], FROM);
                let y = y + 66.0;
                label(p, tr!("O computador"), y);
                ui.choice(p, rect(m.x, y + 20.0, m.w, 34.0), &[(tr!("Abre algo"), Act::Deed(false)), (tr!("Escreve um texto"), Act::Deed(true))], self.form.write as usize);
                let y = y + 62.0;
                if self.form.write {
                    self.draw_body_field(p, ui, rect(m.x, y, m.w, foot - y - 30.0));
                } else {
                    self.form.left[PATH] = ui.field(p, rect(m.x, y, m.w, 38.0), '\u{E8A7}', tr!("Programa, pasta, arquivo ou endereço"), &self.form.fields[PATH], self.form.focus == PATH, Act::Field(PATH));
                    let (a, b) = (tr!("Escolher arquivo"), tr!("Escolher pasta"));
                    let (aw, bw) = (p.measure(a, 13.0, 600) + 28.0, p.measure(b, 13.0, 600) + 28.0);
                    ui.button(p, rect(m.x, y + 46.0, aw, 34.0), a, Tone::Plain, Act::File);
                    ui.button(p, rect(m.x + aw + 8.0, y + 46.0, bw, 34.0), b, Tone::Plain, Act::Dir);
                }
            }
            _ => {
                label(p, tr!("Quando eu escrever"), y);
                self.form.left[SHORT] = ui.field(p, rect(m.x, y + 20.0, m.w.min(240.0), 36.0), '\0', ";fim", &self.form.fields[SHORT], self.form.focus == SHORT, Act::Field(SHORT));
                let y = y + 66.0;
                label(p, tr!("Aparece"), y);
                self.draw_body_field(p, ui, rect(m.x, y + 20.0, m.w, foot - y - 20.0 - 30.0));
            }
        }
        let f = &self.form;
        let (s, col) = if !f.wrong.is_empty() {
            (f.wrong.clone(), pal.bad)
        } else if f.busy {
            (tr!("Outro programa já usa este atalho.").into(), pal.warn)
        } else if let Some(s) = &f.warn {
            (s.clone(), pal.warn)
        } else {
            (String::new(), pal.dim)
        };
        let s = match (self.tab, s.is_empty()) {
            // Só enquanto não há nada mais importante a dizer.
            (HOTKEYS, true) if f.write => tr!("Quebra de linha é um Enter. Ctrl + Enter guarda.").into(),
            (SNIPS, true) => tr!("Quebra de linha é um Enter. Ctrl + Enter guarda.").into(),
            _ => s,
        };
        let bw = 100.0;
        wrap(p, &s, rect(m.x + 4.0, foot - 2.0, m.w - bw * 2.0 - 24.0, 40.0), 12.0, col);
        ui.button(p, rect(m.right() - bw * 2.0 - 8.0, foot, bw, 38.0), tr!("Cancelar"), Tone::Plain, Act::Back);
        ui.button(p, rect(m.right() - bw, foot, bw, 38.0), tr!("Guardar"), Tone::Accent, Act::Save);
    }
    /// O texto de várias linhas e, embaixo, o que se pode pôr nele.
    fn draw_body_field(&mut self, p: &mut Painter, ui: &mut Ui<Act>, r: Rect) {
        let (pal, focus) = (ui.pal, self.form.focus == BODY);
        let b = rect(r.x, r.y, r.w, r.h - 16.0);
        p.fill(b, 11.0, pal.well);
        p.stroke(b, 11.0, if focus { 1.4 } else { 1.0 }, if focus { pal.accent.alpha(0.85) } else { pal.line });
        let t = b.inset(12.0, 8.0);
        if self.form.fields[BODY].is_empty() {
            p.text(tr!("O texto inteiro"), rect(t.x, t.y, t.w, 20.0), style(13.0, 400, pal.faint, Align::Left));
        }
        let caret = self.form.area.draw(p, &pal, t, &self.form.fields[BODY], focus);
        if focus {
            ui.caret = caret;
        }
        ui.text(b, Act::Field(BODY));
        let mut x = r.x;
        for (i, s) in [tr!("Data"), tr!("Hora de agora"), tr!("Copiado"), tr!("Cursor aqui")].into_iter().enumerate() {
            let w = p.measure(s, 12.0, 550) + 32.0;
            let q = rect(x, r.bottom() - 10.0, w, 28.0);
            p.fill(q, 14.0, pal.track);
            p.icon('\u{E710}', rect(q.x + 8.0, q.y, 12.0, q.h), 9.0, pal.dim);
            p.text(s, rect(q.x + 23.0, q.y, w - 28.0, q.h), style(12.0, 550, pal.text, Align::Left));
            ui.round(q, 14.0, Act::Token(i));
            x += w + 6.0;
        }
        debug_assert_eq!(form::TOKENS.len(), 4);
    }
}

fn draw_swap(p: &Painter, pal: &Palette, s: &Swap, t: Rect) {
    let half = (t.w - 34.0) / 2.0;
    let cy = t.y + 20.0;
    let x = caps(p, pal, &s.rule.from.shown(), t.x, cy, half, s.on);
    p.icon('\u{E72A}', rect(x + 6.0, cy - 11.0, 22.0, 22.0), 11.0, pal.dim);
    match s.rule.to {
        To::Off => p.text(tr!("nada"), rect(x + 34.0, cy - 13.0, half, 26.0), style(12.5, 500, pal.dim, Align::Left)),
        To::Press(c) => {
            caps(p, pal, &c.shown(), x + 34.0, cy, t.right() - x - 34.0, s.on);
        }
    }
    p.text(&where_text(&s.rule.scope), rect(t.x + 1.0, t.y + 35.0, t.w, 18.0), style(11.5, 400, pal.dim, Align::Left));
}
fn draw_hot(p: &Painter, pal: &Palette, h: &Hot, t: Rect, taken: bool) {
    let x = caps(p, pal, &h.keys.shown(), t.x, t.y + 20.0, t.w, h.on);
    if taken {
        p.text(tr!("já é de outro programa"), rect(x + 10.0, t.y + 7.0, t.right() - x - 10.0, 26.0), style(11.5, 500, pal.warn, Align::Left));
    }
    let s = match &h.deed {
        Deed::Open(s) => tr!("Abre {}", s),
        Deed::Write(s) => tr!("Escreve “{}”", first(s)),
    };
    p.text(&s, rect(t.x + 1.0, t.y + 35.0, t.w, 18.0), style(11.5, 400, pal.dim, Align::Left));
}
fn draw_snip(p: &Painter, pal: &Palette, s: &Snip, t: Rect) {
    caps(p, pal, &s.short, t.x, t.y + 20.0, t.w, s.on);
    p.text(&first(&s.text), rect(t.x + 1.0, t.y + 35.0, t.w, 18.0), style(11.5, 400, pal.dim, Align::Left));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn teclas_cabem_na_lista() {
        for w in [360.0, 520.0, 1200.0] {
            let (keys, heads, tall) = grid(w);
            assert!(heads.len() == 9 && keys.len() > 100);
            for (i, (a, k)) in keys.iter().enumerate() {
                assert!(a.x >= 0.0 && a.right() <= w + 0.1 && a.bottom() <= tall, "{k:x}");
                assert!(keys[i + 1..].iter().all(|(b, _)| a.right() <= b.x || b.right() <= a.x || a.bottom() <= b.y || b.bottom() <= a.y));
            }
        }
    }
}
