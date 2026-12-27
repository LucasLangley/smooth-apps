//! Ver, instalar e tirar fontes, e o mapa de caracteres.
#![windows_subsystem = "windows"]
mod chars;
mod kin;
mod own;
mod sfnt;

use chars::{Map, HEAD};
use kin::{Class, Cut, Fam, From, Look};
use own::{Kind, Loose, Owned};
use smooth_base::field::{Did, Field};
use smooth_base::files::plain;
use smooth_base::menu::{Item, Row};
use smooth_base::shell::{self, About, Desk, Program, Reply, Tone, Ui, BAR, MINE, PAD};
use smooth_base::win::{self, Ev};
use smooth_base::{ops, pick, style, tr};
use smooth_compose::{Align, Gfx, Painter, TextStyle};
use smooth_shapes::{rect, Rect};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver, Sender};
use windows::core::Result;
use windows::Win32::Graphics::DirectWrite::{IDWriteFont, IDWriteFontCollection};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

#[derive(Clone, Copy, PartialEq)]
enum Act {
    Open,
    Filter(usize),
    Field(usize),
    Size,
    Fam(usize),
    Back,
    Map,
    Reveal,
    CopyName,
    Remove,
    RemoveYes,
    Install,
    InstallYes,
    Cut(usize),
    Ch(usize),
    Part(usize),
    Add,
    Copy(usize),
    CopyPick,
    Undo,
    Clear,
}
#[derive(Clone, Copy, PartialEq)]
enum Page {
    List,
    Family,
    Map,
}
const FIND: usize = 0;
const SAMPLE: usize = 1;
const CODE: usize = 2;
/// Vários arquivos podem chegar um a um: espera o último.
const JOIN: usize = MINE;
const SIZES: [f32; 6] = [12.0, 16.0, 24.0, 36.0, 48.0, 72.0];
const SMALL: f32 = 12.0;
const LARGE: f32 = 96.0;
const TOP: f32 = BAR + 50.0;
const TITLE: f32 = 44.0;
const LABEL: f32 = 130.0;
const BLOCK: f32 = 30.0;
const TYPES: [(&str, &str); 1] = [("Fontes", "*.ttf;*.otf;*.ttc")];

/// Os objetos do DirectWrite podem mudar de thread; só o Rust não sabe disso.
struct Carry(IDWriteFontCollection);
unsafe impl Send for Carry {}
type Refused = (String, sfnt::Bad);
type Firsts = HashMap<(String, From), Option<(IDWriteFont, Look)>>;
enum Done {
    Scan { sys: Option<Carry>, fake: Option<Carry>, all: Vec<Fam>, mine: Vec<Owned>, everyone: Vec<Owned> },
    Peek { coll: Option<Carry>, seen: Vec<Fam>, loose: Vec<Loose>, bad: Vec<Refused> },
    /// As que entraram, e quantas não deu.
    In(Vec<Owned>, usize),
    /// As que saíram, quantas não deu, e se todos os arquivos foram para a Lixeira.
    Out(Vec<Owned>, usize, bool),
}

struct Fonts {
    gfx: Rc<Gfx>,
    tx: Sender<Done>,
    rx: Receiver<Done>,
    sys: Option<IDWriteFontCollection>,
    fake: Option<IDWriteFontCollection>,
    peek: Option<IDWriteFontCollection>,
    all: Vec<Fam>,
    mine: Vec<Owned>,
    everyone: Vec<Owned>,
    /// As dos arquivos abertos só para ver, e se é delas que se trata agora.
    seen: Vec<Fam>,
    loose: Vec<Loose>,
    peeking: bool,
    loading: bool,
    /// Pedido de fora: abrir direto no mapa de caracteres.
    straight: bool,
    /// Instalando ou tirando.
    busy: bool,
    page: Page,
    filter: usize,
    shown: Vec<usize>,
    at: usize,
    list_y: f32,
    fam: Option<Fam>,
    cuts: Vec<Cut>,
    cut: usize,
    facts: Vec<(&'static str, String)>,
    /// O estilo comum de cada família já desenhada na lista.
    firsts: RefCell<Firsts>,
    fields: [Field; 3],
    focus: usize,
    left: [f32; 3],
    held: bool,
    size: f32,
    slide: Rect,
    map: Map,
    ch: usize,
    side: f32,
    picked: String,
    wrong: String,
    coming: Vec<PathBuf>,
}

fn count(n: usize) -> String {
    let s = n.to_string();
    let b: Vec<&str> = s.as_bytes().rchunks(3).rev().filter_map(|c| std::str::from_utf8(c).ok()).collect();
    b.join(if smooth_base::lang::english() { "," } else { "." })
}
fn kind(f: &Fam) -> &'static str {
    match f.class {
        _ if f.mono => tr!("Largura fixa"),
        Class::Serif => tr!("Com serifa"),
        Class::Sans => tr!("Sem serifa"),
        Class::Other if !f.own.is_empty() => tr!("Símbolos"),
        Class::Other => "",
    }
}
fn styles(n: usize) -> String {
    if n == 1 { tr!("1 estilo").into() } else { tr!("{} estilos", n) }
}
fn joined(v: &[&str]) -> String {
    v.iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" · ")
}
/// Se a família passa pelo filtro e pela procura.
fn fits(f: &Fam, filter: usize, words: &[String]) -> bool {
    let ok = match filter {
        1 => f.class == Class::Serif,
        2 => f.class == Class::Sans,
        3 => f.mono,
        4 => !f.mine.is_empty(),
        _ => true,
    };
    let name = plain(&f.name);
    ok && words.iter().all(|w| name.contains(w.as_str()))
}
fn name(p: &std::path::Path) -> String {
    p.file_name().unwrap_or_default().to_string_lossy().into_owned()
}
fn is_font(p: &std::path::Path) -> bool {
    p.extension().is_some_and(|e| ["ttf", "otf", "ttc"].iter().any(|x| e.eq_ignore_ascii_case(x)))
}
/// Uma pasta solta na janela vale pelas fontes que tem dentro.
fn opened(v: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = vec![];
    for p in v {
        let p = std::path::absolute(&p).unwrap_or(p);
        let all = if p.is_dir() { std::fs::read_dir(&p).map(|d| d.flatten().map(|e| e.path()).filter(|p| is_font(p)).collect()).unwrap_or_default() } else { vec![p] };
        for p in all {
            if !out.contains(&p) {
                out.push(p);
            }
        }
    }
    out
}

impl Fonts {
    fn work(&self, d: &Desk<Self>, f: impl FnOnce() -> Done + Send + 'static) {
        let (tx, bell) = (self.tx.clone(), d.bell());
        std::thread::spawn(move || {
            let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            let _ = tx.send(f());
            bell();
        });
    }
    fn scan(&mut self, d: &mut Desk<Self>) {
        self.loading = true;
        let pretend: Vec<Owned> = if ops::pretend() { self.mine.clone() } else { vec![] };
        self.work(d, move || {
            let mine = if ops::pretend() { pretend } else { own::mine() };
            own::sweep(&mine);
            let sys = kin::system().ok();
            let mut all = sys.as_ref().map(|c| kin::scan(c, From::System, &mine)).unwrap_or_default();
            let mut fake = None;
            if ops::pretend() {
                // O teste mostra só o que vem com o Windows, mais o que se instalou de mentira.
                let root = std::env::var("SystemRoot").unwrap_or_default().to_lowercase();
                all.retain(|f| f.files.iter().all(|p| p.to_string_lossy().to_lowercase().starts_with(&root)));
                fake = kin::loose(&mine.iter().map(|o| o.file.clone()).collect::<Vec<_>>()).ok();
                let new = fake.as_ref().filter(|_| !mine.is_empty()).map(|c| kin::scan(c, From::Pretend, &mine)).unwrap_or_default();
                all.retain(|f| !new.iter().any(|n| n.name == f.name));
                all.extend(new);
                all.sort_by_cached_key(|f| plain(&f.name));
            }
            Done::Scan { sys: sys.map(Carry), fake: fake.map(Carry), all, mine, everyone: own::everyone() }
        });
    }
    fn open(&mut self, d: &mut Desk<Self>, v: Vec<PathBuf>) {
        let v = opened(v);
        if v.is_empty() {
            return;
        }
        let pretend = ops::pretend().then(|| self.mine.clone());
        self.work(d, move || {
            let (mine, everyone) = (pretend.unwrap_or_else(own::mine), own::everyone());
            let (mut loose, mut bad): (Vec<Loose>, Vec<Refused>) = (vec![], vec![]);
            for p in v {
                match own::open(&p, &mine, &everyone) {
                    Ok(l) => loose.push(l),
                    Err(e) => bad.push((name(&p), e)),
                }
            }
            let coll = kin::loose(&loose.iter().map(|l| l.file.clone()).collect::<Vec<_>>()).ok();
            let seen = coll.as_ref().filter(|_| !loose.is_empty()).map(|c| kin::scan(c, From::Peek, &[])).unwrap_or_default();
            Done::Peek { coll: coll.map(Carry), seen, loose, bad }
        });
    }
    fn coll(&self, f: From) -> Option<&IDWriteFontCollection> {
        match f {
            From::System => self.sys.as_ref(),
            From::Peek => self.peek.as_ref(),
            From::Pretend => self.fake.as_ref(),
        }
    }
    fn text(&self, i: usize) -> String {
        self.fields[i].string()
    }
    fn fams(&self) -> &[Fam] {
        if self.peeking { &self.seen } else { &self.all }
    }
    fn fill(&mut self) {
        let words: Vec<String> = if self.peeking { vec![] } else { plain(&self.text(FIND)).split_whitespace().map(str::to_string).collect() };
        let filter = if self.peeking { 0 } else { self.filter };
        self.shown = self.fams().iter().enumerate().filter(|(_, f)| fits(f, filter, &words)).map(|x| x.0).collect();
        self.at = self.at.min(self.shown.len().saturating_sub(1));
    }
    fn picked_fam(&self) -> Option<&Fam> {
        self.shown.get(self.at).and_then(|i| self.fams().get(*i))
    }
    fn row(&self) -> f32 {
        (34.0 + (self.size * 1.5).max(26.0)).round()
    }
    fn list(&self, (w, h): (f32, f32)) -> Rect {
        rect(PAD, TOP + 44.0, w - PAD * 2.0, h - TOP - 44.0 - PAD)
    }
    fn go(&mut self, d: &mut Desk<Self>, page: Page) {
        if self.page == Page::List && page != Page::List {
            self.list_y = d.unrolled();
        }
        self.page = page;
        self.wrong.clear();
        self.focus = [FIND, SAMPLE, CODE][page as usize];
        if page == Page::List && self.peeking {
            self.focus = SAMPLE;
        }
        d.jump(if page == Page::List { self.list_y } else { 0.0 });
    }
    /// Abre a página da família.
    fn enter(&mut self, d: &mut Desk<Self>, f: Fam) {
        self.cuts = self.coll(f.from).map(|c| kin::cuts(c, &f.name)).unwrap_or_default();
        // O estilo comum é o primeiro que se quer ver.
        self.cut = self.cuts.iter().enumerate().min_by_key(|(_, c)| ((c.weight - 400).abs(), c.look.slanted())).map_or(0, |x| x.0);
        self.fam = Some(f);
        self.fact();
        self.go(d, Page::Family);
    }
    fn fact(&mut self) {
        self.facts.clear();
        let (Some(f), Some(c)) = (&self.fam, self.cuts.get(self.cut)) else { return };
        let [version, who, maker, rights] = kin::about(&c.font);
        let n = Map::new(&kin::ranges(&c.font)).all.len();
        let version = version.strip_prefix("Version ").map(str::to_string).unwrap_or(version);
        let who = if who.contains(&maker) { who } else if maker.contains(&who) { maker } else { format!("{who}, {maker}") };
        self.facts = vec![
            (tr!("Nome"), format!("{} {}", f.name, c.name)),
            (tr!("Versão"), version),
            (tr!("Autor"), who),
            (tr!("Direitos"), rights),
            (tr!("Caracteres"), count(n)),
            (tr!("Arquivo"), c.file.display().to_string()),
        ];
        self.facts.retain(|f| !f.1.is_empty());
    }
    fn open_map(&mut self, d: &mut Desk<Self>) {
        let Some(c) = self.cuts.get(self.cut) else { return };
        self.map = Map::new(&kin::ranges(&c.font));
        (self.side, self.fields[CODE]) = (0.0, Field::default());
        self.go(d, Page::Map);
        // O espaço, que costuma ser o primeiro, não mostra nada.
        self.ch = self.map.find('A').or_else(|| self.map.all.iter().position(|c| !c.is_whitespace())).unwrap_or(0);
    }
    fn back(&mut self, d: &mut Desk<Self>) {
        match self.page {
            Page::Map => self.go(d, Page::Family),
            Page::Family if !self.peeking || self.seen.len() > 1 => self.go(d, Page::List),
            _ if self.peeking => {
                self.unpeek();
                self.fill();
                self.go(d, Page::List);
            }
            _ => {}
        }
    }
    fn unpeek(&mut self) {
        self.peeking = false;
        self.seen.clear();
        self.loose.clear();
        self.peek = None;
        self.firsts.borrow_mut().retain(|k, _| k.1 != From::Peek);
    }
    /// Os arquivos de que se trata: os da família aberta, ou todos.
    fn about(&self) -> Vec<&Loose> {
        let f = self.fam.as_ref().filter(|_| self.page != Page::List);
        self.loose.iter().filter(|l| f.is_none_or(|f| f.files.iter().any(|p| p.to_string_lossy().eq_ignore_ascii_case(&l.file.to_string_lossy())))).collect()
    }
    fn fresh(&self) -> Vec<Loose> {
        self.about().into_iter().filter(|l| matches!(l.kind, Kind::New | Kind::Swap(_))).cloned().collect()
    }
    fn install(&mut self, d: &mut Desk<Self>) {
        let v = self.fresh();
        if v.is_empty() || self.busy {
            return;
        }
        self.busy = true;
        d.say(tr!("Instalando…"));
        self.work(d, move || {
            let all: Vec<Owned> = v.iter().filter_map(own::install).collect();
            own::tell();
            let bad = v.len() - all.len();
            Done::In(all, bad)
        });
    }
    fn remove(&mut self, d: &mut Desk<Self>) {
        let Some(v) = self.fam.as_ref().map(|f| f.mine.clone()).filter(|v| !v.is_empty() && !self.busy) else { return };
        self.busy = true;
        // Solta a fonte antes: um arquivo em uso não vai para a Lixeira.
        self.leave_fam(d);
        self.firsts.borrow_mut().clear();
        self.sys = None;
        self.shown.clear();
        self.work(d, move || {
            let mut clean = true;
            let gone: Vec<Owned> = v.iter().filter(|o| own::remove(o).inspect(|c| clean &= c).is_some()).cloned().collect();
            own::tell();
            let bad = v.len() - gone.len();
            Done::Out(gone, bad, clean)
        });
    }
    fn leave_fam(&mut self, d: &mut Desk<Self>) {
        self.cuts.clear();
        self.facts.clear();
        self.fam = None;
        if self.page != Page::List {
            self.go(d, Page::List);
        }
    }
    fn done(&mut self, d: &mut Desk<Self>, w: Done) -> Result<()> {
        match w {
            Done::Scan { sys, fake, all, mine, everyone } => {
                (self.sys, self.fake, self.all, self.mine, self.everyone, self.loading) = (sys.map(|c| c.0), fake.map(|c| c.0), all, mine, everyone, false);
                self.firsts.borrow_mut().retain(|k, _| k.1 == From::Peek);
                d.sub = tr!("{} famílias", count(self.all.len()));
                // A página aberta continua, com o que mudou nela.
                if let Some(f) = self.fam.clone().filter(|f| f.from != From::Peek) {
                    match self.all.iter().find(|x| x.name == f.name).cloned() {
                        Some(f) => {
                            self.cuts = self.coll(f.from).map(|c| kin::cuts(c, &f.name)).unwrap_or_default();
                            self.cut = self.cut.min(self.cuts.len().saturating_sub(1));
                            self.fam = Some(f);
                            self.fact();
                        }
                        None => self.leave_fam(d),
                    }
                }
                self.fill();
                if std::mem::take(&mut self.straight) {
                    let f = ["Segoe UI", "Arial"].iter().find_map(|n| self.all.iter().find(|f| f.name == *n)).or(self.all.first()).cloned();
                    if let Some(f) = f {
                        self.enter(d, f);
                        self.open_map(d);
                    }
                }
            }
            Done::Peek { coll, seen, loose, bad } => {
                if !seen.is_empty() {
                    self.unpeek();
                    (self.peek, self.seen, self.loose, self.peeking) = (coll.map(|c| c.0), seen, loose, true);
                    if self.page == Page::List {
                        self.list_y = 0.0;
                    }
                    self.at = 0;
                    self.fill();
                    match &self.seen[..] {
                        [one] => {
                            let f = one.clone();
                            self.enter(d, f);
                        }
                        _ => {
                            self.fam = None;
                            self.page = Page::List;
                            self.list_y = 0.0;
                            self.go(d, Page::List);
                        }
                    }
                }
                if let [(n, e)] = &bad[..] {
                    d.ask(tr!("Não dá para abrir"), format!("{n}: {}.", e.says()), vec![Reply { text: tr!("Entendi"), tone: Tone::Accent, act: None }])?;
                } else if !bad.is_empty() {
                    let mut s: String = bad.iter().take(6).map(|(n, e)| format!("{n}: {}.\n", e.says())).collect();
                    if bad.len() > 6 {
                        s += &tr!("E mais {}.", bad.len() - 6);
                    }
                    d.ask(tr!("{} arquivos não abrem", bad.len()), s.trim_end(), vec![Reply { text: tr!("Entendi"), tone: Tone::Accent, act: None }])?;
                }
            }
            Done::In(v, bad) => {
                self.busy = false;
                for l in self.loose.iter_mut().filter(|l| v.iter().any(|o| o.value == l.value)) {
                    l.kind = Kind::Have;
                }
                match (v.len(), bad) {
                    (0, _) => d.say(tr!("Não foi possível instalar")),
                    (n, 1..) => d.say(tr!("{} instaladas, {} não deu", n, bad)),
                    (1, _) => d.say(tr!("Fonte instalada")),
                    (n, _) => d.say(tr!("{} fontes instaladas", n)),
                }
                if ops::pretend() {
                    self.mine.retain(|o| !v.iter().any(|n| n.value == o.value));
                    self.mine.extend(v);
                }
                self.scan(d);
            }
            Done::Out(v, bad, clean) => {
                self.busy = false;
                d.say(match (bad, clean) {
                    (1.., _) => tr!("Não foi possível tirar tudo"),
                    (_, true) => tr!("Fonte tirada"),
                    _ => tr!("Fonte tirada. O arquivo está em uso e vai para a Lixeira depois"),
                });
                self.mine.retain(|o| !v.contains(o));
                self.scan(d);
            }
        }
        d.paint();
        Ok(())
    }

    fn zoom(&mut self, d: &mut Desk<Self>, by: f32) {
        // A linha escolhida continua à vista quando as linhas crescem.
        let was = self.row();
        self.size = (self.size + by).clamp(SMALL, LARGE).round();
        if self.page == Page::List {
            d.jump(d.unrolled() * self.row() / was);
        }
        d.paint();
    }
    /// Os lugares do mapa: os blocos, a grade, o escolhido e a linha dos escolhidos.
    fn spots(&self, (w, h): (f32, f32)) -> [Rect; 4] {
        let (a, c) = if w < 860.0 { (164.0, 206.0) } else { (210.0, 250.0) };
        let foot = rect(PAD, h - PAD - 44.0, w - PAD * 2.0, 44.0);
        let tall = foot.y - 8.0 - TOP;
        [rect(PAD, TOP, a, tall), rect(PAD * 2.0 + a, TOP, w - a - c - PAD * 4.0, tall), rect(w - PAD - c, TOP, c, tall), foot]
    }
    fn cells(&self, w: f32) -> (usize, f32) {
        let n = ((w - 16.0) / 46.0).max(1.0) as usize;
        (n, (w - 16.0) / n as f32)
    }
    /// Para onde rolar a grade, que está em `now`, para o escolhido aparecer; a lista de blocos já vai.
    fn place(&mut self, size: (f32, f32), now: f32, top: bool) -> f32 {
        let [side, grid, ..] = self.spots(size);
        let part = self.map.part_of(self.ch);
        let y = part as f32 * BLOCK;
        self.side = self.side.clamp((y + BLOCK + 12.0 - side.h).max(0.0), y);
        let (cols, cell) = self.cells(grid.w - 2.0);
        let Some(p) = self.map.parts.get(part) else { return 0.0 };
        let head = self.map.tops(cols, cell).0[part];
        let y = head + HEAD + ((self.ch - p.from) / cols) as f32 * cell;
        match () {
            _ if top => head,
            _ if y < now + 4.0 => if y - HEAD <= head { head } else { y - 4.0 },
            _ if y + cell > now + grid.h - 6.0 => y + cell - grid.h + 10.0,
            _ => now,
        }
    }
    /// Escolhe um caractere e o põe à vista na grade e na lista de blocos.
    fn select(&mut self, d: &mut Desk<Self>, i: usize, top: bool) -> Result<()> {
        self.ch = i;
        let (now, h) = (d.unrolled(), self.spots(d.size)[1].h);
        let to = self.place(d.size, now, top);
        d.paint();
        // Longe, ir direto é melhor que ver passar milhares de sinais.
        if (to - now).abs() > h * 2.0 {
            d.jump(to);
            return Ok(());
        }
        let m = d.theme.motion.sink();
        d.scroll_to(to, m)
    }
    fn seek(&mut self, d: &mut Desk<Self>) -> Result<()> {
        self.wrong.clear();
        let s = self.text(CODE);
        if s.is_empty() {
            return Ok(());
        }
        match chars::seek(&s) {
            None => self.wrong = tr!("Escreva um código, como U+00E7, ou o caractere").into(),
            Some(c) => match self.map.find(c) {
                Some(i) => return self.select(d, i, false),
                None => self.wrong = tr!("Esta fonte não tem {}", chars::code(c)),
            },
        }
        Ok(())
    }
    fn walk(&mut self, d: &mut Desk<Self>, to: usize) -> Result<()> {
        if self.shown.is_empty() {
            return Ok(());
        }
        self.at = to.min(self.shown.len() - 1);
        let (h, v, now) = (self.row(), self.list(d.size), d.unrolled());
        let y = 6.0 + self.at as f32 * h;
        let to = if y < now { y - 6.0 } else if y + h > now + v.h { y + h - v.h + 8.0 } else { now };
        d.paint();
        let m = d.theme.motion.sink();
        d.scroll_to(to, m)
    }
    fn menu(&mut self, d: &mut Desk<Self>, at: (f32, f32)) -> Result<()> {
        let Some(f) = self.picked_fam().cloned() else { return Ok(()) };
        let row = |icon, text, keys, red, act| Row::Item(Item { icon, text, keys, on: true, red, act });
        let mut v = vec![
            row('\u{E8D2}', tr!("Ver os estilos"), "Enter", false, Act::Fam(self.at)),
            row('\u{E8C1}', tr!("Mapa de caracteres"), "Ctrl+M", false, Act::Map),
            row('\u{E8C8}', tr!("Copiar o nome"), "Ctrl+C", false, Act::CopyName),
            row('\u{E838}', tr!("Mostrar o arquivo"), "", false, Act::Reveal),
        ];
        if !f.mine.is_empty() {
            v.push(Row::Line);
            v.push(row('\u{E74D}', tr!("Tirar do Windows"), "", true, Act::Remove));
        }
        d.paint();
        d.menu(at, &v)
    }
    /// O que vale para a família escolhida na lista quando a página dela não está aberta.
    fn on(&mut self) -> Option<Fam> {
        if self.page == Page::List {
            let f = self.picked_fam()?.clone();
            self.cuts = self.coll(f.from).map(|c| kin::cuts(c, &f.name)).unwrap_or_default();
            self.cut = self.cuts.iter().enumerate().min_by_key(|(_, c)| ((c.weight - 400).abs(), c.look.slanted())).map_or(0, |x| x.0);
            self.fam = Some(f);
            self.fact();
        }
        self.fam.clone()
    }

    /// O texto de exemplo e o tamanho, iguais na lista e na página da família.
    fn draw_sample(&mut self, p: &mut Painter, ui: &mut Ui<Act>, hint: &str) {
        let (pal, w) = (ui.pal, ui.size.0);
        let r = rect(PAD, TOP, w - PAD * 3.0 - 230.0, 36.0);
        self.left[SAMPLE] = ui.field(p, r, '\u{E8D2}', hint, &self.fields[SAMPLE], self.focus == SAMPLE, Act::Field(SAMPLE));
        p.text("A", rect(r.right() + 12.0, TOP, 16.0, 36.0), style(11.0, 600, pal.dim, Align::Center));
        self.slide = rect(r.right() + 38.0, TOP, 140.0, 36.0);
        ui.slider(p, self.slide, (self.size - SMALL) / (LARGE - SMALL), Act::Size);
        p.text(&format!("{:.0}", self.size), rect(w - PAD - 40.0, TOP, 36.0, 36.0), style(13.0, 600, pal.text, Align::Right));
    }
    /// A faixa de cima de tudo que não é a lista: voltar, nome, o que é, e os botões à direita.
    fn draw_head(&self, p: &Painter, ui: &mut Ui<Act>, name: &str, sub: &str, warn: bool, right: &[(&str, Tone, Act)]) -> f32 {
        let (pal, y) = (ui.pal, BAR + 4.0);
        ui.icon(p, rect(PAD, y, 36.0, 36.0), '\u{E72B}', false, tr!("Voltar"), Act::Back);
        let mut x = ui.size.0 - PAD;
        for (s, tone, a) in right {
            let w = (p.measure(s, 13.0, 600) + 28.0).ceil();
            x -= w;
            ui.button(p, rect(x, y, w, 36.0), s, *tone, *a);
            x -= 8.0;
        }
        p.text(name, rect(56.0, y - 1.0, x - 66.0, 21.0), style(16.0, 700, pal.text, Align::Left));
        p.text(sub, rect(56.0, y + 19.0, x - 66.0, 17.0), style(12.0, 450, if warn { pal.warn } else { pal.dim }, Align::Left));
        x
    }
    fn draw_list(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (pal, w, y) = (ui.pal, ui.size.0, BAR + 4.0);
        if self.peeking {
            let n = self.fresh().len();
            let sub = match n {
                0 => tr!("Já estão instaladas").to_string(),
                1 => tr!("1 nova").into(),
                n => tr!("{} novas", n),
            };
            let b = [(tr!("Instalar todas"), if self.busy { Tone::Plain } else { Tone::Accent }, Act::Install)];
            self.draw_head(p, ui, &tr!("{} famílias para ver", self.seen.len()), &sub, false, if n > 0 { &b } else { &[] });
        } else {
            let c = rect(w - PAD - 44.0 - 440.0, y, 440.0, 36.0);
            let f = rect(PAD, y, c.x - PAD * 2.0, 36.0);
            self.left[FIND] = ui.field(p, f, '\u{E721}', tr!("Procurar"), &self.fields[FIND], self.focus == FIND, Act::Field(FIND));
            if !self.fields[FIND].is_empty() {
                ui.icon(p, rect(f.right() - 31.0, y + 5.0, 26.0, 26.0), '\u{E711}', false, "", Act::Clear);
            }
            ui.choice(p, c, &[(tr!("Todas"), Act::Filter(0)), (tr!("Com serifa"), Act::Filter(1)), (tr!("Sem serifa"), Act::Filter(2)), (tr!("Largura fixa"), Act::Filter(3)), (tr!("Minhas"), Act::Filter(4))], self.filter);
            ui.icon(p, rect(w - PAD - 36.0, y, 36.0, 36.0), '\u{E8E5}', false, tr!("Abrir arquivo de fonte"), Act::Open);
        }
        self.draw_sample(p, ui, tr!("Texto de exemplo"));
        let l = self.list(ui.size);
        ui.card(p, l);
        if self.shown.is_empty() {
            let (t, s) = match () {
                _ if self.loading || self.busy => (tr!("Carregando…"), ""),
                _ if !self.fields[FIND].is_empty() => (tr!("Nada com esse nome"), ""),
                _ if self.filter == 4 => (tr!("Nenhuma fonte sua ainda"), tr!("Solte um arquivo .ttf, .otf ou .ttc aqui para ver e instalar")),
                _ => (tr!("Nenhuma fonte assim"), ""),
            };
            p.text(t, rect(l.x, l.cy() - 26.0, l.w, 26.0), style(16.0, 650, pal.text, Align::Center));
            p.text(s, rect(l.x, l.cy() + 2.0, l.w, 20.0), style(13.0, 450, pal.dim, Align::Center));
        }
    }
    fn draw_family(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let Some(f) = self.fam.clone() else { return };
        let mut b = vec![(tr!("Mostrar o arquivo"), Tone::Plain, Act::Reveal), (tr!("Mapa de caracteres"), Tone::Plain, Act::Map)];
        let from = if f.from == From::Peek {
            let (n, all) = (self.fresh(), self.about());
            if !n.is_empty() {
                let swap = n.iter().any(|l| matches!(l.kind, Kind::Swap(_)));
                b.insert(0, (if swap { tr!("Trocar") } else { tr!("Instalar") }, if self.busy { Tone::Plain } else { Tone::Accent }, Act::Install));
                if swap { tr!("Você tem outra com este nome") } else { tr!("Ainda não está instalada") }
            } else if all.iter().any(|l| l.kind == Kind::All) {
                tr!("Já vem no Windows")
            } else {
                tr!("Já está instalada")
            }
        } else if !f.mine.is_empty() {
            b.insert(0, (tr!("Tirar"), Tone::Red, Act::Remove));
            tr!("Instalada por você")
        } else {
            ""
        };
        self.draw_head(p, ui, &f.name, &joined(&[from, &styles(f.styles), kind(&f)]), false, &b);
        self.draw_sample(p, ui, tr!("Texto de exemplo"));
        ui.card(p, self.list(ui.size));
    }
    fn draw_map(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        let [side, grid, one, foot] = self.spots(ui.size);
        let (Some(f), Some(cut)) = (&self.fam, self.cuts.get(self.cut)) else { return };
        let q = rect(ui.size.0 - PAD - 230.0, BAR + 4.0, 230.0, 36.0);
        let sub = if self.wrong.is_empty() { joined(&[&cut.name, &tr!("{} caracteres", count(self.map.all.len()))]) } else { self.wrong.clone() };
        // O campo faz o papel dos botões: o nome acaba antes dele.
        let was = ui.size;
        ui.size.0 = q.x;
        self.draw_head(p, ui, &f.name, &sub, !self.wrong.is_empty(), &[]);
        ui.size = was;
        self.left[CODE] = ui.field(p, q, '\u{E721}', tr!("U+00E7, e7 ou ç"), &self.fields[CODE], self.focus == CODE, Act::Field(CODE));
        for c in [side, grid, one] {
            ui.card(p, c);
        }
        let on = self.map.part_of(self.ch);
        p.clip(side.inset(1.0, 5.0));
        for (i, b) in self.map.parts.iter().enumerate() {
            let r = rect(side.x + 6.0, side.y + 6.0 + i as f32 * BLOCK - self.side, side.w - 12.0, BLOCK);
            if r.bottom() < side.y + 6.0 || r.y > side.bottom() - 6.0 {
                continue;
            }
            if i == on {
                p.fill(r.inset(0.0, 1.0), 9.0, pal.raised);
            }
            p.text(b.name, rect(r.x + 10.0, r.y, r.w - 20.0, r.h), style(12.5, if i == on { 600 } else { 450 }, if i == on { pal.text } else { pal.dim }, Align::Left));
            // Só a parte à vista recebe o clique.
            let (a, z) = (r.y.max(side.y + 6.0), r.bottom().min(side.bottom() - 6.0));
            ui.round(rect(r.x, a, r.w, z - a), 10.0, Act::Part(i));
        }
        p.unclip();
        let Some(c) = self.map.all.get(self.ch).copied() else { return };
        let tall = (one.h - 184.0).clamp(84.0, 220.0);
        let g = rect(one.x + 12.0, one.y + 12.0, one.w - 24.0, tall);
        p.fill(g, 12.0, pal.well);
        p.clip(g);
        if let Some(pen) = cut.look.pen(tall * 0.56, Align::Center) {
            pen.text(p, &c.to_string(), g, pal.text);
        }
        p.unclip();
        let mut y = g.bottom() + 8.0;
        p.text(&chars::code(c), rect(g.x + 4.0, y, g.w - 8.0, 24.0), style(17.0, 700, pal.text, Align::Left));
        p.text(chars::block_name(c), rect(g.x + 4.0, y + 23.0, g.w - 8.0, 17.0), style(12.0, 450, pal.dim, Align::Left));
        y += 46.0;
        let keys = chars::alt(c);
        for (i, (l, s)) in [("HTML", chars::html(c)), (if keys.is_some() { tr!("Teclado") } else { tr!("No Word") }, keys.unwrap_or_else(|| format!("{:04X}, Alt+X", c as u32)))].iter().enumerate() {
            let r = rect(g.x, y, g.w, 28.0);
            p.text(l, rect(r.x + 4.0, r.y, 70.0, r.h), style(12.0, 500, pal.dim, Align::Left));
            p.text(s, rect(r.x + 64.0, r.y, r.w - 70.0, r.h), style(13.0, 600, pal.text, Align::Right));
            ui.push_tip(r, Act::Copy(i + 1), tr!("Copiar"));
            y += 28.0;
        }
        let (half, y) = ((g.w - 8.0) / 2.0, one.bottom() - 12.0 - 34.0);
        ui.button(p, rect(g.x, y, half, 34.0), tr!("Copiar"), Tone::Accent, Act::Copy(0));
        ui.button(p, rect(g.x + half + 8.0, y, half, 34.0), tr!("Juntar"), Tone::Plain, Act::Add);
        // Os escolhidos, na própria letra.
        p.fill(foot, 13.0, pal.well);
        p.stroke(foot, 13.0, 1.0, pal.line);
        let some = !self.picked.is_empty();
        let room = foot.w - 28.0 - if some { 190.0 } else { 0.0 };
        if !some {
            p.text(tr!("Os caracteres que você juntar aparecem aqui, para copiar de uma vez"), rect(foot.x + 14.0, foot.y, room, foot.h), style(13.0, 400, pal.faint, Align::Left));
            return;
        }
        p.clip(rect(foot.x + 4.0, foot.y + 2.0, room + 10.0, foot.h - 4.0));
        if let Some(pen) = cut.look.pen(20.0, Align::Left) {
            pen.text(p, &self.picked, rect(foot.x + 14.0, foot.y, room, foot.h), pal.text);
        }
        p.unclip();
        let mut x = foot.right() - 5.0 - 96.0;
        ui.button(p, rect(x, foot.y + 5.0, 96.0, 34.0), tr!("Copiar"), Tone::Accent, Act::CopyPick);
        for (g, tip, a) in [('\u{E74D}', tr!("Limpar"), Act::Clear), ('\u{E750}', tr!("Tirar o último"), Act::Undo)] {
            x -= 40.0;
            ui.icon(p, rect(x, foot.y + 5.0, 36.0, 34.0), g, false, tip, a);
        }
    }

    /// Onde começam os tamanhos e os dados na página da família, e a altura toda.
    fn plan(&self, w: f32) -> (f32, f32, f32) {
        let a = 6.0 + self.cuts.len() as f32 * self.row();
        let b = a + TITLE + SIZES.iter().map(|s| tall(*s)).sum::<f32>() + 6.0;
        (a, b, b + TITLE + self.facts.iter().map(|f| self.fact_h(&f.1, w)).sum::<f32>() + 10.0)
    }
    fn fact_h(&self, s: &str, w: f32) -> f32 {
        self.gfx.shared.measure(s, 13.0, 450, Some(w - LABEL - 44.0)).1.ceil() + 12.0
    }
    fn body_list(&self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (pal, w, h) = (ui.pal, ui.size.0, self.row());
        let typed = self.text(SAMPLE);
        for (n, i) in self.shown.iter().enumerate() {
            let r = rect(6.0, 6.0 + n as f32 * h, w - 18.0, h);
            if !p.sees(r) {
                continue;
            }
            let f = &self.fams()[*i];
            if n == self.at {
                p.fill(r.inset(0.0, 1.0), 12.0, pal.raised);
            } else if n > 0 && n != self.at + 1 {
                p.fill(rect(r.x + 14.0, r.y, r.w - 28.0, 1.0), 0.0, pal.line);
            }
            let mut firsts = self.firsts.borrow_mut();
            let first = firsts.entry((f.name.clone(), f.from)).or_insert_with(|| self.coll(f.from).and_then(|c| kin::first(c, &f.name).ok()));
            let lack = first.as_ref().is_some_and(|x| typed.chars().any(|c| !kin::has(&x.0, c)));
            let mine = if f.mine.is_empty() { "" } else { tr!("Instalada por você") };
            let more = if lack { tr!("Não tem todas estas letras").to_string() } else { joined(&[mine, kind(f), &styles(f.styles)]) };
            let long = p.measure(&more, 12.0, 450).min(r.w * 0.55) + 2.0;
            p.text(&f.name, rect(r.x + 14.0, r.y + 8.0, r.w - 40.0 - long, 18.0), style(12.5, 600, pal.dim, Align::Left));
            p.text(&more, rect(r.right() - 14.0 - long, r.y + 8.0, long, 18.0), style(12.0, 450, if lack { pal.warn } else { pal.faint }, Align::Right));
            let s = if !typed.is_empty() { &typed } else if !f.own.is_empty() { &f.own } else { &f.name };
            let t = rect(r.x + 14.0, r.y + 27.0, r.w - 28.0, h - 31.0);
            if let Some(pen) = first.as_ref().and_then(|x| x.1.pen(self.size, Align::Left)) {
                p.clip(t.inset(-10.0, -2.0));
                pen.text(p, s, t, pal.text);
                p.unclip();
            }
            ui.round(r.inset(0.0, 1.0), 10.0, Act::Fam(n));
        }
    }
    fn body_family(&self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (pal, w, h) = (ui.pal, ui.size.0, self.row());
        let Some(f) = &self.fam else { return };
        let s = match self.text(SAMPLE) {
            s if !s.is_empty() => s,
            _ if !f.own.is_empty() => f.own.clone(),
            _ => tr!("Um pequeno jabuti xereta viu dez cegonhas felizes").into(),
        };
        let (a, b, _) = self.plan(w);
        for (i, c) in self.cuts.iter().enumerate() {
            let r = rect(6.0, 6.0 + i as f32 * h, w - 18.0, h);
            if !p.sees(r) {
                continue;
            }
            if i == self.cut {
                p.fill(r.inset(0.0, 1.0), 12.0, pal.raised);
            } else if i > 0 && i != self.cut + 1 {
                p.fill(rect(r.x + 14.0, r.y, r.w - 28.0, 1.0), 0.0, pal.line);
            }
            p.text(&c.name, rect(r.x + 14.0, r.y + 8.0, r.w - 80.0, 18.0), style(12.5, 600, pal.dim, Align::Left));
            p.text(&c.weight.to_string(), rect(r.right() - 64.0, r.y + 8.0, 50.0, 18.0), style(12.0, 450, pal.faint, Align::Right));
            let t = rect(r.x + 14.0, r.y + 27.0, r.w - 28.0, h - 31.0);
            if let Some(pen) = c.look.pen(self.size, Align::Left) {
                p.clip(t.inset(-10.0, -2.0));
                pen.text(p, &s, t, pal.text);
                p.unclip();
            }
            ui.round(r.inset(0.0, 1.0), 10.0, Act::Cut(i));
        }
        let title = |p: &Painter, y: f32, s: &str| p.text(s, rect(20.0, y + 14.0, w - 50.0, 24.0), style(15.0, 650, pal.text, Align::Left));
        let Some(c) = self.cuts.get(self.cut) else { return };
        title(p, a, &tr!("{} em vários tamanhos", c.name));
        let mut y = a + TITLE;
        for size in SIZES {
            let r = rect(20.0, y, w - 50.0, tall(size));
            y += r.h;
            p.text(&format!("{size:.0}"), rect(r.x, r.y, 30.0, r.h), style(12.0, 500, pal.faint, Align::Left));
            if let Some(pen) = c.look.pen(size, Align::Left) {
                p.clip(rect(r.x + 32.0, r.y, r.w - 32.0, r.h));
                pen.text(p, &s, rect(r.x + 40.0, r.y, r.w - 40.0, r.h), pal.text);
                p.unclip();
            }
        }
        title(p, b, tr!("Dados"));
        let mut y = b + TITLE;
        for (l, s) in &self.facts {
            let t = self.fact_h(s, w);
            p.text(l, rect(20.0, y, LABEL - 10.0, 18.0), style(13.0, 500, pal.dim, Align::Left));
            p.text(s, rect(20.0 + LABEL, y, w - LABEL - 44.0, t), TextStyle { wrap: true, ..style(13.0, 450, pal.text, Align::Left) });
            y += t;
        }
    }
    fn body_map(&self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (pal, w) = (ui.pal, ui.size.0);
        let (cols, cell) = self.cells(w);
        let Some(pen) = self.cuts.get(self.cut).and_then(|c| c.look.pen(cell * 0.5, Align::Center)) else { return };
        let tops = self.map.tops(cols, cell).0;
        for (part, y) in self.map.parts.iter().zip(tops) {
            let rows = part.n.div_ceil(cols);
            if !p.sees(rect(0.0, y, w, HEAD + rows as f32 * cell)) {
                continue;
            }
            p.text(part.name, rect(12.0, y + 8.0, w - 100.0, 20.0), style(12.5, 600, pal.dim, Align::Left));
            p.text(&count(part.n), rect(w - 90.0, y + 8.0, 74.0, 20.0), style(12.0, 450, pal.faint, Align::Right));
            for row in 0..rows {
                let y = y + HEAD + row as f32 * cell;
                if !p.sees(rect(0.0, y, w, cell)) {
                    continue;
                }
                for col in 0..cols.min(part.n - row * cols) {
                    let i = part.from + row * cols + col;
                    let r = rect(6.0 + col as f32 * cell, y, cell, cell).inset(1.5, 1.5);
                    if i == self.ch {
                        p.fill(r, 10.0, pal.raised);
                        p.stroke(r, 10.0, 1.2, pal.accent.alpha(0.8));
                    }
                    p.clip(r);
                    pen.text(p, &self.map.all[i].to_string(), r, pal.text);
                    p.unclip();
                    ui.hit(r, Act::Ch(i));
                }
            }
        }
    }
}
fn tall(size: f32) -> f32 {
    (size * 1.5 + 8.0).round()
}

impl Program for Fonts {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothFonts", name: "Fontes", folder: "Smooth Fonts", icon: '\u{E8D2}', size: (1040.0, 700.0), min: (700.0, 460.0) };
    fn new(d: &mut Desk<Self>) -> Result<Self> {
        let (tx, rx) = channel();
        let num = |k: &str| d.saved(k).and_then(|s| s.parse::<f32>().ok());
        let mut f = Fonts {
            gfx: d.gfx.clone(),
            tx,
            rx,
            sys: None,
            fake: None,
            peek: None,
            all: vec![],
            mine: vec![],
            everyone: vec![],
            seen: vec![],
            loose: vec![],
            peeking: false,
            loading: true,
            straight: std::env::args().any(|a| a == MAP),
            busy: false,
            page: Page::List,
            filter: num("filtro").map_or(0, |n| n as usize).min(4),
            shown: vec![],
            at: 0,
            list_y: 0.0,
            fam: None,
            cuts: vec![],
            cut: 0,
            facts: vec![],
            firsts: Default::default(),
            fields: [Field::default(), Field::new(d.saved("exemplo").unwrap_or("")), Field::default()],
            focus: FIND,
            left: [0.0; 3],
            held: false,
            size: num("tamanho").unwrap_or(28.0).clamp(SMALL, LARGE),
            slide: rect(0.0, 0.0, 1.0, 1.0),
            map: Map::default(),
            ch: 0,
            side: 0.0,
            picked: String::new(),
            wrong: String::new(),
            coming: vec![],
        };
        d.sub = tr!("Carregando…").into();
        win::accept(d.hwnd);
        f.scan(d);
        f.open(d, std::env::args_os().skip(1).filter(|a| a != MAP).map(PathBuf::from).collect());
        Ok(f)
    }
    fn placed(&mut self, d: &mut Desk<Self>, _: bool) -> Result<()> {
        // A grade mudou de colunas: o escolhido volta a aparecer.
        if self.page == Page::Map {
            let y = self.place(d.size, d.unrolled(), false);
            d.jump(y);
        }
        Ok(())
    }
    fn keep(&self) -> Vec<(&'static str, String)> {
        vec![("filtro", self.filter.to_string()), ("exemplo", self.text(SAMPLE)), ("tamanho", self.size.to_string())]
    }
    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        match self.page {
            Page::List => self.draw_list(p, ui),
            Page::Family => self.draw_family(p, ui),
            Page::Map => self.draw_map(p, ui),
        }
    }
    fn body(&mut self, size: (f32, f32)) -> Option<(Rect, f32)> {
        let r = if self.page == Page::Map { self.spots(size)[1] } else { self.list(size) }.inset(1.0, 1.0);
        let tall = match self.page {
            Page::List => self.shown.len() as f32 * self.row() + 12.0,
            Page::Family => self.plan(r.w).2,
            Page::Map => {
                let (cols, cell) = self.cells(r.w);
                self.map.tops(cols, cell).1 + 6.0
            }
        };
        Some((r, tall))
    }
    fn draw_body(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        match self.page {
            Page::List => self.body_list(p, ui),
            Page::Family => self.body_family(p, ui),
            Page::Map => self.body_map(p, ui),
        }
    }
    fn drag(&mut self, d: &mut Desk<Self>, a: Act, at: (f32, f32), end: bool) -> Result<()> {
        match a {
            Act::Size => {
                let to = SMALL + ((at.0 - self.slide.x) / self.slide.w).clamp(0.0, 1.0) * (LARGE - SMALL);
                self.zoom(d, to - self.size);
            }
            Act::Field(n) => {
                let f = &mut self.fields[n];
                let i = d.gfx.shared.char_at(&f.string(), 13.0, 400, at.0 - self.left[n]);
                if self.held {
                    f.caret = i;
                } else {
                    f.mark(i, i);
                }
                (self.focus, self.held) = (n, !end);
            }
            _ => {}
        }
        d.paint();
        Ok(())
    }
    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        d.paint();
        match a {
            Act::Open => d.modal(|h| pick::open(h, &TYPES), |s, d, v| {
                s.open(d, v);
                Ok(())
            }),
            Act::Filter(i) => {
                (self.filter, self.at) = (i, 0);
                self.fill();
                d.jump(0.0);
            }
            Act::Field(_) | Act::Size => {}
            Act::Fam(n) => {
                self.at = n;
                if let Some(f) = self.picked_fam().cloned() {
                    self.enter(d, f);
                }
            }
            Act::Back => self.back(d),
            Act::Map => {
                if self.on().is_some() {
                    self.open_map(d);
                }
            }
            Act::Reveal => {
                if let (Some(_), Some(c)) = (self.on(), self.cuts.get(self.cut)) {
                    // Nos testes nenhuma janela aparece na frente da pessoa.
                    if !ops::pretend() {
                        ops::reveal(&c.file);
                    }
                }
            }
            Act::CopyName => {
                if let Some(f) = self.on() {
                    if ops::put_text(d.hwnd, &f.name).is_ok() {
                        d.say(tr!("{} copiado", f.name));
                    }
                }
            }
            Act::Remove => {
                let Some(f) = self.on().filter(|f| !f.mine.is_empty()) else { return Ok(()) };
                let files = |bin: bool| f.mine.iter().filter(|o| own::inside(&o.file) == bin).map(|o| name(&o.file)).collect::<Vec<_>>().join(", ");
                let (bin, stay) = (files(true), files(false));
                let mut s = if bin.is_empty() { tr!("Sai só para você.").to_string() } else { tr!("Sai só para você, e vai para a Lixeira: {}.", bin) };
                if !stay.is_empty() {
                    s += "\n";
                    s += &tr!("O arquivo fica onde está: {}.", stay);
                }
                // Um arquivo pode ter mais de uma família.
                let also: Vec<&str> = self.all.iter().filter(|x| x.name != f.name && x.mine.iter().any(|o| f.mine.contains(o))).map(|x| x.name.as_str()).collect();
                if !also.is_empty() {
                    s += "\n";
                    s += &tr!("No mesmo arquivo, sai também: {}.", also.join(", "));
                }
                d.ask(tr!("Tirar “{}”?", f.name), s, vec![Reply { text: tr!("Tirar"), tone: Tone::Red, act: Some(Act::RemoveYes) }, Reply { text: tr!("Cancelar"), tone: Tone::Plain, act: None }])?;
            }
            Act::RemoveYes => self.remove(d),
            Act::Install => {
                let v = self.fresh();
                let old: Vec<&str> = v.iter().filter_map(|l| if let Kind::Swap(o) = &l.kind { Some(o.value.rsplit_once(" (").map_or(o.value.as_str(), |x| x.0)) } else { None }).collect();
                if old.is_empty() {
                    self.install(d);
                } else if !self.busy {
                    let s = tr!("Você já tem {}, em outra versão. A de antes vai para a Lixeira.", old.join(", "));
                    d.ask(tr!("Trocar pela deste arquivo?"), s, vec![Reply { text: tr!("Trocar"), tone: Tone::Accent, act: Some(Act::InstallYes) }, Reply { text: tr!("Cancelar"), tone: Tone::Plain, act: None }])?;
                }
            }
            Act::InstallYes => self.install(d),
            Act::Cut(i) => {
                self.cut = i;
                self.fact();
            }
            Act::Ch(i) => self.select(d, i, false)?,
            Act::Part(i) => {
                if let Some(from) = self.map.parts.get(i).map(|p| p.from) {
                    self.select(d, from, true)?;
                }
            }
            Act::Add => {
                if let Some(c) = self.map.all.get(self.ch) {
                    self.picked.push(*c);
                }
            }
            Act::Undo => {
                self.picked.pop();
            }
            Act::Copy(i) => {
                let Some(c) = self.map.all.get(self.ch).copied() else { return Ok(()) };
                let s = match i {
                    0 => c.to_string(),
                    1 => chars::html(c),
                    _ => chars::alt(c).unwrap_or_else(|| format!("{:04X}", c as u32)),
                };
                if ops::put_text(d.hwnd, &s).is_ok() {
                    d.say(tr!("{} copiado", if c.is_whitespace() && i == 0 { chars::code(c) } else { s }));
                }
            }
            Act::CopyPick => {
                if !self.picked.is_empty() && ops::put_text(d.hwnd, &self.picked).is_ok() {
                    d.say(tr!("{} copiado", self.picked));
                }
            }
            Act::Clear if self.page == Page::Map => self.picked.clear(),
            Act::Clear => {
                self.fields[FIND] = Field::default();
                self.focus = FIND;
                self.typed(d)?;
            }
        }
        Ok(())
    }
    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        match e {
            Ev::Wake => {
                while let Ok(w) = self.rx.try_recv() {
                    self.done(d, w)?;
                }
            }
            Ev::Drop => {
                self.coming.extend(win::dropped());
                d.timer(JOIN, 150);
            }
            Ev::Timer(JOIN) => {
                d.stop(JOIN);
                let v = std::mem::take(&mut self.coming);
                self.open(d, v);
            }
            Ev::Wheel(n, ..) if win::held(VK_CONTROL) && self.page != Page::Map => self.zoom(d, n as f32 / 120.0 * 4.0),
            Ev::Wheel(n, x, y) if self.page == Page::Map => {
                let side = self.spots(d.size)[0];
                if side.contains(x as f32 / d.k, y as f32 / d.k) {
                    let most = (self.map.parts.len() as f32 * BLOCK + 12.0 - side.h).max(0.0);
                    self.side = (self.side - n as f32 / 120.0 * 90.0).clamp(0.0, most);
                    d.paint();
                }
            }
            Ev::Menu(x, y) if self.page == Page::List && !d.busy() => {
                let (x, y) = (x as f32 / d.k, y as f32 / d.k);
                let v = self.list(d.size);
                let n = ((y - v.y - 6.0 + d.unrolled()) / self.row()).max(0.0) as usize;
                if v.contains(x, y) && n < self.shown.len() {
                    self.at = n;
                    self.menu(d, (x, y))?;
                }
            }
            Ev::Side(true) => self.act(d, Act::Back)?,
            Ev::Double(..) if self.page == Page::Map && self.focus == CODE => {
                self.fields[CODE].mark_all();
                d.paint();
            }
            Ev::Double(..) => {
                self.fields[self.focus].mark_all();
                d.paint();
            }
            Ev::Char(c) if !c.is_control() && !(win::held(VK_CONTROL) && !win::held(VK_MENU)) => {
                self.fields[self.focus].insert(&c.to_string());
                self.typed(d)?;
            }
            Ev::Key(k) => self.key(d, VIRTUAL_KEY(k))?,
            _ => {}
        }
        Ok(())
    }
}
impl Fonts {
    /// O campo em que se escreve mudou.
    fn typed(&mut self, d: &mut Desk<Self>) -> Result<()> {
        d.paint();
        match self.focus {
            FIND => {
                self.at = 0;
                self.fill();
                d.jump(0.0);
                Ok(())
            }
            CODE => self.seek(d),
            _ => Ok(()),
        }
    }
    fn key(&mut self, d: &mut Desk<Self>, k: VIRTUAL_KEY) -> Result<()> {
        let (ctrl, shift, alt) = (win::held(VK_CONTROL), win::held(VK_SHIFT), win::held(VK_MENU));
        d.paint();
        let page = (self.list(d.size).h / self.row()).max(1.0) as usize;
        let empty = self.fields[self.focus].is_empty();
        let marked = self.fields[self.focus].marked();
        match k {
            VK_LEFT if alt => return self.act(d, Act::Back),
            VK_O if ctrl => return self.act(d, Act::Open),
            VK_M if ctrl && self.page != Page::Map => return self.act(d, Act::Map),
            VK_F if ctrl && self.page != Page::Family => {
                self.focus = if self.page == Page::Map { CODE } else if self.peeking { SAMPLE } else { FIND };
                self.fields[self.focus].mark_all();
            }
            VK_F5 => self.scan(d),
            VK_OEM_PLUS | VK_ADD if ctrl => self.zoom(d, 4.0),
            VK_OEM_MINUS | VK_SUBTRACT if ctrl => self.zoom(d, -4.0),
            VK_ESCAPE if !empty && self.page != Page::Family => {
                self.fields[self.focus] = Field::default();
                self.wrong.clear();
                return self.typed(d);
            }
            VK_ESCAPE => return self.act(d, Act::Back),
            VK_V if ctrl => {
                let t: String = ops::text().unwrap_or_default().chars().map(|c| if c.is_control() { ' ' } else { c }).take(200).collect();
                self.fields[self.focus].insert(&t);
                return self.typed(d);
            }
            VK_C | VK_X if ctrl && !marked.is_empty() => {
                if ops::put_text(d.hwnd, &marked).is_ok() && k == VK_X {
                    self.fields[self.focus].insert("");
                    return self.typed(d);
                }
            }
            VK_C if ctrl => return self.act(d, if self.page == Page::Map { Act::Copy(0) } else { Act::CopyName }),
            _ => match (self.page, k) {
                (Page::List, VK_TAB) if !self.peeking => {
                    self.focus = if self.focus == FIND { SAMPLE } else { FIND };
                    self.fields[self.focus].mark_all();
                }
                (Page::List, VK_RETURN) => return self.act(d, Act::Fam(self.at)),
                (Page::List, VK_UP) => return self.walk(d, self.at.saturating_sub(1)),
                (Page::List, VK_DOWN) => return self.walk(d, self.at + 1),
                (Page::List, VK_PRIOR) => return self.walk(d, self.at.saturating_sub(page)),
                (Page::List, VK_NEXT) => return self.walk(d, self.at + page),
                (Page::List, VK_HOME) if ctrl => return self.walk(d, 0),
                (Page::List, VK_END) if ctrl => return self.walk(d, usize::MAX),
                (Page::List, VK_APPS) | (Page::List, VK_F10) if k == VK_APPS || shift => {
                    let v = self.list(d.size);
                    let y = v.y + 6.0 + self.at as f32 * self.row() - d.unrolled() + 30.0;
                    return self.menu(d, (v.x + 60.0, y.clamp(v.y, v.bottom())));
                }
                (Page::Family, VK_UP | VK_DOWN) if !self.cuts.is_empty() => {
                    let to = if k == VK_UP { self.cut.saturating_sub(1) } else { (self.cut + 1).min(self.cuts.len() - 1) };
                    self.act(d, Act::Cut(to))?;
                    let (h, v, now) = (self.row(), self.list(d.size), d.unrolled());
                    let y = 6.0 + to as f32 * h;
                    let m = d.theme.motion.sink();
                    return d.scroll_to(if y < now { y - 6.0 } else if y + h > now + v.h { y + h - v.h + 8.0 } else { now }, m);
                }
                (Page::Family, VK_PRIOR | VK_NEXT) => {
                    let (to, m) = (d.unrolled() + self.list(d.size).h * if k == VK_NEXT { 0.8 } else { -0.8 }, d.theme.motion.sink());
                    return d.scroll_to(to, m);
                }
                (Page::Map, VK_RETURN) => return self.act(d, Act::Add),
                (Page::Map, VK_BACK) if empty => return self.act(d, Act::Undo),
                (Page::Map, VK_UP | VK_DOWN | VK_PRIOR | VK_NEXT) if !self.map.all.is_empty() => {
                    let grid = self.spots(d.size)[1];
                    let (cols, cell) = self.cells(grid.w - 2.0);
                    let n = if matches!(k, VK_PRIOR | VK_NEXT) { ((grid.h / cell) as usize).max(2) - 1 } else { 1 };
                    let to = (0..n).fold(self.ch, |i, _| self.map.step(i, cols, matches!(k, VK_DOWN | VK_NEXT)));
                    return self.select(d, to, false);
                }
                (Page::Map, VK_LEFT) if empty => return self.select(d, self.ch.saturating_sub(1), false),
                (Page::Map, VK_RIGHT) if empty && self.ch + 1 < self.map.all.len() => return self.select(d, self.ch + 1, false),
                _ => {
                    if self.fields[self.focus].key(k, ctrl, shift) == Did::Changed {
                        return self.typed(d);
                    }
                }
            },
        }
        Ok(())
    }
}
/// `Smooth Fonts.exe --caracteres` abre no mapa, no lugar do charmap do Windows.
const MAP: &str = "--caracteres";
fn main() {
    let v: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let map = v.iter().any(|p| p.as_os_str() == MAP);
    if !map && !v.is_empty() && v.iter().all(|p| win::hand_over(Fonts::ABOUT.class, Some(p))) {
        return;
    }
    shell::run::<Fonts>();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn procura_e_filtro() {
        let f = |name: &str, class, mono, mine: bool| Fam { name: name.into(), from: From::System, class, mono, styles: 1, files: vec![], mine: if mine { vec![Owned { value: name.into(), file: "a.ttf".into() }] } else { vec![] }, own: String::new() };
        let all = [f("Árvore Serif", Class::Serif, false, true), f("Código Mono", Class::Sans, true, false), f("Desenhos", Class::Other, false, false)];
        let go = |filter, q: &str| {
            let w: Vec<String> = plain(q).split_whitespace().map(str::to_string).collect();
            all.iter().filter(|f| fits(f, filter, &w)).map(|f| f.name.as_str()).collect::<Vec<_>>()
        };
        assert_eq!(go(0, "").len(), 3);
        assert_eq!((go(1, ""), go(2, ""), go(3, ""), go(4, "")), (vec!["Árvore Serif"], vec!["Código Mono"], vec!["Código Mono"], vec!["Árvore Serif"]));
        assert_eq!(go(0, "ARV ser"), ["Árvore Serif"]);
        assert!(go(1, "codigo").is_empty());
    }
    #[test]
    fn numeros() {
        assert_eq!((count(7), count(1234), count(1234567)), ("7".into(), "1.234".into(), "1.234.567".into()));
        assert_eq!(joined(&["", "a", "", "b"]), "a · b");
    }
}
