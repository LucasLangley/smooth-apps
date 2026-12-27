//! Smooth Write: documentos com formatação, em .docx e .rtf, no lugar do WordPad.
#![windows_subsystem = "windows"]
mod board;
mod docx;
mod draft;
mod files;
mod form;
mod html;
mod lay;
mod model;
mod pack;
mod pop;
mod print;
mod rtf;
mod sample;
mod shelf;
mod tools;
mod view;
mod xml;

use files::{Hold, Then};
use model::*;
use pop::{Gone, Pop, What};
use smooth_base::field::{Did, Field};
use smooth_base::menu::{Item, Row};
use smooth_base::shell::{self, About, Desk, Program, Tone, Ui, BAR, MINE, PAD};
use smooth_base::win::{self, Ev};
use smooth_base::{ops, style, tr};
use smooth_compose::{Align, Painter};
use smooth_shapes::{rect, Rect};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use view::View;
use windows::core::Result;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

/// A cor de um link novo.
pub const LINK: u32 = 0x0b61c4;
const FOOT: f32 = 32.0;
const SCROLL: usize = MINE;
const DRAFT: usize = MINE + 1;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Act {
    // Arquivo.
    New,
    Open,
    Save,
    SaveAs,
    Print,
    Pdf,
    More,
    SaveNext,
    DropNext,
    Sure(u8),
    Reload,
    KeepMine,
    Losses,
    Recover,
    Forget,
    ForgetNow,
    Quit,
    // Letras.
    PickStyle,
    PickFont,
    PickSize,
    PickInk,
    PickPen,
    PickPara,
    Style(u8),
    Font(usize),
    Size(u16),
    Ink(Option<u32>),
    Pen(Option<u32>),
    Bold,
    Italic,
    Under,
    Strike,
    Plain,
    // Parágrafos.
    Side(Side),
    List(Mark),
    Indent(bool),
    Tall(u16),
    Space(bool),
    Fresh,
    Restart,
    Close,
    Tab(bool),
    // Texto.
    Enter,
    Turn,
    Break,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    PastePlain,
    Erase,
    Back(bool),
    Del(bool),
    All,
    Go(Way, bool),
    // Busca, links e imagens.
    Find,
    Replace,
    Link,
    Hide,
    Next,
    Prev,
    Case,
    One,
    Every,
    SetLink,
    Unlink,
    Visit,
    First,
    Second,
    Picture,
    Fit(u8),
    // A janela.
    Zoom(i32),
    Dark,
    Page,
    Shade,
}
/// Para onde o cursor anda.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Way {
    Left,
    Right,
    WordLeft,
    WordRight,
    Up,
    Down,
    PageUp,
    PageDown,
    Home,
    End,
    Top,
    Bottom,
}
#[derive(Clone, Copy, PartialEq)]
enum Strip {
    None,
    Find,
    Replace,
    Link,
}
#[derive(Clone, Copy, PartialEq)]
enum Focus {
    Page,
    First,
    Second,
}

/// O que um atalho faz, esteja o cursor onde estiver.
fn anywhere(k: VIRTUAL_KEY, ctrl: bool, shift: bool) -> Option<Act> {
    Some(match k {
        VK_N if ctrl => Act::New,
        VK_O if ctrl => Act::Open,
        VK_S if ctrl && shift => Act::SaveAs,
        VK_S if ctrl => Act::Save,
        VK_F12 => Act::SaveAs,
        VK_P if ctrl => Act::Print,
        VK_W | VK_F4 if ctrl => Act::Quit,
        VK_F if ctrl => Act::Find,
        VK_H if ctrl => Act::Replace,
        VK_F3 if shift => Act::Prev,
        VK_F3 => Act::Next,
        VK_OEM_PLUS | VK_ADD if ctrl => Act::Zoom(1),
        VK_OEM_MINUS | VK_SUBTRACT if ctrl => Act::Zoom(-1),
        VK_0 | VK_NUMPAD0 if ctrl => Act::Zoom(0),
        _ => return None,
    })
}
/// O que uma tecla faz com o cursor na folha.
fn page_key(k: VIRTUAL_KEY, ctrl: bool, shift: bool) -> Option<Act> {
    Some(match k {
        VK_B if ctrl => Act::Bold,
        VK_I if ctrl => Act::Italic,
        VK_U if ctrl => Act::Under,
        VK_E if ctrl => Act::Side(Side::Center),
        VK_L if ctrl && shift => Act::List(Mark::Dot),
        VK_L if ctrl => Act::Side(Side::Left),
        VK_R if ctrl => Act::Side(Side::Right),
        VK_J if ctrl => Act::Side(Side::Both),
        VK_K if ctrl => Act::Link,
        VK_SPACE if ctrl => Act::Plain,
        VK_Z if ctrl && shift => Act::Redo,
        VK_Z if ctrl => Act::Undo,
        VK_Y if ctrl => Act::Redo,
        VK_X if ctrl => Act::Cut,
        VK_C | VK_INSERT if ctrl => Act::Copy,
        VK_V if ctrl && shift => Act::PastePlain,
        VK_V if ctrl => Act::Paste,
        VK_INSERT if shift => Act::Paste,
        VK_DELETE if shift => Act::Cut,
        VK_A if ctrl => Act::All,
        VK_RETURN if ctrl => Act::Break,
        VK_RETURN if shift => Act::Turn,
        VK_RETURN => Act::Enter,
        VK_TAB if !ctrl => Act::Tab(!shift),
        VK_BACK => Act::Back(ctrl),
        VK_DELETE => Act::Del(ctrl),
        VK_LEFT => Act::Go(if ctrl { Way::WordLeft } else { Way::Left }, shift),
        VK_RIGHT => Act::Go(if ctrl { Way::WordRight } else { Way::Right }, shift),
        VK_HOME => Act::Go(if ctrl { Way::Top } else { Way::Home }, shift),
        VK_END => Act::Go(if ctrl { Way::Bottom } else { Way::End }, shift),
        VK_UP => Act::Go(Way::Up, shift),
        VK_DOWN => Act::Go(Way::Down, shift),
        VK_PRIOR => Act::Go(Way::PageUp, shift),
        VK_NEXT => Act::Go(Way::PageDown, shift),
        _ => return None,
    })
}

pub struct Write {
    doc: Doc,
    caret: Pos,
    anchor: Pos,
    /// O jeito escolhido com nada marcado: vale para a próxima letra.
    pen: Option<Face>,
    view: View,
    fonts: Rc<lay::Fonts>,
    names: Vec<String>,
    dark: bool,
    files: Hold,
    strip: Strip,
    focus: Focus,
    active: bool,
    first: Field,
    second: Field,
    /// Onde começa o texto de cada campo.
    from: [f32; 2],
    case: bool,
    marks: Vec<(usize, usize, usize)>,
    searched: u64,
    /// A coluna que as setas para cima e para baixo tentam manter.
    want: Option<f32>,
    grip: Option<f32>,
    selecting: bool,
    word: Option<Sel>,
    double: Option<(Instant, (f32, f32))>,
    pop: Option<Pop>,
    gone: Option<Gone>,
    count: (u64, Sel, String),
}
type Sel = (Pos, Pos);

fn item(icon: char, text: &'static str, keys: &'static str, act: Act) -> Row<Act> {
    Row::Item(Item { icon, text, keys, on: true, red: false, act })
}
fn tick(text: &'static str, on: bool, act: Act) -> Row<Act> {
    item(if on { '\u{E73E}' } else { ' ' }, text, "", act)
}
fn thousands(n: usize) -> String {
    let s = n.to_string();
    let mut o = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            o.push(if smooth_base::lang::comma() == "," { '.' } else { ',' });
        }
        o.push(c);
    }
    o
}
/// Um endereço escrito de qualquer jeito, pronto para o link.
fn address(s: &str) -> Option<String> {
    let s = s.trim();
    if s.is_empty() || s.contains(char::is_whitespace) {
        return None;
    }
    let low = s.to_lowercase();
    Some(if low.starts_with("http://") || low.starts_with("https://") || low.starts_with("mailto:") || s.starts_with('#') {
        s.into()
    } else if s.contains('@') && !s.contains('/') {
        format!("mailto:{s}")
    } else {
        format!("https://{s}")
    })
}

impl Write {
    fn span(&self) -> Sel {
        (self.caret.min(self.anchor), self.caret.max(self.anchor))
    }
    fn sel(&self) -> Sel {
        (self.caret, self.anchor)
    }
    fn bars(&self) -> f32 {
        match self.strip {
            Strip::None => 0.0,
            Strip::Replace => 84.0,
            _ => 44.0,
        }
    }
    fn sheet(&self, size: (f32, f32)) -> Rect {
        let y = BAR + tools::places(size.0).1 + self.bars();
        rect(PAD, y, size.0 - PAD * 2.0, (size.1 - y - FOOT).max(40.0))
    }
    /// O jeito das letras onde o cursor está, ou do começo do trecho marcado.
    fn face(&self) -> Arc<Face> {
        if let Some(p) = &self.pen {
            return Arc::new(p.clone());
        }
        let (a, b) = self.span();
        let p = &self.doc.paras()[a.line];
        match p.spans().find(|(s, e, _)| a != b && *s <= a.at && a.at < *e) {
            Some((_, _, f)) => f.clone(),
            None => p.pen(a.at),
        }
    }
    /// Põe na tela o que mudou no texto, no cursor ou na rolagem.
    fn show(&mut self, d: &mut Desk<Self>) -> Result<()> {
        let v = self.sheet(d.size);
        self.view.place(v.inset(1.0, 1.0), &self.doc)?;
        let c = std::mem::take(&mut self.doc.changes);
        self.view.changed(&self.doc, c);
        let finding = matches!(self.strip, Strip::Find | Strip::Replace);
        if finding && self.searched != self.doc.state() {
            self.search();
        }
        d.title = format!("{}{}", if self.doc.dirty() { "• " } else { "" }, self.files.name());
        d.sub = self.files.place();
        d.free = 34.0 * 7.0 + 26.0;
        d.paint();
        let marks: &[_] = if finding { &self.marks } else { &[] };
        let focus = self.focus == Focus::Page && self.active && self.pop.is_none() && !self.files.opening();
        self.view.paint(&self.doc, &d.theme, (self.caret, self.anchor), focus, marks)
    }
    /// O texto ou o cursor mudou: repinta e deixa o cursor à vista.
    fn moved(&mut self, d: &mut Desk<Self>, middle: bool) -> Result<()> {
        let c = std::mem::take(&mut self.doc.changes);
        self.view.changed(&self.doc, c);
        self.view.stale();
        self.view.reveal(&self.doc, self.caret, middle, d.theme.motion.sink())?;
        self.show(d)
    }
    fn set(&mut self, d: &mut Desk<Self>, to: Pos, keep: bool) -> Result<()> {
        self.caret = to;
        if !keep {
            self.anchor = to;
        }
        self.doc.seal();
        (self.want, self.pen) = (None, None);
        self.moved(d, false)
    }
    /// Depois de uma edição, o cursor fica no fim do que entrou.
    fn land(&mut self, d: &mut Desk<Self>, to: Pos) -> Result<()> {
        (self.caret, self.anchor) = (to, to);
        (self.want, self.pen) = (None, None);
        self.moved(d, false)
    }
    fn put(&mut self, d: &mut Desk<Self>, s: &str, why: Why) -> Result<()> {
        let (a, b) = self.span();
        let mut f = self.face();
        if f.pic.is_some() || a != b && f.link.is_some() && self.pen.is_none() {
            f = self.doc.paras()[a.line].pen(a.at);
        }
        let to = self.doc.insert(a, b, s, &f, self.sel(), why);
        self.land(d, to)
    }
    fn erase(&mut self, d: &mut Desk<Self>, back: bool, word: bool) -> Result<()> {
        let (mut a, mut b) = self.span();
        let mut why = Why::Other;
        if a == b {
            let f = self.doc.paras()[a.line].fmt;
            if back && a.at == 0 && (f.list.is_some() || f.pad > 0 || f.first != 0) {
                // No começo do item, primeiro sai o marcador, depois o recuo.
                let sel = self.sel();
                self.doc.shape(a.line, a.line, sel, |p| if p.fmt.list.take().is_none() { (p.fmt.pad, p.fmt.first) = (0, 0) } else { p.fmt.first = 0 });
                return self.moved(d, false);
            }
            why = Why::Erase;
            match (back, word) {
                (true, true) => a = self.doc.word_left(a),
                (true, false) => a = self.doc.left(a),
                (false, true) => b = self.doc.word_right(b),
                (false, false) => b = self.doc.right(b),
            }
        }
        if a == b {
            return Ok(());
        }
        let to = self.doc.swap(a, b, vec![], true, self.sel(), why);
        self.land(d, to)
    }
    /// Muda as letras marcadas; sem nada marcado, muda a próxima.
    fn letters(&mut self, d: &mut Desk<Self>, f: impl Fn(&mut Face)) -> Result<()> {
        let (a, b) = self.span();
        if a != b {
            self.doc.paint(a, b, self.sel(), f);
            return self.moved(d, false);
        }
        let mut q = Face { pic: None, ..(*self.face()).clone() };
        f(&mut q);
        if self.doc.paras()[a.line].text.is_empty() {
            self.doc.paint(a, a, self.sel(), f);
        }
        self.pen = Some(q);
        self.moved(d, false)
    }
    fn paras(&mut self, d: &mut Desk<Self>, f: impl Fn(&mut Para)) -> Result<()> {
        let (a, b) = self.span();
        // Marcado até o começo do seguinte, esse não entra.
        let last = if b.at == 0 && b.line > a.line { b.line - 1 } else { b.line };
        self.doc.shape(a.line, last, self.sel(), f);
        self.pen = None;
        self.moved(d, false)
    }
    fn list(&mut self, d: &mut Desk<Self>, m: Mark) -> Result<()> {
        let (a, b) = self.span();
        let all = &self.doc.paras()[a.line..=b.line];
        if all.iter().all(|p| p.fmt.list.is_some_and(|l| l.mark == m)) {
            return self.paras(d, |p| (p.fmt.list, p.fmt.pad, p.fmt.first) = (None, 0, 0));
        }
        self.paras(d, |p| {
            let level = p.fmt.list.map_or(0, |l| l.level);
            p.fmt.list = Some(List { mark: m, level, close: false, start: None });
            (p.fmt.pad, p.fmt.first, p.fmt.head) = (STEP * (level as i32 + 1), -360, 0);
        })
    }
    fn indent(&mut self, d: &mut Desk<Self>, more: bool) -> Result<()> {
        self.paras(d, |p| {
            let by = if more { STEP } else { -STEP };
            match &mut p.fmt.list {
                Some(l) => {
                    let to = (l.level as i32 + by.signum()).clamp(0, 8);
                    if to != l.level as i32 {
                        (l.level, l.start) = (to as u8, None);
                        p.fmt.pad = (p.fmt.pad + by).max(360);
                    }
                }
                None => p.fmt.pad = (p.fmt.pad + by).clamp(0, STEP * 10),
            }
        })
    }
    fn style(&mut self, d: &mut Desk<Self>, h: u8) -> Result<()> {
        let base = self.doc.text.base.clone();
        self.paras(d, |p| {
            let to = docx::heading(&base, h);
            let f = |q: &mut Face| (q.size, q.bold) = (to.size, to.bold);
            let n = p.text.len();
            p.paint(0, n, &f);
            let mut q = (*p.face).clone();
            f(&mut q);
            p.face = Arc::new(q);
            if h > 0 {
                (p.fmt.list, p.fmt.pad, p.fmt.first) = (None, 0, 0);
            }
            (p.fmt.head, p.fmt.before, p.fmt.after) = (h, if h > 0 { 240 } else { 0 }, 120);
        })
    }
    fn go(&mut self, d: &mut Desk<Self>, w: Way, keep: bool) -> Result<()> {
        let (a, b) = self.span();
        let c = self.caret;
        let to = match w {
            Way::Left if a != b && !keep => a,
            Way::Right if a != b && !keep => b,
            Way::Left => self.doc.left(c),
            Way::Right => self.doc.right(c),
            Way::WordLeft => self.doc.word_left(c),
            Way::WordRight => self.doc.word_right(c),
            Way::Home => self.view.edge(&self.doc, c, false),
            Way::End => self.view.edge(&self.doc, c, true),
            Way::Top => Pos::default(),
            Way::Bottom => self.doc.end(),
            Way::Up | Way::Down | Way::PageUp | Way::PageDown => {
                let x = self.want.unwrap_or_else(|| self.view.spot(&self.doc, c).0);
                let down = matches!(w, Way::Down | Way::PageDown);
                let to = if matches!(w, Way::Up | Way::Down) { self.view.vertical(&self.doc, c, x, down) } else { self.view.leap(&self.doc, c, x, down) };
                self.set(d, to, keep)?;
                self.want = Some(x);
                return Ok(());
            }
        };
        self.set(d, to, keep)
    }

    // ---- busca e links ---------------------------------------------------------------------

    fn search(&mut self) {
        self.marks = self.doc.find(&self.first.string(), self.case);
        self.searched = self.doc.state();
        self.view.stale();
    }
    /// Qual dos achados está marcado agora.
    fn current(&self) -> Option<usize> {
        let (a, b) = self.span();
        let i = self.marks.partition_point(|m| pos(m.0, m.1) < a);
        self.marks.get(i).filter(|m| a == pos(m.0, m.1) && b == pos(m.0, m.2)).map(|_| i)
    }
    fn jump(&mut self, d: &mut Desk<Self>, back: bool, stay: bool) -> Result<()> {
        self.search();
        if self.marks.is_empty() {
            return self.show(d);
        }
        let (a, b) = self.span();
        let i = if back {
            self.marks.iter().rposition(|m| pos(m.0, m.1) < a).unwrap_or(self.marks.len() - 1)
        } else {
            let from = if stay { a } else { b };
            self.marks.iter().position(|m| pos(m.0, m.1) >= from).unwrap_or(0)
        };
        let m = self.marks[i];
        (self.anchor, self.caret) = (pos(m.0, m.1), pos(m.0, m.2));
        (self.want, self.pen) = (None, None);
        self.moved(d, true)
    }
    fn strip(&mut self, d: &mut Desk<Self>, s: Strip) -> Result<()> {
        let (a, b) = self.span();
        if s == Strip::Link {
            self.first = Field::new(self.face().link.as_deref().unwrap_or(""));
        } else if a != b && a.line == b.line {
            let t: String = self.doc.paras()[a.line].text[a.at..b.at].chars().filter(|c| *c != PIC && *c != TURN).collect();
            self.first = Field::new(&t);
        } else if self.strip == Strip::Link {
            self.first = Field::default();
        }
        self.first.mark_all();
        self.strip = s;
        self.focus = if s == Strip::None { Focus::Page } else { Focus::First };
        self.searched = 0;
        self.view.stale();
        self.show(d)
    }
    fn typed(&mut self, d: &mut Desk<Self>) -> Result<()> {
        if self.focus != Focus::First || self.strip == Strip::Link {
            return self.show(d);
        }
        self.jump(d, false, true)
    }
    /// O link inteiro em volta do cursor, com o trecho que ele cobre.
    fn link(&self) -> Option<(Arc<str>, usize, usize)> {
        let c = self.span().0;
        let p = &self.doc.paras()[c.line];
        let l = p.spans().find(|(s, e, f)| f.link.is_some() && *s <= c.at && c.at <= *e)?.2.link.clone()?;
        let mut span: Option<(usize, usize)> = None;
        for (s, e, f) in p.spans() {
            if f.link.as_ref() == Some(&l) {
                match &mut span {
                    Some(x) if x.1 == s => x.1 = e,
                    Some(x) if x.0 <= c.at && c.at <= x.1 => break,
                    _ => span = Some((s, e)),
                }
            }
        }
        span.map(|(s, e)| (l, s, e))
    }
    fn set_link(&mut self, d: &mut Desk<Self>, to: Option<String>) -> Result<()> {
        let (mut a, mut b) = self.span();
        if a == b {
            if let Some((_, s, e)) = self.link() {
                (a, b) = (pos(a.line, s), pos(a.line, e));
            } else if to.is_some() {
                let w = self.doc.word(a);
                let t = &self.doc.paras()[a.line].text[w.0.at..w.1.at];
                if t.chars().any(char::is_alphanumeric) {
                    (a, b) = w;
                }
            }
        }
        let sel = self.sel();
        let look = |q: &mut Face| {
            q.link = to.as_deref().map(Into::into);
            (q.under, q.color) = (to.is_some(), to.as_ref().map(|_| LINK));
        };
        if a != b {
            self.doc.paint(a, b, sel, look);
        } else if let Some(t) = &to {
            // Sem texto para virar link, o próprio endereço entra.
            let mut q = Face { pic: None, ..(*self.face()).clone() };
            look(&mut q);
            let end = self.doc.insert(a, a, t, &Arc::new(q), sel, Why::Other);
            (self.caret, self.anchor) = (end, end);
        }
        (self.strip, self.focus, self.pen) = (Strip::None, Focus::Page, None);
        self.moved(d, false)
    }
    fn visit(&mut self, d: &mut Desk<Self>) -> Result<()> {
        let Some((l, ..)) = self.link() else { return Ok(()) };
        if !l.starts_with("https://") && !l.starts_with("http://") {
            d.say(tr!("Só links da internet abrem daqui"));
        } else if ops::pretend() {
            d.say(&*l);
        } else {
            ops::browse(&l);
        }
        Ok(())
    }

    // ---- teclado e mouse -------------------------------------------------------------------

    fn key(&mut self, d: &mut Desk<Self>, k: VIRTUAL_KEY) -> Result<()> {
        let shift = win::held(VK_SHIFT);
        // AltGr chega como Ctrl e Alt juntos, e serve para escrever.
        let ctrl = win::held(VK_CONTROL) && !win::held(VK_MENU);
        if self.pop.is_some() {
            return self.pop_key(d, k);
        }
        if let Some(a) = anywhere(k, ctrl, shift) {
            return self.act(d, a);
        }
        if k == VK_ESCAPE && self.strip != Strip::None {
            return self.act(d, Act::Hide);
        }
        if self.focus != Focus::Page {
            return self.field_key(d, k, ctrl, shift);
        }
        match k {
            VK_UP | VK_DOWN if ctrl => {
                self.view.roll(if k == VK_UP { -40.0 } else { 40.0 }, d.theme.motion.sink())?;
                self.show(d)
            }
            VK_APPS => {
                let (x, y, h) = self.view.on_screen(&self.doc, self.caret);
                let v = self.view.view;
                self.context(d, (x + 20.0, (y + h).clamp(v.y, v.bottom())))
            }
            _ => match page_key(k, ctrl, shift) {
                Some(a) => self.act(d, a),
                None => Ok(()),
            },
        }
    }
    fn field_key(&mut self, d: &mut Desk<Self>, k: VIRTUAL_KEY, ctrl: bool, shift: bool) -> Result<()> {
        let first = self.focus == Focus::First;
        match k {
            VK_RETURN if self.strip == Strip::Link => return self.act(d, Act::SetLink),
            VK_RETURN if first => return self.jump(d, shift, false),
            VK_RETURN => return self.act(d, Act::One),
            VK_TAB if self.strip == Strip::Replace => {
                self.focus = if first { Focus::Second } else { Focus::First };
                return self.show(d);
            }
            _ => {}
        }
        let f = if first { &mut self.first } else { &mut self.second };
        let mut did = f.key(k, ctrl, shift);
        match k {
            VK_C | VK_X if ctrl && !f.marked().is_empty() => {
                if ops::put_text(d.hwnd, &f.marked()).is_ok() && k == VK_X {
                    f.insert("");
                    did = Did::Changed;
                }
            }
            VK_V if ctrl => {
                if let Some(s) = ops::text() {
                    f.insert(s.lines().next().unwrap_or(""));
                    did = Did::Changed;
                }
            }
            _ => {}
        }
        match did {
            Did::Changed => self.typed(d),
            Did::Moved => {
                d.paint();
                Ok(())
            }
            Did::Nothing => Ok(()),
        }
    }
    fn open_pop(&mut self, d: &mut Desk<Self>, what: What) -> Result<()> {
        let a = match what {
            What::Font => Act::PickFont,
            What::Size => Act::PickSize,
            What::Ink => Act::PickInk,
            What::Pen => Act::PickPen,
        };
        let from = tools::places(d.size.0).0.into_iter().find(|t| t.0 == a).map_or(rect(PAD, BAR, 40.0, 34.0), |t| t.1);
        self.fill_pop(d, what, from, String::new())
    }
    fn fill_pop(&mut self, d: &mut Desk<Self>, what: What, from: Rect, query: String) -> Result<()> {
        self.shut_pop(d)?;
        if self.names.is_empty() {
            self.names = self.fonts.families();
        }
        let f = self.face();
        let now = if what == What::Font { f.font.to_string() } else { pop::points(f.size) };
        self.pop = Some(Pop::new(d, what, from, query, &self.names, &now, if what == What::Ink { f.color } else { f.mark })?);
        self.show(d)
    }
    fn shut_pop(&mut self, d: &mut Desk<Self>) -> Result<()> {
        if let Some(p) = self.pop.take() {
            self.gone = Some(p.close(d)?);
            self.view.stale();
        }
        Ok(())
    }
    fn pop_key(&mut self, d: &mut Desk<Self>, k: VIRTUAL_KEY) -> Result<()> {
        let Some(p) = &mut self.pop else { return Ok(()) };
        match k {
            VK_UP | VK_DOWN => p.step(d, k == VK_DOWN),
            VK_RETURN => match p.enter() {
                Some(a) => {
                    self.shut_pop(d)?;
                    self.act(d, a)
                }
                None => Ok(()),
            },
            VK_ESCAPE => {
                self.shut_pop(d)?;
                self.show(d)
            }
            VK_BACK if !p.query.is_empty() => {
                let (what, from, mut q) = (p.what, p.from(), p.query.clone());
                q.pop();
                self.fill_pop(d, what, from, q)
            }
            _ => Ok(()),
        }
    }
    fn context(&mut self, d: &mut Desk<Self>, at: (f32, f32)) -> Result<()> {
        let mut v = vec![];
        let (a, b) = self.span();
        if a != b && self.doc.paras()[a.line].pic(a.at).is_some() {
            v.extend([item('\u{E8B9}', tr!("Imagem na largura da folha"), "", Act::Fit(100)), item(' ', tr!("Metade da largura"), "", Act::Fit(50)), item(' ', tr!("Um quarto da largura"), "", Act::Fit(25)), item(' ', tr!("Tamanho original"), "", Act::Fit(0)), Row::Line]);
        }
        if self.link().is_some() {
            v.extend([item('\u{E774}', tr!("Abrir o link"), tr!("Ctrl+clique"), Act::Visit), item('\u{E71B}', tr!("Mudar o link"), "Ctrl+K", Act::Link), item(' ', tr!("Tirar o link"), "", Act::Unlink), Row::Line]);
        }
        if a != b {
            v.extend([item('\u{E8C6}', tr!("Recortar"), "Ctrl+X", Act::Cut), item('\u{E8C8}', tr!("Copiar"), "Ctrl+C", Act::Copy)]);
        }
        v.extend([item('\u{E77F}', tr!("Colar"), "Ctrl+V", Act::Paste), item(' ', tr!("Colar sem formato"), "Ctrl+Shift+V", Act::PastePlain)]);
        if a != b {
            v.extend([item('\u{E74D}', tr!("Apagar"), "Del", Act::Erase), item(' ', tr!("Tirar o formato"), "", Act::Plain)]);
        }
        v.push(Row::Line);
        let (u, r) = self.doc.can();
        if u {
            v.push(item('\u{E7A7}', tr!("Desfazer"), "Ctrl+Z", Act::Undo));
        }
        if r {
            v.push(item('\u{E7A6}', tr!("Refazer"), "Ctrl+Y", Act::Redo));
        }
        v.push(item('\u{E8B3}', tr!("Selecionar tudo"), "Ctrl+A", Act::All));
        d.menu(at, &v)
    }
    fn pull(&mut self, d: &mut Desk<Self>, at: (f32, f32)) -> Result<()> {
        let v = self.view.view;
        let p = self.view.at(&self.doc, at.0, at.1.clamp(v.y, v.bottom() - 2.0));
        match self.word {
            Some((a, b)) => {
                let w = self.doc.word(p);
                (self.anchor, self.caret) = if p < a { (b, w.0) } else { (a, b.max(w.1)) };
            }
            None => self.caret = p,
        }
        self.want = None;
        self.view.stale();
        self.show(d)
    }
    fn press(&mut self, d: &mut Desk<Self>, at: (f32, f32)) -> Result<()> {
        self.selecting = true;
        let was = std::mem::replace(&mut self.focus, Focus::Page);
        self.pen = None;
        self.view.stale();
        if let Some(t) = self.view.thumb().filter(|t| at.0 >= t.x - 5.0) {
            self.grip = Some(if at.1 >= t.y && at.1 <= t.bottom() { at.1 - t.y } else { t.h / 2.0 });
            return self.show(d);
        }
        if self.double.take().is_some_and(|(t, p)| t.elapsed() < Duration::from_millis(450) && (p.0 - at.0).abs() + (p.1 - at.1).abs() < 8.0) {
            // Terceiro clique: o parágrafo todo.
            let l = self.caret.line;
            let all = (pos(l, 0), pos(l, self.doc.paras()[l].text.len()));
            ((self.anchor, self.caret), self.word) = (all, Some(all));
            return self.show(d);
        }
        self.doc.seal();
        self.want = None;
        let keep = win::held(VK_SHIFT) && was == Focus::Page;
        if let Some(p) = self.view.pic_at(&self.doc, at.0, at.1).filter(|_| !keep) {
            let all = (p, pos(p.line, p.at + PIC.len_utf8()));
            ((self.anchor, self.caret), self.word) = (all, Some(all));
            return self.show(d);
        }
        self.caret = self.view.at(&self.doc, at.0, at.1);
        if !keep {
            self.anchor = self.caret;
        }
        self.show(d)?;
        if win::held(VK_CONTROL) { self.visit(d) } else { Ok(()) }
    }
    fn paste(&mut self, d: &mut Desk<Self>, plain: bool) -> Result<()> {
        if !plain {
            if let Some((v, lost)) = board::rich() {
                let (a, b) = self.span();
                let to = self.doc.swap(a, b, v, false, self.sel(), Why::Other);
                if lost != 0 {
                    d.say(tr!("Colado sem o que não cabe aqui: {}", form::names(lost).join("; ")));
                }
                return self.land(d, to);
            }
        }
        match ops::text() {
            Some(s) => self.put(d, &s, Why::Other),
            None => {
                self.files.paste(d);
                self.show(d)
            }
        }
    }
    fn fit(&mut self, d: &mut Desk<Self>, part: u8) -> Result<()> {
        let room = self.doc.text.paper.room();
        self.letters(d, move |f| {
            let Some(p) = &f.pic else { return };
            let Some((w, h)) = form::dims(&p.data) else { return };
            let (w, h) = (w.max(1) as f32, h.max(1) as f32);
            // 15 é o tamanho de um pixel em 1/20 de ponto.
            let mut to = if part == 0 { w * 15.0 } else { room.0 as f32 * part as f32 / 100.0 }.min(room.0 as f32);
            to = to.min(room.1 as f32 * w / h);
            f.pic = Some(Arc::new(Pic { w: (to as u32).max(15), h: ((to * h / w) as u32).max(15), ..(**p).clone() }));
        })
    }
    /// Uma imagem entra no lugar do trecho marcado, do tamanho dela ou o que couber.
    fn picture(&mut self, d: &mut Desk<Self>, p: Pic) -> Result<()> {
        let room = self.doc.text.paper.room();
        let k = (room.0 as f32 / p.w as f32).min(room.1 as f32 * 0.8 / p.h as f32).min(1.0);
        let p = Pic { w: ((p.w as f32 * k) as u32).max(15), h: ((p.h as f32 * k) as u32).max(15), ..p };
        let (a, b) = self.span();
        let f = self.doc.paras()[a.line].pen(a.at);
        let mut q = Para::new(f.clone(), Fmt::default());
        q.push_pic(Arc::new(p), &f);
        let to = self.doc.swap(a, b, vec![q], true, self.sel(), Why::Other);
        self.land(d, to)
    }
    /// Outro documento na janela.
    fn fresh(&mut self, d: &mut Desk<Self>, t: Text) -> Result<()> {
        self.doc = Doc::new(t);
        (self.caret, self.anchor, self.pen, self.want) = (Pos::default(), Pos::default(), None, None);
        (self.searched, self.focus, self.count.0) = (0, Focus::Page, 0);
        if self.strip == Strip::Link {
            self.strip = Strip::None;
        }
        let v = self.sheet(d.size);
        self.view.place(v.inset(1.0, 1.0), &self.doc)?;
        self.view.reset(&self.doc);
        self.view.scroll_to(0.0, None)?;
        self.view.appear(&d.theme)?;
        self.show(d)
    }
    fn count(&mut self) -> String {
        let key = (self.doc.state(), self.span());
        if (self.count.0, self.count.1) != key {
            let (a, b) = key.1;
            let (n, c) = if a == b { self.view.total() } else { self.doc.piece(a, b).iter().map(|p| view::count(&p.text)).fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1)) };
            let w = if n == 1 { tr!("1 palavra").to_string() } else { tr!("{} palavras", thousands(n)) };
            let c = if c == 1 { tr!("1 caractere").to_string() } else { tr!("{} caracteres", thousands(c)) };
            self.count = (key.0, key.1, if a == b { format!("{w}   ·   {c}") } else { tr!("Marcado: {}   ·   {}", w, c) });
        }
        self.count.2.clone()
    }
    fn now(&self) -> tools::Now {
        let f = self.face();
        let p = &self.doc.paras()[self.span().0.line].fmt;
        tools::Now {
            style: match p.head {
                1 => tr!("Título 1"),
                2 => tr!("Título 2"),
                3 => tr!("Título 3"),
                _ => tr!("Texto"),
            },
            font: f.font.to_string(),
            size: pop::points(f.size),
            on: [f.bold, f.italic, f.under, f.strike],
            ink: f.color,
            pen: f.mark,
            side: p.side,
            list: p.list.map(|l| l.mark),
            link: f.link.is_some(),
        }
    }
    fn view(d: &Desk<Self>, fonts: &Rc<lay::Fonts>, zoom: f32, dark: bool) -> Result<View> {
        View::new(&d.gfx, fonts.clone(), &d.front, &d.theme, d.k, shelf::Shelf::new(d.bell()), zoom, dark && d.theme.pal.dark)
    }
}

impl Program for Write {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothWrite", name: "Documentos", folder: if cfg!(debug_assertions) { "Smooth Write Teste" } else { "Smooth Write" }, icon: '\u{E8A5}', size: (940.0, 660.0), min: (620.0, 460.0) };

    fn new(d: &mut Desk<Self>) -> Result<Self> {
        let fonts = Rc::new(lay::Fonts::new()?);
        let dark = d.saved("folha") != Some("branca");
        let zoom = d.saved("zoom").and_then(|z| z.parse().ok()).unwrap_or(1.0f32).clamp(0.3, 4.0);
        let view = Self::view(d, &fonts, zoom, dark)?;
        let (mut text, mut path) = (Text::default(), None);
        for a in std::env::args_os().skip(1) {
            match a.to_str() {
                Some("--exemplo") if ops::pretend() => text = sample::text(),
                Some("--exemplo-longo") if ops::pretend() => text = sample::long(300),
                _ => path = path.or(Some(PathBuf::from(a))),
            }
        }
        let mut w = Write {
            doc: Doc::new(text),
            caret: Pos::default(),
            anchor: Pos::default(),
            pen: None,
            view,
            fonts,
            names: vec![],
            dark,
            files: Hold::new(d),
            strip: Strip::None,
            focus: Focus::Page,
            active: true,
            first: Field::default(),
            second: Field::default(),
            from: [0.0; 2],
            case: false,
            marks: vec![],
            searched: 0,
            want: None,
            grip: None,
            selecting: false,
            word: None,
            double: None,
            pop: None,
            gone: None,
            count: (0, Default::default(), String::new()),
        };
        w.view.place(w.sheet(d.size).inset(1.0, 1.0), &w.doc)?;
        w.view.reset(&w.doc);
        win::accept(d.hwnd);
        d.timer(DRAFT, 15_000);
        if let Some(p) = path {
            w.open(d, p)?;
        }
        Ok(w)
    }
    fn keep(&self) -> Vec<(&'static str, String)> {
        vec![("zoom", format!("{:.3}", self.view.zoom)), ("folha", if self.dark { "tema" } else { "branca" }.into())]
    }
    fn closing(&mut self, d: &mut Desk<Self>) -> bool {
        if self.files.saving() {
            // Fecha sozinho assim que terminar.
            self.files.then = Then::Leave;
            return false;
        }
        if self.doc.dirty() {
            let _ = self.unsaved(d, Then::Leave);
            return false;
        }
        self.files.den.drop_file();
        true
    }

    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        let (w, h) = ui.size;
        let mut x = ui.bar.right() - 34.0;
        let can = self.doc.can();
        for (g, tip, a, on, lit) in [
            ('\u{E712}', tr!("Mais"), Act::More, false, true),
            ('\u{E721}', tr!("Procurar (Ctrl+F)"), Act::Find, matches!(self.strip, Strip::Find | Strip::Replace), true),
            ('\u{E7A6}', tr!("Refazer (Ctrl+Y)"), Act::Redo, false, can.1),
            ('\u{E7A7}', tr!("Desfazer (Ctrl+Z)"), Act::Undo, false, can.0),
            ('\u{E74E}', tr!("Salvar (Ctrl+S)"), Act::Save, false, true),
            ('\u{E838}', tr!("Abrir (Ctrl+O)"), Act::Open, false, true),
            ('\u{E710}', tr!("Documento novo (Ctrl+N)"), Act::New, false, true),
        ] {
            let r = rect(x, 11.0, 34.0, 34.0);
            if lit {
                ui.icon(p, r, g, on, tip, a);
            } else {
                p.icon(g, r, 14.0, pal.faint);
            }
            x -= 34.0;
        }
        tools::draw(p, ui, &self.now());

        let mut y = BAR + tools::places(w).1;
        if self.strip != Strip::None {
            let link = self.strip == Strip::Link;
            let r = rect(PAD, y, (w - PAD * 2.0 - if link { 300.0 } else { 206.0 }).clamp(120.0, 420.0), 36.0);
            let (hint, glyph) = if link { (tr!("Endereço, como exemplo.com"), '\u{E71B}') } else { (tr!("Procurar"), '\u{E721}') };
            self.from[0] = ui.field(p, r, glyph, hint, &self.first, self.focus == Focus::First, Act::First);
            let mut x = r.right() + 8.0;
            if link {
                ui.button(p, rect(x, y + 1.0, 100.0, 34.0), tr!("Pôr link"), Tone::Accent, Act::SetLink);
                if self.link().is_some() {
                    ui.button(p, rect(x + 106.0, y + 1.0, 100.0, 34.0), tr!("Tirar link"), Tone::Plain, Act::Unlink);
                }
            } else {
                let n = self.marks.len();
                let s = match self.current() {
                    _ if self.first.is_empty() => String::new(),
                    _ if n == 0 => tr!("nada").into(),
                    Some(i) => format!("{}/{n}", i + 1),
                    None => n.to_string(),
                };
                p.text(&s, rect(x, y, 62.0, 36.0), style(12.0, 500, if n == 0 { pal.bad } else { pal.dim }, Align::Left));
                x += 62.0;
                ui.icon(p, rect(x, y + 1.0, 34.0, 34.0), '\u{E70E}', false, tr!("Anterior (Shift+F3)"), Act::Prev);
                ui.icon(p, rect(x + 34.0, y + 1.0, 34.0, 34.0), '\u{E70D}', false, tr!("Próximo (F3)"), Act::Next);
                ui.icon(p, rect(x + 68.0, y + 1.0, 34.0, 34.0), '\u{E8E9}', self.case, tr!("Diferenciar maiúsculas"), Act::Case);
            }
            ui.icon(p, rect(w - PAD - 34.0, y + 1.0, 34.0, 34.0), '\u{E8BB}', false, tr!("Fechar (Esc)"), Act::Hide);
            if self.strip == Strip::Replace {
                let r = rect(PAD, y + 40.0, r.w, 36.0);
                self.from[1] = ui.field(p, r, '\u{E8AB}', tr!("Trocar por"), &self.second, self.focus == Focus::Second, Act::Second);
                ui.button(p, rect(r.right() + 8.0, r.y + 1.0, 78.0, 34.0), tr!("Trocar"), Tone::Plain, Act::One);
                ui.button(p, rect(r.right() + 92.0, r.y + 1.0, 106.0, 34.0), tr!("Trocar todas"), Tone::Plain, Act::Every);
            }
            y += self.bars();
        }
        let _ = y;
        let r = self.sheet(ui.size);
        p.fill(r, 12.0, pal.well);
        p.stroke(r, 12.0, 1.0, pal.line);
        ui.text(r, Act::Page);

        // Em baixo: quanto se escreveu, o tamanho na tela e como o arquivo é guardado.
        let y = h - FOOT + 2.0;
        let mut right = w - PAD - 2.0;
        let mut pill = |s: &str, a: Act, c, ui: &mut Ui<Act>| {
            let long = p.measure(s, 11.5, 450) + 18.0;
            right -= long;
            let r = rect(right, y + 2.0, long, FOOT - 8.0);
            p.text(s, r, style(11.5, 450, c, Align::Center));
            ui.round(r, 8.0, a);
        };
        pill(&format!("{:.0}%", self.view.zoom * 100.0), Act::Zoom(0), pal.dim, ui);
        pill(self.files.note.form.name(), Act::SaveAs, pal.dim, ui);
        if self.files.note.lost != 0 {
            pill(tr!("Parte deste arquivo não cabe aqui"), Act::Losses, pal.warn, ui);
        }
        let s = self.files.busy().map_or_else(|| self.count(), str::to_string);
        p.text(&s, rect(PAD + 6.0, y, right - PAD - 14.0, FOOT - 4.0), style(11.5, 450, pal.dim, Align::Left));
        if self.pop.is_some() {
            ui.still(rect(0.0, 0.0, w, h), Act::Shade);
        }
    }

    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        // Enquanto outro documento chega, este não muda.
        if self.files.opening() && !matches!(a, Act::Zoom(_) | Act::Shade | Act::Hide | Act::Quit) {
            return Ok(());
        }
        match a {
            Act::New | Act::Open | Act::Save | Act::SaveAs | Act::Print | Act::Pdf | Act::SaveNext | Act::DropNext | Act::Sure(_) | Act::Reload | Act::KeepMine | Act::Losses | Act::Recover | Act::Forget | Act::ForgetNow | Act::Picture => self.file_act(d, a),
            Act::Quit => {
                d.quit();
                Ok(())
            }
            Act::More => {
                let mut v = vec![
                    item('\u{E792}', tr!("Salvar como"), "Ctrl+Shift+S", Act::SaveAs),
                    item('\u{E749}', tr!("Imprimir"), "Ctrl+P", Act::Print),
                    item('\u{EA90}', tr!("Exportar em PDF"), "", Act::Pdf),
                    Row::Line,
                    item('\u{E8AB}', tr!("Procurar e trocar"), "Ctrl+H", Act::Replace),
                    item('\u{E7C3}', tr!("Página nova"), "Ctrl+Enter", Act::Break),
                    item(' ', tr!("Tirar o formato"), "", Act::Plain),
                    Row::Line,
                    item('\u{E8A3}', tr!("Mais perto"), "Ctrl +", Act::Zoom(1)),
                    item('\u{E71F}', tr!("Mais longe"), "Ctrl -", Act::Zoom(-1)),
                ];
                if d.theme.pal.dark {
                    v.push(tick(tr!("Folha escura no tema escuro"), self.dark, Act::Dark));
                }
                if !self.files.orphans.is_empty() {
                    v.extend([Row::Line, item('\u{E81C}', tr!("Recuperar o que não foi salvo"), "", Act::Recover), item(' ', tr!("Apagar o que não foi salvo"), "", Act::Forget)]);
                }
                d.menu((d.size.0 - 10.0, BAR - 4.0), &v)
            }

            Act::PickStyle => {
                let h = self.doc.paras()[self.span().0.line].fmt.head;
                let at = tools::places(d.size.0).0[0].1;
                d.menu((at.x, at.bottom() + 6.0), &[tick(tr!("Texto"), h == 0, Act::Style(0)), tick(tr!("Título 1"), h == 1, Act::Style(1)), tick(tr!("Título 2"), h == 2, Act::Style(2)), tick(tr!("Título 3"), h == 3, Act::Style(3))])
            }
            Act::PickFont => self.open_pop(d, What::Font),
            Act::PickSize => self.open_pop(d, What::Size),
            Act::PickInk => self.open_pop(d, What::Ink),
            Act::PickPen => self.open_pop(d, What::Pen),
            Act::PickPara => {
                let f = self.doc.paras()[self.span().0.line].fmt;
                let at = tools::places(d.size.0).0.into_iter().find(|t| t.0 == a).map_or(rect(0.0, BAR, 1.0, 1.0), |t| t.1);
                let tall = |t: &'static str, n| tick(t, f.line == Line::Times(n), Act::Tall(n));
                let mut v = vec![
                    tall(tr!("Linhas juntas (1,0)"), 240),
                    tall(tr!("Um pouco soltas (1,15)"), 276),
                    tall(tr!("Uma e meia (1,5)"), 360),
                    tall(tr!("Dobro (2,0)"), 480),
                    Row::Line,
                    tick(tr!("Espaço depois do parágrafo"), f.after > 0, Act::Space(f.after == 0)),
                    tick(tr!("Começar em página nova"), f.fresh, Act::Fresh),
                    Row::Line,
                    tick(tr!("Lista com a, b, c"), f.list.is_some_and(|l| l.mark == Mark::Low), Act::List(Mark::Low)),
                    tick(tr!("Lista com i, ii, iii"), f.list.is_some_and(|l| l.mark == Mark::RomanLow), Act::List(Mark::RomanLow)),
                ];
                if let Some(l) = f.list.filter(|l| l.mark != Mark::Dot) {
                    v.extend([tick(tr!("Parêntese no lugar do ponto"), l.close, Act::Close), tick(tr!("Recomeçar a contagem aqui"), l.start.is_some(), Act::Restart)]);
                }
                d.menu((at.x, at.bottom() + 6.0), &v)
            }
            Act::Style(h) => self.style(d, h),
            Act::Font(i) => match self.names.get(i).cloned() {
                Some(n) => self.letters(d, move |f| f.font = n.as_str().into()),
                None => Ok(()),
            },
            Act::Size(n) => self.letters(d, move |f| f.size = n),
            Act::Ink(c) => self.letters(d, move |f| f.color = c),
            Act::Pen(c) => self.letters(d, move |f| f.mark = c),
            Act::Bold => {
                let on = !self.face().bold;
                self.letters(d, move |f| f.bold = on)
            }
            Act::Italic => {
                let on = !self.face().italic;
                self.letters(d, move |f| f.italic = on)
            }
            Act::Under => {
                let on = !self.face().under;
                self.letters(d, move |f| f.under = on)
            }
            Act::Strike => {
                let on = !self.face().strike;
                self.letters(d, move |f| f.strike = on)
            }
            Act::Plain => {
                let base = self.doc.text.base.clone();
                self.letters(d, move |f| *f = Face { link: f.link.clone(), pic: f.pic.clone(), color: f.link.as_ref().map(|_| LINK), under: f.link.is_some(), ..(*base).clone() })
            }

            Act::Side(s) => self.paras(d, move |p| p.fmt.side = s),
            Act::List(m) => self.list(d, m),
            Act::Indent(more) => self.indent(d, more),
            Act::Tall(n) => self.paras(d, move |p| p.fmt.line = Line::Times(n)),
            Act::Space(on) => self.paras(d, move |p| p.fmt.after = if on { 120 } else { 0 }),
            Act::Fresh => {
                let on = !self.doc.paras()[self.span().0.line].fmt.fresh;
                let (l, sel) = (self.span().0.line, self.sel());
                self.doc.shape(l, l, sel, |p| p.fmt.fresh = on);
                self.moved(d, false)
            }
            Act::Restart => {
                let (l, sel) = (self.span().0.line, self.sel());
                self.doc.shape(l, l, sel, |p| p.fmt.list = p.fmt.list.map(|l| List { start: if l.start.is_some() { None } else { Some(1) }, ..l }));
                self.moved(d, false)
            }
            Act::Close => {
                let on = !self.doc.paras()[self.span().0.line].fmt.list.is_some_and(|l| l.close);
                self.paras(d, move |p| p.fmt.list = p.fmt.list.map(|l| List { close: on, ..l }))
            }
            Act::Tab(more) => {
                let (a, b) = self.span();
                let p = &self.doc.paras()[a.line];
                // Numa lista muda o nível; com vários parágrafos, o recuo; no meio do texto, é um espaço.
                if a.line != b.line || p.fmt.list.is_some() && a.at == 0 || !more || p.fmt.list.is_some() && p.text.is_empty() {
                    return self.indent(d, more);
                }
                self.put(d, "\t", Why::Type)
            }

            Act::Enter => {
                let (a, b) = self.span();
                let p = &self.doc.paras()[a.line];
                if a == b && p.text.is_empty() && p.fmt.list.is_some() {
                    // Enter num item vazio sobe um nível, e no primeiro sai da lista.
                    return if p.fmt.list.is_some_and(|l| l.level > 0) { self.indent(d, false) } else { self.paras(d, |p| (p.fmt.list, p.fmt.pad, p.fmt.first) = (None, 0, 0)) };
                }
                let pen = self.pen.take();
                let to = self.doc.split(a, b, self.sel());
                self.land(d, to)?;
                // O que se escolheu para a próxima letra continua valendo na linha nova.
                self.pen = pen;
                Ok(())
            }
            Act::Turn => self.put(d, "\u{2028}", Why::Type),
            Act::Break => {
                let (a, b) = self.span();
                let to = self.doc.split(a, b, self.sel());
                self.doc.shape(to.line, to.line, (to, to), |p| p.fmt.fresh = true);
                self.land(d, to)
            }
            Act::Undo | Act::Redo => {
                let Some(to) = (if a == Act::Undo { self.doc.undo() } else { self.doc.redo() }) else { return Ok(()) };
                (self.caret, self.anchor) = (self.doc.clamp(to.0), self.doc.clamp(to.1));
                (self.want, self.pen) = (None, None);
                self.moved(d, false)
            }
            Act::Cut | Act::Copy => {
                let (from, to) = self.span();
                if from == to {
                    return Ok(());
                }
                if board::copy(d.hwnd, &self.doc.piece(from, to), &self.doc.text).is_err() {
                    // Sem ter copiado, recortar perderia o texto.
                    d.say(tr!("Outro programa está usando a área de transferência"));
                    return Ok(());
                }
                if a == Act::Cut { self.erase(d, false, false) } else { Ok(()) }
            }
            Act::Paste => self.paste(d, false),
            Act::PastePlain => self.paste(d, true),
            Act::Erase => self.erase(d, false, false),
            Act::Back(word) => self.erase(d, true, word),
            Act::Del(word) => self.erase(d, false, word),
            Act::All => {
                (self.anchor, self.caret, self.pen) = (Pos::default(), self.doc.end(), None);
                self.view.stale();
                self.show(d)
            }
            Act::Go(w, keep) => self.go(d, w, keep),

            Act::Find => self.strip(d, if self.strip == Strip::Replace { Strip::Replace } else { Strip::Find }),
            Act::Replace => self.strip(d, Strip::Replace),
            Act::Link => self.strip(d, Strip::Link),
            Act::Hide => {
                (self.strip, self.focus) = (Strip::None, Focus::Page);
                self.view.stale();
                self.show(d)
            }
            Act::Next | Act::Prev => {
                if self.first.is_empty() || !matches!(self.strip, Strip::Find | Strip::Replace) {
                    return self.strip(d, Strip::Find);
                }
                self.jump(d, a == Act::Prev, false)
            }
            Act::Case => {
                self.case = !self.case;
                self.search();
                self.show(d)
            }
            Act::One => {
                if let Some(i) = self.current() {
                    let (m, s) = (self.marks[i], self.second.string());
                    self.doc.swap_all(&[m], &s, self.sel());
                    let to = pos(m.0, m.1 + s.len());
                    (self.caret, self.anchor) = (to, to);
                }
                self.jump(d, false, true)
            }
            Act::Every => {
                self.search();
                let n = self.marks.len();
                let s = self.second.string();
                self.doc.swap_all(&self.marks, &s, self.sel());
                self.caret = self.doc.clamp(self.caret);
                self.anchor = self.caret;
                d.say(match n {
                    0 => tr!("Nada para trocar").to_string(),
                    1 => tr!("1 troca").into(),
                    n => tr!("{} trocas", thousands(n)),
                });
                self.moved(d, false)
            }
            Act::SetLink => match address(&self.first.string()) {
                Some(l) => self.set_link(d, Some(l)),
                None if self.first.is_empty() => self.set_link(d, None),
                None => {
                    d.say(tr!("Um endereço não tem espaços"));
                    Ok(())
                }
            },
            Act::Unlink => self.set_link(d, None),
            Act::Visit => self.visit(d),
            Act::Fit(part) => self.fit(d, part),

            Act::Zoom(n) => {
                let z = match n {
                    0 => 1.0,
                    n => self.view.zoom * 1.1f32.powi(n),
                };
                self.view.set_zoom(z, None, &self.doc)?;
                self.show(d)
            }
            Act::Dark => {
                self.dark = !self.dark;
                self.view.dark = self.dark && d.theme.pal.dark;
                self.view.stale();
                self.show(d)
            }
            Act::Shade => {
                let (Some(at), Some(p)) = (d.mouse, &self.pop) else { return Ok(()) };
                match p.pick(at) {
                    Ok(None) => Ok(()),
                    Ok(Some(a)) => {
                        self.shut_pop(d)?;
                        self.act(d, a)
                    }
                    Err(()) => {
                        self.shut_pop(d)?;
                        self.show(d)
                    }
                }
            }
            Act::First | Act::Second | Act::Page => Ok(()),
        }
    }

    fn drag(&mut self, d: &mut Desk<Self>, a: Act, at: (f32, f32), end: bool) -> Result<()> {
        match a {
            Act::First | Act::Second => {
                let i = usize::from(a == Act::Second);
                let f = if i == 0 { &mut self.first } else { &mut self.second };
                let to = d.gfx.shared.char_at(&f.string(), 13.0, 400, at.0 - self.from[i]);
                let from = if self.selecting { let s = f.span(); if f.caret == s.0 { s.1 } else { s.0 } } else { to };
                f.mark(from, to);
                self.selecting = !end;
                let to = if i == 0 { Focus::First } else { Focus::Second };
                if self.focus != to {
                    self.focus = to;
                    self.view.stale();
                    return self.show(d);
                }
                Ok(())
            }
            Act::Page => {
                if !self.selecting && !end {
                    return self.press(d, at);
                }
                if let Some(g) = self.grip {
                    self.view.drag_thumb(at.1, g)?;
                } else if self.selecting && !(end && self.word.is_some()) {
                    let v = self.view.view;
                    if (at.1 < v.y || at.1 > v.bottom()) && !end { d.timer(SCROLL, 30) } else { d.stop(SCROLL) }
                    self.pull(d, at)?;
                }
                if end {
                    (self.selecting, self.grip, self.word) = (false, None, None);
                    d.stop(SCROLL);
                }
                self.show(d)
            }
            _ => Ok(()),
        }
    }

    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        let k = d.k;
        let dip = |x: i32, y: i32| (x as f32 / k, y as f32 / k);
        match e {
            Ev::Key(c) => self.key(d, VIRTUAL_KEY(c)),
            Ev::Char(c) if !c.is_control() && (!win::held(VK_CONTROL) || win::held(VK_MENU)) => {
                if let Some(p) = &self.pop {
                    if !p.typing() || p.what == What::Size && !(c.is_ascii_digit() || matches!(c, ',' | '.')) || p.query.is_empty() && c == ' ' {
                        return Ok(());
                    }
                    let (what, from, q) = (p.what, p.from(), format!("{}{c}", p.query));
                    return self.fill_pop(d, what, from, q);
                }
                if self.files.opening() {
                    return Ok(());
                }
                match self.focus {
                    Focus::Page => self.put(d, c.encode_utf8(&mut [0; 4]), Why::Type),
                    f => {
                        let f = if f == Focus::First { &mut self.first } else { &mut self.second };
                        f.insert(c.encode_utf8(&mut [0; 4]));
                        self.typed(d)
                    }
                }
            }
            Ev::Move(x, y) => {
                let at = dip(x, y);
                match &mut self.pop {
                    Some(p) => p.over(d, at),
                    None => Ok(()),
                }
            }
            Ev::Double(x, y) => {
                let at = dip(x, y);
                if !self.view.view.contains(at.0, at.1) {
                    // Duplo clique num campo marca tudo.
                    if self.focus == Focus::First { self.first.mark_all() } else { self.second.mark_all() }
                    d.paint();
                    return Ok(());
                }
                let p = self.view.at(&self.doc, at.0, at.1);
                let w = self.doc.word(p);
                (self.anchor, self.caret) = w;
                (self.word, self.selecting, self.focus, self.pen) = (Some(w), true, Focus::Page, None);
                self.double = Some((Instant::now(), at));
                self.view.stale();
                self.show(d)
            }
            Ev::Right(x, y) => {
                let at = dip(x, y);
                if self.pop.is_some() {
                    self.shut_pop(d)?;
                    return self.show(d);
                }
                if !self.view.view.contains(at.0, at.1) {
                    return Ok(());
                }
                (self.focus, self.pen) = (Focus::Page, None);
                let p = self.view.at(&self.doc, at.0, at.1);
                let (a, b) = self.span();
                if let Some(q) = self.view.pic_at(&self.doc, at.0, at.1) {
                    (self.anchor, self.caret) = (q, pos(q.line, q.at + PIC.len_utf8()));
                } else if p < a || p > b || a == b {
                    (self.caret, self.anchor) = (p, p);
                }
                self.view.stale();
                self.show(d)
            }
            Ev::Menu(x, y) => {
                let at = dip(x, y);
                if self.view.view.contains(at.0, at.1) && self.pop.is_none() { self.context(d, at) } else { Ok(()) }
            }
            Ev::Wheel(n, x, y) => {
                let by = n as f32 / 120.0;
                if let Some(p) = &mut self.pop {
                    p.roll(d, -by * 96.0)?;
                    let at = dip(x, y);
                    return p.over(d, at);
                }
                if win::held(VK_CONTROL) {
                    let at = dip(x, y).1.clamp(self.view.view.y, self.view.view.bottom());
                    self.view.set_zoom(self.view.zoom * 1.1f32.powf(by), Some(at), &self.doc)?;
                } else {
                    self.view.roll(-by * 110.0, d.theme.motion.sink())?;
                }
                self.show(d)
            }
            Ev::Timer(SCROLL) => {
                let (Some(at), v) = (d.mouse, self.view.view) else { return Ok(()) };
                let by = if at.1 < v.y { at.1 - v.y } else { (at.1 - v.bottom()).max(0.0) };
                self.view.roll(by.clamp(-90.0, 90.0) * 0.6, None)?;
                self.pull(d, at)
            }
            Ev::Timer(DRAFT) => {
                self.draft(d);
                Ok(())
            }
            Ev::Wake => {
                if self.view.shelf.collect() {
                    self.view.stale();
                }
                self.heard(d)?;
                self.show(d)
            }
            Ev::Active(on) => {
                self.active = on;
                self.view.stale();
                self.show(d)?;
                if on {
                    self.check(d)
                } else {
                    self.draft(d);
                    Ok(())
                }
            }
            Ev::Drop => {
                let all = win::dropped();
                self.dropped(d, all)
            }
            _ => Ok(()),
        }
    }

    fn placed(&mut self, d: &mut Desk<Self>, fresh: bool) -> Result<()> {
        // As listas abertas não acompanham a janela: fecham.
        self.shut_pop(d)?;
        self.gone = None;
        let y = self.view.y.target();
        if fresh {
            self.view = Self::view(d, &self.fonts, self.view.zoom, self.dark)?;
            self.view.place(self.sheet(d.size).inset(1.0, 1.0), &self.doc)?;
            self.view.reset(&self.doc);
        }
        self.view.place(self.sheet(d.size).inset(1.0, 1.0), &self.doc)?;
        self.view.scroll_to(y, None)?;
        self.show(d)
    }
}

fn main() {
    shell::run::<Write>();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn atalhos() {
        let any = |k, c, s| anywhere(k, c, s);
        assert_eq!([any(VK_N, true, false), any(VK_O, true, false), any(VK_S, true, false), any(VK_S, true, true)], [Some(Act::New), Some(Act::Open), Some(Act::Save), Some(Act::SaveAs)]);
        assert_eq!([any(VK_F, true, false), any(VK_H, true, false), any(VK_F3, false, true), any(VK_P, true, false)], [Some(Act::Find), Some(Act::Replace), Some(Act::Prev), Some(Act::Print)]);
        // Sem Ctrl, uma letra é só uma letra.
        for k in [VK_N, VK_S, VK_B, VK_Z, VK_V, VK_E, VK_0] {
            assert_eq!((any(k, false, false), page_key(k, false, true)), (None, None));
        }
        let page = |k, c, s| page_key(k, c, s).unwrap();
        assert_eq!([page(VK_B, true, false), page(VK_I, true, false), page(VK_U, true, false)], [Act::Bold, Act::Italic, Act::Under]);
        assert_eq!([VK_E, VK_L, VK_R, VK_J].map(|k| page(k, true, false)), [Side::Center, Side::Left, Side::Right, Side::Both].map(Act::Side));
        assert_eq!([VK_Z, VK_Y, VK_A, VK_C, VK_X, VK_V].map(|k| page(k, true, false)), [Act::Undo, Act::Redo, Act::All, Act::Copy, Act::Cut, Act::Paste]);
        assert_eq!((page(VK_V, true, true), page(VK_Z, true, true)), (Act::PastePlain, Act::Redo));
        assert_eq!((page(VK_TAB, false, false), page(VK_TAB, false, true)), (Act::Tab(true), Act::Tab(false)));
        assert_eq!((page(VK_LEFT, true, true), page(VK_HOME, false, false), page(VK_HOME, true, false)), (Act::Go(Way::WordLeft, true), Act::Go(Way::Home, false), Act::Go(Way::Top, false)));
        assert_eq!((page(VK_NEXT, false, true), page(VK_END, true, true)), (Act::Go(Way::PageDown, true), Act::Go(Way::Bottom, true)));
        assert_eq!((page(VK_RETURN, false, false), page(VK_RETURN, false, true), page(VK_RETURN, true, false)), (Act::Enter, Act::Turn, Act::Break));
    }
    #[test]
    fn enderecos() {
        let a = |s: &str| address(s).unwrap_or_default();
        assert_eq!((a(" exemplo.com/a "), a("ana@exemplo.com"), a("http://x"), a("dois nomes"), a("")), ("https://exemplo.com/a".into(), "mailto:ana@exemplo.com".into(), "http://x".into(), String::new(), String::new()));
    }
}
