//! Os contatos: a agenda desta pessoa num arquivo aberto (.vcf), só neste computador.
#![windows_subsystem = "windows"]
mod card;
#[cfg(debug_assertions)]
mod demo;
mod form;
mod same;
mod store;
mod table;
mod time;
mod view;

use card::{Card, Entry, LABELS};
use form::{Piece, Set, Slot, What};
use smooth_base::area::Area;
use smooth_base::field::{Did, Field};
use smooth_base::menu::{Item, Row};
use smooth_base::pic::{Format, Image};
use smooth_base::shell::{self, About, Desk, Program, Reply, Tone, Ui, BAR, PAD};
use smooth_base::win::{self, Ev};
use smooth_base::{files, lock, ops, pick, tr};
use smooth_compose::{Bitmap, Painter};
use smooth_shapes::{rect, Rect};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use windows::core::{w, Result, HSTRING};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

const ROW: f32 = 54.0;
const HEAD: f32 = 28.0;
/// O título de uma página inteira, e os botões embaixo dela.
const TOP: f32 = 62.0;
const FOOT: f32 = 62.0;
const FIND: usize = 0;
/// O lado de uma foto guardada.
const FACE: u32 = 288;

#[derive(Clone, Copy, PartialEq)]
enum Act {
    Field(usize),
    Pick(usize),
    Filter,
    Show(usize),
    Add,
    Edit,
    Save,
    /// Sai da página, e pergunta antes se há algo escrito.
    Leave,
    Cancel,
    Star,
    More,
    Tools,
    Trash,
    Back,
    Erase,
    EraseNow,
    Empty,
    EmptyNow,
    Undo,
    Copy(Set, usize),
    CopyNote,
    Go(Set, usize),
    Label(Set, usize),
    SetLabel(Set, usize, usize),
    Less(Set, usize),
    Plus(Set),
    Photo,
    Choose,
    NoPhoto,
    Slide,
    Zoom,
    Turn,
    Cut,
    Import,
    Join,
    Export(bool),
    ExportOne,
    Twins,
    Step(bool),
    Merge,
    Apart,
    Days,
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum Page {
    View,
    Edit,
    Crop,
    /// O que veio de um arquivo, antes de juntar.
    Bring,
    Twins,
    Days,
}
#[derive(Clone, PartialEq, Debug)]
enum Show {
    All,
    Star,
    Group(String),
    Trash,
}
/// Uma linha da lista: uma letra, ou um contato pela posição dele.
#[derive(Clone, PartialEq, Debug)]
enum Line {
    Head(String),
    One(usize),
}
/// O que volta de outra thread.
enum Done {
    Read(String, Option<(Vec<Card>, bool)>),
    Photo(std::result::Result<Image, String>),
}
struct Bring {
    cards: Vec<Rc<Card>>,
    /// Os que já estão na agenda, iguais.
    have: Vec<bool>,
    name: String,
    good: bool,
}
/// O quadrado que vira a foto: o canto e o lado, nos pontos da imagem.
struct Crop {
    img: Image,
    bmp: Rc<Bitmap>,
    x: f32,
    y: f32,
    side: f32,
    /// Onde o ponteiro pegou, e onde estava o quadrado.
    held: Option<((f32, f32), (f32, f32))>,
}
impl Crop {
    fn new(img: Image) -> Crop {
        let side = img.w.min(img.h) as f32;
        Crop { bmp: img.bitmap(), x: (img.w as f32 - side) / 2.0, y: (img.h as f32 - side) / 2.0, side, img, held: None }
    }
    fn small(&self) -> f32 {
        self.img.w.min(self.img.h) as f32
    }
    fn place(&mut self, x: f32, y: f32) {
        self.x = x.clamp(0.0, self.img.w as f32 - self.side);
        self.y = y.clamp(0.0, self.img.h as f32 - self.side);
    }
    /// 0 mostra o máximo da foto; 1, um quarto dela.
    fn zoom(&mut self, v: f32) {
        let (cx, cy) = (self.x + self.side / 2.0, self.y + self.side / 2.0);
        self.side = self.small() * (1.0 - 0.75 * v.clamp(0.0, 1.0));
        self.place(cx - self.side / 2.0, cy - self.side / 2.0);
    }
    fn zoomed(&self) -> f32 {
        (1.0 - self.side / self.small()) / 0.75
    }
}

struct People {
    dir: PathBuf,
    /// Nada se grava: o exemplo, ou um arquivo que não se conseguiu ler.
    demo: bool,
    shut: bool,
    all: Vec<Rc<Card>>,
    hay: Vec<(String, String)>,
    past: Vec<Vec<Rc<Card>>>,
    page: Page,
    show: Show,
    lines: Vec<Line>,
    sel: Option<String>,
    /// Com o Tab, qual dos dados do contato está escolhido.
    mark: Option<usize>,
    /// Quanto a ficha rolou, e a altura dela.
    top: f32,
    high: f32,
    /// O primeiro é sempre a busca.
    slots: Vec<Slot>,
    at: usize,
    held: bool,
    text: Area,
    draft: Card,
    was: Card,
    wrong: String,
    crop: Option<Crop>,
    slide: Rect,
    frame: Rect,
    bring: Option<Bring>,
    twins: Vec<Vec<String>>,
    turn: usize,
    days: Vec<(i64, usize)>,
    faces: HashMap<*const Vec<u8>, (Arc<Vec<u8>>, Option<Rc<Bitmap>>)>,
    busy: bool,
    tx: Sender<Done>,
    rx: Receiver<Done>,
}

fn row(icon: char, text: &'static str, keys: &'static str, act: Act) -> Row<Act> {
    Row::Item(Item { icon, text, keys, act, on: true, red: false })
}
/// Os nomes dos grupos vivem no menu, que só aceita textos que duram.
fn lasting(s: &str) -> &'static str {
    thread_local!(static ALL: std::cell::RefCell<std::collections::HashSet<&'static str>> = Default::default());
    ALL.with_borrow_mut(|a| {
        if let Some(t) = a.get(s) {
            return *t;
        }
        let t: &'static str = Box::leak(s.to_string().into_boxed_str());
        a.insert(t);
        t
    })
}
fn label(e: &Entry, s: Set) -> String {
    match e.label() {
        "CELL" => tr!("Celular"),
        "HOME" => tr!("Casa"),
        "WORK" => tr!("Trabalho"),
        "FAX" => tr!("Fax"),
        "OTHER" => tr!("Outro"),
        "" | "HomePage" => match s {
            Set::Phone => tr!("Telefone"),
            Set::Mail => tr!("E-mail"),
            Set::Place => tr!("Endereço"),
            Set::Site => tr!("Site"),
        },
        l => l,
    }
    .into()
}
/// O endereço que dá para abrir: só da internet, e com https quando não diz.
fn link(s: &str) -> Option<String> {
    let s = s.trim();
    if s.is_empty() || s.contains(|c: char| c.is_whitespace() || c.is_control() || c == '"') {
        return None;
    }
    match s.split_once("://") {
        Some((a, b)) if ["http", "https"].contains(&&*a.to_lowercase()) && !b.is_empty() => Some(format!("{}://{b}", a.to_lowercase())),
        Some(_) => None,
        None if s.contains('.') && !s.starts_with(['.', '/', '\\']) && !s.contains(['\\', ':']) => Some(format!("https://{s}")),
        None => None,
    }
}
/// O que o Windows recebe para escrever ou ligar. Nada além de um endereço ou de um número passa.
fn call(s: Set, text: &str) -> Option<String> {
    match s {
        Set::Site => link(text),
        Set::Mail => {
            let t = text.trim();
            let (a, b) = t.rsplit_once('@')?;
            if a.is_empty() || b.is_empty() {
                return None;
            }
            let safe = |c: u8| c.is_ascii_alphanumeric() || b"@.-_+".contains(&c);
            Some(t.bytes().fold("mailto:".to_string(), |o, c| if safe(c) { o + &(c as char).to_string() } else { format!("{o}%{c:02X}") }))
        }
        Set::Phone => {
            let n: String = text.chars().filter(|c| c.is_ascii_digit() || "+*#".contains(*c)).collect();
            (n.chars().any(|c| c.is_ascii_digit())).then(|| format!("tel:{}", n.replace('#', "%23")))
        }
        Set::Place => None,
    }
}
/// Um arquivo de outra agenda, seja qual for o nome dele. As fotos grandes encolhem.
fn read(p: &Path) -> Option<(Vec<Card>, bool)> {
    if std::fs::metadata(p).ok()?.len() > 256 << 20 {
        return None;
    }
    let b = std::fs::read(p).ok()?;
    let flat = card::bytes(&b);
    let (mut v, good) = if flat.windows(11).take(4096).any(|w| w.eq_ignore_ascii_case(b"BEGIN:VCARD")) { card::read(&b) } else { (table::read(&card::decode(&b))?, true) };
    for c in &mut v {
        // A lixeira de outro computador não vem.
        (c.gone, c.apart) = (None, vec![]);
        if let Some(b) = c.photo.as_ref().filter(|b| b.len() > 60_000) {
            if let Some(b) = shrink(b) {
                c.photo = Some(Arc::new(b));
            }
        }
    }
    Some((v, good))
}
fn shrink(b: &[u8]) -> Option<Vec<u8>> {
    let i = Image::read(b).ok()?;
    let k = (FACE as f32 / i.w.min(i.h) as f32).min(1.0);
    i.resize((i.w as f32 * k) as u32, (i.h as f32 * k) as u32).ok()?.encode(Format::Jpeg).ok().filter(|n| n.len() < b.len())
}
/// Que linhas a lista mostra. Sem busca, os favoritos vêm antes e cada letra tem o seu título.
fn lines(all: &[Rc<Card>], hay: &[(String, String)], show: &Show, query: &str) -> Vec<Line> {
    let q = files::plain(query);
    let words: Vec<&str> = q.split_whitespace().collect();
    let num = card::digits(query);
    let mostly = !num.is_empty() && num.len() >= 3 && query.chars().all(|c| c.is_ascii_digit() || " ()+-./".contains(c));
    let hit = |i: usize| words.iter().all(|w| hay[i].0.contains(w)) || mostly && hay[i].1.contains(&num);
    let mut v: Vec<usize> = (0..all.len())
        .filter(|i| {
            let c = &all[*i];
            c.gone.is_some() == (*show == Show::Trash)
                && match show {
                    Show::Star => c.star,
                    Show::Group(g) => c.groups.contains(g),
                    _ => true,
                }
                && hit(*i)
        })
        .collect();
    v.sort_by(|a, b| hay[*a].0.cmp(&hay[*b].0));
    if !words.is_empty() {
        // Primeiro quem tem um nome que começa assim.
        let first = |i: usize| hay[i].0.lines().next().unwrap_or("").split_whitespace().any(|w| w.starts_with(words[0]));
        v.sort_by_key(|i| !first(*i));
        return v.into_iter().map(Line::One).collect();
    }
    let mut out = vec![];
    if *show == Show::All {
        let (star, rest): (Vec<usize>, Vec<usize>) = v.into_iter().partition(|i| all[*i].star);
        if !star.is_empty() {
            out.push(Line::Head(tr!("Favoritos").into()));
            out.extend(star.into_iter().map(Line::One));
        }
        v = rest;
    }
    let mut last = None;
    for i in v {
        let c = hay[i].0.chars().next().filter(|c| c.is_alphabetic()).map_or('#', |c| c.to_uppercase().next().unwrap_or(c));
        if last != Some(c) {
            last = Some(c);
            out.push(Line::Head(c.to_string()));
        }
        out.push(Line::One(i));
    }
    out
}

impl People {
    fn one(&self) -> Option<&Rc<Card>> {
        let id = self.sel.as_ref()?;
        self.all.iter().find(|c| c.id == *id)
    }
    fn find(&self) -> String {
        self.slots[FIND].field.string()
    }
    fn groups(&self) -> Vec<String> {
        let mut v: Vec<String> = self.all.iter().filter(|c| c.gone.is_none()).flat_map(|c| c.groups.iter().cloned()).collect();
        v.sort_by_key(|g| files::plain(g));
        v.dedup();
        v
    }
    fn count(&self) -> usize {
        self.lines.iter().filter(|l| matches!(l, Line::One(_))).count()
    }
    /// Refaz a lista; quem estava escolhido e saiu dela dá lugar ao primeiro.
    fn sort(&mut self) {
        self.lines = lines(&self.all, &self.hay, &self.show, &self.find());
        let in_list = |id: &String| self.lines.iter().any(|l| matches!(l, Line::One(i) if self.all[*i].id == *id));
        if !self.sel.as_ref().is_some_and(in_list) {
            let first = self.lines.iter().find_map(|l| if let Line::One(i) = l { Some(self.all[*i].id.clone()) } else { None });
            self.pick(first);
        }
    }
    fn pick(&mut self, id: Option<String>) {
        (self.sel, self.top, self.mark) = (id, 0.0, None);
    }
    fn renew(&mut self) {
        self.hay = self.all.iter().map(|c| c.hay()).collect();
        self.sort();
    }
    /// Onde cada linha começa, e a altura delas.
    fn offset(&self, n: usize) -> f32 {
        self.lines[..n].iter().map(|l| if matches!(l, Line::Head(_)) { HEAD } else { ROW }).sum()
    }
    fn reveal(&self, d: &mut Desk<Self>) {
        let Some(n) = self.lines.iter().position(|l| matches!(l, Line::One(i) if Some(&self.all[*i].id) == self.sel.as_ref())) else { return };
        // A letra em cima do primeiro aparece junto.
        let up = if n > 0 && matches!(self.lines[n - 1], Line::Head(_)) { HEAD } else { 0.0 };
        let (y, h, now) = (self.offset(n), self.list(d.size).h, d.unrolled());
        if y - up < now {
            d.jump(y - up);
        } else if y + ROW > now + h {
            d.jump(y + ROW - h);
        }
    }
    fn save(&self) -> bool {
        self.demo || !self.shut && store::save(&self.dir, &self.all)
    }
    /// Guarda como estava, muda e grava. Se não gravar, nada muda.
    fn change(&mut self, d: &mut Desk<Self>, go: impl FnOnce(&mut Vec<Rc<Card>>)) -> bool {
        let was = self.all.clone();
        go(&mut self.all);
        let ok = self.save();
        if ok {
            self.past.push(was);
            if self.past.len() > 40 {
                self.past.remove(0);
            }
        } else {
            self.all = was;
            d.say(tr!("Não foi possível gravar os contatos. Nada mudou."));
        }
        self.renew();
        d.paint();
        ok
    }
    fn turn_one(&mut self, d: &mut Desk<Self>, go: impl FnOnce(&mut Card)) -> bool {
        let Some(id) = self.sel.clone() else { return false };
        self.change(d, |v| {
            if let Some(c) = v.iter_mut().find(|c| c.id == id) {
                go(Rc::make_mut(c));
            }
        })
    }
    fn undo(&mut self, d: &mut Desk<Self>) {
        let Some(v) = self.past.pop() else { return d.say(tr!("Nada para desfazer")) };
        let was = std::mem::replace(&mut self.all, v);
        if self.save() {
            d.say(tr!("Desfeito"));
        } else if let Some(v) = Some(std::mem::replace(&mut self.all, was)) {
            self.past.push(v);
            d.say(tr!("Não foi possível gravar os contatos. Nada mudou."));
        }
        self.renew();
        if self.page == Page::Twins {
            self.look();
        }
    }

    // ---- escrever num contato ----------------------------------------------------------------

    fn edit(&mut self, d: &mut Desk<Self>, c: Card) {
        self.was = c.clone();
        self.draft = c;
        self.form(vec![]);
        (self.page, self.at, self.wrong, self.text) = (Page::Edit, 1, String::new(), Area::default());
        self.slots[1].field.mark_all();
        d.jump(0.0);
    }
    /// Refaz os campos para a ficha de agora; a busca continua a mesma.
    fn form(&mut self, old: Vec<Slot>) {
        self.slots.truncate(1);
        self.slots.extend(form::slots(&self.draft, old));
    }
    /// Muda as linhas da ficha sem perder o que já se escreveu, e põe o cursor em `to`.
    fn redo(&mut self, d: &mut Desk<Self>, go: impl FnOnce(&mut Card), to: Option<What>) {
        self.draft = form::pull(&self.draft, &self.slots[1..]).0;
        go(&mut self.draft);
        let here = self.slots.get(self.at).map(|s| s.what);
        let old = self.slots.drain(1..).collect();
        self.form(old);
        self.at = to.or(here).and_then(|w| self.slots.iter().position(|s| s.what == w)).unwrap_or(1);
        self.follow(d);
    }
    fn dirty(&self) -> bool {
        let (c, bad) = form::pull(&self.draft, &self.slots[1..]);
        bad.is_some() || c.tidy() != self.was.clone().tidy()
    }
    fn commit(&mut self, d: &mut Desk<Self>) -> bool {
        let (c, bad) = form::pull(&self.draft, &self.slots[1..]);
        let mut c = c.tidy();
        if let Some(i) = bad {
            self.at = i + 1;
            self.wrong = tr!("Escreva o aniversário como dia/mês/ano, ou só dia/mês").into();
            self.follow(d);
            return false;
        }
        if c.blank() {
            self.wrong = tr!("Escreva pelo menos o nome").into();
            return false;
        }
        c.rest.retain(|l| card::rest_name(l) != "REV");
        let id = c.id.clone();
        let c = Rc::new(c);
        let ok = self.change(d, |v| match v.iter_mut().find(|x| x.id == c.id) {
            Some(x) => *x = c,
            None => v.push(c),
        });
        if ok {
            self.leave();
            self.sel = Some(id.clone());
            self.sort();
            if self.sel.as_ref() != Some(&id) {
                // Não cabe no que se está vendo: mostra todos.
                self.slots[FIND].field = Field::default();
                self.show = Show::All;
                self.sel = Some(id);
                self.sort();
            }
            self.settle(d);
        }
        ok
    }
    /// Volta para a lista.
    fn leave(&mut self) {
        (self.page, self.at, self.crop, self.bring) = (Page::View, FIND, None, None);
        self.wrong.clear();
        self.slots.truncate(1);
        (self.draft, self.was) = (Card::default(), Card::default());
        self.mark = None;
    }
    /// A lista voltou, com outra altura: mostra o escolhido.
    fn settle(&self, d: &mut Desk<Self>) {
        d.jump(0.0);
        let n = self.lines.iter().position(|l| matches!(l, Line::One(i) if Some(&self.all[*i].id) == self.sel.as_ref()));
        if let Some(n) = n {
            let (y, h) = (self.offset(n), self.list(d.size).h);
            if y + ROW > h {
                d.jump(y - h / 2.0);
            }
        }
    }
    /// Rola até o campo em que se escreve.
    fn follow(&mut self, d: &mut Desk<Self>) {
        let b = self.inside(d.size);
        let (v, _) = form::layout(&self.slots[1..], b.w);
        let Some((r, _)) = v.into_iter().find(|p| matches!(p.1, Piece::Field(i, _) if i + 1 == self.at)) else { return };
        let now = d.unrolled();
        if r.y - 30.0 < now {
            d.jump((r.y - 60.0).max(0.0));
        } else if r.bottom() + 12.0 > now + b.h {
            d.jump(r.bottom() + 24.0 - b.h);
        }
        d.paint();
    }

    // ---- arquivos ----------------------------------------------------------------------------

    fn work(&mut self, d: &mut Desk<Self>, f: impl FnOnce() -> Done + Send + 'static) {
        if self.busy {
            return;
        }
        self.busy = true;
        let (tx, bell) = (self.tx.clone(), d.bell());
        std::thread::spawn(move || {
            let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
            let _ = tx.send(f());
            if com {
                unsafe { CoUninitialize() };
            }
            bell();
        });
        d.paint();
    }
    /// Um arquivo solto na janela, escolhido ou aberto com o programa.
    fn receive(&mut self, d: &mut Desk<Self>, p: &Path) {
        let p = p.to_path_buf();
        if self.page == Page::Edit || self.page == Page::Crop {
            let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
            if ["vcf", "vcard", "csv", "txt"].contains(&&*ext) {
                return d.say(tr!("Guarde esta ficha antes de trazer um arquivo"));
            }
            return self.photo(d, p);
        }
        let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
        self.work(d, move || Done::Read(name, read(&p)));
    }
    fn photo(&mut self, d: &mut Desk<Self>, p: PathBuf) {
        self.work(d, move || {
            Done::Photo(Image::load(&p).map(|i| {
                let k = (2400.0 / i.w.max(i.h) as f32).min(1.0);
                if k < 1.0 { i.resize((i.w as f32 * k) as u32, (i.h as f32 * k) as u32).unwrap_or(i) } else { i }
            }))
        });
    }
    fn done(&mut self, d: &mut Desk<Self>, r: Done) {
        self.busy = false;
        match r {
            Done::Read(_, None) => d.say(tr!("Este arquivo não tem contatos que eu saiba ler")),
            Done::Read(_, Some((v, _))) if v.is_empty() => d.say(tr!("Não há contatos neste arquivo")),
            Done::Read(..) if self.page == Page::Edit => {}
            Done::Read(name, Some((v, good))) => {
                let mut by: HashMap<String, Vec<&Rc<Card>>> = HashMap::new();
                for c in self.all.iter().filter(|c| c.gone.is_none()) {
                    by.entry(files::plain(&c.full)).or_default().push(c);
                }
                let mut v: Vec<Rc<Card>> = v.into_iter().map(Rc::new).collect();
                v.sort_by_cached_key(|c| files::plain(&c.full));
                let have = v.iter().map(|c| by.get(&files::plain(&c.full)).is_some_and(|m| m.iter().any(|m| same::holds(m, c)))).collect();
                self.leave();
                (self.page, self.bring) = (Page::Bring, Some(Bring { cards: v, have, name, good }));
                d.jump(0.0);
            }
            Done::Photo(Ok(i)) if self.page == Page::Edit => (self.crop, self.page) = (Some(Crop::new(i)), Page::Crop),
            Done::Photo(Ok(_)) => {}
            Done::Photo(Err(e)) => d.say(e),
        }
    }
    fn join(&mut self, d: &mut Desk<Self>) -> Result<()> {
        let Some(b) = self.bring.take() else { return Ok(()) };
        let new: Vec<Rc<Card>> = b.cards.into_iter().zip(b.have).filter(|x| !x.1).map(|x| x.0).collect();
        let (n, first) = (new.len(), std::cell::Cell::new(None));
        let ok = n == 0
            || self.change(d, |v| {
                let mut ids: std::collections::HashSet<String> = v.iter().map(|c| c.id.clone()).collect();
                for mut c in new {
                    if c.id.is_empty() || !ids.insert(c.id.clone()) {
                        Rc::make_mut(&mut c).id = card::fresh_id();
                        ids.insert(c.id.clone());
                    }
                    first.set(first.take().or(Some(c.id.clone())));
                    v.push(c);
                }
            });
        self.leave();
        self.show = Show::All;
        self.slots[FIND].field = Field::default();
        if let Some(id) = first.take().filter(|_| ok) {
            self.pick(Some(id));
        }
        self.sort();
        self.settle(d);
        if !ok || n == 0 {
            return Ok(());
        }
        let said = if n == 1 { tr!("1 contato novo").to_string() } else { tr!("{} contatos novos", n) };
        let twins = same::find(&self.all).len();
        if twins == 0 {
            d.say(said);
            return Ok(());
        }
        let body = if twins == 1 { tr!("Um deles parece ser alguém que está duas vezes na agenda.").to_string() } else { tr!("{} pessoas parecem estar mais de uma vez na agenda.", twins) };
        d.ask(said, body, vec![Reply { text: tr!("Ver os repetidos"), tone: Tone::Accent, act: Some(Act::Twins) }, Reply { text: tr!("Depois"), tone: Tone::Plain, act: None }])
    }
    fn export(&self, d: &mut Desk<Self>, v: Vec<Rc<Card>>, csv: bool, name: String) {
        let (types, ext): (&[(&str, &str)], _) = if csv { (&[("CSV", "*.csv")], "csv") } else { (&[("vCard", "*.vcf")], "vcf") };
        let name: String = name.chars().filter(|c| ops::allowed(*c)).collect();
        let types = types.to_vec();
        d.modal(
            move |h| pick::save(h, &types, ext, &format!("{name}.{ext}")),
            move |s, d, p| {
                if let Some(p) = p {
                    // O Excel só reconhece os acentos com a marca do começo.
                    let b = if csv { "\u{feff}".to_string() + &table::write(&v) } else { card::write(&v, false) };
                    // Por cima da própria agenda iria só uma parte dela.
                    let ok = p != store::file(&s.dir) && lock::swap(&p, b.as_bytes());
                    d.say(match (ok, v.len()) {
                        (false, _) => tr!("Não foi possível gravar o arquivo").to_string(),
                        (_, 1) => tr!("1 contato exportado").into(),
                        (_, n) => tr!("{} contatos exportados", n),
                    });
                }
                Ok(())
            },
        );
    }

    // ---- repetidos e aniversários ------------------------------------------------------------

    fn look(&mut self) {
        self.twins = same::find(&self.all).into_iter().map(|g| g.into_iter().map(|i| self.all[i].id.clone()).collect()).collect();
        self.twins.sort_by_cached_key(|g: &Vec<String>| self.all.iter().find(|c| c.id == g[0]).map(|c| files::plain(&c.full)));
        self.turn = self.turn.min(self.twins.len().saturating_sub(1));
    }
    /// Os repetidos que se olham agora.
    fn pair(&self) -> Vec<Rc<Card>> {
        let Some(g) = self.twins.get(self.turn) else { return vec![] };
        g.iter().filter_map(|id| self.all.iter().find(|c| c.id == *id && c.gone.is_none()).cloned()).collect()
    }
    fn merge(&mut self, d: &mut Desk<Self>) {
        let v = self.pair();
        if v.len() < 2 {
            return;
        }
        let new = same::join(&v);
        let (id, today) = (new.id.clone(), time::today());
        let ok = self.change(d, |all| {
            // Os que saem ficam na lixeira; o que manda fica no lugar dele.
            for c in all.iter_mut().filter(|c| v.iter().any(|x| x.id == c.id)) {
                if c.id == id { *c = Rc::new(new.clone()) } else { Rc::make_mut(c).gone = Some(today) }
            }
        });
        if ok {
            self.sel = Some(id);
            self.look();
            d.jump(0.0);
            d.say(tr!("Juntos num contato só. Ctrl+Z desfaz."));
        }
    }
    fn part(&mut self, d: &mut Desk<Self>) {
        let ids: Vec<String> = self.pair().iter().map(|c| c.id.clone()).collect();
        let ok = self.change(d, |all| {
            for c in all.iter_mut().filter(|c| ids.contains(&c.id)) {
                let c = Rc::make_mut(c);
                let others: Vec<String> = ids.iter().filter(|i| **i != c.id && !c.apart.contains(i)).cloned().collect();
                c.apart.extend(others);
            }
        });
        if ok {
            self.look();
            d.jump(0.0);
        }
    }

    // ---- o contato à vista -------------------------------------------------------------------

    /// Os dados do contato, um atrás do outro, para o Tab.
    fn items(&self) -> Vec<(Set, usize)> {
        let Some(c) = self.one() else { return vec![] };
        form::SETS.iter().flat_map(|s| (0..c.list(*s).len()).map(|i| (*s, i))).collect()
    }
    fn copy(&self, d: &mut Desk<Self>, s: &str) {
        d.say(if ops::put_text(d.hwnd, s).is_ok() { tr!("Copiado") } else { tr!("Não foi possível copiar") });
    }
    fn copy_item(&self, d: &mut Desk<Self>, s: Set, i: usize) {
        if let Some(e) = self.one().and_then(|c| c.list(s).get(i)) {
            self.copy(d, &if s == Set::Place { e.line() } else { e.text().to_string() });
        }
    }
    /// Escreve, liga ou abre o site.
    fn go(&self, d: &mut Desk<Self>, s: Set, i: usize) {
        let Some(u) = self.one().and_then(|c| c.list(s).get(i)).and_then(|e| call(s, e.text())) else {
            return if s == Set::Place { self.copy_item(d, s, i) } else { d.say(tr!("Isto não parece um endereço que dê para abrir")) };
        };
        if ops::pretend() {
            return d.say(tr!("Na versão de teste nada sai daqui: {}", u));
        }
        if s == Set::Site {
            return ops::browse(&u);
        }
        // Até 32 é erro: nenhum programa cuida disto neste computador.
        let r = unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(u), None, None, SW_SHOWNORMAL) };
        if r.0 as isize <= 32 {
            d.say(if s == Set::Mail { tr!("Nenhum programa de e-mail está escolhido no Windows") } else { tr!("Nenhum programa de ligações está escolhido no Windows") });
        }
    }
    fn side(w: f32) -> f32 {
        (w * 0.34).clamp(226.0, 320.0).floor()
    }
    fn list(&self, (w, h): (f32, f32)) -> Rect {
        let foot = if self.show == Show::Trash && !self.lines.is_empty() { 44.0 } else { 0.0 };
        rect(PAD, BAR + 88.0, Self::side(w), h - BAR - 88.0 - PAD - foot)
    }
    /// O cartão do contato, ou o da página inteira.
    fn panel(&self, (w, h): (f32, f32)) -> Rect {
        let x = if self.page == Page::View { PAD * 2.0 + Self::side(w) } else { PAD };
        rect(x, BAR + 4.0, w - x - PAD, h - BAR - 4.0 - PAD)
    }
    fn footed(&self) -> bool {
        match self.page {
            Page::Days | Page::View => false,
            Page::Twins => !self.twins.is_empty(),
            _ => true,
        }
    }
    /// O meio de uma página inteira, que rola.
    fn inside(&self, size: (f32, f32)) -> Rect {
        let c = self.panel(size);
        rect(c.x + 1.0, c.y + TOP, c.w - 2.0, c.h - TOP - if self.footed() { FOOT } else { 1.0 })
    }
    fn face(&mut self, c: &Card) -> Option<Rc<Bitmap>> {
        let b = c.photo.as_ref()?;
        if self.faces.len() > 400 {
            self.faces.clear();
        }
        self.faces.entry(Arc::as_ptr(b)).or_insert_with(|| (b.clone(), Image::read(b).ok().map(|i| i.bitmap()))).1.clone()
    }
}
impl Program for People {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothPeople", name: "Contatos", folder: if cfg!(debug_assertions) { "Smooth People Teste" } else { "Smooth People" }, icon: '\u{E77B}', size: (980.0, 680.0), min: (620.0, 460.0) };
    fn new(d: &mut Desk<Self>) -> Result<Self> {
        let dir = shell::folder(Self::ABOUT.folder).unwrap_or_default();
        let demo = cfg!(debug_assertions) && std::env::args().any(|a| a == "--exemplo");
        #[cfg(debug_assertions)]
        let (all, how) = if demo { (demo::cards(time::today()), store::How::Good) } else { store::load(&dir, time::today()) };
        #[cfg(not(debug_assertions))]
        let (all, how) = store::load(&dir, time::today());
        let (tx, rx) = channel();
        let none = rect(0.0, 0.0, 1.0, 1.0);
        let mut s = People {
            dir,
            demo,
            shut: how == store::How::Shut,
            all,
            hay: vec![],
            past: vec![],
            page: Page::View,
            show: Show::All,
            lines: vec![],
            sel: None,
            mark: None,
            top: 0.0,
            high: 0.0,
            slots: vec![form::slot(What::Find, "")],
            at: FIND,
            held: false,
            text: Area::default(),
            draft: Card::default(),
            was: Card::default(),
            wrong: String::new(),
            crop: None,
            slide: none,
            frame: none,
            bring: None,
            twins: vec![],
            turn: 0,
            days: vec![],
            faces: HashMap::new(),
            busy: false,
            tx,
            rx,
        };
        s.renew();
        win::accept(d.hwnd);
        let ok = || vec![Reply { text: tr!("Entendi"), tone: Tone::Accent, act: None }];
        match how {
            store::How::Good => {}
            store::How::Broken(true) => d.ask(tr!("O arquivo dos contatos estava estragado"), tr!("Ele foi guardado à parte, na pasta do programa, e a agenda voltou a ser a da última vez que ela abriu bem."), ok())?,
            store::How::Broken(false) => d.ask(tr!("O arquivo dos contatos estava estragado"), tr!("Ele foi guardado à parte, na pasta do programa. Aqui está o que deu para ler."), ok())?,
            store::How::Shut => d.ask(tr!("Não consegui ler os seus contatos"), tr!("Outro programa está usando o arquivo. Para não perder nada, o que você mudar agora não será gravado. Feche o outro programa e abra este de novo."), ok())?,
        }
        if let Some(f) = std::env::args_os().skip(1).map(PathBuf::from).find(|p| p.is_file()) {
            // Para olhar o recorte sem escolher um arquivo.
            if demo && std::env::args().any(|a| a == "--recorte") {
                let c = s.one().map(|c| (**c).clone()).unwrap_or_default();
                s.edit(d, c);
            }
            s.receive(d, &f);
        }
        Ok(s)
    }
    fn closing(&mut self, d: &mut Desk<Self>) -> bool {
        // O que se escrevia não se perde por fechar a janela.
        if matches!(self.page, Page::Edit | Page::Crop) && self.dirty() && !form::pull(&self.draft, &self.slots[1..]).0.tidy().blank() {
            self.page = Page::Edit;
            return self.commit(d);
        }
        true
    }
    fn placed(&mut self, d: &mut Desk<Self>, _: bool) -> Result<()> {
        d.free = 130.0;
        Ok(())
    }
    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        self.paint(p, ui);
    }
    fn body(&mut self, size: (f32, f32)) -> Option<(Rect, f32)> {
        let b = self.inside(size);
        match self.page {
            Page::View => Some((self.list(size), self.offset(self.lines.len()) + 4.0)),
            Page::Edit => Some((b, form::layout(&self.slots[1..], b.w).1)),
            Page::Crop => None,
            _ => Some((b, self.tall(b.w))),
        }
    }
    fn draw_body(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        self.paint_body(p, ui);
    }
    fn drag(&mut self, d: &mut Desk<Self>, a: Act, at: (f32, f32), end: bool) -> Result<()> {
        match (a, &mut self.crop) {
            (Act::Zoom, Some(c)) => c.zoom((at.0 - self.slide.x) / self.slide.w),
            (Act::Slide, Some(c)) => {
                let k = c.side / self.frame.w;
                let ((hx, hy), (x, y)) = *c.held.get_or_insert((at, (c.x, c.y)));
                c.place(x - (at.0 - hx) * k, y - (at.1 - hy) * k);
                if end {
                    c.held = None;
                }
            }
            (Act::Field(i), _) if i < self.slots.len() => {
                let b = self.inside(d.size);
                let at = if i == FIND { at } else { (at.0 - b.x, at.1 - b.y + d.unrolled()) };
                let s = &mut self.slots[i];
                let n = if s.what == What::Note { self.text.at(at, &s.field) } else { d.gfx.shared.char_at(&s.field.string(), 13.0, 400, at.0 - s.left) };
                if self.held { s.field.caret = n } else { s.field.mark(n, n) }
                (self.at, self.held, self.mark) = (i, !end, None);
            }
            _ => {}
        }
        d.paint();
        Ok(())
    }
    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        d.paint();
        let place = |s: &Self, d: &Desk<Self>, r: Rect| {
            let b = s.inside(d.size);
            (b.x + r.x, b.y + r.bottom() + 4.0 - d.unrolled())
        };
        match a {
            Act::Field(i) => self.at = i,
            Act::Pick(i) => {
                if let Some(id) = self.all.get(i).map(|c| c.id.clone()) {
                    if self.page != Page::View {
                        self.leave();
                        (self.show, self.slots[FIND].field) = (Show::All, Field::default());
                        self.pick(Some(id));
                        self.sort();
                        self.settle(d);
                    } else {
                        self.pick(Some(id));
                    }
                }
            }
            Act::Filter => {
                let mut v = vec![row('\u{E77B}', tr!("Todos os contatos"), "", Act::Show(0)), row('\u{E734}', tr!("Favoritos"), "", Act::Show(1))];
                let g = self.groups();
                if !g.is_empty() {
                    v.push(Row::Line);
                    v.extend(g.iter().take(12).enumerate().map(|(i, g)| row('\u{E902}', lasting(g), "", Act::Show(i + 3))));
                }
                v.extend([Row::Line, row('\u{E74D}', tr!("Lixeira dos contatos"), "", Act::Show(2))]);
                return d.menu((PAD, BAR + 84.0), &v);
            }
            Act::Show(i) => {
                self.show = match i {
                    0 => Show::All,
                    1 => Show::Star,
                    2 => Show::Trash,
                    i => self.groups().into_iter().nth(i - 3).map_or(Show::All, Show::Group),
                };
                self.leave();
                self.sel = None;
                self.sort();
                d.jump(0.0);
            }
            Act::Add => {
                if self.page == Page::Edit && self.dirty() && !self.commit(d) {
                    return Ok(());
                }
                let mut c = Card { id: card::fresh_id(), phones: vec![Entry::new("CELL", "")], mails: vec![Entry::new("HOME", "")], ..Default::default() };
                if let Show::Group(g) = &self.show {
                    c.groups.push(g.clone());
                }
                // Quem se procurou e não existe já começa com o nome escrito.
                let q = self.find();
                if self.page == Page::View && self.lines.is_empty() && !q.trim().is_empty() {
                    if q.chars().any(char::is_alphabetic) {
                        let (a, b) = q.trim().split_once(' ').unwrap_or((q.trim(), ""));
                        (c.name[1], c.name[0]) = (a.into(), b.trim().into());
                        c.full = c.compose();
                    } else {
                        c.phones[0] = Entry::new("CELL", q.trim());
                    }
                }
                self.leave();
                self.edit(d, c);
            }
            Act::Edit => {
                if let Some(c) = self.one().filter(|c| c.gone.is_none()).cloned() {
                    self.edit(d, (*c).clone());
                }
            }
            Act::Save => {
                self.commit(d);
            }
            Act::Leave if self.page == Page::Edit && self.dirty() => {
                return d.ask(tr!("Sair sem guardar?"), tr!("O que você escreveu se perde."), vec![Reply { text: tr!("Guardar"), tone: Tone::Accent, act: Some(Act::Save) }, Reply { text: tr!("Sair sem guardar"), tone: Tone::Plain, act: Some(Act::Cancel) }]);
            }
            Act::Leave => return self.act(d, Act::Cancel),
            Act::Cancel => {
                if self.page == Page::Crop {
                    (self.crop, self.page) = (None, Page::Edit);
                    return Ok(());
                }
                self.leave();
                self.settle(d);
            }
            Act::Star => {
                self.turn_one(d, |c| c.star = !c.star);
            }
            Act::More => {
                let v = [row('\u{EDE1}', tr!("Exportar este contato"), "", Act::ExportOne), Row::Line, Row::Item(Item { icon: '\u{E74D}', text: tr!("Mover para a lixeira"), keys: "Del", act: Act::Trash, on: true, red: true })];
                return d.menu((d.size.0 - PAD - 14.0, BAR + 60.0), &v);
            }
            Act::Tools => {
                let some = self.all.iter().any(|c| c.gone.is_none());
                let on = |r: Row<Act>, on: bool| if let Row::Item(i) = r { Row::Item(Item { on, ..i }) } else { r };
                let v = [
                    row('\u{E787}', tr!("Aniversários"), "Ctrl+B", Act::Days),
                    on(row('\u{E716}', tr!("Repetidos"), "Ctrl+J", Act::Twins), some),
                    on(row('\u{E7A7}', tr!("Desfazer"), "Ctrl+Z", Act::Undo), !self.past.is_empty()),
                    Row::Line,
                    row('\u{E8B5}', tr!("Trazer de um arquivo"), "Ctrl+O", Act::Import),
                    on(row('\u{EDE1}', tr!("Exportar todos (.vcf)"), "Ctrl+S", Act::Export(false)), some),
                    on(row('\u{EDE1}', tr!("Exportar todos (CSV)"), "", Act::Export(true)), some),
                ];
                return d.menu((d.size.0 - 120.0, BAR - 6.0), &v);
            }
            Act::Trash => {
                let today = time::today();
                if self.one().is_some_and(|c| c.gone.is_none()) {
                    let n = self.lines.iter().position(|l| matches!(l, Line::One(i) if Some(&self.all[*i].id) == self.sel.as_ref()));
                    // Depois de apagar, o seguinte fica escolhido.
                    let next = n.and_then(|n| self.lines[n + 1..].iter().chain(self.lines[..n].iter().rev()).find_map(|l| if let Line::One(i) = l { Some(self.all[*i].id.clone()) } else { None }));
                    if self.turn_one(d, |c| c.gone = Some(today)) {
                        d.say(tr!("Na lixeira por {} dias. Ctrl+Z desfaz.", store::STAY));
                        self.pick(next);
                        self.sort();
                    }
                }
            }
            Act::Back => {
                if self.turn_one(d, |c| c.gone = None) {
                    d.say(tr!("De volta à agenda"));
                }
            }
            Act::Erase | Act::Empty => {
                let one = a == Act::Erase;
                let n = self.all.iter().filter(|c| c.gone.is_some()).count();
                let t = match (one, self.one()) {
                    (true, Some(c)) => tr!("Apagar {} de vez?", c.full),
                    (true, None) => return Ok(()),
                    _ if n == 1 => tr!("Apagar de vez o contato da lixeira?").into(),
                    _ => tr!("Apagar de vez os {} contatos da lixeira?", n),
                };
                return d.ask(t, tr!("Não dá para trazer de volta."), vec![Reply { text: tr!("Apagar"), tone: Tone::Red, act: Some(if one { Act::EraseNow } else { Act::EmptyNow }) }, Reply { text: tr!("Cancelar"), tone: Tone::Plain, act: None }]);
            }
            Act::EraseNow | Act::EmptyNow => {
                let id = self.sel.clone();
                if self.change(d, |v| v.retain(|c| c.gone.is_none() || a == Act::EraseNow && Some(&c.id) != id.as_ref())) {
                    // De vez é de vez: desfazer não traz.
                    self.past.clear();
                }
            }
            Act::Undo => self.undo(d),
            Act::Copy(s, i) => self.copy_item(d, s, i),
            Act::CopyNote => {
                if let Some(c) = self.one() {
                    self.copy(d, &c.note.clone());
                }
            }
            Act::Go(s, i) => self.go(d, s, i),
            Act::Label(s, i) => {
                let r = form::layout(&self.slots[1..], self.inside(d.size).w).0.into_iter().find(|p| p.1 == Piece::Label(s, i)).map_or(rect(0.0, 0.0, 0.0, 0.0), |p| p.0);
                let names = [tr!("Celular"), tr!("Casa"), tr!("Trabalho"), tr!("Fax"), tr!("Outro")];
                let v: Vec<Row<Act>> = names.into_iter().enumerate().filter(|(n, _)| s == Set::Phone || ![0, 3].contains(n)).map(|(n, t)| row(['\u{E8EA}', '\u{E80F}', '\u{E821}', '\u{E749}', '\u{E8EC}'][n], t, "", Act::SetLabel(s, i, n))).collect();
                let at = place(self, d, r);
                return d.menu(at, &v);
            }
            Act::SetLabel(s, i, n) => self.redo(
                d,
                |c| {
                    if let Some(e) = c.list_mut(s).get_mut(i) {
                        e.set_label(LABELS[n]);
                    }
                },
                None,
            ),
            Act::Less(s, i) => self.redo(
                d,
                |c| {
                    if i < c.list(s).len() {
                        c.list_mut(s).remove(i);
                    }
                },
                None,
            ),
            Act::Plus(s) => {
                let n = self.draft.list(s).len();
                let what = What::Entry(s, n, if s == Set::Place { card::STREET } else { 0 });
                let l = if s == Set::Phone { "CELL" } else if s == Set::Site { "WORK" } else { "HOME" };
                self.redo(d, |c| c.list_mut(s).push(if s == Set::Place { Entry::place(l) } else { Entry::new(l, "") }), Some(what));
            }
            Act::Photo if self.draft.photo.is_some() => {
                let at = place(self, d, form::layout(&self.slots[1..], self.inside(d.size).w).0[0].0);
                return d.menu(at, &[row('\u{E722}', tr!("Escolher outra foto"), "", Act::Choose), row('\u{E74D}', tr!("Tirar a foto"), "", Act::NoPhoto)]);
            }
            Act::Photo | Act::Choose => d.modal(
                |h| pick::open(h, &[(tr!("Imagens"), "*.jpg;*.jpeg;*.png;*.bmp;*.webp;*.heic;*.gif")]),
                |s, d, v| {
                    if let Some(p) = v.into_iter().next().filter(|_| s.page == Page::Edit) {
                        s.photo(d, p);
                    }
                    Ok(())
                },
            ),
            Act::NoPhoto => self.draft.photo = None,
            Act::Turn => {
                if let Some(c) = &self.crop {
                    self.crop = Some(Crop::new(c.img.turn(true)));
                }
            }
            Act::Cut => {
                if let Some(c) = self.crop.take() {
                    let n = c.side.round().max(1.0) as i32;
                    let b = c.img.crop(c.x.round() as i32, c.y.round() as i32, n, n).and_then(|i| if i.w > FACE { i.resize(FACE, FACE).ok() } else { Some(i) }).and_then(|i| i.encode(Format::Jpeg).ok());
                    match b {
                        Some(b) => self.draft.photo = Some(Arc::new(b)),
                        None => d.say(tr!("Não foi possível usar esta foto")),
                    }
                }
                self.page = Page::Edit;
            }
            Act::Import => d.modal(
                |h| pick::open(h, &[(tr!("Contatos"), "*.vcf;*.vcard;*.csv;*.txt")]),
                |s, d, v| {
                    if let Some(p) = v.into_iter().next().filter(|_| s.page != Page::Edit) {
                        s.receive(d, &p);
                    }
                    Ok(())
                },
            ),
            Act::Join => return self.join(d),
            Act::Export(csv) => {
                let v = self.all.iter().filter(|c| c.gone.is_none()).cloned().collect();
                self.export(d, v, csv, tr!("Contatos").into());
            }
            Act::ExportOne => {
                if let Some(c) = self.one().cloned() {
                    let name = c.full.clone();
                    self.export(d, vec![Rc::new(Card { gone: None, ..(*c).clone() })], false, name);
                }
            }
            Act::Twins => {
                self.leave();
                (self.page, self.turn) = (Page::Twins, 0);
                self.look();
                d.jump(0.0);
            }
            Act::Step(on) => {
                let n = self.twins.len().max(1);
                self.turn = (self.turn + if on { 1 } else { n - 1 }) % n;
                d.jump(0.0);
            }
            Act::Merge => self.merge(d),
            Act::Apart => self.part(d),
            Act::Days => {
                self.leave();
                let today = time::today();
                self.days = self.all.iter().enumerate().filter(|c| c.1.gone.is_none()).filter_map(|(i, c)| Some((c.born?.next(today), i))).collect();
                self.days.sort_by_key(|x| (x.0, self.hay[x.1].0.clone()));
                (self.page, self.mark) = (Page::Days, None);
                d.jump(0.0);
            }
            Act::Slide | Act::Zoom => {}
        }
        Ok(())
    }
    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        match e {
            Ev::Wake => {
                while let Ok(r) = self.rx.try_recv() {
                    self.done(d, r);
                }
                d.paint();
                return Ok(());
            }
            Ev::Drop => {
                if let Some(p) = win::dropped().into_iter().find(|p| p.is_file()) {
                    self.receive(d, &p);
                }
                return Ok(());
            }
            Ev::Wheel(n, _, _) => {
                if self.page == Page::View {
                    self.roll(d, -n as f32 / 120.0 * 90.0);
                } else if let Some(c) = &mut self.crop {
                    let v = c.zoomed() + n as f32 / 120.0 * 0.08;
                    c.zoom(v);
                    d.paint();
                }
                return Ok(());
            }
            Ev::Right(x, y) if self.page == Page::View => {
                let at = (x as f32 / d.k, y as f32 / d.k);
                let l = self.list(d.size);
                if l.contains(at.0, at.1) {
                    let y = at.1 - l.y + d.unrolled();
                    let hit = (0..self.lines.len()).find(|n| (self.offset(*n)..self.offset(*n + 1)).contains(&y));
                    if let Some(Line::One(i)) = hit.map(|n| self.lines[n].clone()) {
                        self.pick(Some(self.all[i].id.clone()));
                        d.paint();
                        let gone = self.all[i].gone.is_some();
                        let red = |t, a| Row::Item(Item { icon: '\u{E74D}', text: t, keys: "Del", act: a, on: true, red: true });
                        return if gone {
                            d.menu(at, &[row('\u{E7A7}', tr!("Tirar da lixeira"), "Enter", Act::Back), Row::Line, red(tr!("Apagar de vez"), Act::Erase)])
                        } else {
                            let star = if self.all[i].star { tr!("Tirar dos favoritos") } else { tr!("Pôr nos favoritos") };
                            d.menu(at, &[row('\u{E70F}', tr!("Mudar"), "Enter", Act::Edit), row('\u{E734}', star, "Ctrl+D", Act::Star), row('\u{EDE1}', tr!("Exportar este contato"), "", Act::ExportOne), Row::Line, red(tr!("Mover para a lixeira"), Act::Trash)])
                        };
                    }
                }
                return Ok(());
            }
            Ev::Key(_) | Ev::Char(_) | Ev::Double(..) => {}
            _ => return Ok(()),
        }
        d.paint();
        let (ctrl, shift) = (win::held(VK_CONTROL), win::held(VK_SHIFT));
        let typing = matches!(self.page, Page::View | Page::Edit) && self.at < self.slots.len();
        let multi = typing && self.slots[self.at].what == What::Note;
        match e {
            Ev::Char(c) if typing && !(ctrl && !win::held(VK_MENU)) && (!c.is_control() || c == '\r' && multi) => {
                self.slots[self.at].field.insert(&if c == '\r' { '\n' } else { c }.to_string());
                self.typed(d);
            }
            Ev::Double(..) if typing => self.slots[self.at].field.mark_all(),
            Ev::Key(k) => return self.key(d, VIRTUAL_KEY(k), ctrl, shift, typing, multi),
            _ => {}
        }
        Ok(())
    }
}
impl People {
    /// Escreveu-se algo no campo de agora.
    fn typed(&mut self, d: &mut Desk<Self>) {
        self.text.follow = true;
        self.wrong.clear();
        self.mark = None;
        if self.at == FIND {
            self.sel = None;
            self.sort();
            d.jump(0.0);
        }
    }
    fn roll(&mut self, d: &mut Desk<Self>, by: f32) {
        self.top = (self.top + by).clamp(0.0, (self.high - self.panel(d.size).h).max(0.0));
        d.paint();
    }
    fn step(&mut self, d: &mut Desk<Self>, n: isize) {
        let v: Vec<usize> = self.lines.iter().filter_map(|l| if let Line::One(i) = l { Some(*i) } else { None }).collect();
        if v.is_empty() {
            return;
        }
        let i = v.iter().position(|i| Some(&self.all[*i].id) == self.sel.as_ref()).unwrap_or(0) as isize;
        let i = i.saturating_add(n).clamp(0, v.len() as isize - 1) as usize;
        self.pick(Some(self.all[v[i]].id.clone()));
        self.reveal(d);
    }
    fn key(&mut self, d: &mut Desk<Self>, k: VIRTUAL_KEY, ctrl: bool, shift: bool, typing: bool, multi: bool) -> Result<()> {
        // O que vale em qualquer página, menos com uma ficha aberta.
        if ctrl && !matches!(self.page, Page::Edit | Page::Crop) {
            let a = match k {
                VK_N => Some(Act::Add),
                VK_J => Some(Act::Twins),
                VK_B => Some(Act::Days),
                VK_O => Some(Act::Import),
                VK_S => Some(Act::Export(false)),
                VK_Z => Some(Act::Undo),
                _ => None,
            };
            if let Some(a) = a {
                return self.act(d, a);
            }
            if k == VK_F && self.page != Page::View {
                self.act(d, Act::Cancel)?;
            }
        }
        match self.page {
            Page::Crop => {
                let Some(c) = &mut self.crop else { return Ok(()) };
                let n = c.side * if shift { 0.1 } else { 0.02 };
                match k {
                    VK_ESCAPE => return self.act(d, Act::Cancel),
                    VK_RETURN => return self.act(d, Act::Cut),
                    VK_R => return self.act(d, Act::Turn),
                    VK_LEFT => c.place(c.x - n, c.y),
                    VK_RIGHT => c.place(c.x + n, c.y),
                    VK_UP => c.place(c.x, c.y - n),
                    VK_DOWN => c.place(c.x, c.y + n),
                    VK_ADD | VK_OEM_PLUS => c.zoom(c.zoomed() + 0.08),
                    VK_SUBTRACT | VK_OEM_MINUS => c.zoom(c.zoomed() - 0.08),
                    _ => {}
                }
                return Ok(());
            }
            Page::Bring | Page::Twins | Page::Days => {
                let twins = self.page == Page::Twins && !self.twins.is_empty();
                match k {
                    VK_ESCAPE => return self.act(d, Act::Cancel),
                    VK_RETURN if self.page == Page::Bring => return self.act(d, Act::Join),
                    VK_RETURN if twins => return self.act(d, Act::Merge),
                    VK_DELETE if twins => return self.act(d, Act::Apart),
                    VK_LEFT | VK_RIGHT if twins => return self.act(d, Act::Step(k == VK_RIGHT)),
                    VK_RETURN => {
                        if let Some(x) = self.mark.and_then(|m| self.days.get(m)) {
                            let i = x.1;
                            return self.act(d, Act::Pick(i));
                        }
                    }
                    VK_UP | VK_DOWN if self.page == Page::Days && !self.days.is_empty() => {
                        let n = self.days.len();
                        let m = match self.mark {
                            None => 0,
                            Some(m) => if k == VK_UP { m.saturating_sub(1) } else { (m + 1).min(n - 1) },
                        };
                        self.mark = Some(m);
                        let (r, h, now) = (self.day_row(m), self.inside(d.size).h, d.unrolled());
                        if r.0 < now {
                            d.jump(r.0);
                        } else if r.0 + r.1 > now + h {
                            d.jump(r.0 + r.1 - h);
                        }
                    }
                    VK_UP | VK_DOWN | VK_PRIOR | VK_NEXT => {
                        let n = if matches!(k, VK_UP | VK_DOWN) { 60.0 } else { self.inside(d.size).h * 0.9 };
                        let to = d.unrolled() + if matches!(k, VK_UP | VK_PRIOR) { -n } else { n };
                        let on = d.theme.motion.sink();
                        d.scroll_to(to, on)?;
                    }
                    _ => {}
                }
                return Ok(());
            }
            Page::Edit => match k {
                VK_ESCAPE => return self.act(d, Act::Leave),
                VK_S if ctrl => return self.act(d, Act::Save),
                VK_RETURN if ctrl || !multi => return self.act(d, Act::Save),
                VK_TAB => {
                    let n = self.slots.len() - 1;
                    self.at = (self.at - 1 + if shift { n - 1 } else { 1 }) % n + 1;
                    if self.slots[self.at].what != What::Note {
                        self.slots[self.at].field.mark_all();
                    }
                    self.follow(d);
                    return Ok(());
                }
                // Outro rótulo, e mais uma linha, sem tirar as mãos do teclado.
                VK_T | VK_M if ctrl => {
                    if let What::Entry(s, i, _) = self.slots[self.at].what {
                        if k == VK_M {
                            return self.act(d, Act::Plus(s));
                        }
                        let has: &[usize] = if s == Set::Phone { &[0, 1, 2, 3, 4] } else { &[1, 2, 4] };
                        let now = self.draft.list(s).get(i).and_then(|e| LABELS.iter().position(|l| *l == e.label()));
                        let n = now.and_then(|n| has.iter().position(|h| *h == n)).map_or(0, |p| (p + 1) % has.len());
                        return self.act(d, Act::SetLabel(s, i, has[n]));
                    }
                }
                _ => {}
            },
            Page::View => {
                let items = self.items();
                let trash = self.show == Show::Trash;
                let clean = self.slots[FIND].field.is_empty();
                match k {
                    VK_ESCAPE if self.mark.is_some() => self.mark = None,
                    VK_ESCAPE if !clean => {
                        self.slots[FIND].field = Field::default();
                        self.sort();
                        self.settle(d);
                    }
                    VK_ESCAPE if self.show != Show::All => return self.act(d, Act::Show(0)),
                    VK_F if ctrl => self.slots[FIND].field.mark_all(),
                    VK_E if ctrl => return self.act(d, Act::Edit),
                    VK_D if ctrl && !trash => return self.act(d, Act::Star),
                    VK_UP => self.step(d, -1),
                    VK_DOWN => self.step(d, 1),
                    VK_PRIOR => self.step(d, -8),
                    VK_NEXT => self.step(d, 8),
                    VK_HOME if ctrl => self.step(d, isize::MIN / 2),
                    VK_END if ctrl => self.step(d, isize::MAX / 2),
                    VK_TAB if !items.is_empty() => {
                        let n = items.len();
                        self.mark = Some(match self.mark {
                            None => if shift { n - 1 } else { 0 },
                            Some(m) => (m + if shift { n - 1 } else { 1 }) % n,
                        });
                        self.show_mark(d);
                    }
                    VK_RETURN => {
                        return match self.mark.and_then(|m| items.get(m)) {
                            Some((s, i)) => self.act(d, Act::Go(*s, *i)),
                            None if trash => self.act(d, Act::Back),
                            None if self.lines.is_empty() && !clean => self.act(d, Act::Add),
                            None => self.act(d, Act::Edit),
                        }
                    }
                    VK_DELETE if clean => return self.act(d, if trash { Act::Erase } else { Act::Trash }),
                    // Sem nada marcado na busca, copia o telefone; ou o dado escolhido com o Tab.
                    VK_C if ctrl && self.slots[FIND].field.marked().is_empty() => {
                        if let Some((s, i)) = self.mark.and_then(|m| items.get(m)).or(items.first()) {
                            self.copy_item(d, *s, *i);
                        }
                    }
                    _ => return self.write(d, k, ctrl, shift, typing, multi),
                }
                return Ok(());
            }
        }
        self.write(d, k, ctrl, shift, typing, multi)
    }
    /// As teclas de quem escreve num campo.
    fn write(&mut self, d: &mut Desk<Self>, k: VIRTUAL_KEY, ctrl: bool, shift: bool, typing: bool, multi: bool) -> Result<()> {
        if !typing {
            return Ok(());
        }
        let f = &mut self.slots[self.at].field;
        match k {
            VK_V if ctrl => {
                let t = ops::text().unwrap_or_default();
                let t: String = if multi { t.replace("\r\n", "\n").chars().filter(|c| *c == '\n' || *c == '\t' || !c.is_control()).take(50_000).collect() } else { t.trim().replace(['\r', '\n'], " ").chars().filter(|c| !c.is_control()).take(1000).collect() };
                f.insert(&t);
                self.typed(d);
            }
            VK_C | VK_X if ctrl => {
                let t = f.marked();
                if !t.is_empty() && ops::put_text(d.hwnd, &t).is_ok() && k == VK_X {
                    f.insert("");
                    self.typed(d);
                }
            }
            VK_UP | VK_DOWN | VK_HOME | VK_END if multi && !ctrl => self.text.step(f, k, shift),
            _ => match f.key(k, ctrl, shift) {
                Did::Changed => self.typed(d),
                Did::Moved => self.text.follow = true,
                Did::Nothing => {}
            },
        }
        Ok(())
    }
}
fn main() {
    // Uma agenda só: a segunda cópia chama a que já está aberta.
    let file = std::env::args_os().skip(1).map(PathBuf::from).find(|p| p.is_file());
    if win::hand_over(People::ABOUT.class, file.as_deref()) {
        return;
    }
    shell::run::<People>();
}

#[cfg(test)]
mod tests {
    use super::*;
    fn all(v: &[(&str, bool)]) -> (Vec<Rc<Card>>, Vec<(String, String)>) {
        let v: Vec<Rc<Card>> = v.iter().map(|(n, s)| Rc::new(Card { id: n.to_string(), full: n.to_string(), star: *s, phones: vec![Entry::new("", "(11) 95555-0101")], ..Default::default() })).collect();
        let h = v.iter().map(|c| c.hay()).collect();
        (v, h)
    }
    fn text(v: &[Rc<Card>], l: &[Line]) -> String {
        l.iter().map(|l| if let Line::One(i) = l { v[*i].full.clone() } else if let Line::Head(s) = l { format!("[{s}]") } else { String::new() }).collect::<Vec<_>>().join(" ")
    }
    #[test]
    fn letras_e_busca() {
        let (v, h) = all(&[("Zé", false), ("Élida Ana", false), ("eva", false), ("Ana", true), ("3M", false)]);
        let see = |s: &Show, q: &str| text(&v, &lines(&v, &h, s, q));
        assert_eq!(see(&Show::All, ""), format!("[{}] Ana [#] 3M [E] Élida Ana eva [Z] Zé", tr!("Favoritos")));
        assert_eq!(see(&Show::Star, ""), "[A] Ana");
        assert_eq!(see(&Show::All, "elida"), "Élida Ana");
        assert_eq!(see(&Show::All, "ANA"), "Ana Élida Ana");
        assert_eq!(see(&Show::All, "ana él"), "Élida Ana");
        assert_eq!(see(&Show::All, "95555-01").split(' ').count(), 6);
        assert_eq!(see(&Show::All, "xis"), "");
        assert_eq!(see(&Show::Trash, ""), "");
        assert_eq!(see(&Show::Group("a".into()), ""), "");
    }
    #[test]
    fn o_que_sai_do_programa() {
        assert_eq!(call(Set::Phone, "+55 (11) 95555-0101").as_deref(), Some("tel:+5511955550101"));
        assert_eq!(call(Set::Phone, "*123#").as_deref(), Some("tel:*123%23"));
        assert_eq!(call(Set::Phone, "sem número"), None);
        assert_eq!(call(Set::Mail, " ana@example.com ").as_deref(), Some("mailto:ana@example.com"));
        assert_eq!(call(Set::Mail, "a b?cc=x&y@example.com").as_deref(), Some("mailto:a%20b%3Fcc%3Dx%26y@example.com"));
        assert_eq!(call(Set::Mail, "ana"), None);
        assert_eq!(call(Set::Site, "example.com/a").as_deref(), Some("https://example.com/a"));
        assert_eq!(call(Set::Site, "HTTP://example.com").as_deref(), Some("http://example.com"));
        for bad in ["file:///c:/a.exe", "javascript:a.b", "C:\\a.exe", "ms-settings:x", "a b.com", ""] {
            assert_eq!(call(Set::Site, bad), None, "{bad}");
        }
    }
    #[test]
    fn recorte() {
        let mut c = Crop::new(Image::new(400, 200, [0, 0, 0, 255]));
        assert_eq!((c.x, c.y, c.side), (100.0, 0.0, 200.0));
        c.place(900.0, -5.0);
        assert_eq!((c.x, c.y), (200.0, 0.0));
        c.zoom(1.0);
        assert_eq!((c.side, c.x, c.y), (50.0, 275.0, 75.0));
        assert!((c.zoomed() - 1.0).abs() < 0.001);
        c.zoom(0.0);
        assert_eq!((c.side, c.x, c.y), (200.0, 200.0, 0.0));
    }
    #[test]
    fn um_arquivo_de_fora() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        let d = std::env::temp_dir().join(format!("smooth-people-fora-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let big = Image { w: 900, h: 700, px: (0..900 * 700).flat_map(|i: u32| [(i.wrapping_mul(2654435761) >> 24) as u8, (i >> 3) as u8, i as u8, 255]).collect() }.encode(Format::Jpeg).unwrap();
        let c = Card { full: "Ana".into(), photo: Some(Arc::new(big.clone())), gone: Some(9), ..Default::default() };
        std::fs::write(d.join("a.txt"), card::write(&[Rc::new(c)], true)).unwrap();
        let (v, good) = read(&d.join("a.txt")).unwrap();
        assert!(good && v[0].gone.is_none() && v[0].photo.as_ref().unwrap().len() < big.len());
        let i = Image::read(v[0].photo.as_ref().unwrap()).unwrap();
        assert_eq!((i.w, i.h), (370, FACE));
        std::fs::write(d.join("b.csv"), b"Nome;Telefone\nZ\xe9;1\n").unwrap();
        assert_eq!(read(&d.join("b.csv")).unwrap().0[0].full, "Zé");
        std::fs::write(d.join("c.csv"), "nada").unwrap();
        assert!(read(&d.join("c.csv")).is_none() && read(&d.join("nao")).is_none());
        std::fs::remove_dir_all(&d).unwrap();
    }
    #[test]
    fn enderecos_de_idioma() {
        assert_eq!(label(&Entry::new("Praia", "x"), Set::Phone), "Praia");
        assert_eq!(label(&Entry::new("", "x"), Set::Mail), tr!("E-mail"));
    }
}
