//! A janela de uma nota: papel colorido, uma faixa que a arrasta e o texto.
use crate::paper::{self, ink, Ink, Past, DONE, DOT, TODO};
use crate::store::{self, Lock, Note, CLASS};
use smooth_base::area::Area;
use smooth_base::field::Field;
use smooth_base::shell::{self, About, Desk, Program, Reply, Tone, Ui, MINE};
use smooth_base::win::{self, Ev};
use smooth_base::{ops, style, tr};
use smooth_compose::painter::{Para, Type};
use smooth_compose::{Align, Painter};
use smooth_shapes::color::Color;
use smooth_shapes::{rect, Rect};
use std::cell::RefCell;
use std::path::PathBuf;
use std::time::Instant;
use windows::core::*;
use windows::Win32::Foundation::RECT;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const SAVE: usize = MINE;
/// Enquanto a janela é arrastada ou muda de tamanho.
const MOVED: usize = MINE + 1;
const TOP: f32 = 38.0;
const ROW: f32 = 20.0;
/// As versões de teste ficam longe dos olhos da pessoa.
pub const AWAY: i32 = if cfg!(debug_assertions) { -6000 } else { 0 };

thread_local! {
    static WHICH: RefCell<Option<(Note, bool, bool, Lock)>> = const { RefCell::new(None) };
}
pub fn run(n: Note, fresh: bool, quiet: bool, lock: Lock) {
    WHICH.set(Some((n, fresh, quiet, lock)));
    shell::run::<Paper>();
}

#[derive(Clone, Copy, PartialEq)]
pub enum Act {
    Text,
    Check(usize),
    New,
    Pin,
    Menu(bool),
    Color(u8),
    Boxes,
    List,
    Trash,
    Quit,
    QuitAnyway,
}
pub struct Paper {
    dir: PathBuf,
    n: Note,
    ink: Ink,
    field: Field,
    area: Area,
    past: Past,
    /// As linhas quebradas do mesmo jeito que `Area` as quebra, para saber onde estão as marcas.
    kind: Option<Type>,
    para: Option<Para>,
    made: (String, f32),
    marks: Vec<(char, usize, usize, usize)>,
    menu: bool,
    held: bool,
    /// Tem o teclado.
    on: bool,
    quiet: bool,
    /// Já houve texto: mesmo vazia, a nota continua no disco.
    real: bool,
    /// Falta gravar.
    stale: bool,
    gone: bool,
    last: RECT,
    title: String,
    _lock: Lock,
}
impl Paper {
    fn title(&mut self, d: &Desk<Self>) {
        let t = self.field.string();
        let t = t.lines().map(|l| paper::cut(l).1.trim()).find(|l| !l.is_empty()).unwrap_or(tr!("Nota adesiva"));
        let t: String = t.chars().take(60).collect();
        if t != self.title {
            let _ = unsafe { SetWindowTextW(d.hwnd, &HSTRING::from(&t)) };
            self.title = t;
        }
    }
    /// Onde a janela está agora; minimizada, vale o de antes.
    fn measure(&mut self, d: &Desk<Self>) {
        let mut r = RECT::default();
        unsafe {
            if IsIconic(d.hwnd).as_bool() || GetWindowRect(d.hwnd, &mut r).is_err() {
                return;
            }
        }
        let new = (Some((r.left - AWAY, r.top)), ((r.right - r.left) as f32 / d.k, (r.bottom - r.top) as f32 / d.k));
        if self.n.at != new.0 || (self.n.size.0 - new.1.0).abs() + (self.n.size.1 - new.1.1).abs() > 1.0 {
            (self.n.at, self.n.size, self.stale) = (new.0, new.1, true);
        }
    }
    fn save(&mut self, d: &mut Desk<Self>) -> bool {
        d.stop(SAVE);
        self.measure(d);
        self.n.text = paper::plain(&self.field.string());
        self.real |= !self.n.text.trim().is_empty();
        if self.gone || !self.stale || !self.real {
            return true;
        }
        self.stale = !self.n.save(&self.dir);
        if self.stale {
            d.say(tr!("Não foi possível salvar"));
            d.timer(SAVE, 4000);
        }
        !self.stale
    }
    fn touch(&mut self, d: &mut Desk<Self>) {
        self.stale = true;
        d.timer(SAVE, 300);
        d.paint();
    }
    fn edit(&mut self, d: &mut Desk<Self>, typing: bool, go: impl FnOnce(&mut Field)) {
        let was = (self.field.string(), self.field.caret);
        go(&mut self.field);
        self.area.follow = true;
        d.paint();
        if self.field.string() != was.0 {
            self.past.push(was, typing, Instant::now());
            self.changed(d);
        }
    }
    fn changed(&mut self, d: &mut Desk<Self>) {
        self.n.when = store::now();
        self.area.follow = true;
        self.title(d);
        self.touch(d);
    }
    fn paint_color(&mut self, d: &Desk<Self>) {
        let dark = d.theme.pal.dark;
        self.ink = ink(self.n.color, dark);
        let c = self.ink.back.mix(if dark { Color::WHITE } else { Color::BLACK }, 0.14);
        let q = |v: f32| (v * 255.0) as u32;
        win::frame(d.hwnd, dark, q(c.b) << 16 | q(c.g) << 8 | q(c.r));
    }
    fn order(&self, d: &Desk<Self>) {
        let _ = unsafe { SetWindowPos(d.hwnd, Some(if self.n.top { HWND_TOPMOST } else { HWND_NOTOPMOST }), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
    }
    fn place(&self, d: &Desk<Self>) {
        let mut r = RECT::default();
        let _ = unsafe { GetWindowRect(d.hwnd, &mut r) };
        // Uma nota nova não cobre exatamente as que já estão abertas.
        let step = (store::windows().len() % 8) as i32 * (28.0 * d.k) as i32;
        let at = self.n.at.unwrap_or((r.left + step, r.top + step));
        let ((x, y), (w, h)) = store::fit(at, self.n.size, &win::screens());
        // Ao cair numa tela de outra escala o Windows muda o tamanho; a segunda vez o devolve.
        for _ in 0..2 {
            let _ = unsafe { SetWindowPos(d.hwnd, None, x + AWAY, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE) };
        }
    }

    fn room((w, h): (f32, f32)) -> Rect {
        // Só linhas inteiras.
        rect(16.0, TOP + 8.0, w - 32.0, ((h - TOP - 14.0) / ROW).floor() * ROW)
    }
    fn draw_marks(&mut self, p: &mut Painter, ui: &mut Ui<Act>, r: Rect) {
        let pal = self.ink.pal;
        let text = self.field.string();
        if self.kind.is_none() {
            self.kind = p.shared().kind("", 13.0, 450, true, ROW).ok();
        }
        if self.para.is_none() || self.made.1 != r.w || self.made.0 != text {
            self.marks = paper::marks(&text);
            self.para = self.kind.as_ref().and_then(|k| p.shared().para(k, &text, r.w, 0.0).ok());
            self.made = (text, r.w);
        }
        let Some(para) = &self.para else { return };
        let up = r.y - self.area.slack().1;
        p.clip(r.inset(-3.0, 0.0));
        let (a, b) = self.field.span();
        for (c, from, to, at) in &self.marks {
            let Some(q) = para.boxes(*from, *from + 1).first().map(|q| q.offset(r.x, up)) else { continue };
            if *c == DONE && *to > *from + 2 {
                for q in para.boxes(*from + 2, *to) {
                    let q = q.offset(r.x, up);
                    if a == b {
                        p.fill(q, 0.0, self.ink.back.alpha(0.45));
                    }
                    p.fill(rect(q.x, (q.y + ROW * 0.52).round(), q.w, 1.0), 0.0, pal.text.alpha(0.55));
                }
            }
            let y = q.y + ROW / 2.0;
            if *c == DOT {
                p.circle(q.x + 3.0, y, 2.4, pal.text.alpha(0.75));
                continue;
            }
            let b = rect(q.x - 1.0, (y - 7.0).round(), 13.0, 13.0);
            if *c == TODO {
                p.stroke(b, 4.0, 1.4, pal.text.alpha(0.6));
            } else {
                p.fill(b, 4.0, pal.accent);
                p.icon('\u{E73E}', b, 9.0, pal.on_accent);
            }
            if b.y > r.y - 8.0 && b.bottom() < r.bottom() + 8.0 {
                ui.still(b.inset(-3.0, -3.0), Act::Check(*at));
            }
        }
        p.unclip();
    }
    fn draw_menu(&self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (pal, (w, h)) = (self.ink.pal, ui.size);
        ui.still(rect(0.0, 0.0, w, h), Act::Menu(false));
        let r = rect(8.0, 8.0, (w - 16.0).min(300.0), 154.0);
        let r = rect(w - 8.0 - r.w, r.y, r.w, r.h);
        p.fill(r.inset(-1.0, -1.0), 15.0, Color::BLACK.alpha(if pal.dark { 0.4 } else { 0.12 }));
        p.fill(r, 14.0, self.ink.strip);
        ui.still(r, Act::Menu(true));
        let step = (r.w - 24.0) / 6.0;
        for c in 0..6u8 {
            let (x, y) = (r.x + 12.0 + step * (c as f32 + 0.5), r.y + 25.0);
            let i = ink(c, pal.dark);
            p.circle(x, y, 12.0, i.pal.accent);
            p.circle(x, y, 10.8, if pal.dark { i.strip } else { i.back });
            if c == self.n.color {
                p.icon('\u{E73E}', rect(x - 10.0, y - 10.0, 20.0, 20.0), 10.0, pal.text);
            }
            ui.round(rect(x - 14.0, y - 14.0, 28.0, 28.0), 14.0, Act::Color(c));
        }
        let rows = [('\u{E73A}', tr!("Caixa de marcar"), "Ctrl+L", Act::Boxes), ('\u{E8FD}', tr!("Todas as notas"), "Ctrl+H", Act::List), ('\u{E74D}', tr!("Apagar a nota"), "Ctrl+D", Act::Trash)];
        for (i, (icon, text, keys, act)) in rows.into_iter().enumerate() {
            let q = rect(r.x + 6.0, r.y + 50.0 + i as f32 * 33.0, r.w - 12.0, 32.0);
            let col = if act == Act::Trash { pal.bad } else { pal.text };
            p.icon(icon, rect(q.x + 6.0, q.y, 24.0, q.h), 13.0, col);
            let kw = p.measure(keys, 11.5, 400) + 10.0;
            p.text(text, rect(q.x + 38.0, q.y, q.w - 38.0 - kw, q.h), style(13.0, 450, col, Align::Left));
            p.text(keys, rect(q.right() - kw, q.y, kw - 10.0, q.h), style(11.5, 400, pal.dim, Align::Right));
            ui.hit(q, act);
        }
    }
}
impl Program for Paper {
    type Act = Act;
    const ABOUT: About = About { class: CLASS, name: "Nota adesiva", folder: if cfg!(debug_assertions) { "Smooth Sticky Teste\\janela" } else { "Smooth Sticky\\janela" }, icon: '\u{E70B}', size: (300.0, 300.0), min: (220.0, 172.0) };
    const BARE: bool = true;
    fn new(d: &mut Desk<Self>) -> Result<Self> {
        let (mut n, fresh, quiet, lock) = WHICH.take().ok_or_else(Error::empty)?;
        if fresh {
            // A cor da última.
            n.color = d.saved("cor").and_then(|c| c.parse().ok()).unwrap_or(0) % 6;
        }
        n.open = true;
        let mut field = Field::new(&paper::show(&n.text));
        field.mark(usize::MAX, usize::MAX);
        unsafe {
            // Clicar duas vezes na faixa não estica a nota na tela toda.
            SetWindowLongPtrW(d.hwnd, GWL_STYLE, GetWindowLongPtrW(d.hwnd, GWL_STYLE) & !(WS_MAXIMIZEBOX.0 as isize));
        }
        store::sign(d.hwnd, n.id);
        let ink = ink(n.color, d.theme.pal.dark);
        let mut area = Area::default();
        area.follow = true;
        let mut s = Paper { dir: store::dir(), n, ink, field, area, past: Past::default(), kind: None, para: None, made: Default::default(), marks: vec![], menu: false, held: false, on: !quiet, quiet, real: !fresh, stale: true, gone: false, last: RECT::default(), title: String::new(), _lock: lock };
        s.place(d);
        s.order(d);
        s.title(d);
        // Aparece já no tamanho e na escala da tela em que caiu.
        d.late = true;
        d.bell()();
        Ok(s)
    }
    fn placed(&mut self, d: &mut Desk<Self>, fresh: bool) -> Result<()> {
        if fresh {
            (self.kind, self.para) = (None, None);
        }
        self.paint_color(d);
        d.timer(MOVED, 300);
        Ok(())
    }
    fn keep(&self) -> Vec<(&'static str, String)> {
        vec![("cor", self.n.color.to_string())]
    }
    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        ui.pal = self.ink.pal;
        let (pal, (w, h)) = (ui.pal, ui.size);
        p.fill(rect(0.0, 0.0, w, h), 0.0, self.ink.back);
        p.fill(rect(0.0, 0.0, w, TOP), 0.0, self.ink.strip);
        let r = Paper::room(ui.size);
        ui.text(rect(0.0, TOP, w, h - TOP), Act::Text);
        let caret = self.area.draw(p, &pal, r, &self.field, self.on && !self.menu);
        if self.field.is_empty() {
            p.text(tr!("Escreva aqui"), rect(r.x, r.y, r.w, ROW), style(13.0, 450, pal.dim, Align::Left));
        }
        self.draw_marks(p, ui, r);
        ui.caret = caret;
        let (more, at) = self.area.slack();
        if more > 0.0 {
            let long = (r.h * r.h / (r.h + more)).max(24.0);
            p.fill(rect(w - 8.0, r.y + (r.h - long) * at / more, 4.0, long), 2.0, pal.text.alpha(0.28));
        }
        let b = |x: f32| rect(x, 4.0, 30.0, 30.0);
        ui.icon(p, b(6.0), '\u{E710}', false, tr!("Nova nota (Ctrl+N)"), Act::New);
        ui.icon(p, b(w - 100.0), if self.n.top { '\u{E841}' } else { '\u{E718}' }, self.n.top, if self.n.top { tr!("Sempre na frente") } else { tr!("Deixar sempre na frente") }, Act::Pin);
        ui.icon(p, b(w - 68.0), '\u{E712}', false, tr!("Mais"), Act::Menu(true));
        let c = b(w - 36.0);
        p.icon('\u{E8BB}', c, 10.0, pal.text);
        ui.push_tip(c, Act::Quit, tr!("Fechar"));
        if self.menu {
            self.draw_menu(p, ui);
        }
    }
    fn closing(&mut self, d: &mut Desk<Self>) -> bool {
        if self.gone {
            return true;
        }
        // Fechada por quem atualiza os programas, ela continua valendo como aberta.
        let open = win::leaving();
        self.stale |= self.n.open != open;
        self.n.open = open;
        if self.save(d) || win::leaving() {
            return true;
        }
        self.n.open = true;
        let _ = d.ask(tr!("Fechar sem salvar?"), tr!("O Windows não deixou gravar esta nota."), vec![Reply { text: tr!("Voltar"), tone: Tone::Accent, act: None }, Reply { text: tr!("Fechar"), tone: Tone::Red, act: Some(Act::QuitAnyway) }]);
        false
    }
    fn drag(&mut self, d: &mut Desk<Self>, a: Act, at: (f32, f32), end: bool) -> Result<()> {
        if a != Act::Text {
            return Ok(());
        }
        let i = self.area.at(at, &self.field);
        if self.held {
            // Uma ponta fica onde o dedo desceu.
            let (a, b) = self.field.span();
            let from = if self.field.caret == a { b } else { a };
            self.field.mark(from, i);
        } else {
            self.field.mark(i, i);
        }
        if end {
            paper::settle(&mut self.field, false);
        }
        self.held = !end;
        self.area.follow = true;
        d.paint();
        Ok(())
    }
    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        match a {
            Act::Text => {}
            Act::Check(i) => self.edit(d, false, |f| paper::check(f, i)),
            Act::New => store::spawn(&["--nova"]),
            Act::Pin => {
                self.n.top = !self.n.top;
                self.order(d);
                self.touch(d);
            }
            Act::Menu(on) => self.menu = on,
            Act::Color(c) => {
                (self.n.color, self.menu) = (c, false);
                self.paint_color(d);
                self.touch(d);
            }
            Act::Boxes => {
                self.menu = false;
                self.edit(d, false, paper::cycle);
            }
            Act::List => {
                self.menu = false;
                store::spawn(&[]);
            }
            Act::Trash => {
                self.n.open = false;
                self.stale = true;
                // Sem texto nenhum não há o que guardar.
                if !self.real && self.field.is_empty() || self.save(d) && store::carry(self.n.id, &self.dir, &store::trash(&self.dir)) {
                    self.gone = true;
                    d.quit();
                } else {
                    (self.n.open, self.menu) = (true, false);
                    d.say(tr!("Não foi possível apagar"));
                }
            }
            Act::Quit => d.quit(),
            Act::QuitAnyway => {
                self.gone = true;
                d.quit();
            }
        }
        d.paint();
        Ok(())
    }
    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        match e {
            Ev::Wake => {
                if self.quiet {
                    let _ = unsafe { ShowWindow(d.hwnd, SW_SHOWNOACTIVATE) };
                } else {
                    win::show(d.hwnd);
                }
                self.save(d);
            }
            Ev::Timer(SAVE) => {
                self.save(d);
            }
            Ev::Away => {
                self.menu = false;
                d.timer(MOVED, 300);
                d.paint();
            }
            Ev::Timer(MOVED) => {
                let mut r = RECT::default();
                let _ = unsafe { GetWindowRect(d.hwnd, &mut r) };
                if std::mem::replace(&mut self.last, r) == r && !win::held(VK_LBUTTON) {
                    d.stop(MOVED);
                    self.save(d);
                }
            }
            // A lista pede: quem escreve nesta nota é só esta janela.
            Ev::Drop => {
                for s in win::dropped() {
                    let s = s.to_string_lossy().into_owned();
                    if let Some(c) = s.strip_prefix("cor ").and_then(|c| c.parse().ok()) {
                        self.act(d, Act::Color(c))?;
                    } else if s == "apagar" {
                        self.act(d, Act::Trash)?;
                    }
                }
            }
            // Nos testes o teclado de verdade nunca está aqui.
            Ev::Active(on) if !cfg!(debug_assertions) => {
                self.on = on;
                d.paint();
            }
            Ev::Wheel(n, ..) => {
                if self.area.wheel(n) {
                    d.paint();
                }
            }
            Ev::Double(x, y) => {
                let i = self.area.at((x as f32 / d.k, y as f32 / d.k), &self.field);
                paper::pick_word(&mut self.field, i);
                d.paint();
            }
            Ev::Right(..) => {
                self.menu = !self.menu;
                d.paint();
            }
            Ev::Char(c) if !self.menu && !(win::held(VK_CONTROL) && !win::held(VK_MENU)) && (!c.is_control() || c == '\r' || c == '\t') => self.edit(d, true, |f| paper::write(f, c)),
            Ev::Key(k) => return self.key(d, VIRTUAL_KEY(k)),
            _ => {}
        }
        Ok(())
    }
}
impl Paper {
    fn key(&mut self, d: &mut Desk<Self>, k: VIRTUAL_KEY) -> Result<()> {
        let (ctrl, shift) = (win::held(VK_CONTROL) && !win::held(VK_MENU), win::held(VK_SHIFT));
        match k {
            VK_ESCAPE => self.menu = false,
            VK_F10 | VK_APPS => self.menu = !self.menu,
            VK_N if ctrl => return self.act(d, Act::New),
            VK_W if ctrl => return self.act(d, Act::Quit),
            VK_D if ctrl => return self.act(d, Act::Trash),
            VK_H if ctrl => return self.act(d, Act::List),
            VK_T if ctrl => return self.act(d, Act::Pin),
            VK_L if ctrl => return self.act(d, Act::Boxes),
            _ if ctrl && (VK_1.0..=VK_6.0).contains(&k.0) => return self.act(d, Act::Color((k.0 - VK_1.0) as u8)),
            VK_S if ctrl => {
                self.save(d);
            }
            _ if self.menu => {}
            VK_RETURN if ctrl => self.edit(d, false, paper::check_here),
            VK_Z | VK_Y if ctrl => {
                if self.past.go(&mut self.field, k == VK_Y || shift) {
                    self.changed(d);
                }
            }
            VK_V if ctrl => {
                let t = ops::text().unwrap_or_default();
                self.edit(d, false, |f| paper::paste(f, &t));
            }
            VK_C | VK_X if ctrl => {
                let t = paper::plain(&self.field.marked());
                if !t.is_empty() && ops::put_text(d.hwnd, &t.replace('\n', "\r\n")).is_ok() && k == VK_X {
                    self.edit(d, false, |f| paper::paste(f, ""));
                }
            }
            VK_UP | VK_DOWN | VK_HOME | VK_END if !ctrl => {
                self.area.step(&mut self.field, k, shift);
                paper::settle(&mut self.field, false);
            }
            VK_PRIOR | VK_NEXT => {
                let n = (self.area.room().h / ROW).max(1.0) as usize;
                (0..n).for_each(|_| self.area.step(&mut self.field, if k == VK_PRIOR { VK_UP } else { VK_DOWN }, shift));
                paper::settle(&mut self.field, false);
            }
            VK_BACK | VK_DELETE => self.edit(d, true, |f| paper::key(f, k, ctrl, shift)),
            _ => {
                let was = self.field.span();
                paper::key(&mut self.field, k, ctrl, shift);
                self.area.follow |= was != self.field.span();
            }
        }
        d.paint();
        Ok(())
    }
}
