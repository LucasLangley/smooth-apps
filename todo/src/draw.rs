//! O que se vê: as listas à esquerda, as tarefas no meio e os detalhes de uma à direita.
use crate::book::Task;
use crate::time::{self, DAY};
use crate::*;
use smooth_base::style;
use smooth_compose::Align;
use smooth_shapes::color::{Color, Palette};

/// Um pedaço do painel dos detalhes.
#[derive(Clone, Copy, PartialEq)]
enum Part {
    Title,
    Step(usize),
    NewStep,
    Mine,
    Date,
    Month,
    Time,
    Rule,
    List,
    Note,
}
const HEAD: f32 = 50.0;

/// A bolinha de marcar. `v` vai de vazia a feita.
fn tick(p: &Painter, pal: &Palette, x: f32, y: f32, r: f32, v: f32) {
    p.oval(rect(x - r, y - r, r * 2.0, r * 2.0), 1.5, if v > 0.0 { pal.accent } else { pal.faint });
    if v > 0.0 {
        p.circle(x, y, r * v, pal.accent.alpha(v));
        p.icon('\u{E73E}', rect(x - r, y - r, r * 2.0, r * 2.0), r * 1.05, pal.on_accent.alpha(v));
    }
}
fn meet(a: Rect, b: Rect) -> Option<Rect> {
    let (x, y) = (a.x.max(b.x), a.y.max(b.y));
    let r = rect(x, y, a.right().min(b.right()) - x, a.bottom().min(b.bottom()) - y);
    (r.w > 2.0 && r.h > 2.0).then_some(r)
}

impl Todo {
    pub fn draw_bar(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let b = ui.bar;
        ui.icon(p, rect(b.right() - 36.0, b.y, 34.0, 34.0), '\u{E712}', false, tr!("Mais"), Act::More);
    }

    pub fn draw_side(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        let s = self.side(ui.size);
        let f = rect(s.x, s.y, s.w, 38.0);
        self.left[FIND] = ui.field(p, f, '\u{E721}', tr!("Procurar"), &self.fields[FIND], self.focus == FIND, Act::Field(FIND));
        if !self.fields[FIND].is_empty() {
            ui.icon(p, rect(f.right() - 33.0, f.y + 4.0, 30.0, 30.0), '\u{E894}', false, tr!("Limpar"), Act::ClearFind);
        }
        let aim = self.pull.as_ref().filter(|x| x.moved && matches!(x.act, Act::Task(_))).and_then(|x| self.aim(ui.size, x.at));
        let row = |p: &Painter, r: Rect, icon: char, name: &str, n: usize, on: bool, hot: bool| {
            if on {
                p.fill(r, 10.0, pal.raised.alpha(pal.raised.a * 0.8));
            }
            if hot {
                p.fill(r, 10.0, pal.accent.alpha(0.18));
                p.stroke(r, 10.0, 1.5, pal.accent);
            }
            p.icon(icon, rect(r.x + 8.0, r.y, 22.0, r.h), 14.0, if on { pal.accent } else { pal.dim });
            let c = if n > 0 { n.to_string() } else { String::new() };
            let cw = p.measure(&c, 12.0, 500) + 12.0;
            p.text(name, rect(r.x + 38.0, r.y, r.w - 38.0 - cw - 4.0, r.h), style(13.5, if on { 600 } else { 450 }, pal.text, Align::Left));
            p.text(&c, rect(r.right() - cw - 2.0, r.y, cw - 8.0, r.h), style(12.0, 500, pal.dim, Align::Right));
        };
        let find = self.finding();
        for (i, (v, icon, name)) in [(View::Day, '\u{E706}', tr!("Meu dia")), (View::Star, '\u{E734}', tr!("Importantes")), (View::Dates, '\u{E787}', tr!("Com data")), (View::All, '\u{E80F}', tr!("Todas"))].into_iter().enumerate() {
            let r = rect(s.x, s.y + 46.0 + i as f32 * 38.0, s.w, 36.0);
            row(p, r, icon, name, self.open(v), self.view == v && !find, aim == Some(Act::View(v)));
            ui.hit(r, Act::View(v));
        }
        let c = self.shelf(ui.size);
        p.fill(rect(c.x + 8.0, c.y - 8.0, c.w - 16.0, 1.0), 0.0, pal.line);
        self.slack[0] = (self.book.lists.len() as f32 * 38.0 - c.h).max(0.0);
        self.slide[0] = self.slide[0].clamp(0.0, self.slack[0]);
        p.clip(c);
        for i in 0..self.book.lists.len() {
            let r = rect(c.x, c.y + i as f32 * 38.0 - self.slide[0], c.w, 36.0);
            let Some(q) = meet(r, c) else { continue };
            let (id, name) = self.book.lists[i].clone();
            if self.focus == NAME && self.naming == id {
                self.left[NAME] = ui.field(p, r, '\u{E8FD}', tr!("Nome da lista"), &self.fields[NAME], true, Act::Field(NAME));
                continue;
            }
            let act = Act::List(id);
            if self.hover == Some(act) && self.pull.is_none() {
                p.fill(r, 10.0, pal.glow);
            }
            row(p, r, '\u{E8FD}', &name, self.open(View::List(id)), self.view == View::List(id) && !find, aim == Some(act));
            ui.drag(q, act);
        }
        if let Some(x) = self.pull.as_ref().filter(|x| x.moved && matches!(x.act, Act::List(_))) {
            let to = ((x.at.1 - c.y + self.slide[0]) / 38.0).round().clamp(0.0, self.book.lists.len() as f32);
            p.fill(rect(c.x + 6.0, c.y + to * 38.0 - self.slide[0] - 2.5, c.w - 12.0, 3.0), 1.5, pal.accent);
        }
        p.unclip();
        if self.book.lists.is_empty() {
            p.text(tr!("Separe as tarefas em listas"), rect(c.x + 8.0, c.y, c.w - 16.0, 30.0), style(12.0, 400, pal.faint, Align::Left));
        }
        let r = rect(s.x, s.bottom() - 38.0, s.w, 38.0);
        p.fill(r, 11.0, pal.track);
        p.icon('\u{E710}', rect(r.x + 8.0, r.y, 22.0, r.h), 13.0, pal.text);
        p.text(tr!("Lista nova"), rect(r.x + 38.0, r.y, r.w - 46.0, r.h), style(13.0, 550, pal.text, Align::Left));
        // A dica cobriria o nome que se escreve.
        if self.focus == NAME { ui.hit(r, Act::NewList) } else { ui.push_tip(r, Act::NewList, "Ctrl+Shift+N") }
    }

    pub fn draw_main(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (pal, m, today) = (ui.pal, self.main(ui.size), self.today());
        p.text(&self.title(), rect(m.x + 4.0, m.y - 2.0, m.w - 50.0, 30.0), style(22.0, 700, pal.text, Align::Left));
        let (open, _) = self.seen();
        let n = match open.len() {
            0 => tr!("Nada por fazer").to_string(),
            1 => tr!("1 por fazer").into(),
            n => tr!("{} por fazer", n),
        };
        let sub = if self.view == View::Day && !self.finding() { time::long(today, today) } else { n };
        p.text(&sub, rect(m.x + 4.0, m.y + 28.0, m.w - 50.0, 18.0), style(12.5, 450, pal.dim, Align::Left));
        if let (View::List(l), false) = (self.view, self.finding()) {
            ui.icon(p, rect(m.right() - 36.0, m.y, 34.0, 34.0), '\u{E712}', false, tr!("Mais"), Act::ListMenu(l));
        }
        let full = !self.fields[ADD].string().trim().is_empty();
        let bw = if full { p.measure(tr!("Adicionar"), 13.0, 600) + 34.0 } else { 0.0 };
        let f = rect(m.x, m.y + 54.0, m.w - if full { bw + 8.0 } else { 0.0 }, 40.0);
        self.left[ADD] = ui.field(p, f, '\u{E710}', tr!("Nova tarefa, como “pagar luz amanhã”"), &self.fields[ADD], self.focus == ADD, Act::Field(ADD));
        if full {
            ui.button(p, rect(f.right() + 8.0, f.y, bw, 40.0), tr!("Adicionar"), Tone::Accent, Act::Add);
        }
        if self.asking() {
            let s = say(self.found.day.unwrap_or(today), self.found.time, self.found.rule, today);
            let y = f.bottom() + 6.0;
            let w = (p.measure(&s, 12.5, 600) + 66.0).min(m.w);
            let c = rect(m.x, y, w, 30.0);
            p.fill(c, 15.0, pal.accent.alpha(0.18));
            p.icon(if self.found.rule.is_some() { '\u{E8EE}' } else { '\u{E787}' }, rect(c.x + 8.0, y, 22.0, 30.0), 12.5, pal.accent);
            p.text(&s, rect(c.x + 34.0, y, c.w - 64.0, 30.0), style(12.5, 600, pal.text, Align::Left));
            let x = rect(c.right() - 29.0, y + 2.0, 26.0, 26.0);
            p.icon('\u{E8BB}', x, 8.5, pal.dim);
            ui.push_tip(x, Act::Literal, tr!("Não é uma data: deixar como escrevi"));
            p.text(&self.found.text, rect(c.right() + 10.0, y, m.right() - c.right() - 14.0, 30.0), style(12.5, 450, pal.dim, Align::Left));
        }
        if self.lines.is_empty() {
            let v = self.list(ui.size);
            let c = v.center(v.w, 80.0);
            let (icon, s) = if self.finding() { ('\u{E721}', tr!("Nada encontrado")) } else if self.view == View::Day { ('\u{E706}', tr!("Nada para hoje")) } else { ('\u{E73A}', tr!("Nenhuma tarefa aqui")) };
            p.icon(icon, rect(c.x, c.y, c.w, 40.0), 28.0, pal.faint);
            p.text(s, rect(c.x, c.y + 46.0, c.w, 24.0), style(14.0, 500, pal.dim, Align::Center));
        }
    }

    /// O que vai embaixo do nome: desenho, texto, e se é urgente (2) ou de hoje (1).
    pub fn meta(&self, t: &Task, today: i64) -> Vec<(char, String, u8)> {
        let mut v = vec![];
        if let Some(d) = t.done {
            v.push(('\u{E73E}', tr!("Feita: {}", say(d.div_euclid(DAY), Some(d.rem_euclid(DAY)), None, today)), 0));
        } else if let Some(d) = t.day {
            let hot = if t.late(time::now()) { 2 } else { (d == today) as u8 };
            v.push((if t.rule.is_some() { '\u{E8EE}' } else if t.time.is_some() { '\u{EA8F}' } else { '\u{E787}' }, say(d, t.time, t.rule, today), hot));
        }
        if t.done.is_none() && t.mine == Some(today) && self.view != View::Day {
            v.push(('\u{E706}', tr!("Meu dia").into(), 0));
        }
        if let Some(n) = self.name(t.list).filter(|_| self.view != View::List(t.list) || self.finding()) {
            v.push(('\u{E8FD}', n.into(), 0));
        }
        if !t.steps.is_empty() {
            v.push(('\u{E73A}', tr!("{} de {}", t.steps.iter().filter(|s| s.done).count(), t.steps.len()), 0));
        }
        if !t.note.trim().is_empty() {
            v.push(('\u{E70B}', String::new(), 0));
        }
        v
    }
    /// Uma tarefa; `loose` é a que vai com o ponteiro.
    fn draw_task(&self, p: &mut Painter, pal: &Palette, r: Rect, t: &Task, loose: bool) {
        let (today, act) = (self.today(), Act::Task(t.id));
        let on = self.at == Some(t.id);
        let going = !loose && self.pull.as_ref().is_some_and(|x| x.moved && x.act == act);
        let k = if going { 0.35 } else { 1.0 };
        if loose {
            p.fill(r, 12.0, pal.solid);
        }
        p.fill(r, 12.0, pal.card.alpha(pal.card.a * 0.75 * k));
        if self.hover == Some(act) && self.pull.is_none() {
            p.fill(r, 12.0, pal.glow);
        }
        p.stroke(r, 12.0, if on || loose { 1.5 } else { 1.0 }, if on || loose { pal.accent.alpha(0.8 * k) } else { pal.line });
        let v = match (t.done, self.doing) {
            (Some(_), _) => 1.0,
            (_, Some((id, from))) if id == t.id => 1.0 - (1.0 - (from.elapsed().as_secs_f32() / DONE.as_secs_f32()).min(1.0)).powi(3),
            _ => 0.0,
        };
        tick(p, pal, r.x + 24.0, r.cy(), 10.0, v);
        let meta = self.meta(t, today);
        let w = r.w - 46.0 - 44.0;
        let y = if meta.is_empty() { r.cy() - 11.0 } else { r.y + 7.0 };
        let ink = pal.text.alpha(pal.text.a * k * (1.0 - 0.45 * v));
        p.text(&t.text, rect(r.x + 46.0, y, w, 22.0), style(14.0, 500, ink, Align::Left));
        if v > 0.0 {
            p.fill(rect(r.x + 46.0, (y + 11.5).round(), p.measure(&t.text, 14.0, 500).min(w) * v, 1.0), 0.0, ink);
        }
        let (mut x, end) = (r.x + 46.0, r.right() - 44.0);
        for (icon, s, hot) in meta {
            let c = match hot {
                2 => pal.bad,
                1 => pal.accent,
                _ => pal.dim,
            };
            let c = c.alpha(c.a * k);
            if x + 30.0 > end {
                break;
            }
            p.icon(icon, rect(x - 1.0, y + 23.0, 13.0, 17.0), 11.0, c);
            let sw = p.measure(&s, 12.0, 450);
            p.text(&s, rect(x + 16.0, y + 23.0, (sw + 2.0).min(end - x - 16.0), 17.0), style(12.0, 450, c, Align::Left));
            x += sw + if s.is_empty() { 18.0 } else { 30.0 };
        }
        p.icon(if t.star { '\u{E735}' } else { '\u{E734}' }, rect(r.right() - 40.0, r.y, 32.0, r.h), 14.0, if t.star { pal.accent.alpha(k) } else { pal.faint.alpha(pal.faint.a * k) });
    }
    pub fn draw_lines(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (pal, w) = (ui.pal, ui.size.0 - 10.0);
        for (l, y, h) in &self.lines {
            let (y, h) = (*y, *h);
            if !p.sees(rect(0.0, y, w, h)) {
                continue;
            }
            match l {
                Line::Head(s, bad) => p.text(s, rect(4.0, y + 6.0, w - 8.0, 20.0), style(12.5, 650, if *bad { pal.bad } else { pal.dim }, Align::Left)),
                Line::Done(n) => {
                    let s = tr!("Feitas ({})", n);
                    let r = rect(0.0, y + 4.0, p.measure(&s, 13.0, 600) + 42.0, 30.0);
                    p.icon(if self.folded && !self.finding() { '\u{E76C}' } else { '\u{E70D}' }, rect(r.x + 6.0, r.y, 20.0, r.h), 10.0, pal.dim);
                    p.text(&s, rect(r.x + 30.0, r.y, r.w - 30.0, r.h), style(13.0, 600, pal.dim, Align::Left));
                    ui.hit(r, Act::Folded);
                }
                Line::Task(id) => {
                    let Some(t) = self.book.at(*id) else { continue };
                    let r = rect(0.0, y, w, h - 6.0);
                    self.draw_task(p, &pal, r, t, false);
                    ui.drag(r, Act::Task(*id));
                    ui.round(rect(r.x + 8.0, r.cy() - 16.0, 32.0, 32.0), 14.0, Act::Done(*id));
                    ui.hit(rect(r.right() - 40.0, r.cy() - 16.0, 32.0, 32.0), Act::Star(*id));
                }
            }
        }
        let Some(x) = self.pull.as_ref().filter(|x| x.moved) else { return };
        let Act::Task(id) = x.act else { return };
        let (Some(t), aim) = (self.book.at(id), self.aim(self.whole, x.at).is_some()) else { return };
        if self.sortable() && t.done.is_none() && !aim {
            let (_, y) = self.gap(x.y);
            p.fill(rect(4.0, (y - 4.5).max(0.0), w - 8.0, 3.0), 1.5, pal.accent);
        }
        let h = self.lines.iter().find(|l| matches!(l.0, Line::Task(i) if i == id)).map_or(50.0, |l| l.2) - 6.0;
        // Mais estreita, para se ver a linha de onde ela cai.
        self.draw_task(p, &pal, rect(26.0, x.y - h / 2.0, (w * 0.7).max(240.0), h), t, true);
    }

    fn plan(&self, t: &Task, room: f32) -> (Vec<(Part, f32, f32)>, f32) {
        let (mut v, mut y) = (vec![], 0.0);
        let mut put = |a: Part, h: f32| {
            // A última ocupa o que sobrar.
            let h = if a == Part::Note { h.max(room - y) } else { h };
            v.push((a, y, h));
            y += h;
        };
        put(Part::Title, 46.0);
        (0..t.steps.len()).for_each(|i| put(Part::Step(i), 34.0));
        put(Part::NewStep, 50.0);
        if t.day.is_none_or(|d| d > self.today()) {
            put(Part::Mine, 38.0);
        }
        put(Part::Date, 38.0);
        if self.month.is_some() {
            put(Part::Month, 230.0);
        }
        [Part::Time, Part::Rule, Part::List].into_iter().for_each(|a| put(a, 38.0));
        put(Part::Note, 130.0);
        (v, y)
    }
    /// O campo em que se escreve precisa estar à vista.
    pub fn reveal(&mut self) {
        self.bring = true;
    }
    pub fn draw_panel(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        let r = self.details(ui.size);
        let Some(t) = self.at.and_then(|a| self.book.at(a)).cloned() else { return };
        ui.card(p, r);
        ui.still(r, Act::Nothing);
        let v = rect(r.x + 12.0, r.y + HEAD, r.w - 24.0, r.h - HEAD - 12.0);
        let (parts, tall) = self.plan(&t, v.h);
        self.slack[1] = (tall - v.h).max(0.0);
        if std::mem::take(&mut self.bring) {
            let want = match self.focus {
                TITLE => Some(Part::Title),
                STEP => Some(Part::NewStep),
                TIME => Some(Part::Time),
                NOTE => Some(Part::Note),
                _ => None,
            };
            if let Some((_, y, h)) = parts.iter().find(|x| Some(x.0) == want) {
                self.slide[1] = self.slide[1].clamp((y + h - v.h).max(0.0), *y);
            }
        }
        self.slide[1] = self.slide[1].clamp(0.0, self.slack[1]);
        let caret = ui.caret.take();
        p.clip(v.inset(-2.0, 0.0));
        for (a, y, h) in parts {
            let q = rect(v.x, v.y + y - self.slide[1], v.w, h);
            if meet(q, v).is_some() {
                self.draw_part(p, ui, a, q, &t);
            }
        }
        p.unclip();
        // O que passou da borda não pode ser clicado nem ter cursor.
        ui.caret = match ui.caret {
            Some(c) => (c.y > v.y - 4.0 && c.bottom() < v.bottom() + 4.0).then_some(c),
            None => caret,
        };
        ui.still(rect(r.x, r.y, r.w, HEAD), Act::Nothing);
        ui.still(rect(r.x, v.bottom(), r.w, ui.size.1 - v.bottom()), Act::Nothing);
        if self.slack[1] > 0.0 {
            let long = v.h * v.h / tall;
            p.fill(rect(r.right() - 7.0, v.y + (v.h - long) * self.slide[1] / self.slack[1], 4.0, long), 2.0, pal.faint.alpha(pal.faint.a * 0.7));
        }
        let b = |x: f32| rect(x, r.y + 9.0, 32.0, 32.0);
        ui.icon(p, b(r.right() - 42.0), '\u{E8BB}', false, tr!("Fechar os detalhes (Esc)"), Act::Close);
        ui.icon(p, b(r.right() - 76.0), '\u{E74D}', false, tr!("Apagar"), Act::Drop(t.id));
        ui.icon(p, b(r.right() - 110.0), if t.star { '\u{E735}' } else { '\u{E734}' }, t.star, tr!("Importante"), Act::Star(t.id));
        let done = t.done.is_some() || self.doing.is_some_and(|x| x.0 == t.id);
        tick(p, &pal, r.x + 28.0, r.y + 25.0, 10.0, done as u8 as f32);
        let s = if done { tr!("Feita") } else { tr!("Por fazer") };
        let w = (p.measure(s, 13.0, 550) + 48.0).min(r.w - 120.0);
        p.text(s, rect(r.x + 46.0, r.y + 9.0, w - 40.0, 32.0), style(13.0, 550, pal.dim, Align::Left));
        ui.hit(rect(r.x + 10.0, r.y + 9.0, w, 32.0), Act::Done(t.id));
    }
    /// Uma linha que se clica: desenho, texto, e um x que a esvazia.
    #[allow(clippy::too_many_arguments)]
    fn option(&self, p: &Painter, ui: &mut Ui<Act>, q: Rect, icon: char, s: &str, on: bool, col: Color, act: Act, clear: Option<(Act, &'static str)>) {
        let pal = ui.pal;
        let r = rect(q.x, q.y, q.w, q.h - 4.0);
        p.icon(icon, rect(r.x + 6.0, r.y, 22.0, r.h), 14.0, if on { col } else { pal.dim });
        let x = if on { clear } else { None };
        p.text(s, rect(r.x + 38.0, r.y, r.w - 42.0 - if x.is_some() { 32.0 } else { 0.0 }, r.h), style(13.0, if on { 550 } else { 450 }, if on { col } else { pal.dim }, Align::Left));
        ui.hit(r, act);
        if let Some((a, tip)) = x {
            let c = rect(r.right() - 32.0, r.y + 3.0, 28.0, 28.0);
            p.icon('\u{E8BB}', c, 8.5, pal.dim);
            ui.push_tip(c, a, tip);
        }
    }
    fn draw_part(&mut self, p: &mut Painter, ui: &mut Ui<Act>, a: Part, q: Rect, t: &Task) {
        let (pal, today) = (ui.pal, self.today());
        match a {
            Part::Title => {
                let (r, on) = (rect(q.x, q.y, q.w, 38.0), self.focus == TITLE);
                // Parado, o que não cabe acaba em reticências, que um campo não tem.
                let f = if on { &self.fields[TITLE] } else { &Field::default() };
                self.left[TITLE] = ui.field(p, r, '\0', if on { tr!("O que é para fazer") } else { "" }, f, on, Act::Field(TITLE));
                if !on {
                    let x = self.left[TITLE];
                    p.text(&t.text, rect(x, r.y, r.right() - x - 10.0, r.h), style(13.0, 400, pal.text, Align::Left));
                }
            }
            Part::Step(i) => {
                let s = &t.steps[i];
                tick(p, &pal, q.x + 16.0, q.y + 15.0, 7.5, s.done as u8 as f32);
                ui.round(rect(q.x + 2.0, q.y + 1.0, 28.0, 28.0), 14.0, Act::Step(i));
                let r = rect(q.x + 34.0, q.y, q.w - 34.0 - 32.0, 30.0);
                if self.focus == LINE && self.line == i {
                    self.left[LINE] = ui.field(p, r, '\0', "", &self.fields[LINE], true, Act::Field(LINE));
                } else {
                    let ink = if s.done { pal.dim } else { pal.text };
                    p.text(&s.text, rect(r.x + 4.0, r.y, r.w - 8.0, r.h), style(13.0, 450, ink, Align::Left));
                    if s.done {
                        p.fill(rect(r.x + 4.0, (r.cy() + 0.5).round(), p.measure(&s.text, 13.0, 450).min(r.w - 8.0), 1.0), 0.0, ink);
                    }
                    ui.hit(r, Act::EditStep(i));
                }
                let x = rect(q.right() - 30.0, q.y + 1.0, 28.0, 28.0);
                p.icon('\u{E8BB}', x, 8.5, pal.faint);
                ui.push_tip(x, Act::DropStep(i), tr!("Tirar o passo"));
            }
            Part::NewStep => {
                self.left[STEP] = ui.field(p, rect(q.x, q.y + 2.0, q.w, 34.0), '\u{E710}', if t.steps.is_empty() { tr!("Dividir em passos") } else { tr!("Outro passo") }, &self.fields[STEP], self.focus == STEP, Act::Field(STEP));
                p.fill(rect(q.x, q.y + 43.0, q.w, 1.0), 0.0, pal.line);
            }
            Part::Mine => {
                let on = t.mine == Some(today);
                self.option(p, ui, q, '\u{E706}', if on { tr!("Está em Meu dia") } else { tr!("Pôr em Meu dia") }, on, pal.accent, Act::Mine(t.id), Some((Act::Mine(t.id), tr!("Tirar de Meu dia"))));
            }
            Part::Date => {
                let s = t.day.map_or(tr!("Pôr uma data").to_string(), |d| {
                    // "Amanhã" ganha o dia do mês; "25 dez" já o tem.
                    let s = time::short(d, today);
                    if s.starts_with(|c: char| c.is_ascii_digit()) || s.ends_with(|c: char| c.is_ascii_digit()) { s } else { format!("{s}, {}", short_date(d)) }
                });
                self.option(p, ui, q, '\u{E787}', &s, t.day.is_some(), if t.late(time::now()) { pal.bad } else { pal.accent }, Act::Dates(t.id), Some((Act::SetDay(t.id, None), tr!("Tirar a data"))));
            }
            Part::Month => self.draw_month(p, ui, q, t),
            Part::Time => {
                p.icon('\u{EA8F}', rect(q.x + 6.0, q.y, 22.0, q.h - 4.0), 14.0, if t.time.is_some() { pal.accent } else { pal.dim });
                p.text(tr!("Lembrar às"), rect(q.x + 38.0, q.y, q.w - 38.0 - 126.0, q.h - 4.0), style(13.0, if t.time.is_some() { 550 } else { 450 }, if t.time.is_some() { pal.accent } else { pal.dim }, Align::Left));
                let f = rect(q.right() - 122.0, q.y + 1.0, 88.0, 32.0);
                self.left[TIME] = ui.field(p, f, '\0', "14:30", &self.fields[TIME], self.focus == TIME, Act::Field(TIME));
                if t.time.is_some() {
                    let c = rect(q.right() - 32.0, q.y + 3.0, 28.0, 28.0);
                    p.icon('\u{E8BB}', c, 8.5, pal.dim);
                    ui.push_tip(c, Act::NoTime(t.id), tr!("Não lembrar"));
                }
            }
            Part::Rule => self.option(p, ui, q, '\u{E8EE}', rule_name(t.rule), t.rule.is_some(), pal.accent, Act::Rules(t.id), Some((Act::SetRule(t.id, None), tr!("Não repetir")))),
            Part::List => {
                let n = self.name(t.list).map(String::from);
                self.option(p, ui, q, '\u{E8FD}', n.as_deref().unwrap_or(tr!("Nenhuma lista")), n.is_some(), pal.text, Act::Lists(t.id), Some((Act::SetList(t.id, 0), tr!("Tirar da lista"))));
            }
            Part::Note => {
                let r = rect(q.x, q.y + 6.0, q.w, q.h - 6.0);
                let on = self.focus == NOTE;
                p.fill(r, 11.0, pal.well);
                p.stroke(r, 11.0, if on { 1.4 } else { 1.0 }, if on { pal.accent.alpha(0.85) } else { pal.line });
                // Só linhas inteiras.
                let i = rect(r.x + 12.0, r.y + 9.0, r.w - 24.0, ((r.h - 16.0) / 20.0).floor() * 20.0);
                ui.text(r, Act::Field(NOTE));
                let c = self.note.draw(p, &pal, i, &self.fields[NOTE], on);
                if self.fields[NOTE].is_empty() {
                    p.text(tr!("Anotações"), rect(i.x, i.y, i.w, 20.0), style(13.0, 400, pal.faint, Align::Left));
                }
                if on {
                    ui.caret = c;
                }
            }
        }
    }
    fn draw_month(&self, p: &mut Painter, ui: &mut Ui<Act>, q: Rect, t: &Task) {
        let (pal, today, at) = (ui.pal, self.today(), self.month.unwrap_or(0));
        let (y, m, _) = time::civil(at);
        let name = if lang::english() { format!("{} {y}", time::month(m)) } else { format!("{} de {y}", time::month(m)) };
        p.text(&name, rect(q.x + 6.0, q.y, q.w - 76.0, 28.0), style(13.0, 650, pal.text, Align::Left));
        ui.icon(p, rect(q.right() - 62.0, q.y, 28.0, 28.0), '\u{E76B}', false, tr!("Mês anterior"), Act::Turn(-1));
        ui.icon(p, rect(q.right() - 30.0, q.y, 28.0, 28.0), '\u{E76C}', false, tr!("Mês seguinte"), Act::Turn(1));
        let one = time::day(y, m, 1);
        let from = one - (time::weekday(one) - self.first).rem_euclid(7);
        let (cw, ch) = (q.w / 7.0, 28.0);
        for i in 0..7 {
            let s: String = lang::t(time::DAYS[time::weekday(from + i) as usize]).chars().take(1).flat_map(char::to_uppercase).collect();
            p.text(&s, rect(q.x + i as f32 * cw, q.y + 30.0, cw, 18.0), style(11.0, 550, pal.faint, Align::Center));
        }
        for i in 0..42 {
            let d = from + i;
            let (_, dm, k) = time::civil(d);
            let c = rect(q.x + (i % 7) as f32 * cw, q.y + 50.0 + (i / 7) as f32 * ch, cw, ch).center(26.0, 26.0);
            let on = t.day == Some(d);
            if on {
                p.circle(c.cx(), c.cy(), 13.0, pal.accent);
            } else if d == today {
                p.oval(c, 1.4, pal.accent);
            }
            if d == at && !on {
                p.circle(c.cx(), c.cy(), 13.0, pal.raised);
            }
            p.text(&k.to_string(), c, style(12.0, if on || d == today { 700 } else { 500 }, if on { pal.on_accent } else if dm == m { pal.text } else { pal.faint }, Align::Center));
            ui.round(c, 14.0, Act::Pick(d));
        }
    }
}
/// "28 dez", para acompanhar "Amanhã".
fn short_date(d: i64) -> String {
    // Longe de hoje, `short` escreve sempre o dia e o mês; o ano se repete e não faz falta.
    let (y, m, k) = time::civil(d);
    let far = time::day(y, if m > 6 { 1 } else { 12 }, 15);
    let s = time::short(d, far);
    debug_assert!(s.contains(&k.to_string()));
    s
}
