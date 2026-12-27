#![windows_subsystem = "windows"]
//! Smooth Notes: um bloco de notas com abas, busca e o cursor que desliza.
mod doc;
mod page;

use smooth_base::tr;
use doc::{decode, encode, ending, pos, Doc, Enc, Eol, Pos, Why};
use page::{Look, Page};
use smooth_base::field::{Did, Field};
use smooth_base::menu::{Item, Row};
use smooth_base::shell::{self, About, Desk, Program, Reply, Tone, Ui, BAR, MINE, PAD};
use smooth_base::win::{self, Ev};
use smooth_base::{ops, pick, style};
use smooth_compose::{Align, Painter};
use smooth_shapes::{rect, Rect};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};
use windows::core::*;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

const TYPES: [(&str, &str); 2] = [("Texto", "*.txt;*.md;*.log;*.csv;*.json;*.xml;*.ini;*.toml;*.yaml;*.yml"), ("Todos os arquivos", "*.*")];
const FOOT: f32 = 32.0;
const SCROLL: usize = MINE;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Act {
    New,
    Open,
    Save,
    SaveAs,
    Tab(usize),
    Shut(usize),
    More,
    Wrap,
    Numbers,
    Mono,
    Zoom(i32),
    PickEnc,
    PickEol,
    SetEnc(Enc),
    SetEol(Eol),
    Find,
    Replace,
    Goto,
    Hide,
    Next,
    Prev,
    Case,
    One,
    Every,
    First,
    Second,
    Page,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    Erase,
    All,
    Now,
    SaveClose,
    DropClose,
    Over,
    InUtf8,
    Reload,
}
/// O que fazer depois de salvar.
#[derive(Clone, Copy, PartialEq)]
enum Then {
    Stay,
    Close,
    Leave,
}
#[derive(Clone, Copy, PartialEq)]
enum Strip {
    None,
    Find,
    Replace,
    Goto,
}
#[derive(Clone, Copy, PartialEq)]
enum Focus {
    Page,
    First,
    Second,
}
type Stamp = Option<(SystemTime, u64)>;
struct Tab {
    doc: Doc,
    path: Option<PathBuf>,
    enc: Enc,
    eol: Eol,
    caret: Pos,
    anchor: Pos,
    y: f32,
    stamp: Stamp,
    /// Número de quem ainda não tem arquivo.
    n: usize,
}
impl Tab {
    fn name(&self) -> String {
        match self.path.as_ref().and_then(|p| p.file_name()) {
            Some(n) => n.to_string_lossy().into(),
            None if self.n == 1 => tr!("Sem título").into(),
            None => tr!("Sem título {}", self.n),
        }
    }
    fn span(&self) -> (Pos, Pos) {
        (self.caret.min(self.anchor), self.caret.max(self.anchor))
    }
}
fn stamp(p: &Path) -> Stamp {
    let m = std::fs::metadata(p).ok()?;
    Some((m.modified().ok()?, m.len()))
}

struct Notes {
    tabs: Vec<Tab>,
    at: usize,
    page: Page,
    look: Look,
    strip: Strip,
    focus: Focus,
    active: bool,
    first: Field,
    second: Field,
    /// Onde começa o texto de cada campo.
    from: [f32; 2],
    case: bool,
    marks: Vec<(usize, usize, usize)>,
    searched: (u64, usize),
    /// A coluna que as setas para cima e para baixo tentam manter.
    want: Option<f32>,
    grip: Option<f32>,
    selecting: bool,
    word: Option<(Pos, Pos)>,
    double: Option<(Instant, (f32, f32))>,
    then: Then,
    chars: (u64, usize, usize),
}

fn item(icon: char, text: &'static str, keys: &'static str, act: Act) -> Row<Act> {
    Row::Item(Item { icon, text, keys, on: true, red: false, act })
}
fn tick(text: &'static str, keys: &'static str, on: bool, act: Act) -> Row<Act> {
    Row::Item(Item { icon: if on { '\u{E73E}' } else { ' ' }, text, keys, on: true, red: false, act })
}
fn bars(strip: Strip) -> f32 {
    match strip {
        Strip::None => 0.0,
        Strip::Replace => 84.0,
        _ => 44.0,
    }
}

impl Notes {
    fn blank(&self) -> Tab {
        let n = (1..).find(|n| !self.tabs.iter().any(|t| t.path.is_none() && t.n == *n)).unwrap();
        Tab { doc: Doc::new(""), path: None, enc: Enc::Utf8, eol: Eol::CrLf, caret: Pos::default(), anchor: Pos::default(), y: 0.0, stamp: None, n }
    }
    fn top(&self) -> f32 {
        BAR + if self.tabs.len() > 1 { 40.0 } else { 0.0 } + bars(self.strip)
    }
    fn sheet(&self, size: (f32, f32)) -> Rect {
        let y = self.top();
        rect(PAD, y, size.0 - PAD * 2.0, (size.1 - y - FOOT).max(40.0))
    }
    /// Põe na tela o que mudou no texto, no cursor ou na rolagem.
    fn show(&mut self, d: &mut Desk<Self>) -> Result<()> {
        let v = self.sheet(d.size);
        let t = &mut self.tabs[self.at];
        self.page.place(v.inset(1.0, 1.0), &t.doc)?;
        let c = std::mem::take(&mut t.doc.changes);
        if !c.is_empty() {
            self.page.changed(&t.doc, c);
        }
        if self.strip != Strip::None && self.searched != (t.doc.version, self.at) {
            self.search();
        }
        let t = &self.tabs[self.at];
        let marks: &[_] = if matches!(self.strip, Strip::Find | Strip::Replace) { &self.marks } else { &[] };
        let mark = if t.doc.dirty() { "• " } else { "" };
        d.title = format!("{mark}{}", t.name());
        d.sub = t.path.as_ref().and_then(|p| p.parent()).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
        d.free = if d.size.0 < 560.0 { 128.0 } else { 200.0 };
        d.paint();
        self.page.paint(&t.doc, &d.theme, (t.caret, t.anchor), self.focus == Focus::Page && self.active, marks, true)
    }
    /// O texto, o cursor ou o trecho marcado mudou: repinta e deixa o cursor à vista.
    fn moved(&mut self, d: &mut Desk<Self>, middle: bool) -> Result<()> {
        let c = std::mem::take(&mut self.tabs[self.at].doc.changes);
        self.page.changed(&self.tabs[self.at].doc, c);
        let t = &self.tabs[self.at];
        self.page.reveal(&t.doc, t.caret, middle, d.theme.motion.sink())?;
        self.show(d)
    }
    fn set(&mut self, d: &mut Desk<Self>, to: Pos, keep: bool) -> Result<()> {
        let t = &mut self.tabs[self.at];
        t.caret = to;
        if !keep {
            t.anchor = to;
        }
        t.doc.seal();
        self.want = None;
        self.moved(d, false)
    }
    fn put(&mut self, d: &mut Desk<Self>, s: &str, why: Why) -> Result<()> {
        let t = &mut self.tabs[self.at];
        let (a, b) = t.span();
        t.caret = t.doc.replace(a, b, s, (t.caret, t.anchor), why);
        t.anchor = t.caret;
        self.want = None;
        self.moved(d, false)
    }
    fn erase(&mut self, d: &mut Desk<Self>, back: bool, word: bool) -> Result<()> {
        let t = &mut self.tabs[self.at];
        let marks = (t.caret, t.anchor);
        let (mut a, mut b) = t.span();
        let mut why = Why::Other;
        if a == b {
            why = Why::Erase;
            match (back, word) {
                (true, true) => a = t.doc.word_left(a),
                (true, false) => a = t.doc.left(a),
                (false, true) => b = t.doc.word_right(b),
                (false, false) => b = t.doc.right(b),
            }
        }
        if a == b {
            return Ok(());
        }
        t.caret = t.doc.replace(a, b, "", marks, why);
        t.anchor = t.caret;
        self.want = None;
        self.moved(d, false)
    }
    /// Tab com várias linhas marcadas empurra todas; com Shift, puxa.
    fn indent(&mut self, d: &mut Desk<Self>, out: bool) -> Result<()> {
        let t = &mut self.tabs[self.at];
        let (a, b) = t.span();
        if !out && a.line == b.line {
            return self.put(d, "\t", Why::Type);
        }
        let last = if b.at == 0 && b.line > a.line { b.line - 1 } else { b.line };
        let mut all = vec![];
        let shift = |p: Pos, at: usize| -> Pos { if p.line >= a.line && p.line <= last && p.at > 0 { pos(p.line, if out { p.at.saturating_sub(at) } else { p.at + 1 }) } else { p } };
        let mut cut = vec![0; last - a.line + 1];
        for l in a.line..=last {
            let s = &t.doc.lines[l];
            if out {
                let n = if s.starts_with('\t') { 1 } else { s.bytes().take(4).take_while(|c| *c == b' ').count() };
                cut[l - a.line] = n;
                if n > 0 {
                    all.push((pos(l, 0), pos(l, n), String::new()));
                }
            } else {
                all.push((pos(l, 0), pos(l, 0), "\t".to_string()));
            }
        }
        let of = |p: Pos| cut.get(p.line.wrapping_sub(a.line)).copied().unwrap_or(0);
        let (c, n) = (shift(t.caret, of(t.caret)), shift(t.anchor, of(t.anchor)));
        t.doc.replace_all(&all, (t.caret, t.anchor));
        (t.caret, t.anchor) = (c, n);
        self.moved(d, false)
    }

    // ---- abas e arquivos -------------------------------------------------------------------

    fn go(&mut self, d: &mut Desk<Self>, to: usize) -> Result<()> {
        if let Some(t) = self.tabs.get_mut(self.at) {
            t.y = self.page.y.target();
        }
        self.at = to.min(self.tabs.len() - 1);
        d.hush();
        self.fresh(d)
    }
    /// A folha passa a mostrar a aba atual do zero.
    fn fresh(&mut self, d: &mut Desk<Self>) -> Result<()> {
        self.want = None;
        self.searched.1 = usize::MAX;
        let v = self.sheet(d.size);
        let t = &mut self.tabs[self.at];
        t.doc.changes.clear();
        self.page.place(v.inset(1.0, 1.0), &t.doc)?;
        self.page.reset(&t.doc);
        self.page.x = 0.0;
        self.page.scroll_to(t.y, None)?;
        self.page.appear(&d.theme)?;
        self.show(d)
    }
    fn open(&mut self, d: &mut Desk<Self>, all: Vec<PathBuf>) -> Result<()> {
        let mut to = None;
        for p in all {
            let p = std::path::absolute(&p).unwrap_or(p);
            if let Some(i) = self.tabs.iter().position(|t| t.path.as_ref() == Some(&p)) {
                to = Some(i);
                continue;
            }
            let mut t = self.blank();
            if p.is_dir() {
                d.say(tr!("Isso é uma pasta, não um arquivo"));
                continue;
            }
            if p.exists() {
                match std::fs::read(&p) {
                    Ok(b) => {
                        let (s, enc) = decode(&b);
                        let (eol, mixed) = ending(&s);
                        if mixed {
                            d.say(tr!("Mistura fins de linha; ao salvar, todos viram {}", eol.name()));
                        }
                        (t.doc, t.enc, t.eol, t.stamp) = (Doc::new(&s), enc, eol, stamp(&p));
                    }
                    Err(e) => {
                        d.say(why(&e, tr!("abrir")));
                        continue;
                    }
                }
            }
            t.path = Some(p);
            let spare = self.tabs.get(self.at).is_some_and(|t| t.path.is_none() && !t.doc.dirty() && t.doc.end() == Pos::default());
            if spare {
                self.tabs[self.at] = t;
                self.chars.0 = u64::MAX;
                to = Some(self.at);
            } else {
                self.tabs.push(t);
                to = Some(self.tabs.len() - 1);
            }
        }
        match to {
            Some(i) => {
                if let Some(t) = self.tabs.get_mut(self.at).filter(|_| i != self.at) {
                    t.y = self.page.y.target();
                }
                self.at = i;
                self.focus = Focus::Page;
                self.fresh(d)
            }
            None => self.show(d),
        }
    }
    fn save(&mut self, d: &mut Desk<Self>, other: bool, then: Then) -> Result<()> {
        self.then = then;
        let t = &self.tabs[self.at];
        match t.path.clone().filter(|_| !other) {
            Some(p) => self.write(d, p, false),
            None => {
                // O nome já vem com o começo do texto, como sugestão.
                let mut name = t.path.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                if name.is_empty() {
                    let line = t.doc.lines.iter().find(|l| !l.trim().is_empty()).cloned().unwrap_or_default();
                    let s: String = line.chars().map(|c| if ops::allowed(c) { c } else { ' ' }).take(40).collect();
                    name = s.trim().trim_end_matches('.').to_string();
                    if name.is_empty() {
                        name = t.name();
                    }
                    name += ".txt";
                }
                d.modal(move |h| pick::save(h, &TYPES, "txt", &name), |app, d, p| match p {
                    Some(p) => app.write(d, p, true),
                    None => Ok(()),
                });
                Ok(())
            }
        }
    }
    fn write(&mut self, d: &mut Desk<Self>, p: PathBuf, over: bool) -> Result<()> {
        let t = &mut self.tabs[self.at];
        if !over && t.stamp.is_some() && p.exists() && stamp(&p) != t.stamp {
            return d.ask(tr!("O arquivo mudou fora daqui"), tr!("Outro programa salvou este arquivo depois que você o abriu. Salvar por cima apaga o que ele escreveu."), vec![
                Reply { text: tr!("Salvar por cima"), tone: Tone::Red, act: Some(Act::Over) },
                Reply { text: tr!("Abrir o outro"), tone: Tone::Plain, act: Some(Act::Reload) },
                Reply { text: tr!("Cancelar"), tone: Tone::Plain, act: None },
            ]);
        }
        let Some(b) = encode(&t.doc.text(t.eol), t.enc) else {
            return d.ask(tr!("Há sinais que não cabem"), tr!("Este texto tem sinais que {} não guarda. Em UTF-8 cabem todos.", t.enc.name()), vec![
                Reply { text: tr!("Salvar em UTF-8"), tone: Tone::Accent, act: Some(Act::InUtf8) },
                Reply { text: tr!("Cancelar"), tone: Tone::Plain, act: None },
            ]);
        };
        if let Err(e) = std::fs::write(&p, b) {
            d.say(why(&e, tr!("salvar")));
            return self.show(d);
        }
        t.stamp = stamp(&p);
        t.path = Some(p);
        t.doc.mark_saved();
        match std::mem::replace(&mut self.then, Then::Stay) {
            Then::Stay => {
                d.say(tr!("Salvo"));
                self.show(d)
            }
            Then::Close => self.shut(d, self.at),
            Then::Leave => {
                d.quit();
                Ok(())
            }
        }
    }
    fn unsaved(&mut self, d: &mut Desk<Self>, i: usize, then: Then) -> Result<()> {
        if i != self.at {
            self.go(d, i)?;
        }
        self.then = then;
        d.ask(tr!("Salvar {}?", self.tabs[i].name()), tr!("O que você mudou ainda não está no arquivo."), vec![
            Reply { text: tr!("Salvar"), tone: Tone::Accent, act: Some(Act::SaveClose) },
            Reply { text: tr!("Não salvar"), tone: Tone::Plain, act: Some(Act::DropClose) },
            Reply { text: tr!("Cancelar"), tone: Tone::Plain, act: None },
        ])
    }
    fn shut(&mut self, d: &mut Desk<Self>, i: usize) -> Result<()> {
        self.tabs.remove(i);
        self.chars.0 = u64::MAX;
        if self.tabs.is_empty() {
            let t = self.blank();
            self.tabs.push(t);
        }
        if self.at > i || self.at >= self.tabs.len() {
            self.at = self.at.saturating_sub(1);
        }
        self.fresh(d)
    }
    /// Alguém salvou o arquivo por fora: traz o novo, se nada daqui se perde.
    fn check(&mut self, d: &mut Desk<Self>) -> Result<()> {
        let t = &mut self.tabs[self.at];
        let Some(p) = &t.path else { return Ok(()) };
        let now = stamp(p);
        if now == t.stamp || t.stamp.is_none() {
            return Ok(());
        }
        if now.is_none() {
            t.stamp = None;
            t.doc.mark_changed();
            d.say(tr!("O arquivo foi apagado ou mudou de lugar; o texto continua aqui"));
            return self.show(d);
        }
        if t.doc.dirty() {
            d.say(tr!("Outro programa mudou este arquivo"));
            return Ok(());
        }
        self.reload(d)?;
        d.say(tr!("O arquivo mudou por fora; mostrando o novo"));
        Ok(())
    }
    fn reload(&mut self, d: &mut Desk<Self>) -> Result<()> {
        let y = self.page.y.target();
        let t = &mut self.tabs[self.at];
        let Some(p) = &t.path else { return Ok(()) };
        match std::fs::read(p) {
            Ok(b) => {
                let (s, enc) = decode(&b);
                (t.eol, _) = ending(&s);
                (t.doc, t.enc, t.stamp, t.y) = (Doc::new(&s), enc, stamp(p), y);
                self.chars.0 = u64::MAX;
                (t.caret, t.anchor) = (t.doc.clamp(t.caret), t.doc.clamp(t.anchor));
                self.fresh(d)
            }
            Err(e) => {
                d.say(why(&e, tr!("abrir")));
                Ok(())
            }
        }
    }

    // ---- busca -----------------------------------------------------------------------------

    fn search(&mut self) {
        let t = &self.tabs[self.at];
        self.marks = if self.strip == Strip::Goto { vec![] } else { t.doc.find(&self.first.string(), self.case) };
        self.searched = (t.doc.version, self.at);
        self.page.stale();
    }
    /// Qual dos achados está marcado agora.
    fn current(&self) -> Option<usize> {
        let (a, b) = self.tabs[self.at].span();
        self.marks.iter().position(|m| a == pos(m.0, m.1) && b == pos(m.0, m.2))
    }
    fn jump(&mut self, d: &mut Desk<Self>, back: bool, stay: bool) -> Result<()> {
        if self.first.is_empty() {
            return self.show(d);
        }
        self.search();
        if self.marks.is_empty() {
            return self.show(d);
        }
        let t = &mut self.tabs[self.at];
        let (a, b) = t.span();
        let i = if back {
            self.marks.iter().rposition(|m| pos(m.0, m.1) < a).unwrap_or(self.marks.len() - 1)
        } else {
            let from = if stay { a } else { b };
            self.marks.iter().position(|m| pos(m.0, m.1) >= from).unwrap_or(0)
        };
        let m = self.marks[i];
        (t.anchor, t.caret) = (pos(m.0, m.1), pos(m.0, m.2));
        self.want = None;
        self.moved(d, true)
    }
    fn strip(&mut self, d: &mut Desk<Self>, s: Strip) -> Result<()> {
        let t = &self.tabs[self.at];
        let (a, b) = t.span();
        if s == Strip::Goto {
            self.first = Field::new(&(t.caret.line + 1).to_string());
        } else if a != b && a.line == b.line {
            self.first = Field::new(&t.doc.part(a, b));
        } else if self.strip == Strip::Goto {
            self.first = Field::default();
        }
        self.first.mark_all();
        self.strip = s;
        self.focus = if s == Strip::None { Focus::Page } else { Focus::First };
        self.searched.1 = usize::MAX;
        self.page.stale();
        self.show(d)
    }
    fn typed(&mut self, d: &mut Desk<Self>) -> Result<()> {
        if self.focus != Focus::First {
            return self.show(d);
        }
        if self.strip == Strip::Goto {
            let n = self.first.string().trim().parse::<usize>().unwrap_or(0);
            if n > 0 {
                let t = &mut self.tabs[self.at];
                t.caret = pos(n.min(t.doc.lines.len()) - 1, 0);
                t.anchor = t.caret;
                return self.moved(d, true);
            }
            return self.show(d);
        }
        self.search();
        self.jump(d, false, true)
    }

    // ---- teclado e mouse -------------------------------------------------------------------

    fn key(&mut self, d: &mut Desk<Self>, k: VIRTUAL_KEY) -> Result<()> {
        let shift = win::held(VK_SHIFT);
        // AltGr chega como Ctrl e Alt juntos, e serve para escrever.
        let ctrl = win::held(VK_CONTROL) && !win::held(VK_MENU);
        let a = match k {
            VK_N | VK_T if ctrl => Act::New,
            VK_O if ctrl => Act::Open,
            VK_S if ctrl && shift => Act::SaveAs,
            VK_S if ctrl => Act::Save,
            VK_W | VK_F4 if ctrl => Act::Shut(self.at),
            VK_TAB if ctrl => Act::Tab((self.at + if shift { self.tabs.len() - 1 } else { 1 }) % self.tabs.len()),
            VK_F if ctrl => Act::Find,
            VK_H if ctrl => Act::Replace,
            VK_G if ctrl => Act::Goto,
            VK_F3 if shift => Act::Prev,
            VK_F3 => Act::Next,
            VK_F5 => Act::Now,
            VK_OEM_PLUS | VK_ADD if ctrl => Act::Zoom(1),
            VK_OEM_MINUS | VK_SUBTRACT if ctrl => Act::Zoom(-1),
            VK_0 | VK_NUMPAD0 if ctrl => Act::Zoom(0),
            VK_ESCAPE if self.strip != Strip::None => Act::Hide,
            _ if self.focus != Focus::Page => return self.field_key(d, k, ctrl, shift),
            VK_Z if ctrl && shift => Act::Redo,
            VK_Z if ctrl => Act::Undo,
            VK_Y if ctrl => Act::Redo,
            VK_X if ctrl => Act::Cut,
            VK_C | VK_INSERT if ctrl => Act::Copy,
            VK_V if ctrl => Act::Paste,
            VK_INSERT if shift => Act::Paste,
            VK_DELETE if shift => Act::Cut,
            VK_A if ctrl => Act::All,
            _ => return self.page_key(d, k, ctrl, shift),
        };
        self.act(d, a)
    }
    fn field_key(&mut self, d: &mut Desk<Self>, k: VIRTUAL_KEY, ctrl: bool, shift: bool) -> Result<()> {
        let first = self.focus == Focus::First;
        match k {
            VK_RETURN if self.strip == Strip::Goto => return self.act(d, Act::Hide),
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
                let _ = ops::put_text(d.hwnd, &f.marked());
                if k == VK_X {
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
    fn page_key(&mut self, d: &mut Desk<Self>, k: VIRTUAL_KEY, ctrl: bool, shift: bool) -> Result<()> {
        let t = &self.tabs[self.at];
        let (a, b) = t.span();
        let c = t.caret;
        let to = match k {
            VK_LEFT if a != b && !shift && !ctrl => a,
            VK_RIGHT if a != b && !shift && !ctrl => b,
            VK_LEFT if ctrl => t.doc.word_left(c),
            VK_RIGHT if ctrl => t.doc.word_right(c),
            VK_LEFT => t.doc.left(c),
            VK_RIGHT => t.doc.right(c),
            VK_HOME if ctrl => Pos::default(),
            VK_END if ctrl => t.doc.end(),
            VK_HOME => self.page.edge(&t.doc, c, false),
            VK_END => self.page.edge(&t.doc, c, true),
            VK_UP | VK_DOWN if ctrl => {
                let by = self.page.row() * if k == VK_UP { -1.0 } else { 1.0 };
                self.page.scroll_to(self.page.y.target() + by, d.theme.motion.sink())?;
                return self.show(d);
            }
            VK_UP | VK_DOWN | VK_PRIOR | VK_NEXT => {
                let by = match k {
                    VK_UP => -1.0,
                    VK_DOWN => 1.0,
                    VK_PRIOR => -self.page.page_rows(),
                    _ => self.page.page_rows(),
                };
                let x = self.want.unwrap_or_else(|| self.page.spot(&t.doc, c).0);
                let to = self.page.vertical(&t.doc, c, x, by);
                self.set(d, to, shift)?;
                self.want = Some(x);
                return Ok(());
            }
            VK_RETURN => return self.put(d, "\n", Why::Type),
            VK_BACK => return self.erase(d, true, ctrl),
            VK_DELETE => return self.erase(d, false, ctrl),
            VK_TAB => return self.indent(d, shift),
            VK_APPS => {
                let (x, y) = self.page.spot(&t.doc, c);
                let v = self.page.view;
                let at = (v.x + x + 20.0, (v.y + y - self.page.y.target() + self.page.row()).clamp(v.y, v.bottom()));
                return self.context(d, at);
            }
            _ => return Ok(()),
        };
        self.set(d, to, shift)
    }
    fn context(&mut self, d: &mut Desk<Self>, at: (f32, f32)) -> Result<()> {
        let t = &self.tabs[self.at];
        let mut v = vec![];
        if t.caret != t.anchor {
            v.extend([item('\u{E8C6}', tr!("Recortar"), "Ctrl+X", Act::Cut), item('\u{E8C8}', tr!("Copiar"), "Ctrl+C", Act::Copy)]);
        }
        v.push(item('\u{E77F}', tr!("Colar"), "Ctrl+V", Act::Paste));
        if t.caret != t.anchor {
            v.push(item('\u{E74D}', tr!("Apagar"), "Del", Act::Erase));
        }
        v.push(Row::Line);
        let (u, r) = t.doc.can();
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
        let v = self.page.view;
        let t = &mut self.tabs[self.at];
        let p = self.page.at(&t.doc, at.0, at.1.clamp(v.y, v.bottom() - 2.0));
        match self.word {
            Some((a, b)) => {
                let w = t.doc.word(p);
                (t.anchor, t.caret) = if p < a { (b, w.0) } else { (a, b.max(w.1)) };
            }
            None => t.caret = p,
        }
        self.want = None;
        self.show_sel(d)
    }
    fn show_sel(&mut self, d: &mut Desk<Self>) -> Result<()> {
        self.page.stale();
        self.show(d)
    }
}
fn why(e: &std::io::Error, what: &str) -> String {
    match e.kind() {
        std::io::ErrorKind::PermissionDenied => tr!("O Windows não deixou {} este arquivo", what),
        std::io::ErrorKind::NotFound => tr!("Não foi possível {}: o lugar não existe mais", what),
        _ => tr!("Não foi possível {}: {}", what, e),
    }
}

impl Program for Notes {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothNotes", name: "Bloco de notas", folder: "Smooth Notes", icon: '\u{E70B}', size: (860.0, 620.0), min: (420.0, 300.0) };

    fn new(d: &mut Desk<Self>) -> Result<Self> {
        let on = |k: &str, or: bool| d.saved(k).map_or(or, |v| v == "sim");
        let look = Look { size: d.saved("letra").and_then(|v| v.parse().ok()).unwrap_or(15.0f32).clamp(8.0, 60.0), mono: on("mono", false), wrap: on("quebra", true), numbers: on("numeros", false) };
        let page = Page::new(&d.gfx, &d.front, &d.theme, d.k, look)?;
        let mut n = Notes {
            tabs: vec![],
            at: 0,
            page,
            look,
            strip: Strip::None,
            focus: Focus::Page,
            active: true,
            first: Field::default(),
            second: Field::default(),
            from: [0.0; 2],
            case: false,
            marks: vec![],
            searched: (0, usize::MAX),
            want: None,
            grip: None,
            selecting: false,
            word: None,
            double: None,
            then: Then::Stay,
            chars: (u64::MAX, 0, 0),
        };
        let t = n.blank();
        n.tabs.push(t);
        win::accept(d.hwnd);
        let all: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
        n.open(d, all)?;
        Ok(n)
    }
    fn keep(&self) -> Vec<(&'static str, String)> {
        let s = |b: bool| if b { "sim" } else { "nao" }.to_string();
        vec![("letra", self.look.size.to_string()), ("mono", s(self.look.mono)), ("quebra", s(self.look.wrap)), ("numeros", s(self.look.numbers))]
    }
    fn closing(&mut self, d: &mut Desk<Self>) -> bool {
        match self.tabs.iter().position(|t| t.doc.dirty()) {
            Some(i) => {
                let _ = self.unsaved(d, i, Then::Leave);
                false
            }
            None => true,
        }
    }

    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        let (w, h) = ui.size;
        let mut x = ui.bar.right() - 34.0;
        for (g, tip, a, on) in [
            ('\u{E712}', tr!("Mais"), Act::More, false),
            ('\u{E721}', tr!("Procurar (Ctrl+F)"), Act::Find, matches!(self.strip, Strip::Find | Strip::Replace)),
            ('\u{E74E}', tr!("Salvar (Ctrl+S)"), Act::Save, false),
            ('\u{E838}', tr!("Abrir (Ctrl+O)"), Act::Open, false),
            ('\u{E710}', tr!("Nova aba (Ctrl+N)"), Act::New, false),
        ] {
            if x >= ui.bar.x - 2.0 {
                ui.icon(p, rect(x, 11.0, 34.0, 34.0), g, on, tip, a);
            }
            x -= 36.0;
        }
        let mut y = BAR;
        if self.tabs.len() > 1 {
            let n = self.tabs.len() as f32;
            let each = ((w - PAD * 2.0 + 4.0) / n).min(210.0);
            for (i, t) in self.tabs.iter().enumerate() {
                let r = rect(PAD + i as f32 * each, y, each - 4.0, 34.0);
                let on = i == self.at;
                p.fill(r, 10.0, if on { pal.raised } else { pal.well });
                p.stroke(r, 10.0, 1.0, pal.line);
                ui.hit(r, Act::Tab(i));
                let close = each > 84.0 || on;
                let room = r.w - if close { 40.0 } else { 14.0 };
                p.text(&t.name(), rect(r.x + 12.0, r.y, room - 4.0, r.h), style(12.5, if on { 600 } else { 450 }, if on { pal.text } else { pal.dim }, Align::Left));
                if close {
                    let c = rect(r.right() - 29.0, r.y + 5.0, 24.0, 24.0);
                    if t.doc.dirty() {
                        p.circle(c.cx(), c.cy(), 3.5, pal.accent);
                    } else {
                        p.icon('\u{E8BB}', c, 8.0, pal.dim);
                    }
                    ui.round(c, 8.0, Act::Shut(i));
                }
            }
            y += 40.0;
        }
        if self.strip != Strip::None {
            let goto = self.strip == Strip::Goto;
            let r = rect(PAD, y, (w - PAD * 2.0 - 206.0).clamp(120.0, 380.0), 36.0);
            let (hint, glyph) = if goto { (tr!("Número da linha"), '\u{E8D1}') } else { (tr!("Procurar"), '\u{E721}') };
            self.from[0] = ui.field(p, r, glyph, hint, &self.first, self.focus == Focus::First, Act::First);
            let mut x = r.right() + 8.0;
            if goto {
                let s = tr!("de {}", self.tabs[self.at].doc.lines.len());
                p.text(&s, rect(x, y, 120.0, 36.0), style(12.5, 450, pal.dim, Align::Left));
            } else {
                let n = self.marks.len();
                let s = match self.current() {
                    _ if self.first.is_empty() => String::new(),
                    _ if n == 0 => "nada".into(),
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
        }
        let r = self.sheet(ui.size);
        p.fill(r, 12.0, pal.card.alpha(pal.card.a * 0.62));
        p.stroke(r, 12.0, 1.0, pal.line);
        ui.text(r, Act::Page);

        // Em baixo: onde está o cursor e como o arquivo é guardado.
        let t = &self.tabs[self.at];
        let y = h - FOOT + 2.0;
        let small = |s: &str, x: f32, w: f32, a: Align| p.text(s, rect(x, y, w, FOOT - 4.0), style(11.5, 450, pal.dim, a));
        let mut right = w - PAD - 2.0;
        let mut pill = |s: &str, a: Act, ui: &mut Ui<Act>| {
            let long = p.measure(s, 11.5, 450) + 18.0;
            right -= long;
            let r = rect(right, y + 2.0, long, FOOT - 8.0);
            p.text(s, r, style(11.5, 450, pal.dim, Align::Center));
            ui.round(r, 8.0, a);
        };
        pill(t.enc.name(), Act::PickEnc, ui);
        pill(if w > 560.0 { t.eol.name() } else { t.eol.name().split_once('(').map_or("", |s| s.1.trim_end_matches(')')) }, Act::PickEol, ui);
        let zoom = (self.look.size / 15.0 * 100.0).round();
        if zoom != 100.0 {
            pill(&format!("{zoom}%"), Act::Zoom(0), ui);
        }
        if self.chars.0 != t.doc.version || self.chars.1 != self.at {
            self.chars = (t.doc.version, self.at, t.doc.count(Pos::default(), t.doc.end()));
        }
        let (a, b) = t.span();
        let col = t.doc.lines[t.caret.line][..t.caret.at].chars().count() + 1;
        let many = |n: usize| if n == 1 { tr!("1 caractere").to_string() } else { tr!("{} caracteres", thousands(n)) };
        let s = if a == b { many(self.chars.2) } else { tr!("{} marcados", thousands(t.doc.count(a, b))) };
        small(&tr!("Linha {}, coluna {}   ·   {}", thousands(t.caret.line + 1), col, s), PAD + 6.0, right - PAD - 10.0, Align::Left);
    }

    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        match a {
            Act::New => {
                let t = self.blank();
                self.tabs.push(t);
                self.focus = Focus::Page;
                self.go(d, self.tabs.len() - 1)
            }
            Act::Open => {
                d.modal(|h| pick::open(h, &TYPES), |app, d, all| app.open(d, all));
                Ok(())
            }
            Act::Save => self.save(d, false, Then::Stay),
            Act::SaveAs => self.save(d, true, Then::Stay),
            Act::Tab(i) => {
                self.focus = Focus::Page;
                if i == self.at { self.show(d) } else { self.go(d, i) }
            }
            Act::Shut(i) => {
                if self.tabs[i].doc.dirty() {
                    return self.unsaved(d, i, Then::Close);
                }
                if self.tabs.len() == 1 && self.tabs[0].path.is_none() {
                    d.quit();
                    return Ok(());
                }
                if i == self.at {
                    return self.shut(d, i);
                }
                self.tabs.remove(i);
                self.chars.0 = u64::MAX;
                self.at -= usize::from(self.at > i);
                self.searched.1 = usize::MAX;
                self.show(d)
            }
            Act::More => {
                let l = self.look;
                d.menu((d.size.0 - 10.0, BAR - 4.0), &[
                    item('\u{E792}', tr!("Salvar como"), "Ctrl+Shift+S", Act::SaveAs),
                    Row::Line,
                    item('\u{E8AB}', tr!("Procurar e trocar"), "Ctrl+H", Act::Replace),
                    item('\u{E8D1}', tr!("Ir para a linha"), "Ctrl+G", Act::Goto),
                    item('\u{E787}', tr!("Data e hora"), "F5", Act::Now),
                    Row::Line,
                    tick(tr!("Quebrar linhas longas"), "", l.wrap, Act::Wrap),
                    tick(tr!("Números das linhas"), "", l.numbers, Act::Numbers),
                    tick(tr!("Letras da mesma largura"), "", l.mono, Act::Mono),
                    Row::Line,
                    item('\u{E8A3}', tr!("Letra maior"), "Ctrl +", Act::Zoom(1)),
                    item('\u{E71F}', tr!("Letra menor"), "Ctrl -", Act::Zoom(-1)),
                ])
            }
            Act::Wrap | Act::Numbers | Act::Mono | Act::Zoom(_) => {
                let was = self.page.row();
                let l = &mut self.look;
                match a {
                    Act::Wrap => l.wrap = !l.wrap,
                    Act::Numbers => l.numbers = !l.numbers,
                    Act::Mono => l.mono = !l.mono,
                    Act::Zoom(0) => l.size = 15.0,
                    Act::Zoom(n) => l.size = (l.size + n as f32 * if l.size >= 24.0 { 3.0 } else { 1.5 }).clamp(8.0, 60.0),
                    _ => {}
                }
                self.page.set_look(self.look, &self.tabs[self.at].doc)?;
                let y = self.page.y.target() * self.page.row() / was;
                self.page.scroll_to(y, None)?;
                self.show(d)
            }
            Act::PickEnc | Act::PickEol => {
                let t = &self.tabs[self.at];
                let v: Vec<_> = if a == Act::PickEnc {
                    Enc::ALL.iter().map(|e| tick(e.name(), "", *e == t.enc, Act::SetEnc(*e))).collect()
                } else {
                    [Eol::CrLf, Eol::Lf, Eol::Cr].iter().map(|e| tick(e.name(), "", *e == t.eol, Act::SetEol(*e))).collect()
                };
                d.menu((d.size.0 - 10.0, d.size.1 - FOOT), &v)
            }
            Act::SetEnc(e) => {
                let t = &mut self.tabs[self.at];
                if t.enc != e {
                    t.enc = e;
                    t.doc.mark_changed();
                    d.say(tr!("Vale quando você salvar"));
                }
                self.show(d)
            }
            Act::SetEol(e) => {
                let t = &mut self.tabs[self.at];
                if t.eol != e {
                    t.eol = e;
                    t.doc.mark_changed();
                    d.say(tr!("Vale quando você salvar"));
                }
                self.show(d)
            }
            Act::Find => self.strip(d, if self.strip == Strip::Replace { Strip::Replace } else { Strip::Find }),
            Act::Replace => self.strip(d, Strip::Replace),
            Act::Goto => self.strip(d, Strip::Goto),
            Act::Hide => {
                self.strip = Strip::None;
                self.focus = Focus::Page;
                self.page.stale();
                self.show(d)
            }
            Act::Next | Act::Prev => {
                if self.first.is_empty() || matches!(self.strip, Strip::None | Strip::Goto) && self.marks.is_empty() {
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
                if self.current().is_some() {
                    let s = self.second.string();
                    let t = &mut self.tabs[self.at];
                    let (a, b) = t.span();
                    t.caret = t.doc.replace(a, b, &s, (t.caret, t.anchor), Why::Other);
                    t.anchor = t.caret;
                    let c = std::mem::take(&mut t.doc.changes);
                    self.page.changed(&t.doc, c);
                }
                self.jump(d, false, true)
            }
            Act::Every => {
                self.search();
                let s = self.second.string();
                let n = self.marks.len();
                let all: Vec<_> = self.marks.iter().map(|m| (pos(m.0, m.1), pos(m.0, m.2), s.clone())).collect();
                let t = &mut self.tabs[self.at];
                t.doc.replace_all(&all, (t.caret, t.anchor));
                (t.caret, t.anchor) = (t.doc.clamp(t.caret), t.doc.clamp(t.caret));
                d.say(match n {
                    0 => tr!("Nada para trocar").to_string(),
                    1 => tr!("1 troca").into(),
                    n => tr!("{} trocas", thousands(n)),
                });
                self.moved(d, false)
            }
            Act::First | Act::Second | Act::Page => Ok(()),
            Act::Undo | Act::Redo => {
                let t = &mut self.tabs[self.at];
                let to = if a == Act::Undo { t.doc.undo() } else { t.doc.redo().map(|p| (p, p)) };
                let Some(to) = to else { return Ok(()) };
                (t.caret, t.anchor) = to;
                self.want = None;
                self.moved(d, false)
            }
            Act::Cut | Act::Copy => {
                let t = &self.tabs[self.at];
                let (from, to) = t.span();
                if from == to {
                    return Ok(());
                }
                if ops::put_text(d.hwnd, &t.doc.part(from, to).replace('\n', "\r\n")).is_err() {
                    // Sem ter copiado, recortar perderia o texto.
                    d.say(tr!("Outro programa está usando a área de transferência"));
                    return Ok(());
                }
                if a == Act::Cut { self.put(d, "", Why::Other) } else { Ok(()) }
            }
            Act::Paste => match ops::text() {
                Some(s) => self.put(d, &s, Why::Other),
                None => Ok(()),
            },
            Act::Erase => self.erase(d, false, false),
            Act::All => {
                let t = &mut self.tabs[self.at];
                (t.anchor, t.caret) = (Pos::default(), t.doc.end());
                self.show_sel(d)
            }
            Act::Now => {
                let n = unsafe { GetLocalTime() };
                self.put(d, &format!("{:02}:{:02} {:02}/{:02}/{}", n.wHour, n.wMinute, n.wDay, n.wMonth, n.wYear), Why::Other)
            }
            Act::SaveClose => {
                let then = self.then;
                self.save(d, false, then)
            }
            Act::DropClose => {
                if self.then == Then::Leave {
                    // As outras abas ainda podem ter o que salvar.
                    self.tabs[self.at].doc.mark_saved();
                    d.quit();
                    return Ok(());
                }
                self.shut(d, self.at)
            }
            Act::Over => match self.tabs[self.at].path.clone() {
                Some(p) => self.write(d, p, true),
                None => Ok(()),
            },
            Act::InUtf8 => {
                let t = &mut self.tabs[self.at];
                t.enc = Enc::Utf8;
                match t.path.clone() {
                    Some(p) => self.write(d, p, true),
                    None => {
                        let then = self.then;
                        self.save(d, false, then)
                    }
                }
            }
            Act::Reload => self.reload(d),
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
                    return self.show(d);
                }
                Ok(())
            }
            Act::Page => {
                if !self.selecting && !end {
                    self.selecting = true;
                    let was = std::mem::replace(&mut self.focus, Focus::Page);
                    if let Some(t) = self.page.thumb().filter(|t| at.0 >= t.x - 5.0) {
                        self.grip = Some(if at.1 >= t.y && at.1 <= t.bottom() { at.1 - t.y } else { t.h / 2.0 });
                    } else if self.double.is_some_and(|(t, p)| t.elapsed() < Duration::from_millis(450) && (p.0 - at.0).abs() + (p.1 - at.1).abs() < 8.0) {
                        // Terceiro clique: a linha toda.
                        self.double = None;
                        let t = &mut self.tabs[self.at];
                        let l = t.caret.line;
                        t.anchor = pos(l, 0);
                        t.caret = if l + 1 < t.doc.lines.len() { pos(l + 1, 0) } else { t.doc.end() };
                        self.word = Some((t.anchor, t.caret));
                        return self.show_sel(d);
                    } else {
                        let t = &mut self.tabs[self.at];
                        t.doc.seal();
                        let p = self.page.at(&t.doc, at.0, at.1);
                        t.caret = p;
                        if !win::held(VK_SHIFT) || was != Focus::Page {
                            t.anchor = p;
                        }
                        self.want = None;
                        return self.show_sel(d);
                    }
                }
                if let Some(g) = self.grip {
                    self.page.drag_thumb(at.1, g)?;
                } else if self.selecting && !(end && self.word.is_some()) {
                    let v = self.page.view;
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
            Ev::Char(c) if !c.is_control() && (!win::held(VK_CONTROL) || win::held(VK_MENU)) => match self.focus {
                Focus::Page => self.put(d, c.encode_utf8(&mut [0; 4]), Why::Type),
                f => {
                    let f = if f == Focus::First { &mut self.first } else { &mut self.second };
                    f.insert(c.encode_utf8(&mut [0; 4]));
                    self.typed(d)
                }
            },
            Ev::Double(x, y) => {
                let at = dip(x, y);
                if !self.page.view.contains(at.0, at.1) {
                    // Duplo clique num campo da busca marca tudo.
                    if self.focus == Focus::First { self.first.mark_all() } else { self.second.mark_all() }
                    d.paint();
                    return Ok(());
                }
                let t = &mut self.tabs[self.at];
                let p = self.page.at(&t.doc, at.0, at.1);
                let w = t.doc.word(p);
                (t.anchor, t.caret) = w;
                (self.word, self.selecting, self.focus) = (Some(w), true, Focus::Page);
                self.double = Some((Instant::now(), at));
                self.show_sel(d)
            }
            Ev::Right(x, y) => {
                let at = dip(x, y);
                if self.page.view.contains(at.0, at.1) {
                    self.focus = Focus::Page;
                    let t = &mut self.tabs[self.at];
                    let p = self.page.at(&t.doc, at.0, at.1);
                    let (a, b) = t.span();
                    if p < a || p > b || a == b {
                        (t.caret, t.anchor) = (p, p);
                    }
                    return self.show_sel(d);
                }
                Ok(())
            }
            Ev::Menu(x, y) => {
                let at = dip(x, y);
                if self.page.view.contains(at.0, at.1) { self.context(d, at) } else { Ok(()) }
            }
            Ev::Middle(x, y) => {
                let at = dip(x, y);
                if self.tabs.len() > 1 && at.1 >= BAR && at.1 < BAR + 34.0 {
                    let each = ((d.size.0 - PAD * 2.0 + 4.0) / self.tabs.len() as f32).min(210.0);
                    let i = ((at.0 - PAD) / each).max(0.0) as usize;
                    if i < self.tabs.len() {
                        return self.act(d, Act::Shut(i));
                    }
                }
                Ok(())
            }
            Ev::Wheel(n, ..) => {
                let by = n as f32 / 120.0;
                if win::held(VK_CONTROL) {
                    return self.act(d, Act::Zoom(if by > 0.0 { 1 } else { -1 }));
                }
                if win::held(VK_SHIFT) {
                    self.page.sideways(-by * 80.0);
                } else {
                    self.page.scroll_to(self.page.y.target() - by * self.page.row() * 3.0, d.theme.motion.sink())?;
                }
                self.show(d)
            }
            Ev::Timer(SCROLL) => {
                let (Some(at), v) = (d.mouse, self.page.view) else { return Ok(()) };
                let by = if at.1 < v.y { at.1 - v.y } else { (at.1 - v.bottom()).max(0.0) };
                self.page.scroll_to(self.page.y.target() + by.clamp(-90.0, 90.0) * 0.6, None)?;
                self.pull(d, at)
            }
            Ev::Active(on) => {
                self.active = on;
                self.page.stale();
                self.show(d)?;
                if on { self.check(d) } else { Ok(()) }
            }
            Ev::Drop => {
                let all = win::dropped();
                self.open(d, all)
            }
            _ => Ok(()),
        }
    }

    fn placed(&mut self, d: &mut Desk<Self>, fresh: bool) -> Result<()> {
        if fresh {
            let (y, x) = (self.page.y.target(), self.page.x);
            self.page = Page::new(&d.gfx, &d.front, &d.theme, d.k, self.look)?;
            let v = self.sheet(d.size);
            let t = &self.tabs[self.at];
            self.page.place(v.inset(1.0, 1.0), &t.doc)?;
            self.page.reset(&t.doc);
            self.page.x = x;
            self.page.scroll_to(y, None)?;
            return self.show(d);
        }
        self.show(d)?;
        let y = self.page.y.target();
        self.page.scroll_to(y, None)?;
        self.show(d)
    }
}
fn thousands(n: usize) -> String {
    let s = n.to_string();
    let mut o = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            o.push('.');
        }
        o.push(c);
    }
    o
}

fn main() {
    let all: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    // Uma janela só, com abas: a segunda cópia entrega os arquivos à primeira.
    if win::hand_over(Notes::ABOUT.class, all.first().map(|p| p.as_path())) {
        for p in all.iter().skip(1) {
            win::hand_over(Notes::ABOUT.class, Some(p));
        }
        return;
    }
    shell::run::<Notes>();
}
