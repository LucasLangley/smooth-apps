//! O cofre de senhas: contas, cartões e anotações num arquivo cifrado que nunca sai do computador.
#![windows_subsystem = "windows"]
mod code;
mod hello;
mod item;
mod safe;

use code::{Otp, Recipe};
use item::{Item as Entry, Kind, CODE, NAME, NOTE, PARTS, PASS, SITE, USER};
use safe::{Oops, Safe, Secret};
use smooth_base::area::Area;
use smooth_base::field::{Did, Field};
use smooth_base::menu::{Item, Row};
use smooth_base::shell::{self, About, Desk, Program, Reply, Tone, Ui, BAR, MINE, PAD};
use smooth_base::win::{self, Ev};
use smooth_base::{files, ops, pick, style, tr};
use smooth_compose::{Align, Painter};
use smooth_shapes::color::{rgb, Color};
use smooth_shapes::{rect, Rect};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::core::Result;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

const TICK: usize = MINE;
const CLIP: usize = MINE + 1;
/// Quanto tempo uma senha copiada fica na área de transferência.
const STAY: u32 = 30;
const LEFT: f32 = 304.0;
const ROW: f32 = 56.0;
/// De quanto em quanto tempo a senha mestra é pedida mesmo com o Windows Hello, para ninguém esquecer.
const REMIND: u64 = 14 * 86400;
const WAITS: [u64; 4] = [1, 5, 15, 60];

// Os campos: a busca, os da senha mestra e depois os de um item, na ordem dele.
const FIND: usize = 0;
const MASTER: usize = 1;
const FRESH: usize = 2;
const AGAIN: usize = 3;
const FORM: usize = 4;
const FIELDS: usize = FORM + PARTS;

#[derive(Clone, Copy, PartialEq)]
enum Act {
    Field(usize),
    Eye(usize),
    Create,
    Bring,
    Unlock,
    Hello,
    Before,
    Lock,
    Add,
    New(Kind),
    Pick(u64),
    Show(usize),
    Edit,
    Save,
    Cancel,
    Star,
    More,
    Trash,
    Back,
    Erase,
    EraseNow,
    Empty,
    EmptyNow,
    Copy(usize),
    Old,
    Open,
    Gen,
    Long,
    Digits,
    Signs,
    Clear,
    Settings,
    UseHello,
    Wait(usize),
    Hide,
    Change,
    ChangeNow,
    Keep,
    Import,
    Shred,
    Export,
    ExportNow,
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum Page {
    /// Ainda não há cofre.
    Fresh,
    Locked,
    View,
    Edit,
    Settings,
    Change,
    Export,
}
/// O que volta de outra thread.
enum Done {
    Made(Option<Safe>),
    Opened(std::result::Result<(Safe, Secret), Oops>, bool),
    /// O Windows Hello não abriu.
    Refused(hello::No),
    Changed(std::result::Result<Safe, Oops>),
    Allowed(bool),
    Enrolled(std::result::Result<(), hello::No>),
}

struct Pass {
    file: PathBuf,
    page: Page,
    safe: Option<Safe>,
    items: Vec<Entry>,
    /// Que parte da lista: todas, favoritas, revisar, lixeira.
    show: usize,
    list: Vec<u64>,
    sel: Option<u64>,
    draft: Entry,
    fields: [Field; FIELDS],
    left: [f32; FIELDS],
    seen: [bool; FIELDS],
    note: Area,
    at: usize,
    held: bool,
    gen: Option<Recipe>,
    tx: Sender<Done>,
    rx: Receiver<Done>,
    busy: bool,
    wrong: String,
    used: Instant,
    wait: usize,
    hide: bool,
    hello: bool,
    can_hello: bool,
    /// Quando a senha mestra foi digitada pela última vez.
    typed: u64,
    copied: Option<u32>,
    csv: Option<PathBuf>,
    slide: Rect,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}
fn row(icon: char, text: &'static str, keys: &'static str, act: Act) -> Row<Act> {
    Row::Item(Item { icon, text, keys, act, on: true, red: false })
}
/// Os rótulos de cada tipo, na ordem dos campos. Vazio não existe naquele tipo.
fn labels(k: Kind) -> [&'static str; PARTS] {
    match k {
        Kind::Login => [tr!("Nome"), tr!("Usuário ou e-mail"), tr!("Senha"), tr!("Site"), tr!("Código de duas etapas"), tr!("Anotações")],
        Kind::Card => [tr!("Nome"), tr!("Nome no cartão"), tr!("Número"), tr!("Validade"), tr!("Código de segurança"), tr!("Anotações")],
        Kind::Note => [tr!("Nome"), "", "", "", "", tr!("Anotação")],
    }
}
fn secret(k: Kind, i: usize) -> bool {
    i == PASS && k != Kind::Note || i == CODE
}
/// Uma cor para cada nome, sempre a mesma.
fn tint(s: &str) -> Color {
    let n = s.bytes().fold(7u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32));
    rgb([0x5b8def, 0x9b6cf0, 0xd9608c, 0xdb7a45, 0x4aa672, 0x3b9fb8, 0xb08b2e, 0x7a86a8][n as usize % 8])
}
fn face(p: &Painter, r: Rect, i: &Entry) {
    let name = i.parts[NAME].trim();
    p.fill(r, r.w * 0.3, tint(name));
    match i.kind {
        Kind::Login => {
            let c: String = name.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_else(|| "?".into());
            p.text(&c, r, style(r.w * 0.45, 700, Color::WHITE, Align::Center));
        }
        Kind::Card => p.icon('\u{E8C7}', r, r.w * 0.45, Color::WHITE),
        Kind::Note => p.icon('\u{E70B}', r, r.w * 0.45, Color::WHITE),
    }
}
/// A força em quatro traços e uma palavra, encostada num dos lados.
fn grade(p: &Painter, r: Rect, right: bool, pal: &smooth_shapes::color::Palette, s: &str) {
    if s.is_empty() {
        return;
    }
    let g = code::grade(code::bits(s));
    let col = [pal.bad, pal.warn, pal.accent, rgb(0x46b46e)][g];
    let w = 34.0;
    let word = [tr!("Fraca"), tr!("Razoável"), tr!("Boa"), tr!("Forte")][g];
    let long = 4.0 * (w + 4.0) + 6.0 + p.measure(word, 12.0, 550);
    let r = rect(if right { r.right() - long } else { r.x }, r.y, long + 4.0, r.h);
    for i in 0..4 {
        p.fill(rect(r.x + i as f32 * (w + 4.0), r.cy() - 2.0, w, 4.0), 2.0, if i <= g { col } else { pal.track });
    }
    p.text(word, rect(r.x + 4.0 * (w + 4.0) + 6.0, r.y, 120.0, r.h), style(12.0, 550, col, Align::Left));
}

impl Pass {
    fn open(&self) -> bool {
        self.safe.is_some()
    }
    fn text(&self, i: usize) -> String {
        self.fields[i].string()
    }
    fn get(&self, id: u64) -> Option<&Entry> {
        self.items.iter().find(|i| i.id == id)
    }
    fn one(&self) -> Option<&Entry> {
        self.sel.and_then(|id| self.get(id))
    }
    fn change(&mut self, f: impl FnOnce(&mut Entry)) {
        let id = self.sel;
        if let Some(i) = self.items.iter_mut().find(|i| Some(i.id) == id) {
            f(i);
        }
    }
    /// Por que uma senha merece ser trocada.
    fn flaw(&self, e: &Entry) -> Option<&'static str> {
        let s = &e.parts[PASS];
        if e.kind != Kind::Login || e.gone || s.is_empty() {
            return None;
        }
        if self.items.iter().any(|o| o.id != e.id && !o.gone && o.kind == Kind::Login && o.parts[PASS] == *s) {
            return Some(tr!("repetida"));
        }
        (code::grade(code::bits(s)) == 0).then_some(tr!("fraca"))
    }
    fn sort(&mut self) {
        let q = files::plain(&self.text(FIND));
        let mut v: Vec<(String, u64)> = self
            .items
            .iter()
            .filter(|i| i.gone == (self.show == 3) && (self.show != 1 || i.star) && (self.show != 2 || self.flaw(i).is_some()) && i.has(&q))
            .map(|i| (files::plain(&i.parts[NAME]), i.id))
            .collect();
        v.sort();
        self.list = v.into_iter().map(|x| x.1).collect();
        if self.page == Page::View && !self.sel.is_some_and(|s| self.list.contains(&s)) {
            self.sel = self.list.first().copied();
            self.seen = [false; FIELDS];
            self.show_note();
        }
    }
    fn show_note(&mut self) {
        self.note = Area::default();
        let s = self.one().map(|i| i.parts[NOTE].clone()).unwrap_or_default();
        self.fields[FORM + NOTE].wipe();
        self.fields[FORM + NOTE] = Field::new(&s);
        self.fields[FORM + NOTE].mark(0, 0);
    }
    fn save(&mut self, d: &mut Desk<Self>) -> bool {
        let Some(s) = &self.safe else { return false };
        let r = s.save(&self.file, &item::pack(&self.items).0);
        if r.is_err() {
            d.say(tr!("Não foi possível gravar o cofre. O de antes continua guardado."));
        }
        r.is_ok()
    }
    /// Um trabalho demorado fora da janela.
    fn work(&mut self, d: &mut Desk<Self>, f: impl FnOnce() -> Done + Send + 'static) {
        if self.busy {
            return;
        }
        (self.busy, self.wrong) = (true, String::new());
        let (tx, bell) = (self.tx.clone(), d.bell());
        std::thread::spawn(move || {
            let _ = tx.send(f());
            bell();
        });
        d.paint();
    }
    fn wipe_fields(&mut self) {
        self.fields.iter_mut().for_each(Field::wipe);
        self.seen = [false; FIELDS];
        self.note = Area::default();
        self.gen = None;
    }
    /// Apaga da memória tudo o que estava aberto. O que se editava é gravado antes, para não se perder.
    fn lock(&mut self, d: &mut Desk<Self>) {
        if !self.open() {
            return;
        }
        if self.page == Page::Edit && self.dirty() {
            self.commit(d);
        }
        self.items.iter_mut().for_each(Entry::wipe);
        self.items.clear();
        self.draft.wipe();
        self.draft = Entry::default();
        (self.safe, self.sel, self.list, self.show, self.csv) = (None, None, vec![], 0, None);
        self.wipe_fields();
        self.forget(d);
        d.stop(TICK);
        let _ = d.unask();
        let _ = d.unmenu();
        d.hush();
        (self.page, self.at) = (Page::Locked, MASTER);
        d.paint();
    }
    fn forget(&mut self, d: &mut Desk<Self>) {
        if let Some(t) = self.copied.take() {
            ops::forget_text(d.hwnd, t);
        }
        d.stop(CLIP);
    }
    fn enter(&mut self, d: &mut Desk<Self>, s: Safe, items: Vec<Entry>) {
        self.wipe_fields();
        (self.safe, self.items, self.page, self.at, self.wrong) = (Some(s), items, Page::View, FIND, String::new());
        self.used = Instant::now();
        d.timer(TICK, 1000);
        self.sort();
        d.jump(0.0);
        // Para os testes: o mesmo que escolher este arquivo em Trazer senhas.
        if let Some(p) = std::env::var_os("SMOOTH_PASS_CSV").filter(|_| cfg!(debug_assertions)) {
            self.bring(d, p.into());
        }
    }
    fn wait(&self) -> Duration {
        let test = std::env::var("SMOOTH_PASS_ESPERA").ok().and_then(|s| s.parse().ok()).filter(|_| cfg!(debug_assertions));
        Duration::from_secs(test.unwrap_or(WAITS[self.wait] * 60))
    }
    fn unlock(&mut self, d: &mut Desk<Self>) {
        let word = Secret(self.text(MASTER).into_bytes());
        if word.0.is_empty() {
            return;
        }
        let file = self.file.clone();
        self.work(d, move || Done::Opened(safe::read(&file).and_then(|b| Safe::open(&b, std::str::from_utf8(&word.0).unwrap_or(""))), true));
    }
    fn by_hello(&mut self, d: &mut Desk<Self>) {
        let file = self.file.clone();
        self.work(d, move || match hello::ask(&file) {
            Ok(k) => Done::Opened(safe::read(&file).and_then(|b| Safe::open_with(&b, &k.0)), false),
            Err(n) => Done::Refused(n),
        });
    }
    /// Se a senha mestra nova serve, e o que falta.
    fn fits(&self) -> std::result::Result<(), &'static str> {
        let (a, b) = (self.text(FRESH), self.text(AGAIN));
        if a.is_empty() {
            return Err("");
        }
        if code::grade(code::bits(&a)) == 0 {
            return Err(tr!("Fraca demais. Tente uma frase com quatro ou cinco palavras."));
        }
        if a != b {
            return Err(if b.is_empty() { "" } else { tr!("As duas não são iguais") });
        }
        Ok(())
    }

    fn edit(&mut self, e: Entry) {
        for i in 0..PARTS {
            self.fields[FORM + i].wipe();
            self.fields[FORM + i] = Field::new(&e.parts[i]);
        }
        self.fields[FORM + NOTE].mark(0, 0);
        self.note = Area::default();
        (self.draft, self.page, self.gen, self.wrong) = (e, Page::Edit, None, String::new());
        self.seen = [false; FIELDS];
        self.at = FORM + NAME;
        self.fields[self.at].mark_all();
    }
    fn dirty(&self) -> bool {
        (0..PARTS).any(|i| self.text(FORM + i) != self.draft.parts[i])
    }
    fn commit(&mut self, d: &mut Desk<Self>) -> bool {
        let mut e = self.draft.clone();
        for i in 0..PARTS {
            let s = self.text(FORM + i);
            e.parts[i] = if i == PASS || i == NOTE { s } else { s.trim().into() };
        }
        if e.parts.iter().all(|p| p.is_empty()) {
            self.wrong = tr!("Escreva pelo menos o nome").into();
            return false;
        }
        if e.parts[NAME].is_empty() {
            e.parts[NAME] = item::host(&e.parts[SITE]).filter(|_| e.kind == Kind::Login).unwrap_or_else(|| tr!("Sem nome").into());
        }
        e.at = now();
        let old = self.items.clone();
        match self.items.iter_mut().find(|i| i.id == e.id) {
            Some(i) => {
                if i.parts[PASS] != e.parts[PASS] {
                    e.fresh = e.at;
                    let was = i.parts[PASS].clone();
                    e.remember(&was);
                }
                *i = e.clone();
            }
            None => {
                e.fresh = e.at;
                self.items.push(e.clone());
            }
        }
        if !self.save(d) {
            self.items = old;
            return false;
        }
        old.into_iter().for_each(|mut i| i.wipe());
        self.sel = Some(e.id);
        self.leave();
        if !self.list.contains(&e.id) {
            self.fields[FIND].wipe();
            self.show = 0;
            self.sort();
            self.sel = Some(e.id);
        }
        self.show_note();
        true
    }
    /// Volta para a lista, sem deixar nada do que se digitava.
    fn leave(&mut self) {
        for f in &mut self.fields[MASTER..] {
            f.wipe();
        }
        self.draft.wipe();
        self.draft = Entry::default();
        (self.page, self.gen, self.at, self.wrong) = (Page::View, None, FIND, String::new());
        self.seen = [false; FIELDS];
        self.sort();
        self.show_note();
    }
    fn copy(&mut self, d: &mut Desk<Self>, s: String, hidden: bool, said: &'static str) {
        if s.is_empty() {
            return;
        }
        if !hidden {
            if ops::put_text(d.hwnd, &s).is_ok() {
                self.copied = None;
                d.say(said);
            }
            return;
        }
        match ops::put_secret(d.hwnd, &s) {
            Ok(t) => {
                self.copied = Some(t);
                d.timer(CLIP, STAY * 1000);
                d.say(tr!("{}. Some em {} segundos", said, STAY));
            }
            Err(_) => d.say(tr!("Não foi possível copiar. Tente de novo.")),
        }
        Secret(s.into_bytes());
    }
    fn copy_part(&mut self, d: &mut Desk<Self>, i: usize) {
        let Some(e) = self.one() else { return };
        let k = e.kind;
        let s = if i == CODE && k == Kind::Login { Otp::read(&e.parts[CODE]).map(|o| o.at(now())).unwrap_or_default() } else { e.parts[i].clone() };
        let said = match (k, i) {
            (Kind::Login, PASS) => tr!("Senha copiada"),
            (_, CODE) => tr!("Código copiado"),
            (Kind::Login, USER) => tr!("Usuário copiado"),
            _ => tr!("Copiado"),
        };
        self.copy(d, s, secret(k, i), said);
    }
    fn roll(&mut self) {
        if let Some(r) = self.gen {
            self.fields[FORM + PASS].wipe();
            self.fields[FORM + PASS] = Field::new(&code::make(r));
            self.seen[FORM + PASS] = true;
        }
    }
    /// Por onde o Tab passa.
    fn order(&self) -> Vec<usize> {
        match self.page {
            Page::Fresh => vec![FRESH, AGAIN],
            Page::Locked | Page::Export => vec![MASTER],
            Page::Change => vec![MASTER, FRESH, AGAIN],
            Page::Edit => (0..PARTS).filter(|i| !labels(self.draft.kind)[*i].is_empty()).map(|i| FORM + i).collect(),
            _ => vec![FIND],
        }
    }
    fn hidden(&self, i: usize) -> bool {
        let form = i >= FORM && secret(self.draft.kind, i - FORM);
        ([MASTER, FRESH, AGAIN].contains(&i) || form) && !self.seen[i]
    }

    fn panel(&self, (w, h): (f32, f32)) -> Rect {
        let x = PAD * 2.0 + LEFT;
        rect(x, BAR + 4.0, w - x - PAD, h - BAR - 4.0 - PAD)
    }
    fn side(&self, (_, h): (f32, f32)) -> Rect {
        rect(PAD, BAR + 92.0, LEFT, h - BAR - 92.0 - PAD)
    }
    /// Um campo com o rótulo em cima; os secretos têm o olho.
    fn input(&mut self, p: &mut Painter, ui: &mut Ui<Act>, r: Rect, label: &str, hint: &str, i: usize) {
        if !label.is_empty() {
            p.text(label, rect(r.x + 4.0, r.y - 20.0, r.w, 16.0), style(12.0, 500, ui.pal.dim, Align::Left));
        }
        let eye = [MASTER, FRESH, AGAIN].contains(&i) || i >= FORM && secret(self.draft.kind, i - FORM);
        let on = self.at == i && !self.busy;
        let gen = i == FORM + PASS && self.page == Page::Edit && self.draft.kind == Kind::Login;
        let f = if self.hidden(i) { self.fields[i].dots() } else { self.fields[i].clone() };
        // Os botões ficam dentro da caixa, e o texto não passa por baixo deles.
        let free = if gen { 72.0 } else if eye { 38.0 } else { 0.0 };
        if free > 0.0 {
            p.fill(r, 11.0, ui.pal.well);
            p.stroke(r, 11.0, if on { 1.4 } else { 1.0 }, if on { ui.pal.accent.alpha(0.85) } else { ui.pal.line });
            let t = rect(r.x + 12.0, r.y, r.w - 16.0 - free, r.h);
            let (mut caret, mut from) = (t.x, t.x);
            if f.is_empty() {
                p.text(hint, t, style(13.0, 400, ui.pal.faint, Align::Left));
            } else {
                (caret, from) = smooth_base::field::text_field(p, &f, t, 400, &ui.pal, false);
            }
            if on {
                ui.caret = Some(rect(caret, r.cy() - 9.0, 1.4, 18.0));
            }
            ui.text(rect(r.x, r.y, r.w - free, r.h), Act::Field(i));
            self.left[i] = from;
            let see = self.seen[i];
            ui.icon(p, rect(r.right() - 36.0, r.y + 2.0, 34.0, r.h - 4.0), if see { '\u{ED1A}' } else { '\u{E7B3}' }, false, if see { tr!("Esconder") } else { tr!("Mostrar") }, Act::Eye(i));
            if gen {
                ui.icon(p, rect(r.right() - 70.0, r.y + 2.0, 34.0, r.h - 4.0), '\u{E72C}', self.gen.is_some(), tr!("Sortear uma senha"), Act::Gen);
            }
        } else {
            self.left[i] = ui.field(p, r, '\0', hint, &f, on, Act::Field(i));
        }
    }

    fn draw_gate(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (pal, (w, h)) = (ui.pal, ui.size);
        let fresh = self.page == Page::Fresh;
        let x = (w - 360.0) / 2.0;
        let tall = if fresh { 420.0 } else { 330.0 };
        let mut y = ((h - tall) / 2.0).max(BAR + 6.0);
        p.fill(rect(w / 2.0 - 34.0, y, 68.0, 68.0), 22.0, pal.accent.alpha(0.16));
        p.icon('\u{E72E}', rect(w / 2.0 - 34.0, y, 68.0, 68.0), 28.0, pal.accent);
        y += 84.0;
        p.text(if fresh { tr!("Crie a senha mestra") } else { tr!("Cofre trancado") }, rect(0.0, y, w, 30.0), style(21.0, 700, pal.text, Align::Center));
        y += 32.0;
        let wrap = |p: &Painter, s: &str, y: f32, c: Color| {
            let t = p.height(s, 13.0, 450, 380.0).ceil();
            p.text(s, rect(w / 2.0 - 190.0, y, 380.0, t + 2.0), smooth_compose::TextStyle { wrap: true, ..style(13.0, 450, c, Align::Center) });
            t
        };
        if fresh {
            y += wrap(p, tr!("Só ela abre o cofre. Quem esquecer não tem como recuperar, então use uma frase que você não esqueça."), y, pal.dim) + 36.0;
            self.input(p, ui, rect(x, y, 360.0, 40.0), tr!("Senha mestra"), "", FRESH);
            y += 46.0;
            grade(p, rect(x + 4.0, y, 300.0, 16.0), false, &pal, &self.text(FRESH));
            y += 42.0;
            self.input(p, ui, rect(x, y, 360.0, 40.0), tr!("Outra vez"), "", AGAIN);
            y += 54.0;
            let ok = self.fits();
            ui.button(p, rect(x, y, 360.0, 40.0), if self.busy { tr!("Criando…") } else { tr!("Criar o cofre") }, if ok.is_ok() && !self.busy { Tone::Accent } else { Tone::Plain }, Act::Create);
            y += 48.0;
            if let Err(e) = ok {
                wrap(p, e, y, pal.warn);
            }
            ui.button(p, rect(x, y + 26.0, 360.0, 36.0), tr!("Já tenho um cofre guardado"), Tone::Plain, Act::Bring);
            return;
        }
        wrap(p, tr!("Tudo fica cifrado, só neste computador"), y, pal.dim);
        y += 40.0;
        self.input(p, ui, rect(x, y, 360.0, 40.0), "", tr!("Senha mestra"), MASTER);
        y += 52.0;
        let half = if self.hello { 176.0 } else { 360.0 };
        ui.button(p, rect(x, y, half, 40.0), if self.busy { tr!("Abrindo…") } else { tr!("Abrir") }, if self.busy { Tone::Plain } else { Tone::Accent }, Act::Unlock);
        if self.hello {
            ui.button(p, rect(x + 184.0, y, 176.0, 40.0), "Windows Hello", Tone::Plain, Act::Hello);
        }
        y += 54.0;
        if !self.wrong.is_empty() {
            y += wrap(p, &self.wrong, y, pal.warn) + 14.0;
            if safe::before(&self.file).exists() && self.wrong == tr!("O arquivo do cofre está estragado") {
                ui.button(p, rect(x, y, 360.0, 36.0), tr!("Usar a cópia de antes da última mudança"), Tone::Plain, Act::Before);
            }
        }
    }

    fn draw_view(&mut self, p: &mut Painter, ui: &mut Ui<Act>, c: Rect) {
        let pal = ui.pal;
        let Some(e) = self.one().cloned() else {
            let (g, t, s) = match (self.items.iter().any(|i| !i.gone), self.show) {
                _ if !self.fields[FIND].is_empty() => ('\u{E721}', tr!("Nada com esse nome"), ""),
                (_, 3) => ('\u{E74D}', tr!("Lixeira vazia"), ""),
                (true, 1) => ('\u{E734}', tr!("Nenhuma favorita"), ""),
                (true, 2) => ('\u{E73E}', tr!("Tudo certo"), tr!("Nenhuma senha fraca ou repetida")),
                _ => ('\u{E8D7}', tr!("Guarde a primeira senha"), tr!("Ou traga as que estão no navegador, em Ajustes")),
            };
            p.icon(g, rect(c.x, c.cy() - 76.0, c.w, 44.0), 34.0, pal.faint);
            p.text(t, rect(c.x, c.cy() - 22.0, c.w, 26.0), style(16.0, 650, pal.text, Align::Center));
            p.text(s, rect(c.x, c.cy() + 4.0, c.w, 20.0), style(13.0, 450, pal.dim, Align::Center));
            if g == '\u{E8D7}' {
                ui.button(p, rect(c.cx() - 80.0, c.cy() + 38.0, 160.0, 38.0), tr!("Guardar senha"), Tone::Accent, Act::New(Kind::Login));
            }
            return;
        };
        face(p, rect(c.x + 20.0, c.y + 18.0, 48.0, 48.0), &e);
        let mut x = c.right() - 14.0;
        let mut tool = |ui: &mut Ui<Act>, g, on, tip, a| {
            x -= 36.0;
            ui.icon(p, rect(x, c.y + 24.0, 34.0, 34.0), g, on, tip, a);
        };
        if e.gone {
            tool(ui, '\u{E74D}', false, tr!("Apagar de vez"), Act::Erase);
            tool(ui, '\u{E7A7}', false, tr!("Tirar da Lixeira"), Act::Back);
        } else {
            tool(ui, '\u{E712}', false, tr!("Mais"), Act::More);
            tool(ui, if e.star { '\u{E735}' } else { '\u{E734}' }, e.star, tr!("Favorita"), Act::Star);
            tool(ui, '\u{E70F}', false, tr!("Mudar"), Act::Edit);
        }
        let room = x - c.x - 90.0;
        p.text(&e.parts[NAME], rect(c.x + 80.0, c.y + 18.0, room, 27.0), style(19.0, 700, pal.text, Align::Left));
        let sub = match self.flaw(&e) {
            Some(f) => (if f == tr!("fraca") { tr!("Senha fraca") } else { tr!("Senha repetida") }.to_string(), pal.warn),
            None if e.kind == Kind::Login && !e.parts[PASS].is_empty() => (tr!("Senha trocada {}", ago(e.fresh)), pal.dim),
            None => (tr!("Mudou {}", ago(e.at)), pal.dim),
        };
        p.text(&sub.0, rect(c.x + 80.0, c.y + 45.0, room, 18.0), style(12.5, 450, sub.1, Align::Left));
        let mut y = c.y + 86.0;
        let names = labels(e.kind);
        for i in [USER, PASS, SITE, CODE] {
            if e.parts[i].is_empty() || names[i].is_empty() {
                continue;
            }
            p.fill(rect(c.x + 20.0, y, c.w - 40.0, 1.0), 0.0, pal.line);
            let r = rect(c.x + 20.0, y + 1.0, c.w - 40.0, 58.0);
            p.text(names[i], rect(r.x, r.y + 9.0, r.w - 120.0, 16.0), style(12.0, 500, pal.dim, Align::Left));
            let mut right = r.right() - 34.0;
            ui.icon(p, rect(right, r.y + 12.0, 34.0, 34.0), '\u{E8C8}', false, tr!("Copiar"), Act::Copy(i));
            let otp = if i == CODE && e.kind == Kind::Login { Some(Otp::read(&e.parts[CODE])) } else { None };
            if let Some(o) = &otp {
                let Some(o) = o else {
                    p.text(tr!("Este código não serve. Copie outra vez o do site."), rect(r.x, r.y + 27.0, right - r.x, 22.0), style(13.0, 500, pal.warn, Align::Left));
                    y += 59.0;
                    continue;
                };
                let (t, left) = (o.at(now()), o.every - now() % o.every);
                let (a, b) = t.split_at(t.len() / 2);
                p.text(&format!("{a} {b}"), rect(r.x, r.y + 25.0, 200.0, 26.0), style(20.0, 650, pal.accent, Align::Left));
                p.ring(right - 20.0, r.y + 29.0, 9.0, 2.6, left as f32 / o.every as f32, if left <= 5 { pal.warn } else { pal.accent }, pal.track);
                y += 59.0;
                continue;
            }
            let hide = secret(e.kind, i) && !self.seen[i];
            if secret(e.kind, i) {
                right -= 36.0;
                ui.icon(p, rect(right, r.y + 12.0, 34.0, 34.0), if hide { '\u{E7B3}' } else { '\u{ED1A}' }, false, if hide { tr!("Mostrar") } else { tr!("Esconder") }, Act::Eye(i));
            }
            if i == SITE && e.kind == Kind::Login && item::link(&e.parts[SITE]).is_some() {
                right -= 36.0;
                ui.icon(p, rect(right, r.y + 12.0, 34.0, 34.0), '\u{E8A7}', false, tr!("Abrir o site"), Act::Open);
            }
            let s = if hide { "••••••••••".to_string() } else { e.parts[i].clone() };
            p.text(&s, rect(r.x, r.y + 27.0, right - r.x - 10.0, 22.0), style(14.5, 550, pal.text, Align::Left));
            y += 59.0;
        }
        if !e.parts[NOTE].is_empty() && c.bottom() - y > 60.0 {
            p.fill(rect(c.x + 20.0, y, c.w - 40.0, 1.0), 0.0, pal.line);
            p.text(names[NOTE], rect(c.x + 20.0, y + 10.0, c.w - 120.0, 16.0), style(12.0, 500, pal.dim, Align::Left));
            ui.icon(p, rect(c.right() - 54.0, y + 4.0, 34.0, 30.0), '\u{E8C8}', false, tr!("Copiar"), Act::Copy(NOTE));
            let r = rect(c.x + 20.0, y + 36.0, c.w - 40.0, c.bottom() - y - 50.0);
            self.note.draw(p, &pal, r, &self.fields[FORM + NOTE], false);
        }
    }

    fn draw_edit(&mut self, p: &mut Painter, ui: &mut Ui<Act>, c: Rect) {
        let pal = ui.pal;
        let k = self.draft.kind;
        let names = labels(k);
        let (x, w) = (c.x + 20.0, c.w - 40.0);
        let mut y = c.y + 34.0;
        for i in [NAME, USER, PASS, SITE, CODE] {
            if names[i].is_empty() {
                continue;
            }
            // Num cartão, a validade e o código cabem na mesma linha.
            let half = (w - 12.0) / 2.0;
            let r = match (k, i) {
                (Kind::Card, SITE) => rect(x, y, half, 38.0),
                (Kind::Card, CODE) => rect(x + half + 12.0, y, half, 38.0),
                _ => rect(x, y, w, 38.0),
            };
            let hint = match (k, i) {
                (Kind::Login, SITE) => "exemplo.com",
                (Kind::Login, CODE) => tr!("O texto que o site mostra junto do QR code"),
                (Kind::Card, SITE) => "12/30",
                _ => "",
            };
            self.input(p, ui, r, names[i], hint, FORM + i);
            if (k, i) != (Kind::Card, SITE) {
                y += 62.0;
            }
            if (k, i) == (Kind::Login, PASS) {
                grade(p, rect(x, r.y - 21.0, w - 4.0, 16.0), true, &pal, &self.text(FORM + PASS));
                if let Some(g) = self.gen {
                    let q = rect(x, y - 16.0, w, 134.0);
                    p.fill(q, 14.0, pal.well);
                    p.stroke(q, 14.0, 1.0, pal.line);
                    p.text(&tr!("{} letras e sinais", g.long), rect(q.x + 16.0, q.y + 10.0, 170.0, 24.0), style(13.0, 600, pal.text, Align::Left));
                    self.slide = rect(q.x + 190.0, q.y + 10.0, q.w - 214.0, 24.0);
                    ui.slider(p, self.slide, (g.long as f32 - 8.0) / 56.0, Act::Long);
                    for (n, (t, on, a)) in [(tr!("Números"), g.digits, Act::Digits), (tr!("Sinais como ! e #"), g.signs, Act::Signs), (tr!("Sem parecidos, como 0 e O"), g.clear, Act::Clear)].into_iter().enumerate() {
                        let yy = q.y + 42.0 + n as f32 * 29.0;
                        p.text(t, rect(q.x + 16.0, yy, q.w - 90.0, 24.0), style(13.0, 450, pal.text, Align::Left));
                        ui.switch(p, q.right() - 60.0, yy, on, a);
                    }
                    y += 134.0 + 24.0;
                }
            }
        }
        let foot = c.bottom() - 54.0;
        if foot - y > 44.0 {
            p.text(names[NOTE], rect(x + 4.0, y - 20.0, w, 16.0), style(12.0, 500, pal.dim, Align::Left));
            let r = rect(x, y, w, foot - y - 14.0);
            let on = self.at == FORM + NOTE;
            p.fill(r, 11.0, pal.well);
            p.stroke(r, 11.0, if on { 1.4 } else { 1.0 }, if on { pal.accent.alpha(0.85) } else { pal.line });
            let caret = self.note.draw(p, &pal, r.inset(12.0, 8.0), &self.fields[FORM + NOTE], true);
            if on {
                ui.caret = caret;
            }
            ui.text(r, Act::Field(FORM + NOTE));
        }
        p.text(&self.wrong, rect(x, foot, w - 220.0, 38.0), style(13.0, 500, pal.warn, Align::Left));
        ui.button(p, rect(c.right() - 20.0 - 104.0, foot, 104.0, 38.0), tr!("Guardar"), Tone::Accent, Act::Save);
        ui.button(p, rect(c.right() - 20.0 - 216.0, foot, 104.0, 38.0), tr!("Cancelar"), Tone::Plain, Act::Cancel);
    }

    fn draw_settings(&mut self, p: &mut Painter, ui: &mut Ui<Act>, c: Rect) {
        let pal = ui.pal;
        p.text(tr!("Ajustes"), rect(c.x + 20.0, c.y + 16.0, c.w - 80.0, 28.0), style(19.0, 700, pal.text, Align::Left));
        ui.icon(p, rect(c.right() - 50.0, c.y + 14.0, 34.0, 34.0), '\u{E711}', false, tr!("Voltar"), Act::Cancel);
        let mut y = c.y + 56.0;
        let mut line = |p: &Painter, t: &str, s: &str, room: f32| {
            p.fill(rect(c.x + 20.0, y, c.w - 40.0, 1.0), 0.0, pal.line);
            p.text(t, rect(c.x + 20.0, y + 10.0, c.w - 40.0 - room, 20.0), style(13.5, 600, pal.text, Align::Left));
            p.text(s, rect(c.x + 20.0, y + 30.0, c.w - 40.0 - room, 18.0), style(12.0, 450, pal.dim, Align::Left));
            y += 61.0;
            rect(c.right() - 20.0, y - 61.0, 0.0, 61.0)
        };
        let r = line(p, tr!("Abrir com o Windows Hello"), if self.can_hello { tr!("Rosto, digital ou PIN. A senha mestra é pedida a cada 14 dias") } else { tr!("Este computador não tem, ou não está ligado no Windows") }, 60.0);
        ui.switch(p, r.x - 44.0, r.y + 19.0, self.hello, Act::UseHello);
        let r = line(p, tr!("Trancar sozinho"), tr!("Minutos sem usar"), 220.0);
        let n: Vec<String> = WAITS.iter().map(|m| m.to_string()).collect();
        let n: Vec<(&str, Act)> = n.iter().enumerate().map(|(i, s)| (s.as_str(), Act::Wait(i))).collect();
        ui.choice(p, rect(r.x - 200.0, r.y + 13.0, 200.0, 36.0), &n, self.wait);
        let r = line(p, tr!("Esconder em prints e gravações"), tr!("A janela não sai em capturas nem em telas compartilhadas"), 60.0);
        ui.switch(p, r.x - 44.0, r.y + 19.0, self.hide, Act::Hide);
        for (t, s, b, a) in [
            (tr!("Senha mestra"), tr!("O cofre inteiro é cifrado de novo"), tr!("Trocar"), Act::Change),
            (tr!("Cópia do cofre"), tr!("Cifrada. Guarde num pendrive ou em outro disco"), tr!("Guardar"), Act::Keep),
            (tr!("Trazer senhas"), tr!("O CSV do navegador ou de outro cofre"), tr!("Escolher"), Act::Import),
            (tr!("Levar as senhas"), tr!("Um CSV sem cifra nenhuma, que qualquer um lê"), tr!("Exportar"), Act::Export),
        ] {
            let r = line(p, t, s, 120.0);
            ui.button(p, rect(r.x - 104.0, r.y + 13.0, 104.0, 36.0), b, Tone::Plain, a);
        }
    }

    fn draw_ask(&mut self, p: &mut Painter, ui: &mut Ui<Act>, c: Rect) {
        let pal = ui.pal;
        let change = self.page == Page::Change;
        let (x, w) = (c.x + 20.0, (c.w - 40.0).min(400.0));
        p.text(if change { tr!("Trocar a senha mestra") } else { tr!("Exportar sem cifra") }, rect(x, c.y + 16.0, c.w - 80.0, 28.0), style(19.0, 700, pal.text, Align::Left));
        let s = if change { tr!("Cópias antigas do cofre continuam abrindo com a senha antiga.") } else { tr!("O arquivo mostra todas as senhas a quem abrir. Use e apague logo depois.") };
        let t = p.height(s, 13.0, 450, w);
        p.text(s, rect(x, c.y + 46.0, w, t + 2.0), smooth_compose::TextStyle { wrap: true, ..style(13.0, 450, pal.dim, Align::Left) });
        let mut y = c.y + 46.0 + t + 36.0;
        self.input(p, ui, rect(x, y, w, 40.0), if change { tr!("Senha mestra de agora") } else { tr!("Senha mestra") }, "", MASTER);
        y += 64.0;
        let mut ok = !self.fields[MASTER].is_empty();
        let mut why = self.wrong.clone();
        if change {
            self.input(p, ui, rect(x, y + 2.0, w, 40.0), tr!("Senha nova"), "", FRESH);
            grade(p, rect(x + 4.0, y + 47.0, w, 16.0), false, &pal, &self.text(FRESH));
            y += 88.0;
            self.input(p, ui, rect(x, y, w, 40.0), tr!("Outra vez"), "", AGAIN);
            y += 64.0;
            if let Err(e) = self.fits() {
                ok = false;
                if why.is_empty() {
                    why = e.into();
                }
            }
        }
        ui.button(p, rect(x, y - 8.0, 124.0, 40.0), if self.busy { tr!("Um momento…") } else if change { tr!("Trocar") } else { tr!("Exportar") }, if ok && !self.busy { Tone::Accent } else { Tone::Plain }, if change { Act::ChangeNow } else { Act::ExportNow });
        ui.button(p, rect(x + 132.0, y - 8.0, 104.0, 40.0), tr!("Cancelar"), Tone::Plain, Act::Cancel);
        let t = p.height(&why, 13.0, 500, w);
        p.text(&why, rect(x, y + 44.0, w, t + 2.0), smooth_compose::TextStyle { wrap: true, ..style(13.0, 500, pal.warn, Align::Left) });
    }

    fn done(&mut self, d: &mut Desk<Self>, r: Done) {
        self.busy = false;
        match r {
            Done::Made(Some(s)) => {
                if s.save(&self.file, &item::pack(&[]).0).is_err() {
                    self.wrong = tr!("Não foi possível gravar o cofre").into();
                    return d.say(tr!("Não foi possível gravar o cofre"));
                }
                self.typed = now();
                d.store();
                self.enter(d, s, vec![]);
            }
            Done::Made(None) => d.say(tr!("O Windows não conseguiu criar a chave")),
            Done::Opened(Ok((s, body)), typed) => match item::unpack(&body.0) {
                Some(v) => {
                    if typed {
                        self.typed = now();
                        d.store();
                    }
                    self.enter(d, s, v);
                }
                None => self.wrong = tr!("O arquivo do cofre está estragado").into(),
            },
            Done::Opened(Err(e), typed) => {
                self.wrong = match e {
                    Oops::Wrong => tr!("Esta não é a senha mestra"),
                    // A chave do Hello é de um cofre que já não é este.
                    Oops::Broken if !typed => {
                        self.hello = false;
                        hello::forget(&self.file);
                        tr!("O Windows Hello não abre mais este cofre. Use a senha mestra e ligue de novo em Ajustes.")
                    }
                    Oops::Broken => tr!("O arquivo do cofre está estragado"),
                    Oops::Disk => tr!("Não foi possível ler o arquivo do cofre"),
                }
                .into();
                self.at = MASTER;
                self.fields[MASTER].mark_all();
            }
            Done::Refused(n) => {
                self.at = MASTER;
                self.wrong = match n {
                    hello::No::Left => "",
                    hello::No::Missing => tr!("O Windows Hello não respondeu. Use a senha mestra."),
                    hello::No::Stale => {
                        self.hello = false;
                        hello::forget(&self.file);
                        tr!("O Windows Hello não abre mais este cofre. Use a senha mestra e ligue de novo em Ajustes.")
                    }
                }
                .into();
            }
            Done::Changed(Ok(s)) if self.open() => {
                let old = self.safe.replace(s);
                if !self.save(d) {
                    self.safe = old;
                    return;
                }
                // A cópia de antes ainda abriria com a senha antiga.
                if let Ok(b) = safe::read(&self.file) {
                    let _ = safe::write(&safe::before(&self.file), &b);
                }
                let had = std::mem::take(&mut self.hello);
                hello::forget(&self.file);
                self.typed = now();
                d.store();
                self.leave();
                self.page = Page::Settings;
                d.say(if had { tr!("Senha trocada. Ligue o Windows Hello outra vez.") } else { tr!("Senha mestra trocada") });
            }
            Done::Changed(Err(e)) => self.refuse(e),
            Done::Allowed(true) if self.open() => {
                self.leave();
                self.page = Page::Settings;
                let name = format!("{}.csv", tr!("Senhas"));
                d.modal(
                    move |h| pick::save(h, &[("CSV", "*.csv")], "csv", &name),
                    |s, d, p| {
                        if let Some(p) = p.filter(|_| s.open()) {
                            let ok = std::fs::write(&p, &item::export(&s.items).0).is_ok();
                            d.say(if ok { tr!("Exportado. Apague o arquivo assim que usar.") } else { tr!("Não foi possível gravar o arquivo") });
                        }
                        Ok(())
                    },
                );
            }
            Done::Allowed(false) => self.refuse(Oops::Wrong),
            Done::Enrolled(r) if self.open() => match r {
                Ok(()) => {
                    self.hello = true;
                    d.say(tr!("Da próxima vez, abra com o Windows Hello"));
                }
                Err(hello::No::Left) => {}
                Err(_) => d.say(tr!("O Windows Hello não está pronto neste computador")),
            },
            // Trancou enquanto a conta era feita.
            Done::Enrolled(_) => hello::forget(&self.file),
            Done::Changed(Ok(_)) | Done::Allowed(true) => {}
        }
    }
    fn refuse(&mut self, e: Oops) {
        self.wrong = if e == Oops::Wrong { tr!("Esta não é a senha mestra") } else { tr!("Não foi possível ler o arquivo do cofre") }.into();
        self.at = MASTER;
        self.fields[MASTER].mark_all();
    }
    fn bring(&mut self, d: &mut Desk<Self>, p: PathBuf) {
        let mut raw = match std::fs::metadata(&p).ok().filter(|m| m.len() < 32 << 20).and_then(|_| std::fs::read(&p).ok()) {
            Some(b) => Secret(b),
            None => return d.say(tr!("Não foi possível ler o arquivo")),
        };
        let found = item::import(&String::from_utf8_lossy(&raw.0), now());
        safe::wipe(&mut raw.0);
        let Some(v) = found.filter(|v| !v.is_empty()) else { return d.say(tr!("Não há senhas neste arquivo")) };
        let (all, mut n) = (v.len(), 0);
        let before = self.items.len();
        for mut i in v {
            let same = |o: &Entry| !o.gone && o.kind == i.kind && o.parts[USER] == i.parts[USER] && o.parts[PASS] == i.parts[PASS] && [CODE, NOTE].iter().all(|n| i.parts[*n].is_empty() || o.parts[*n] == i.parts[*n]) && item::host(&o.parts[SITE]) == item::host(&i.parts[SITE]) && (i.kind == Kind::Login || o.parts[NAME] == i.parts[NAME]);
            if !self.items.iter().any(same) {
                i.id = fresh_id();
                self.items.push(i);
                n += 1;
            }
        }
        if n > 0 && !self.save(d) {
            self.items.truncate(before);
            return;
        }
        (self.show, self.csv) = (0, Some(p));
        self.leave();
        let t = match n {
            0 => tr!("Nenhuma senha nova").to_string(),
            1 => tr!("1 senha guardada").to_string(),
            n => tr!("{} senhas guardadas", n),
        };
        let had = match all - n {
            0 => String::new(),
            1 => format!("{} ", tr!("1 já estava aqui.")),
            m => format!("{} ", tr!("{} já estavam aqui.", m)),
        };
        let _ = d.ask(t, had + tr!("O arquivo CSV continua no disco, com as senhas abertas para qualquer programa. Apagar agora, sem passar pela Lixeira?"), vec![Reply { text: tr!("Apagar o arquivo"), tone: Tone::Accent, act: Some(Act::Shred) }, Reply { text: tr!("Deixar"), tone: Tone::Plain, act: None }]);
    }
}
fn fresh_id() -> u64 {
    let mut b = [0; 8];
    safe::random(&mut b);
    u64::from_le_bytes(b)
}
fn ago(t: u64) -> String {
    match now().saturating_sub(t) / 86400 {
        0 => tr!("hoje").into(),
        1 => tr!("ontem").into(),
        n @ 2..=59 => tr!("há {} dias", n),
        n @ 60..=729 => tr!("há {} meses", n / 30),
        n => tr!("há {} anos", n / 365),
    }
}

impl Program for Pass {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothPass", name: "Senhas", folder: "Smooth Pass", icon: '\u{E8D7}', size: (940.0, 700.0), min: (780.0, 620.0) };
    fn new(d: &mut Desk<Self>) -> Result<Self> {
        let file = shell::folder(Self::ABOUT.folder).unwrap_or_default().join("cofre.smooth");
        let (tx, rx) = channel();
        let has = file.exists() || safe::before(&file).exists();
        let on = |k: &str, or: bool| d.saved(k).map_or(or, |s| s == "1");
        let hide = on("esconder", true);
        let mut s = Pass {
            page: if has { Page::Locked } else { Page::Fresh },
            safe: None,
            items: vec![],
            show: 0,
            list: vec![],
            sel: None,
            draft: Entry::default(),
            fields: Default::default(),
            left: [0.0; FIELDS],
            seen: [false; FIELDS],
            note: Area::default(),
            at: if has { MASTER } else { FRESH },
            held: false,
            gen: None,
            tx,
            rx,
            busy: false,
            wrong: String::new(),
            used: Instant::now(),
            wait: d.saved("trancar").and_then(|s| s.parse().ok()).filter(|i| *i < WAITS.len()).unwrap_or(1),
            hide,
            hello: hello::file(&file).exists(),
            can_hello: hello::ready(),
            typed: d.saved("mestra").and_then(|s| s.parse().ok()).unwrap_or(0),
            copied: None,
            csv: None,
            slide: rect(0.0, 0.0, 1.0, 1.0),
            file,
        };
        // Um cofre que sumiu no meio de uma troca ainda tem a cópia ao lado.
        if has && !s.file.exists() {
            let _ = safe::read(&safe::before(&s.file)).map(|b| safe::write(&s.file, &b));
        }
        win::accept(d.hwnd);
        win::guard(d.hwnd);
        if !cfg!(debug_assertions) {
            win::private(d.hwnd, hide);
        }
        if has && s.hello && now().saturating_sub(s.typed) > REMIND {
            s.wrong = tr!("Hoje é dia de digitar a senha mestra, para você não esquecer dela").into();
        } else if has && s.hello {
            s.by_hello(d);
        }
        Ok(s)
    }
    fn placed(&mut self, d: &mut Desk<Self>, _: bool) -> Result<()> {
        d.free = 130.0;
        Ok(())
    }
    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        if !self.open() {
            return self.draw_gate(p, ui);
        }
        let (pal, b) = (ui.pal, ui.bar);
        let y = b.cy() - 17.0;
        ui.icon(p, rect(b.right() - 36.0, y, 34.0, 34.0), '\u{E72E}', false, tr!("Trancar (Ctrl+L)"), Act::Lock);
        ui.icon(p, rect(b.right() - 74.0, y, 34.0, 34.0), '\u{E713}', matches!(self.page, Page::Settings | Page::Change | Page::Export), tr!("Ajustes"), Act::Settings);
        ui.icon(p, rect(b.right() - 112.0, y, 34.0, 34.0), '\u{E710}', false, tr!("Guardar mais uma (Ctrl+N)"), Act::Add);
        let f = self.fields[FIND].clone();
        self.left[FIND] = ui.field(p, rect(PAD, BAR + 4.0, LEFT, 38.0), '\u{E721}', tr!("Buscar"), &f, self.at == FIND, Act::Field(FIND));
        ui.choice(p, rect(PAD, BAR + 50.0, LEFT, 34.0), &[(tr!("Todas"), Act::Show(0)), (tr!("Favoritas"), Act::Show(1)), (tr!("Revisar"), Act::Show(2)), (tr!("Lixeira"), Act::Show(3))], self.show);
        let c = self.panel(ui.size);
        ui.card(p, c);
        match self.page {
            Page::Edit => self.draw_edit(p, ui, c),
            Page::Settings => self.draw_settings(p, ui, c),
            Page::Change | Page::Export => self.draw_ask(p, ui, c),
            _ => self.draw_view(p, ui, c),
        }
        if self.show == 3 && !self.list.is_empty() {
            let s = self.side(ui.size);
            p.fill(rect(s.x, s.bottom() - 40.0, s.w, 1.0), 0.0, pal.line);
            ui.button(p, rect(s.x, s.bottom() - 34.0, s.w, 34.0), tr!("Esvaziar a Lixeira"), Tone::Plain, Act::Empty);
        }
    }
    fn body(&mut self, size: (f32, f32)) -> Option<(Rect, f32)> {
        if !self.open() {
            return None;
        }
        let s = self.side(size);
        let foot = if self.show == 3 && !self.list.is_empty() { 44.0 } else { 0.0 };
        Some((rect(s.x, s.y, s.w, s.h - foot), self.list.len() as f32 * ROW + 4.0))
    }
    fn draw_body(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        for (n, id) in self.list.clone().into_iter().enumerate() {
            let r = rect(0.0, n as f32 * ROW, ui.size.0 - 8.0, ROW - 4.0);
            if !p.sees(r) {
                continue;
            }
            let Some(e) = self.get(id) else { continue };
            if self.sel == Some(id) {
                p.fill(r, 13.0, pal.raised);
            }
            face(p, rect(r.x + 9.0, r.y + 8.0, 36.0, 36.0), e);
            let flaw = self.flaw(e);
            let end = if let Some(f) = flaw {
                let w = p.measure(f, 11.0, 600) + 16.0;
                let q = rect(r.right() - w - 8.0, r.cy() - 10.0, w, 20.0);
                p.fill(q, 10.0, pal.warn.alpha(0.16));
                p.text(f, q, style(11.0, 600, pal.warn, Align::Center));
                w + 14.0
            } else if e.star {
                p.icon('\u{E735}', rect(r.right() - 28.0, r.y, 18.0, r.h), 11.0, pal.accent);
                30.0
            } else {
                8.0
            };
            let sub = match e.kind {
                Kind::Login if !e.parts[USER].is_empty() => e.parts[USER].clone(),
                Kind::Login => item::host(&e.parts[SITE]).unwrap_or_default(),
                Kind::Card => {
                    let n: Vec<char> = e.parts[PASS].chars().filter(char::is_ascii_digit).collect();
                    if n.len() < 8 { tr!("Cartão").into() } else { tr!("Cartão final {}", n[n.len() - 4..].iter().collect::<String>()) }
                }
                Kind::Note => tr!("Anotação").into(),
            };
            let w = r.w - 56.0 - end;
            let y = if sub.is_empty() { r.cy() - 10.0 } else { r.y + 7.0 };
            p.text(&e.parts[NAME], rect(r.x + 55.0, y, w, 20.0), style(13.5, 600, pal.text, Align::Left));
            p.text(&sub, rect(r.x + 55.0, r.y + 27.0, w, 17.0), style(12.0, 450, pal.dim, Align::Left));
            ui.hit(r, Act::Pick(id));
        }
    }
    fn drag(&mut self, d: &mut Desk<Self>, a: Act, at: (f32, f32), end: bool) -> Result<()> {
        self.used = Instant::now();
        match a {
            Act::Long => {
                let v = ((at.0 - self.slide.x) / self.slide.w).clamp(0.0, 1.0);
                if let Some(g) = &mut self.gen {
                    let long = 8 + (v * 56.0).round() as usize;
                    if long != g.long {
                        g.long = long;
                        self.roll();
                    }
                }
            }
            Act::Field(i) if !self.busy => {
                let n = if i == FORM + NOTE && self.page == Page::Edit {
                    self.note.at(at, &self.fields[i])
                } else {
                    let f = if self.hidden(i) { self.fields[i].dots() } else { self.fields[i].clone() };
                    d.gfx.shared.char_at(&f.string(), 13.0, 400, at.0 - self.left[i])
                };
                if self.held { self.fields[i].caret = n } else { self.fields[i].mark(n, n) }
                (self.at, self.held) = (i, !end);
            }
            _ => {}
        }
        d.paint();
        Ok(())
    }
    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        self.used = Instant::now();
        d.paint();
        // Mexer na lista no meio de uma edição guarda antes o que se escreveu.
        if self.page == Page::Edit && matches!(a, Act::Pick(_) | Act::Show(_) | Act::New(_) | Act::Settings) && self.dirty() {
            if !self.commit(d) {
                return Ok(());
            }
            d.say(tr!("O que você mudou foi guardado"));
        }
        match a {
            Act::Field(i) => self.at = i,
            Act::Eye(i) => self.seen[i] = !self.seen[i],
            Act::Create => {
                if self.fits().is_ok() {
                    let w = Secret(self.text(FRESH).into_bytes());
                    self.work(d, move || Done::Made(Safe::new(std::str::from_utf8(&w.0).unwrap_or(""))));
                }
            }
            Act::Bring => d.modal(
                |h| pick::open(h, &[(tr!("Cofre do Smooth"), "*.smooth;*.antes")]),
                |s, d, v| {
                    let Some(p) = v.into_iter().next() else { return Ok(()) };
                    if s.file.exists() {
                        return Ok(());
                    }
                    match safe::read(&p) {
                        Ok(b) if Safe::looks(&b) && safe::write(&s.file, &b).is_ok() => (s.page, s.at) = (Page::Locked, MASTER),
                        _ => d.say(tr!("Este arquivo não é um cofre")),
                    }
                    s.wipe_fields();
                    d.paint();
                    Ok(())
                },
            ),
            Act::Unlock => self.unlock(d),
            Act::Hello => self.by_hello(d),
            Act::Before => {
                // O estragado fica guardado ao lado, para o caso de alguém conseguir salvar algo dele.
                let _ = std::fs::copy(&self.file, self.file.with_extension("estragado"));
                if let Ok(b) = safe::read(&safe::before(&self.file)) {
                    if safe::write(&self.file, &b).is_ok() {
                        self.wrong = tr!("Pronto: digite a senha mestra").into();
                    }
                }
            }
            Act::Lock => self.lock(d),
            Act::Add => {
                let r = d.size.0 - 300.0;
                return d.menu((r, BAR - 6.0), &[row('\u{E8D7}', tr!("Senha"), "Ctrl+N", Act::New(Kind::Login)), row('\u{E8C7}', tr!("Cartão"), "", Act::New(Kind::Card)), row('\u{E70B}', tr!("Anotação"), "", Act::New(Kind::Note))]);
            }
            Act::New(k) if self.open() => self.edit(Entry { id: fresh_id(), kind: k, ..Default::default() }),
            Act::Pick(id) if self.open() => {
                self.leave();
                self.sel = Some(id);
                self.show_note();
            }
            Act::Show(i) if self.open() => {
                self.show = i;
                self.leave();
                d.jump(0.0);
            }
            Act::Edit => {
                if let Some(e) = self.one().filter(|e| !e.gone).cloned() {
                    self.edit(e);
                }
            }
            Act::Save => {
                self.commit(d);
            }
            Act::Cancel => {
                let back = matches!(self.page, Page::Change | Page::Export);
                self.leave();
                if back {
                    self.page = Page::Settings;
                }
            }
            Act::Star | Act::Trash | Act::Back => {
                let old = self.one().map(|e| (e.star, e.gone));
                self.change(|e| match a {
                    Act::Star => e.star = !e.star,
                    _ => e.gone = a == Act::Trash,
                });
                if !self.save(d) {
                    if let Some(o) = old {
                        self.change(|e| (e.star, e.gone) = o);
                    }
                    return Ok(());
                }
                if a == Act::Trash {
                    d.say(tr!("Na Lixeira do cofre, até você esvaziar"));
                }
                self.sort();
            }
            Act::More => {
                let old = self.one().is_some_and(|e| e.last().is_some());
                let mut v = vec![];
                if old {
                    v.push(row('\u{E81C}', tr!("Copiar a senha anterior"), "", Act::Old));
                }
                v.push(Row::Item(Item { icon: '\u{E74D}', text: tr!("Mover para a Lixeira"), keys: "Del", act: Act::Trash, on: true, red: true }));
                return d.menu((d.size.0 - 270.0, BAR + 66.0), &v);
            }
            Act::Old => {
                if let Some(s) = self.one().and_then(|e| e.last()) {
                    self.copy(d, s, true, tr!("Senha anterior copiada"));
                }
            }
            Act::Erase | Act::Empty => {
                let n = self.list.len();
                let one = a == Act::Erase;
                let t = if one || n == 1 { tr!("Apagar de vez?").to_string() } else { tr!("Apagar {} itens de vez?", n) };
                return d.ask(t, tr!("Não dá para trazer de volta."), vec![Reply { text: tr!("Apagar"), tone: Tone::Red, act: Some(if one { Act::EraseNow } else { Act::EmptyNow }) }, Reply { text: tr!("Cancelar"), tone: Tone::Plain, act: None }]);
            }
            Act::EraseNow | Act::EmptyNow => {
                let old = self.items.clone();
                let id = self.sel;
                self.items.retain(|i| !i.gone || a == Act::EraseNow && Some(i.id) != id);
                if !self.save(d) {
                    self.items = old;
                    return Ok(());
                }
                // A cópia ao lado ainda teria o que se quis apagar.
                if let Ok(b) = safe::read(&self.file) {
                    let _ = safe::write(&safe::before(&self.file), &b);
                }
                old.into_iter().for_each(|mut i| i.wipe());
                self.sort();
            }
            Act::Copy(i) => self.copy_part(d, i),
            Act::Open => {
                if let Some(u) = self.one().and_then(|e| item::link(&e.parts[SITE])) {
                    ops::browse(&u);
                }
            }
            Act::Gen => {
                self.gen = if self.gen.is_some() { None } else { Some(Recipe::default()) };
                self.at = FORM + PASS;
                self.roll();
            }
            Act::Digits | Act::Signs | Act::Clear => {
                if let Some(g) = &mut self.gen {
                    match a {
                        Act::Digits => g.digits = !g.digits,
                        Act::Signs => g.signs = !g.signs,
                        _ => g.clear = !g.clear,
                    }
                }
                self.roll();
            }
            Act::Long => {}
            Act::Settings if self.open() => {
                let on = self.page == Page::Settings;
                self.leave();
                if !on {
                    self.page = Page::Settings;
                }
            }
            Act::UseHello => {
                if self.hello {
                    hello::forget(&self.file);
                    self.hello = false;
                } else if !self.can_hello {
                    d.say(tr!("Ligue primeiro o Windows Hello nas Configurações do Windows"));
                } else if let Some(s) = &self.safe {
                    let (mut k, file) = (safe::new_key(), self.file.clone());
                    k.0.copy_from_slice(&s.key.0);
                    self.work(d, move || Done::Enrolled(hello::enroll(&file, &k)));
                }
            }
            Act::Wait(i) => {
                self.wait = i;
                d.store();
            }
            Act::Hide => {
                self.hide = !self.hide;
                if !cfg!(debug_assertions) {
                    win::private(d.hwnd, self.hide);
                }
                d.store();
            }
            Act::Change | Act::Export if self.open() => {
                self.leave();
                self.page = if a == Act::Change { Page::Change } else { Page::Export };
                self.at = MASTER;
            }
            Act::ChangeNow if self.fits().is_ok() && !self.fields[MASTER].is_empty() => {
                let (old, new, file) = (Secret(self.text(MASTER).into_bytes()), Secret(self.text(FRESH).into_bytes()), self.file.clone());
                self.work(d, move || {
                    let t = |s: &Secret| String::from_utf8_lossy(&s.0).into_owned();
                    Done::Changed(safe::read(&file).and_then(|b| Safe::open(&b, &t(&old))).and_then(|_| Safe::new(&t(&new)).ok_or(Oops::Broken)))
                });
            }
            Act::ExportNow if !self.fields[MASTER].is_empty() => {
                let (w, file) = (Secret(self.text(MASTER).into_bytes()), self.file.clone());
                self.work(d, move || Done::Allowed(safe::read(&file).and_then(|b| Safe::open(&b, std::str::from_utf8(&w.0).unwrap_or(""))).is_ok()));
            }
            Act::Keep => d.modal(
                |h| pick::save(h, &[(tr!("Cofre do Smooth"), "*.smooth")], "smooth", tr!("Cópia do cofre")),
                |s, d, p| {
                    if let Some(p) = p {
                        let ok = p != s.file && safe::read(&s.file).is_ok_and(|b| Safe::looks(&b) && safe::write(&p, &b).is_ok());
                        d.say(if ok { tr!("Cópia guardada. Ela abre com a mesma senha mestra.") } else { tr!("Não foi possível gravar o arquivo") });
                    }
                    Ok(())
                },
            ),
            Act::Import => d.modal(
                |h| pick::open(h, &[("CSV", "*.csv;*.txt")]),
                |s, d, v| {
                    if let Some(p) = v.into_iter().next().filter(|_| s.open()) {
                        s.bring(d, p);
                        d.paint();
                    }
                    Ok(())
                },
            ),
            Act::Shred => {
                if let Some(p) = self.csv.take() {
                    d.say(if std::fs::remove_file(&p).is_ok() { tr!("Arquivo apagado") } else { tr!("Não foi possível apagar. Apague você mesmo.") });
                }
            }
            _ => {}
        }
        Ok(())
    }
    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        match e {
            Ev::Timer(TICK) => {
                if self.used.elapsed() >= self.wait() {
                    self.lock(d);
                } else if self.page == Page::View && self.one().is_some_and(|e| e.kind == Kind::Login && !e.parts[CODE].is_empty()) {
                    d.paint();
                }
                return Ok(());
            }
            Ev::Timer(CLIP) => {
                self.forget(d);
                return Ok(());
            }
            Ev::Locked => {
                self.lock(d);
                return Ok(());
            }
            Ev::Wake => {
                while let Ok(r) = self.rx.try_recv() {
                    self.done(d, r);
                }
                d.paint();
                return Ok(());
            }
            // Um CSV solto na janela entra como em Trazer senhas.
            Ev::Drop => {
                let p = win::dropped().into_iter().find(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("csv")));
                if let Some(p) = p.filter(|_| self.open() && self.page != Page::Edit && !self.busy) {
                    self.used = Instant::now();
                    self.bring(d, p);
                    d.paint();
                }
                return Ok(());
            }
            Ev::Wheel(n, _, _) => {
                self.used = Instant::now();
                if self.open() && matches!(self.page, Page::View | Page::Edit) && self.note.wheel(n) {
                    d.paint();
                }
                return Ok(());
            }
            Ev::Key(_) | Ev::Char(_) | Ev::Down(..) | Ev::Double(..) => self.used = Instant::now(),
            _ => return Ok(()),
        }
        if self.busy {
            return Ok(());
        }
        let (ctrl, shift) = (win::held(VK_CONTROL), win::held(VK_SHIFT));
        let (order, at) = (self.order(), self.at);
        let multi = at == FORM + NOTE;
        let open = order.contains(&at);
        match e {
            Ev::Char(c) if open && !(ctrl && !win::held(VK_MENU)) && (!c.is_control() || c == '\r' && multi) => {
                self.fields[at].insert(&if c == '\r' { '\n' } else { c }.to_string());
                self.note.follow = multi;
                if at == FIND {
                    self.sort();
                    d.jump(0.0);
                }
                if self.page != Page::Locked || !self.wrong.is_empty() {
                    self.wrong.clear();
                }
            }
            Ev::Double(..) if open => self.fields[at].mark_all(),
            Ev::Key(k) => {
                let k = VIRTUAL_KEY(k);
                match k {
                    VK_L if ctrl && self.open() => self.lock(d),
                    VK_N if ctrl && self.open() => return self.act(d, Act::New(Kind::Login)),
                    VK_F if ctrl && self.open() => {
                        if self.page == Page::Edit && self.dirty() && !self.commit(d) {
                            return Ok(());
                        }
                        self.leave();
                        self.fields[FIND].mark_all();
                    }
                    VK_E if ctrl && self.page == Page::View => return self.act(d, Act::Edit),
                    VK_S if ctrl && self.page == Page::Edit => return self.act(d, Act::Save),
                    VK_ESCAPE => match self.page {
                        Page::View if !self.fields[FIND].is_empty() => {
                            self.fields[FIND].wipe();
                            self.sort();
                        }
                        Page::Edit if self.dirty() => {
                            return d.ask(tr!("Sair sem guardar?"), tr!("O que você escreveu se perde."), vec![Reply { text: tr!("Guardar"), tone: Tone::Accent, act: Some(Act::Save) }, Reply { text: tr!("Sair sem guardar"), tone: Tone::Plain, act: Some(Act::Cancel) }]);
                        }
                        Page::Edit | Page::Settings | Page::Change | Page::Export => return self.act(d, Act::Cancel),
                        _ => {}
                    },
                    VK_TAB if order.len() > 1 => {
                        let i = order.iter().position(|i| *i == at).unwrap_or(0);
                        self.at = order[(i + if shift { order.len() - 1 } else { 1 }) % order.len()];
                        if self.at == FORM + NOTE {
                            // Com o sorteio aberto, numa janela baixa, a anotação não cabe.
                            self.gen = None;
                        } else {
                            self.fields[self.at].mark_all();
                        }
                    }
                    VK_RETURN if !multi || ctrl => {
                        let next = order.iter().position(|i| *i == at).and_then(|i| order.get(i + 1)).copied();
                        return match self.page {
                            Page::Fresh if at == FRESH => {
                                self.at = AGAIN;
                                d.paint();
                                Ok(())
                            }
                            Page::Fresh => self.act(d, Act::Create),
                            Page::Locked => self.act(d, Act::Unlock),
                            Page::Edit => self.act(d, Act::Save),
                            Page::Change if next.is_some() => {
                                self.at = next.unwrap_or(MASTER);
                                d.paint();
                                Ok(())
                            }
                            Page::Change => self.act(d, Act::ChangeNow),
                            Page::Export => self.act(d, Act::ExportNow),
                            Page::View => self.act(d, Act::Edit),
                            _ => Ok(()),
                        };
                    }
                    VK_UP | VK_DOWN if self.page == Page::View => {
                        let i = self.sel.and_then(|s| self.list.iter().position(|x| *x == s)).unwrap_or(0);
                        let i = if k == VK_UP { i.saturating_sub(1) } else { (i + 1).min(self.list.len().saturating_sub(1)) };
                        if let Some(id) = self.list.get(i).copied() {
                            self.act(d, Act::Pick(id))?;
                            let (y, h) = (i as f32 * ROW, self.side(d.size).h);
                            let now = d.unrolled();
                            if y < now {
                                d.jump(y);
                            } else if y + ROW > now + h {
                                d.jump(y + ROW - h);
                            }
                        }
                    }
                    VK_DELETE if self.page == Page::View && self.fields[FIND].is_empty() && self.one().is_some_and(|e| !e.gone) => return self.act(d, Act::Trash),
                    VK_C if ctrl && self.page == Page::View && self.fields[FIND].marked().is_empty() => self.copy_part(d, PASS),
                    VK_B if ctrl && self.page == Page::View => self.copy_part(d, USER),
                    VK_T if ctrl && self.page == Page::View => self.copy_part(d, CODE),
                    _ if !open => return Ok(()),
                    VK_V if ctrl => {
                        let t = ops::text().unwrap_or_default();
                        let t: String = if multi { t.replace("\r\n", "\n").chars().filter(|c| *c == '\n' || *c == '\t' || !c.is_control()).take(50_000).collect() } else { t.trim_matches(['\r', '\n']).chars().filter(|c| !c.is_control()).take(2000).collect() };
                        self.fields[at].insert(&t);
                        self.note.follow = multi;
                        if at == FIND {
                            self.sort();
                        }
                    }
                    // O que está com bolinhas não se copia.
                    VK_C | VK_X if ctrl => {
                        let t = self.fields[at].marked();
                        if t.is_empty() || self.hidden(at) {
                            return Ok(());
                        }
                        self.copy(d, t, at != FIND, tr!("Copiado"));
                        if k == VK_X {
                            self.fields[at].insert("");
                        }
                    }
                    VK_UP | VK_DOWN | VK_HOME | VK_END if multi && !ctrl => self.note.step(&mut self.fields[at], k, shift),
                    _ => match self.fields[at].key(k, ctrl, shift) {
                        Did::Nothing => return Ok(()),
                        did => {
                            self.note.follow = multi;
                            if at == FIND && did == Did::Changed {
                                self.sort();
                                d.jump(0.0);
                            }
                        }
                    },
                }
            }
            _ => return Ok(()),
        }
        d.paint();
        Ok(())
    }
    fn closing(&mut self, d: &mut Desk<Self>) -> bool {
        self.lock(d);
        true
    }
    fn keep(&self) -> Vec<(&'static str, String)> {
        vec![("trancar", self.wait.to_string()), ("esconder", (self.hide as u8).to_string()), ("mestra", self.typed.to_string())]
    }
}

fn main() {
    // Um cofre só: duas cópias gravariam uma por cima da outra.
    if win::hand_over(Pass::ABOUT.class, None) {
        return;
    }
    shell::run::<Pass>();
}
