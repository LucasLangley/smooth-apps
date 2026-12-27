//! As telas de comparar.
use crate::diff;
use crate::text::{End, Line, NONE};
use crate::tree::{How, Meta, Pair};
use crate::{name, Act, Compare, Filter, Page, Texts, BAR, FOOT, HEAD, ITEM, LINE, MAP, MID, PAD};
use smooth_base::shell::{Tone, Ui};
use smooth_base::{files, style, tr};
use smooth_compose::painter::Para;
use smooth_compose::{Align, Painter};
use smooth_shapes::color::{Color, Palette};
use smooth_shapes::{rect, Rect};
use std::ops::Range;
use std::rc::Rc;
use std::sync::atomic::Ordering;

/// Linhas mais compridas que isto se desenham aos pedaços.
const LONG: usize = 1200;

fn digits(t: &Texts) -> f32 {
    t.side.iter().map(|s| s.lines.len()).max().unwrap_or(0).max(99).to_string().len() as f32
}
/// A largura de cada texto, e a que sobra para as letras.
fn half(w: f32) -> f32 {
    ((w - 10.0 - MID) / 2.0).floor()
}
fn gutter(t: &Texts, cell: f32) -> f32 {
    digits(t) * cell * 0.9 + 30.0
}
pub fn room(w: f32, t: &Texts, cell: f32) -> f32 {
    half(w) - gutter(t, cell)
}
/// Quantas unidades de UTF-16 há até este byte.
fn units(s: &str, to: usize) -> usize {
    s[..to].encode_utf16().count()
}
/// O pedaço de uma linha comprida que aparece: o texto, de que byte ele começa e em que coluna.
fn window(s: &str, col: usize, wide: usize) -> (&str, usize, usize) {
    if s.len() <= LONG {
        return (s, 0, 0);
    }
    let from = s.char_indices().nth(col).map_or(s.len(), |c| c.0);
    let to = s[from..].char_indices().nth(wide).map_or(s.len(), |c| from + c.0);
    (&s[from..to], from, col)
}
fn tone(h: How, pal: &Palette) -> (&'static str, Color) {
    match h {
        How::Same => (tr!("Igual"), pal.dim),
        How::Date => (tr!("Outra data"), pal.warn),
        How::Differ => (tr!("Diferente"), pal.warn),
        How::Left => (tr!("Só à esquerda"), pal.bad),
        How::Right => (tr!("Só à direita"), pal.good),
        How::Blind => (tr!("Não lido"), pal.dim),
    }
}
/// "1234567" vira "1.234.567".
fn grouped(n: u64) -> String {
    let s = n.to_string();
    let dot = if smooth_base::lang::english() { ',' } else { '.' };
    s.chars().enumerate().flat_map(|(i, c)| (i > 0 && (s.len() - i) % 3 == 0).then_some(dot).into_iter().chain([c])).collect()
}

impl Compare {
    pub fn paint(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let b = ui.bar;
        let mut x = b.right() - 36.0;
        let mut tool = |p: &Painter, ui: &mut Ui<Act>, g, tip, a| {
            ui.icon(p, rect(x, b.cy() - 17.0, 34.0, 34.0), g, false, tip, a);
            x -= 37.0;
        };
        tool(p, ui, '\u{E712}', tr!("Mais"), Act::More);
        match self.page {
            Page::Home => return self.paint_home(p, ui),
            Page::Wait => return self.paint_wait(p, ui),
            Page::Text => {
                if self.dirty() {
                    tool(p, ui, '\u{E74E}', tr!("Guardar (Ctrl+S)"), Act::Save);
                }
                if self.texts.as_ref().is_some_and(|t| !t.undo.is_empty()) {
                    tool(p, ui, '\u{E7A7}', tr!("Desfazer (Ctrl+Z)"), Act::Undo);
                }
                if self.texts.as_ref().is_some_and(|t| !t.found.hunks.is_empty()) {
                    tool(p, ui, '\u{E70D}', tr!("Próxima diferença (F8)"), Act::Step(true));
                    tool(p, ui, '\u{E70E}', tr!("Diferença anterior (Shift+F8)"), Act::Step(false));
                }
            }
            _ => {}
        }
        if self.inner.is_some() {
            tool(p, ui, '\u{E72B}', tr!("Voltar às pastas (Esc)"), Act::Back);
        }
        self.paint_heads(p, ui);
        let c = self.card(ui.size);
        ui.card(p, c);
        match self.page {
            Page::Text => self.paint_map(p, ui, c),
            Page::Folder => self.paint_folder(p, ui, c),
            Page::Pics => self.paint_pics(p, ui, c),
            _ => self.paint_bytes(p, ui, c),
        }
    }
    /// Os dois caminhos em cima, cada um do lado dele, e a troca no meio.
    fn paint_heads(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        let w = ((ui.size.0 - 2.0 * PAD - 46.0) / 2.0).floor();
        let paths = match (&self.page, &self.folder) {
            (Page::Folder, Some(f)) => f.root.clone().map(Some),
            _ => self.pair(),
        };
        for (i, path) in paths.iter().enumerate() {
            let Some(path) = path else { continue };
            let r = rect(if i == 0 { PAD } else { ui.size.0 - PAD - w }, BAR + 2.0, w, HEAD);
            ui.card(p, r);
            let mut end = r.right() - 12.0;
            p.icon('\u{E70D}', rect(end - 12.0, r.y, 12.0, r.h), 8.0, pal.dim);
            end -= 22.0;
            let mut title = name(path);
            if let (Page::Text, Some(t)) = (&self.page, &self.texts) {
                let s = &t.side[i];
                let (e, mixed) = s.end;
                let e = if s.lines.iter().all(|l| l.end == End::None) { "" } else if mixed { tr!("misto") } else { e.name() };
                let tag = if e.is_empty() { s.enc.name().to_string() } else { format!("{}  ·  {e}", s.enc.name()) };
                let tw = p.measure(&tag, 11.0, 500);
                if tw + 150.0 < r.w {
                    p.text(&tag, rect(end - tw - 2.0, r.y, tw + 4.0, r.h), style(11.0, 500, pal.dim, Align::Right));
                    end -= tw + 12.0;
                }
                if t.dirty(i) {
                    p.circle(r.x + 18.0, r.y + 17.0, 3.5, pal.accent);
                    title = format!("    {title}");
                }
            }
            p.text(&title, rect(r.x + 14.0, r.y + 7.0, end - r.x - 14.0, 20.0), style(13.5, 650, pal.text, Align::Left));
            let up = path.parent().map(|u| self.path_of(u)).unwrap_or_default();
            p.text(&up, rect(r.x + 14.0, r.y + 26.0, end - r.x - 14.0, 17.0), style(11.5, 450, pal.dim, Align::Left));
            ui.round(r, 14.0, Act::Head(i));
        }
        ui.icon(p, rect(ui.size.0 / 2.0 - 17.0, BAR + 2.0 + (HEAD - 34.0) / 2.0, 34.0, 34.0), '\u{E8AB}', false, tr!("Trocar os lados"), Act::Swap);
    }
    fn paint_home(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        let (w, h) = ui.size;
        let cw = ((w - 2.0 * PAD - 12.0) / 2.0).floor().min(440.0);
        let ch = (h - BAR - 130.0).clamp(220.0, 250.0);
        let (x, y) = ((w - cw * 2.0 - 12.0) / 2.0, BAR + 4.0 + ((h - BAR - PAD - ch - 60.0) / 2.0).max(0.0));
        for i in 0..2 {
            let r = rect(x + i as f32 * (cw + 12.0), y, cw, ch);
            ui.card(p, r);
            let path = self.at[i].clone();
            let g = path.as_ref().map_or('\u{E8E5}', |p| if p.is_dir() { '\u{E8B7}' } else { '\u{E8A5}' });
            p.icon(g, rect(r.x, r.y + 28.0, r.w, 44.0), 32.0, if path.is_some() { pal.accent } else { pal.faint });
            let t = path.as_ref().map_or_else(|| if i == 0 { tr!("O primeiro").to_string() } else { tr!("O segundo").into() }, |p| name(p));
            p.text(&t, rect(r.x + 16.0, r.y + 84.0, r.w - 32.0, 26.0), style(16.0, 650, pal.text, Align::Center));
            let s = path.as_ref().map_or_else(|| tr!("Solte aqui um arquivo ou uma pasta").to_string(), |p| p.parent().map(|u| self.path_of(u)).unwrap_or_default());
            p.text(&s, rect(r.x + 16.0, r.y + 112.0, r.w - 32.0, 20.0), style(12.5, 450, pal.dim, Align::Center));
            let bw = ((r.w - 56.0) / 2.0).min(150.0);
            let bx = r.cx() - bw - 4.0;
            ui.button(p, rect(bx, r.bottom() - 62.0, bw, 38.0), tr!("Arquivo"), if path.is_none() { Tone::Accent } else { Tone::Plain }, Act::Choose(i, false));
            ui.button(p, rect(bx + bw + 8.0, r.bottom() - 62.0, bw, 38.0), tr!("Pasta"), Tone::Plain, Act::Choose(i, true));
        }
        let s = if self.wrong.is_empty() { tr!("Textos, imagens, qualquer arquivo ou duas pastas inteiras") } else { &self.wrong };
        p.text(s, rect(PAD, y + ch + 16.0, w - 2.0 * PAD, 24.0), style(13.0, if self.wrong.is_empty() { 450 } else { 550 }, if self.wrong.is_empty() { pal.dim } else { pal.warn }, Align::Center));
    }
    fn paint_wait(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (pal, (w, h)) = (ui.pal, ui.size);
        let c = rect(PAD, BAR + 4.0, w - 2.0 * PAD, h - BAR - 4.0 - PAD);
        ui.card(p, c);
        let Some(k) = &self.work else { return };
        let n = k.seen.load(Ordering::Relaxed);
        p.text(k.text, rect(c.x, c.cy() - 50.0, c.w, 28.0), style(17.0, 650, pal.text, Align::Center));
        let s = match n {
            0 => String::new(),
            1 => tr!("1 arquivo").into(),
            n => tr!("{} arquivos", grouped(n)),
        };
        p.text(&s, rect(c.x, c.cy() - 20.0, c.w, 20.0), style(13.0, 450, pal.dim, Align::Center));
        ui.button(p, rect(c.cx() - 60.0, c.cy() + 14.0, 120.0, 38.0), tr!("Parar"), Tone::Plain, Act::Stop);
    }

    // ---- texto -------------------------------------------------------------------------------

    /// A faixa ao lado, com o arquivo inteiro: onde há diferenças e a parte que se vê.
    fn paint_map(&mut self, p: &mut Painter, ui: &mut Ui<Act>, c: Rect) {
        let pal = ui.pal;
        let Some(t) = &self.texts else { return };
        if t.found.rows.is_empty() {
            return p.text(tr!("Os dois arquivos estão vazios"), c, style(15.0, 600, pal.dim, Align::Center));
        }
        let m = rect(c.right() - MAP, c.y + 10.0, MAP - 9.0, c.h - 20.0);
        self.map = m;
        p.fill(m, 5.0, pal.well);
        // Um arquivo curto não estica no mapa: cada linha tem no máximo a altura dela na tela.
        let k = (m.h / t.found.rows.len() as f32).min(LINE);
        self.map.h = k * t.found.rows.len() as f32 + 8.0 * k / LINE;
        let mut last = [-9.0f32; 2];
        for (n, s) in t.found.spots.iter().enumerate() {
            let h = &t.found.hunks[n];
            let (y, high) = (m.y + s.start as f32 * k, (s.len() as f32 * k).max(2.0));
            for (i, empty, col) in [(0, h.a.is_empty(), pal.bad), (1, h.b.is_empty(), pal.good)] {
                if !empty && y + high > last[i] + 0.7 {
                    last[i] = y + high;
                    p.fill(rect(m.x + 1.5 + i as f32 * (m.w / 2.0 - 0.5), y, m.w / 2.0 - 2.0, high), 1.0, col.alpha(0.85));
                }
            }
        }
        let see = c.h - 2.0;
        if t.found.rows.len() as f32 * LINE + 8.0 > see {
            let y = m.y + self.top / LINE * k;
            let r = rect(m.x - 2.0, y, m.w + 4.0, (see / LINE * k).max(8.0).min(m.bottom() - y + 2.0));
            p.fill(r, 4.0, pal.text.alpha(0.10));
            p.stroke(r, 4.0, 1.0, pal.text.alpha(0.45));
        }
        ui.drag(rect(m.x - 4.0, c.y, MAP, c.h), Act::Map);
    }
    /// O que muda dentro de uma linha da tela, que só se calcula quando ela aparece.
    pub fn marks(&mut self, n: usize) -> (Vec<Range<usize>>, Vec<Range<usize>>) {
        let how = self.rules;
        let Some(t) = &mut self.texts else { return Default::default() };
        let r = t.found.rows[n];
        if r.a == NONE || r.b == NONE {
            return Default::default();
        }
        if t.marks.len() > 3000 {
            t.marks.clear();
        }
        let (a, b) = (&t.side[0].lines[r.a as usize].text, &t.side[1].lines[r.b as usize].text);
        t.marks.entry(n as u32).or_insert_with(|| diff::inside(a, b, &|w| how.key(w))).clone()
    }
    fn para(&mut self, p: &Painter, i: usize, n: u32, s: &str) -> Option<Rc<Para>> {
        let tab = self.cell * 4.0;
        // Um pedaço de linha comprida muda ao andar para o lado, e não se guarda.
        if s.len() > LONG {
            return None;
        }
        let t = self.texts.as_mut()?;
        if let Some(q) = t.paras.get(&(i, n)) {
            return Some(q.clone());
        }
        if t.paras.len() > 2000 {
            t.paras.clear();
        }
        let q = Rc::new(p.shared().para(&self.kind, s, 1e5, tab).ok()?);
        t.paras.insert((i, n), q.clone());
        Some(q)
    }
    pub fn paint_text(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (pal, w, cell) = (ui.pal, ui.size.0, self.cell);
        let Some(t) = &self.texts else { return };
        let (rows, now, x, late) = (t.found.rows.len(), t.now, t.x, t.late);
        let (hw, gut) = (half(w), gutter(t, cell));
        let free = [t.side[0].exact, t.side[1].exact];
        // Só o que está à vista: num arquivo grande são cem mil linhas.
        let seen = |n: usize| p.sees(rect(0.0, n as f32 * LINE, w, LINE));
        let first = first_seen(rows, &|to| p.sees(rect(0.0, 0.0, w, to as f32 * LINE)));
        let count = (first..rows).take_while(|n| seen(*n)).count();
        for i in 0..2 {
            let left = if i == 0 { 0.0 } else { hw + MID };
            let col = if i == 0 { pal.bad } else { pal.good };
            for n in first..first + count {
                let r = self.texts.as_ref().unwrap().found.rows[n];
                let (y, id) = (n as f32 * LINE, if i == 0 { r.a } else { r.b });
                let cellr = rect(left, y, hw, LINE);
                let on = now.is_some_and(|k| k as u32 == r.hunk);
                if r.hunk != NONE {
                    if id == NONE {
                        p.fill(cellr, 0.0, pal.track.alpha(pal.track.a * 0.55));
                    } else {
                        p.fill(cellr, 0.0, col.alpha(if on { 0.17 } else { 0.10 }));
                    }
                    if on {
                        p.fill(rect(if i == 0 { left } else { left + hw - 3.0 }, y, 3.0, LINE), 0.0, pal.accent);
                    }
                    ui.hit(cellr, Act::Here(r.hunk as usize));
                }
                if id == NONE {
                    continue;
                }
                let dim = if r.hunk == NONE { pal.faint } else { pal.dim };
                p.text(&(id + 1).to_string(), rect(left + 4.0, y, gut - 24.0, LINE), style(11.0, 450, dim, Align::Right));
                if r.hunk != NONE {
                    p.text(if i == 0 { "−" } else { "+" }, rect(left + gut - 18.0, y, 14.0, LINE), style(12.5, 650, col, Align::Center));
                }
                let line = self.texts.as_ref().unwrap().side[i].lines[id as usize].clone();
                let marks = if r.hunk == NONE { vec![] } else { let m = self.marks(n); if i == 0 { m.0 } else { m.1 } };
                self.paint_line(p, &pal, rect(left + gut, y, hw - gut - 2.0, LINE), (i, id), &line, &marks, x, col);
            }
        }
        p.fill(rect(hw, 0.0, 1.0, ui.size.1), 0.0, pal.line);
        p.fill(rect(hw + MID - 1.0, 0.0, 1.0, ui.size.1), 0.0, pal.line);
        let t = self.texts.as_ref().unwrap();
        let from = t.found.spots.partition_point(|s| s.end <= first);
        for (n, s) in t.found.spots.iter().enumerate().skip(from).take_while(|s| s.1.start < first + count) {
            let y = s.start as f32 * LINE;
            let on = now == Some(n);
            p.fill(rect(hw + 1.0, y, MID - 2.0, s.len() as f32 * LINE), 0.0, pal.accent.alpha(if on { 0.14 } else { 0.05 }));
            if late {
                continue;
            }
            let col = if on { pal.accent } else { pal.dim };
            for (k, g, tip, right) in [(0, '\u{E72B}', tr!("Levar para a esquerda (Alt+←)"), false), (1, '\u{E72A}', tr!("Levar para a direita (Alt+→)"), true)] {
                if free[right as usize] {
                    let r = rect(hw + 4.0 + k as f32 * 25.0, y, 25.0, LINE);
                    p.icon(g, r, 11.0, col);
                    ui.push_tip(r, Act::Pull(n, right), tip);
                }
            }
        }
    }
    fn paint_line(&mut self, p: &mut Painter, pal: &Palette, r: Rect, (i, id): (usize, u32), l: &Line, marks: &[Range<usize>], x: f32, col: Color) {
        let (s, from, first) = window(&l.text, (x / self.cell) as usize, (r.w / self.cell) as usize + 4);
        let q = if l.text.len() > LONG { p.shared().para(&self.kind, s, 1e5, self.cell * 4.0).ok().map(Rc::new) } else { self.para(p, i, id, s) };
        let Some(q) = q else { return };
        let left = r.x - x + first as f32 * self.cell;
        p.clip(r);
        for m in marks {
            let (a, b) = (m.start.clamp(from, from + s.len()) - from, m.end.clamp(from, from + s.len()) - from);
            if a < b {
                for k in q.boxes(units(s, a), units(s, b)) {
                    p.fill(rect(left + k.x, r.y + 2.0, k.w, r.h - 4.0), 3.0, col.alpha(0.36));
                }
            }
        }
        p.para(&q, left, r.y, pal.text);
        // Quando o fim da linha conta, ele aparece onde é a diferença.
        if !marks.is_empty() || self.rules.end || l.end == End::None && from + s.len() == 0 {
            return p.unclip();
        }
        let main = self.texts.as_ref().map_or(End::Lf, |t| t.side[i].end.0);
        let other = self.texts.as_ref().map_or(main, |t| t.side[1 - i].end.0);
        if l.end != main || main != other {
            let e = if l.end == End::None { tr!("sem fim de linha") } else { l.end.name() };
            let w = p.measure(e, 9.5, 600) + 10.0;
            let k = rect(left + q.width + 8.0, r.y + 4.0, w, r.h - 8.0);
            p.fill(k, 4.0, pal.track);
            p.text(e, k, style(9.5, 600, pal.dim, Align::Center));
        }
        p.unclip();
    }

    // ---- pastas ------------------------------------------------------------------------------

    fn paint_folder(&mut self, p: &mut Painter, ui: &mut Ui<Act>, c: Rect) {
        let pal = ui.pal;
        let Some(f) = &self.folder else { return };
        let long = [tr!("Todos"), tr!("Diferentes"), tr!("Só à esquerda"), tr!("Só à direita"), tr!("Iguais")];
        let short = [tr!("Todos"), tr!("Diferentes"), tr!("Esquerda"), tr!("Direita"), tr!("Iguais")];
        let wide = |names: &[&str; 5]| names.iter().zip(Filter::ALL).map(|(s, x)| p.measure(s, 12.5, 600) + p.measure(&f.count(x).to_string(), 12.0, 500) + 40.0).collect::<Vec<f32>>();
        let (mut names, mut ws) = (long, wide(&long));
        if ws.iter().sum::<f32>() > ui.size.0 - 2.0 * PAD {
            (names, ws) = (short, wide(&short));
        }
        let mut x = PAD;
        for (i, k) in Filter::ALL.into_iter().enumerate() {
            let r = rect(x, c.y - 39.0, ws[i] - 6.0, 30.0);
            x += ws[i];
            let on = f.show == k;
            if on {
                p.fill(r, 15.0, pal.accent.alpha(0.2));
            }
            let n = f.count(k).to_string();
            let nw = p.measure(&n, 12.0, 500) + 2.0;
            p.text(names[i], rect(r.x + 13.0, r.y, r.w - nw - 22.0, r.h), style(12.5, 600, if on { pal.accent } else { pal.text }, Align::Left));
            p.text(&n, rect(r.right() - nw - 12.0, r.y, nw, r.h), style(12.0, 500, if on { pal.accent } else { pal.dim }, Align::Right));
            ui.round(r, 15.0, Act::Filter(k));
        }
        if f.list.is_empty() {
            let r = self.pane(ui.size);
            p.icon('\u{E73E}', rect(r.x, r.cy() - 50.0, r.w, 40.0), 30.0, pal.faint);
            p.text(if f.report.pairs.is_empty() { tr!("As duas pastas estão vazias") } else { tr!("Nada neste filtro") }, rect(r.x, r.cy(), r.w, 26.0), style(15.0, 600, pal.dim, Align::Center));
        }
        let y = c.bottom() - FOOT;
        p.fill(rect(c.x + 1.0, y, c.w - 2.0, 1.0), 0.0, pal.line);
        let (l, r) = (f.going(false).len(), f.going(true).len());
        let mut right = c.right() - 12.0;
        for (t, n, a) in [(tr!("Copiar para a direita"), r, true), (tr!("Copiar para a esquerda"), l, false)] {
            let w = p.measure(t, 13.0, 600) + 28.0;
            right -= w;
            let b = rect(right, y + 10.0, w, 38.0);
            right -= 8.0;
            if n > 0 {
                ui.button(p, b, t, Tone::Plain, Act::Carry(a));
            } else {
                p.fill(b, 11.0, pal.track.alpha(pal.track.a * 0.5));
                p.text(t, b, style(13.0, 600, pal.faint, Align::Center));
            }
        }
        ui.switch(p, c.x + 16.0, y + 17.0, self.deep, Act::Deep);
        p.text(tr!("Ler o conteúdo"), rect(c.x + 70.0, y + 10.0, right - c.x - 74.0, 38.0), style(13.0, 500, pal.text, Align::Left));
    }
    pub fn paint_items(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        let w = ui.size.0 - 10.0;
        let Some(f) = &self.folder else { return };
        // As mesmas colunas em todas as linhas: nome, esquerda, o que muda, direita.
        let (side, mid) = ((w * 0.17).clamp(104.0, 170.0), 104.0);
        let nw = w - 2.0 * side - mid - 12.0;
        for (n, i) in f.list.iter().enumerate() {
            let r = rect(6.0, n as f32 * ITEM + 2.0, w - 6.0, ITEM - 2.0);
            if !p.sees(r) {
                continue;
            }
            let Pair { rel, at, how } = &f.report.pairs[*i];
            if f.picked.contains(i) {
                p.fill(r, 11.0, pal.raised);
            }
            let dir = at.iter().flatten().any(|m| m.dir);
            p.icon(if dir { '\u{E8B7}' } else { '\u{E8A5}' }, rect(r.x + 8.0, r.y, 24.0, r.h), 15.0, if *how == How::Same { pal.dim } else { pal.text });
            let up = rel.parent().filter(|u| !u.as_os_str().is_empty()).map(|u| u.display().to_string()).unwrap_or_default();
            let tall = if up.is_empty() { r.h } else { 20.0 };
            p.text(&name(rel), rect(r.x + 40.0, if up.is_empty() { r.y } else { r.y + 4.0 }, nw - 46.0, tall), style(13.5, 600, pal.text, Align::Left));
            p.text(&up, rect(r.x + 40.0, r.y + 23.0, nw - 46.0, 16.0), style(11.5, 450, pal.dim, Align::Left));
            for (k, m) in at.iter().enumerate() {
                let Some(m) = m else { continue };
                let x = r.x + nw + if k == 0 { 0.0 } else { side + mid };
                let (a, b) = sizes(m);
                p.text(&a, rect(x, r.y + 4.0, side - 6.0, 20.0), style(12.5, 550, pal.text, Align::Center));
                p.text(&b, rect(x, r.y + 23.0, side - 6.0, 16.0), style(11.0, 450, pal.dim, Align::Center));
            }
            let (t, col) = tone(*how, &pal);
            let q = rect(r.x + nw + side + 2.0, r.cy() - 11.0, mid - 8.0, 22.0);
            p.fill(q, 11.0, col.alpha(0.14));
            p.text(t, q, style(11.5, 600, col, Align::Center));
            ui.round(r, 11.0, Act::Pick(n));
        }
    }

    // ---- imagens e outros --------------------------------------------------------------------

    fn paint_pics(&mut self, p: &mut Painter, ui: &mut Ui<Act>, c: Rect) {
        let pal = ui.pal;
        let Some(l) = &self.look else { return };
        let foot = c.bottom() - FOOT;
        let area = rect(c.x + 16.0, c.y + 14.0, c.w - 32.0, foot - c.y - 28.0);
        let fit = |r: Rect, (w, h): (u32, u32)| {
            let k = (r.w / w.max(1) as f32).min(r.h / h.max(1) as f32).min(4.0);
            r.center((w as f32 * k).max(1.0), (h as f32 * k).max(1.0))
        };
        let dims = [0, 1].map(|i| (l.bmp[i].w, l.bmp[i].h));
        if self.over {
            let (a, b) = (fit(area, dims[0]), fit(area, dims[1]));
            let (x, right) = (a.x.min(b.x), a.right().max(b.right()));
            let (y, end) = (a.y.min(b.y), a.bottom().max(b.bottom()));
            let all = rect(x, y, right - x, end - y);
            self.canvas = all;
            let at = all.x + all.w * self.split;
            p.fill(all, 0.0, pal.well);
            p.clip(rect(all.x, all.y, at - all.x, all.h));
            p.image_fit(&l.bmp[0], a, 1.0);
            p.unclip();
            p.clip(rect(at, all.y, all.right() - at, all.h));
            p.image_fit(&l.bmp[1], b, 1.0);
            p.unclip();
            p.fill(rect(at - 1.5, all.y, 3.0, all.h), 0.0, Color::BLACK.alpha(0.35));
            p.fill(rect(at - 0.75, all.y, 1.5, all.h), 0.0, Color::WHITE);
            p.circle(at, all.cy(), 16.0, Color::BLACK.alpha(0.3));
            p.circle(at, all.cy(), 15.0, Color::WHITE);
            p.icon('\u{E76B}', rect(at - 13.0, all.cy() - 8.0, 12.0, 16.0), 8.0, Color::BLACK);
            p.icon('\u{E76C}', rect(at + 1.0, all.cy() - 8.0, 12.0, 16.0), 8.0, Color::BLACK);
            ui.drag(all.inset(-14.0, 0.0), Act::Split);
        } else {
            let w = ((area.w - 14.0) / 2.0).floor();
            for (i, d) in dims.into_iter().enumerate() {
                let r = fit(rect(area.x + i as f32 * (w + 14.0), area.y, w, area.h), d);
                p.fill(r, 0.0, pal.well);
                p.image_fit(&l.bmp[i], r, 1.0);
            }
        }
        p.fill(rect(c.x + 1.0, foot, c.w - 2.0, 1.0), 0.0, pal.line);
        let cw = 250.0f32.min(c.w * 0.44);
        ui.choice(p, rect(c.right() - cw - 12.0, foot + 11.0, cw, 36.0), &[(tr!("Lado a lado"), Act::Over(false)), (tr!("Sobrepostas"), Act::Over(true))], self.over as usize);
        let points = dims[0].0 as u64 * dims[0].1 as u64;
        let t = match l.apart {
            _ if l.same => tr!("Os arquivos são iguais").to_string(),
            Some(0) => tr!("A imagem é igual, o arquivo muda").into(),
            Some(n) if n * 1000 < points => tr!("Menos de 0,1% dos pontos muda").into(),
            Some(n) => tr!("{}% dos pontos mudam", ((n * 100) as f64 / points as f64).round().max(1.0) as u64),
            None => tr!("As medidas são diferentes").into(),
        };
        let w = c.w - cw - 44.0;
        p.text(&t, rect(c.x + 18.0, foot + 9.0, w, 20.0), style(13.5, 650, pal.text, Align::Left));
        let s = [0, 1].map(|i| format!("{} × {}, {}", dims[i].0, dims[i].1, files::size(l.size[i])));
        p.text(&if s[0] == s[1] { s[0].clone() } else { s.join("   |   ") }, rect(c.x + 18.0, foot + 30.0, w, 17.0), style(12.0, 450, pal.dim, Align::Left));
    }
    fn paint_bytes(&mut self, p: &mut Painter, ui: &mut Ui<Act>, c: Rect) {
        let pal = ui.pal;
        let Some((_, b)) = &self.bytes else { return };
        let title = |p: &Painter, y: f32, t: &str, s: &str| {
            p.text(t, rect(c.x + 20.0, y, c.w - 40.0, 28.0), style(18.0, 680, pal.text, Align::Center));
            p.text(s, rect(c.x + 20.0, y + 30.0, c.w - 40.0, 20.0), style(13.0, 450, pal.dim, Align::Center));
        };
        let same = if b.size[0] == b.size[1] { files::size(b.size[0]) } else { format!("{}   |   {}", files::size(b.size[0]), files::size(b.size[1])) };
        let Some(first) = b.first else {
            p.icon('\u{E73E}', rect(c.x, c.cy() - 78.0, c.w, 44.0), 34.0, pal.good);
            return title(p, c.cy() - 24.0, tr!("Os arquivos são iguais"), &same);
        };
        // Com pouca largura, um embaixo do outro.
        let wide = 78.0 * self.cell + 32.0;
        let two = c.w > wide * 2.0 + 52.0;
        let rows = if two { 8 } else { (((c.h - 170.0) / 2.0 / 21.0) as usize).clamp(2, 8) };
        let high = rows as f32 * 21.0 + 18.0;
        let all = 66.0 + if two { high } else { high * 2.0 + 12.0 };
        let y = c.y + ((c.h - all) / 2.0).max(14.0);
        title(p, y, tr!("Os arquivos são diferentes"), &format!("{same}   ·   {}", tr!("a primeira diferença está no byte {}", grouped(first + 1))));
        let w = wide.min(c.w - 32.0);
        for i in 0..2 {
            let r = if two { rect(c.cx() + if i == 0 { -w - 8.0 } else { 8.0 }, y + 66.0, w, high) } else { rect(c.cx() - w / 2.0, y + 66.0 + i as f32 * (high + 12.0), w, high) };
            p.fill(r, 12.0, pal.well);
            p.stroke(r, 12.0, 1.0, pal.line);
            p.clip(r.inset(12.0, 0.0));
            for (n, v) in b.peek[i].chunks(16).take(rows).enumerate() {
                let (at, ly) = (b.from + n as u64 * 16, r.y + 9.0 + n as f32 * 21.0);
                let other = b.peek[1 - i].get(n * 16..).unwrap_or(&[]);
                let put = |s: &str, col: usize, c: Color| {
                    if let Ok(q) = p.shared().para(&self.kind, s, 1e5, 0.0) {
                        p.para(&q, r.x + 14.0 + col as f32 * self.cell, ly, c);
                    }
                };
                put(&format!("{at:08X}"), 0, pal.faint);
                for (k, x) in v.iter().enumerate() {
                    let c = if other.get(k) == Some(x) { pal.dim } else if i == 0 { pal.bad } else { pal.good };
                    put(&format!("{x:02X}"), 10 + k * 3, c);
                    let ch = if (32..127).contains(x) { (*x as char).to_string() } else { "·".into() };
                    put(&ch, 60 + k, c);
                }
            }
            p.unclip();
        }
    }
}
/// O tamanho e a data; numa pasta, o que há dentro.
fn sizes(m: &Meta) -> (String, String) {
    if !m.dir {
        return (files::size(m.size), files::when(m.time));
    }
    (files::size(m.size), if m.files == 1 { tr!("1 arquivo").into() } else { tr!("{} arquivos", m.files) })
}
/// A primeira linha à vista: até ela, tudo o que vem de cima ainda não toca a tela.
fn first_seen(rows: usize, touches: &dyn Fn(usize) -> bool) -> usize {
    let (mut lo, mut hi) = (0, rows);
    while lo < hi {
        let mid = (lo + hi) / 2;
        if touches(mid + 1) { hi = mid } else { lo = mid + 1 }
    }
    lo
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pedaco_de_linha() {
        let s = "çé".repeat(1000);
        assert_eq!(window("curta", 3, 2), ("curta", 0, 0));
        let (t, from, col) = window(&s, 10, 4);
        assert_eq!((t, from, col), ("çéçé", 20, 10));
        assert_eq!(window(&s, 5000, 4).0, "");
        assert_eq!((first_seen(100, &|n| n > 41), first_seen(3, &|_| false), first_seen(0, &|_| true)), (41, 3, 0));
        assert_eq!(units("a😀b", 5), 3);
        assert_eq!((grouped(7), grouped(1234567)), ("7".into(), "1.234.567".into()));
    }
}
