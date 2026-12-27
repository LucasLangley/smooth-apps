//! Teclas, atalhos e textos rápidos: troca teclas de lugar, abre coisas por atalho, escreve textos a
//! partir de abreviações, prende uma janela à frente e mantém o computador acordado.
#![windows_subsystem = "windows"]
mod awake;
mod book;
mod draw;
mod engine;
mod form;
mod hook;
mod key;
mod text;
mod wins;

use awake::Awake;
use book::{Book, Deed, Hot, Opened, Snip, Store, Swap};
use engine::To;
use form::Form;
use hook::{Machine, News, Plan, TEST};
use key::*;
use smooth_base::menu::{Item, Row};
use smooth_base::shell::{self, About, Desk, Program, Reply, Tone, Ui, MINE};
use smooth_base::win::{self, Ev};
use smooth_base::{boot, files, ops, pick, tr};
use smooth_compose::Painter;
use smooth_shapes::Rect;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use windows::core::Result;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::PostQuitMessage;

/// Pergunta ao gancho se está tudo bem.
const PULSE: usize = MINE;
/// Desiste de esperar uma tecla.
const GIVE_UP: usize = MINE + 1;
/// Conta o tempo acordado.
const MINUTE: usize = MINE + 2;

/// Os números dos atalhos no Windows.
const HOT_PIN: usize = 1;
const HOT_PANIC: usize = 2;
const HOT_BREAK: usize = 3;
const HOT_TRY: usize = 9;
const HOTS: usize = 100;

pub const SWAPS: usize = 0;
pub const HOTKEYS: usize = 1;
pub const SNIPS: usize = 2;
pub const PINS: usize = 3;
pub const AWAKE: usize = 4;

#[derive(Clone, Copy, PartialEq)]
pub enum Act {
    Tab(usize),
    New,
    Edit(usize),
    Toggle(usize),
    More(usize),
    Copy(usize),
    Drop(usize),
    Undo,
    /// A pergunta sobre a tecla que se perde foi aceita.
    Risk,
    Master,
    Boot,
    // O formulário.
    Listen(usize),
    Deaf,
    Keys(usize),
    Mod(u8),
    Pick(Key),
    Back,
    Off(bool),
    Scope(usize),
    Programs,
    Exe(usize),
    Deed(bool),
    File,
    Dir,
    Token(usize),
    Field(usize),
    Save,
    // A janela à frente.
    Pinning,
    Free(usize),
    FreeAll,
    // Acordado.
    Minutes(usize),
    Awake,
    Screen,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Page {
    List,
    Form,
    /// A lista de teclas, para este lugar.
    Keys(usize),
}
/// Os lugares que esperam uma tecla: quando apertar, o que fazer, e o atalho de prender.
pub const FROM: usize = 0;
pub const INTO: usize = 1;
pub const PIN: usize = 2;

pub struct App {
    book: Book,
    store: Store,
    /// O que a pessoa precisa saber até resolver.
    alarm: Option<String>,
    /// O aviso é de que o teclado não está sendo ouvido: some quando a pessoa tenta de novo.
    broken: bool,
    tab: usize,
    page: Page,
    /// A linha escolhida com o teclado.
    at: Option<usize>,
    form: Form,
    /// Que lugar espera uma tecla.
    ear: Option<usize>,
    /// Os Ctrl, Alt… escolhidos na lista de teclas.
    mods: u8,
    pending: Option<Book>,
    undo: Option<Book>,
    machine: Option<Machine>,
    news: Arc<Mutex<Vec<News>>>,
    /// Atalhos que o Windows não deu, porque outro programa já os tem.
    taken: Vec<usize>,
    pin_taken: bool,
    /// Quantos números de atalho foram pedidos.
    asked: Vec<usize>,
    pins: Vec<(isize, String)>,
    awake: Awake,
    minutes: usize,
    boot: bool,
    programs: Vec<String>,
}

/// O que um atalho abre: um endereço da internet, ou algo do computador.
fn address(s: &str) -> Option<String> {
    let low = s.to_lowercase();
    if low.starts_with("https://") || low.starts_with("http://") {
        return Some(s.into());
    }
    low.starts_with("www.").then(|| format!("https://{s}"))
}
fn path(s: &str) -> PathBuf {
    s.trim().trim_matches('"').into()
}
/// Se não abrir, chama `lost`. Em outra linha: um disco de rede desligado demora a responder.
fn open(s: &str, lost: impl FnOnce() + Send + 'static) {
    if TEST {
        return;
    }
    if let Some(u) = address(s.trim()) {
        return ops::browse(&u);
    }
    let p = path(s);
    std::thread::spawn(move || unsafe {
        use windows::Win32::System::Com::*;
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        if !files::open(&p) {
            lost();
        }
        CoUninitialize();
    });
}
/// Pede um atalho ao Windows. `false`: alguém já o tem.
fn ask(d: &Desk<App>, id: usize, c: Chord) -> bool {
    let m = [(CTRL, MOD_CONTROL), (SHIFT, MOD_SHIFT), (ALT, MOD_ALT), (WIN, MOD_WIN)].into_iter().filter(|m| c.mods & m.0 != 0).fold(MOD_NOREPEAT, |a, m| a | m.1);
    TEST || unsafe { RegisterHotKey(Some(d.hwnd), id as i32, m, (c.key & 0xff) as u32) }.is_ok()
}
fn unask(d: &Desk<App>, id: usize) {
    if !TEST {
        let _ = unsafe { UnregisterHotKey(Some(d.hwnd), id as i32) };
    }
}

impl App {
    /// Quantas linhas tem a lista à vista.
    fn rows(&self) -> usize {
        match self.tab {
            SWAPS => self.book.swaps.len(),
            HOTKEYS => self.book.hots.len(),
            SNIPS => self.book.snips.len(),
            _ => 0,
        }
    }
    /// Se há algo que precisa do programa aberto.
    fn busy(&self) -> bool {
        let b = &self.book;
        self.awake.on || !self.pins.is_empty() || b.on && (b.listens() || b.pinning || b.hots.iter().any(|h| h.on))
    }
    /// Põe o Windows de acordo com o que está pedido.
    fn sync(&mut self, d: &mut Desk<Self>) {
        for id in std::mem::take(&mut self.asked) {
            unask(d, id);
        }
        self.taken.clear();
        self.pin_taken = false;
        if self.book.on {
            let mut want = |c: Chord, id: usize| {
                let ok = ask(d, id, c);
                if ok {
                    self.asked.push(id);
                }
                ok
            };
            if self.book.pinning {
                self.pin_taken = !want(self.book.pin, HOT_PIN);
            }
            for (i, h) in self.book.hots.iter().enumerate().filter(|h| h.1.on) {
                if !want(h.keys, HOTS + i) {
                    self.taken.push(i);
                }
            }
            // Com o Ctrl apertado a tecla Pause muda de número. Vale também sem o gancho.
            for (id, k) in [(HOT_PANIC, PAUSE), (HOT_BREAK, BREAK)] {
                want(Chord::new(CTRL | ALT, k), id);
            }
        }
        if !self.book.listens() {
            self.quiet(d);
            return;
        }
        if !self.wake(d) {
            return;
        }
        if let Some(m) = &mut self.machine {
            let s = self.book.shorts();
            m.plan(Plan { rules: self.book.rules(), short: s.iter().map(|x| x.short.clone()).collect(), texts: s.into_iter().map(|x| x.text).collect() });
        }
    }
    /// Liga o gancho, se ainda não está.
    fn wake(&mut self, d: &mut Desk<Self>) -> bool {
        if self.machine.is_none() && !TEST {
            let (news, bell) = (self.news.clone(), d.bell());
            self.machine = Machine::start(move |n| {
                news.lock().unwrap_or_else(|e| e.into_inner()).push(n);
                bell();
            });
            match self.machine {
                Some(_) => d.timer(PULSE, 10_000),
                None => {
                    self.broken = true;
                    self.alarm = Some(tr!("O Windows não deixou escutar o teclado. As trocas e os textos não estão valendo.").into());
                }
            }
        }
        self.machine.is_some()
    }
    /// Sem nada que precise dele, o gancho não existe.
    fn quiet(&mut self, d: &Desk<Self>) {
        if self.machine.take().is_some() {
            d.stop(PULSE);
        }
    }
    fn tray(&self, d: &Desk<Self>) {
        let mut s = tr!("Teclas e atalhos").to_string();
        if !self.book.on {
            s = s + ": " + tr!("pausado");
        }
        if self.awake.on {
            s = s + "\n" + &self.awake_text();
        }
        win::tray(d.hwnd, Some(&s));
    }
    fn awake_text(&self) -> String {
        match self.awake.left(awake::secs()) {
            Some(m) => tr!("Acordado até {}", awake::clock(m)),
            None => tr!("Acordado até você desligar").into(),
        }
    }
    /// Guarda e põe para valer.
    fn commit(&mut self, d: &mut Desk<Self>, b: Book) {
        self.book = b;
        if !self.store.save(&self.book) {
            d.say(tr!("Não deu para gravar os ajustes: valem só até fechar"));
        }
        self.sync(d);
        self.tray(d);
        d.paint();
    }
    /// O mesmo, mas antes pergunta se uma tecla importante deixa de existir.
    fn propose(&mut self, d: &mut Desk<Self>, b: Book) -> Result<bool> {
        if b.stranded() {
            let s = tr!("Assim não sobra letra nenhuma, ou nenhum Ctrl, Alt e Win");
            self.form.wrong = s.into();
            d.say(s);
            return Ok(false);
        }
        let old = self.book.lost();
        let gone: Vec<String> = b.lost().into_iter().filter(|k| vital(*k) && !old.contains(k)).map(name).collect();
        if gone.is_empty() {
            self.commit(d, b);
            return Ok(true);
        }
        self.pending = Some(b);
        let r = vec![Reply { text: tr!("Ficar sem ela"), tone: Tone::Red, act: Some(Act::Risk) }, Reply { text: tr!("Cancelar"), tone: Tone::Plain, act: None }];
        d.ask(tr!("Ficar sem a tecla {}?", gone.join(", ")), tr!("Nenhuma outra tecla vai fazer o papel dela. Para voltar atrás, aperte Ctrl + Alt + Pause ou segure os dois Shift por 3 segundos: tudo é pausado."), r)?;
        Ok(false)
    }
    /// Pausa, ou volta. Pausar solta também as janelas presas e deixa o computador dormir.
    fn power(&mut self, d: &mut Desk<Self>, on: bool) {
        if on {
            if std::mem::take(&mut self.broken) {
                self.alarm = None;
            }
        } else {
            // O teclado volta ao normal antes de qualquer outra coisa.
            self.quiet(d);
            wins::free_all();
            self.pins = wins::pinned();
            self.sleep(d);
        }
        let b = Book { on, ..self.book.clone() };
        self.commit(d, b);
    }
    fn sleep(&mut self, d: &Desk<Self>) {
        (self.awake.on, self.awake.end) = (false, None);
        self.awake.apply();
        d.stop(MINUTE);
    }
    /// Desfaz tudo o que o programa mudou no Windows.
    fn off(&mut self, d: &mut Desk<Self>) {
        self.machine = None;
        for id in std::mem::take(&mut self.asked) {
            unask(d, id);
        }
        wins::free_all();
        self.sleep(d);
        win::tray(d.hwnd, None);
    }

    // ---- esperar uma tecla ----

    fn listen(&mut self, d: &mut Desk<Self>, slot: usize) {
        self.ear = Some(slot);
        self.form.wrong.clear();
        d.timer(GIVE_UP, 8000);
        if !TEST {
            if self.wake(d) {
                self.machine.iter().for_each(|m| m.listen(true));
            } else {
                self.deaf(d);
                d.say(tr!("O Windows não deixou escutar o teclado: escolha na lista"));
            }
        }
        d.paint();
    }
    fn deaf(&mut self, d: &mut Desk<Self>) {
        if self.ear.take().is_some() {
            d.stop(GIVE_UP);
            self.machine.iter().for_each(|m| m.listen(false));
            if !self.book.listens() {
                self.quiet(d);
            }
            d.paint();
        }
    }
    /// Uma tecla para um dos lugares, apertada ou escolhida na lista.
    fn give(&mut self, d: &mut Desk<Self>, slot: usize, c: Chord) {
        if slot != PIN {
            self.form.keys[slot] = Some(c);
            self.form.check(&self.book);
            self.form.busy = slot == FROM && self.tab == HOTKEYS && self.form.warn.is_none() && !self.vacant(d, c);
            return;
        }
        match book::hot_error(c).or_else(|| Book { pinning: false, ..self.book.clone() }.hot_taken(c, None)) {
            Some(e) => d.say(e),
            None => {
                let b = Book { pin: c, pinning: true, ..self.book.clone() };
                self.commit(d, b);
            }
        }
    }
    /// Se o Windows daria este atalho a nós.
    fn vacant(&self, d: &Desk<Self>, c: Chord) -> bool {
        let mine = self.book.pinning && self.book.pin == c || self.book.hots.iter().any(|h| h.keys == c);
        if mine || book::hot_error(c).is_some() {
            return true;
        }
        let ok = ask(d, HOT_TRY, c);
        if ok {
            unask(d, HOT_TRY);
        }
        ok
    }
    fn go(&mut self, d: &mut Desk<Self>, p: Page) {
        self.deaf(d);
        self.page = p;
        d.jump(0.0);
        d.paint();
    }
    fn tab(&mut self, d: &mut Desk<Self>, i: usize) {
        (self.tab, self.at) = (i, None);
        self.pins = wins::pinned();
        self.go(d, Page::List);
    }
    /// Lê o formulário e guarda. Devolve se deu certo.
    fn save(&mut self, d: &mut Desk<Self>) -> Result<()> {
        let mut b = self.book.clone();
        let f = &self.form;
        let r = match self.tab {
            SWAPS => f.swap(&b).map(|x| put(&mut b.swaps, f.but, x)),
            HOTKEYS => f.hot(&b).map(|x| put(&mut b.hots, f.but, x)),
            _ => f.snip(&b).map(|x| put(&mut b.snips, f.but, x)),
        };
        match r {
            Err(e) => self.form.wrong = e,
            Ok(i) => {
                if self.propose(d, b)? {
                    self.at = Some(i);
                    self.go(d, Page::List);
                }
            }
        }
        d.paint();
        Ok(())
    }
    fn toggle(&mut self, d: &mut Desk<Self>, i: usize) -> Result<()> {
        let mut b = self.book.clone();
        let bad = match self.tab {
            SWAPS => {
                b.swaps[i].on ^= true;
                if b.swaps[i].on { b.swap_error(&b.swaps[i].rule, Some(i)) } else { None }
            }
            HOTKEYS => {
                b.hots[i].on ^= true;
                if b.hots[i].on { b.hot_taken(b.hots[i].keys, Some(i)) } else { None }
            }
            _ => {
                b.snips[i].on ^= true;
                None
            }
        };
        match bad {
            Some(e) => d.say(e),
            None => {
                self.propose(d, b)?;
            }
        }
        Ok(())
    }
    fn heard(&mut self, d: &mut Desk<Self>) {
        let v = std::mem::take(&mut *self.news.lock().unwrap_or_else(|e| e.into_inner()));
        for n in v {
            match n {
                News::Panic => self.panic(d),
                News::Lost(s) => win::note(d.hwnd, tr!("Não achei o que este atalho abre"), &s),
                News::Heard(c) => {
                    if let Some(s) = self.ear {
                        self.deaf(d);
                        self.give(d, s, c);
                    }
                }
            }
        }
    }
    fn panic(&mut self, d: &mut Desk<Self>) {
        if self.book.on {
            self.deaf(d);
            self.power(d, false);
            d.say(tr!("Tudo pausado: o teclado voltou ao normal"));
            win::note(d.hwnd, tr!("Tudo pausado"), tr!("O teclado voltou ao normal. Clique aqui para abrir as Teclas e atalhos."));
        }
    }
    fn hot(&mut self, d: &mut Desk<Self>, id: usize) {
        match id {
            HOT_PIN => {
                let did = wins::toggle(d.theme.pal.accent);
                self.pins = wins::pinned();
                let (a, b) = match did {
                    // O contorno já diz.
                    wins::Did::Pinned(_) | wins::Did::Freed(_) => return d.paint(),
                    wins::Did::Already(n) => (tr!("Esta janela já fica à frente").to_string(), n),
                    wins::Did::Refused => (tr!("Esta janela não pode ficar à frente").to_string(), tr!("Pode ser um programa aberto como administrador.").to_string()),
                };
                win::note(d.hwnd, &a, &b);
            }
            HOT_PANIC | HOT_BREAK => self.panic(d),
            _ => match self.book.hots.get(id.wrapping_sub(HOTS)).map(|h| h.deed.clone()) {
                Some(Deed::Open(p)) => {
                    let (news, bell, s) = (self.news.clone(), d.bell(), p.clone());
                    open(&p, move || {
                        news.lock().unwrap_or_else(|e| e.into_inner()).push(News::Lost(s));
                        bell();
                    });
                }
                Some(Deed::Write(s)) => hook::write(s),
                None => {}
            },
        }
    }
    fn show(&mut self, d: &mut Desk<Self>) {
        win::show(d.hwnd);
        self.pins = wins::pinned();
        d.paint();
    }
    fn stay_awake(&mut self, d: &mut Desk<Self>, on: bool) {
        if on {
            self.awake.start(awake::TIMES[self.minutes], awake::secs());
            self.awake.apply();
            d.timer(MINUTE, 10_000);
        } else {
            self.sleep(d);
        }
        self.tray(d);
        d.store();
        d.paint();
    }
}
/// Troca a que se editava, ou acrescenta no fim.
fn put<T>(v: &mut Vec<T>, but: Option<usize>, x: T) -> usize {
    match but.filter(|i| *i < v.len()) {
        Some(i) => {
            v[i] = x;
            i
        }
        None => {
            v.push(x);
            v.len() - 1
        }
    }
}

impl Program for App {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothRemap", name: "Teclas e atalhos", folder: if cfg!(debug_assertions) { "Smooth Remap Teste" } else { "Smooth Remap" }, icon: '\u{E765}', size: (940.0, 660.0), min: (620.0, 460.0) };

    fn new(d: &mut Desk<Self>) -> Result<Self> {
        let dir = shell::folder(Self::ABOUT.folder).unwrap_or_default();
        let (store, mut book, how) = Store::open(&dir);
        if TEST && std::env::args().any(|a| a == "--exemplo") {
            book = sample();
        }
        let alarm = match how {
            Opened::Fine => None,
            Opened::Kept(p) => Some(tr!("Uma parte dos ajustes não pôde ser lida. O arquivo de antes ficou guardado como {}.", p.file_name().unwrap_or_default().to_string_lossy())),
            Opened::Shut => Some(tr!("Os ajustes não puderam ser lidos, e o arquivo foi deixado como está. O que mudar agora vale só até fechar.").into()),
        };
        let quiet = std::env::args().any(|a| a == boot::QUIET);
        d.late = quiet;
        let screen = d.saved("tela_acordada") == Some("1");
        let mut a = App {
            book,
            store,
            alarm,
            broken: false,
            tab: 0,
            page: Page::List,
            at: None,
            form: Form::default(),
            ear: None,
            mods: 0,
            pending: None,
            undo: None,
            machine: None,
            news: Arc::default(),
            taken: vec![],
            pin_taken: false,
            asked: vec![],
            pins: wins::pinned(),
            awake: Awake { screen, ..Awake::default() },
            minutes: d.saved("tempo_acordado").and_then(|s| s.parse().ok()).filter(|i| *i < awake::TIMES.len()).unwrap_or(1),
            boot: boot::on(Self::ABOUT.folder),
            programs: vec![],
        };
        if !TEST {
            win::guard(d.hwnd);
        }
        a.sync(d);
        a.tray(d);
        Ok(a)
    }
    fn keep(&self) -> Vec<(&'static str, String)> {
        vec![("tela_acordada", (self.awake.screen as u8).to_string()), ("tempo_acordado", self.minutes.to_string())]
    }
    fn closing(&mut self, d: &mut Desk<Self>) -> bool {
        self.deaf(d);
        if TEST || win::leaving() || !self.busy() {
            self.off(d);
            return true;
        }
        // Fechar a janela só a esconde: as trocas continuam valendo.
        win::hide(d.hwnd);
        false
    }
    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        self.draw_side(p, ui);
        self.draw_main(p, ui);
    }
    fn body(&mut self, size: (f32, f32)) -> Option<(Rect, f32)> {
        self.view(size)
    }
    fn draw_body(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        self.draw_view(p, ui);
    }
    fn drag(&mut self, d: &mut Desk<Self>, a: Act, at: (f32, f32), end: bool) -> Result<()> {
        if let Act::Field(n) = a {
            self.deaf(d);
            self.form.drag(d, n, at, end);
            d.paint();
        }
        Ok(())
    }
    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        // Qualquer outro clique desiste de esperar a tecla.
        self.deaf(d);
        d.paint();
        match a {
            Act::Tab(i) => self.tab(d, i),
            Act::New => {
                if self.rows() >= book::MOST {
                    d.say(tr!("Cabem {}; apague uma antes", book::MOST));
                    return Ok(());
                }
                self.form = Form::new(self.tab);
                self.go(d, Page::Form);
            }
            Act::Edit(i) => {
                self.form = match self.tab {
                    SWAPS => Form::of_swap(i, &self.book.swaps[i]),
                    HOTKEYS => Form::of_hot(i, &self.book.hots[i]),
                    _ => Form::of_snip(i, &self.book.snips[i]),
                };
                self.form.check(&self.book);
                self.at = Some(i);
                self.go(d, Page::Form);
            }
            Act::Toggle(i) => return self.toggle(d, i),
            Act::More(i) => {
                let item = |icon, text, keys, red, act| Row::Item(Item { icon, text, keys, on: true, red, act });
                let at = d.mouse.unwrap_or_default();
                let mut v = vec![item('\u{E70F}', tr!("Mudar"), "Enter", false, Act::Edit(i))];
                if self.tab == SNIPS {
                    v.push(item('\u{E8C8}', tr!("Copiar o texto"), "Ctrl+C", false, Act::Copy(i)));
                }
                v.extend([Row::Line, item('\u{E74D}', tr!("Apagar"), "Del", true, Act::Drop(i))]);
                return d.menu(at, &v);
            }
            Act::Copy(i) => {
                if ops::put_text(d.hwnd, &self.book.snips[i].text).is_ok() {
                    d.say(tr!("Copiado"));
                }
            }
            Act::Drop(i) => {
                let mut b = self.book.clone();
                match self.tab {
                    SWAPS => drop(b.swaps.remove(i)),
                    HOTKEYS => drop(b.hots.remove(i)),
                    _ => drop(b.snips.remove(i)),
                }
                self.undo = Some(self.book.clone());
                self.commit(d, b);
                self.at = self.rows().checked_sub(1).map(|n| i.min(n));
                d.say(tr!("Apagado. Ctrl+Z traz de volta"));
            }
            Act::Undo => {
                if let Some(b) = self.undo.take() {
                    // A pausa de agora continua.
                    let b = Book { on: self.book.on, ..b };
                    self.commit(d, b);
                    d.say(tr!("De volta"));
                }
            }
            Act::Risk => {
                if let Some(b) = self.pending.take() {
                    self.commit(d, b);
                    self.go(d, Page::List);
                }
            }
            Act::Master => {
                let on = !self.book.on;
                self.power(d, on);
            }
            Act::Boot => {
                if boot::set(Self::ABOUT.folder, !self.boot) {
                    self.boot = !self.boot;
                } else {
                    d.say(tr!("O Windows não deixou mudar isto"));
                }
            }
            Act::Listen(s) => self.listen(d, s),
            Act::Deaf => {}
            Act::Keys(s) => {
                self.mods = if s == PIN { self.book.pin.mods } else { self.form.keys[s].map_or(0, |c| c.mods) };
                self.go(d, Page::Keys(s));
            }
            Act::Mod(m) => self.mods ^= m,
            Act::Pick(k) => {
                if let Page::Keys(s) = self.page {
                    self.go(d, if s == PIN { Page::List } else { Page::Form });
                    let mods = if bit(k) != 0 { 0 } else { self.mods };
                    self.give(d, s, Chord::new(mods, k));
                }
            }
            Act::Back => {
                let to = if matches!(self.page, Page::Keys(FROM | INTO)) { Page::Form } else { Page::List };
                self.go(d, to);
            }
            Act::Off(on) => {
                self.form.off = on;
                self.form.check(&self.book);
            }
            Act::Scope(i) => {
                self.form.scope = i;
                self.form.wrong.clear();
                if i > 0 {
                    self.form.focus = form::EXE;
                }
            }
            Act::Programs => {
                self.programs = wins::programs();
                // O menu mostra nomes que vivem até o programa fechar; por isso não se repetem.
                let v: Vec<Row<Act>> = self.programs.iter().take(10).enumerate().map(|(i, s)| Row::Item(Item { icon: '\u{ECAA}', text: forever(s), keys: "", on: true, red: false, act: Act::Exe(i) })).collect();
                if v.is_empty() {
                    d.say(tr!("Nenhum programa aberto"));
                    return Ok(());
                }
                return d.menu(d.mouse.unwrap_or_default(), &v);
            }
            Act::Exe(i) => {
                if let Some(s) = self.programs.get(i).cloned() {
                    self.form.add_exe(&s);
                }
            }
            Act::Deed(write) => {
                self.form.write = write;
                self.form.wrong.clear();
                self.form.focus = if write { form::BODY } else { form::PATH };
            }
            Act::File => d.modal(|h| pick::open(h, &[("Todos os arquivos", "*.*")]).into_iter().next(), |a: &mut App, d, p| a.picked(d, p)),
            Act::Dir => d.modal(pick::dir, |a: &mut App, d, p| a.picked(d, p)),
            Act::Token(i) => self.form.token(i),
            Act::Field(_) => {}
            Act::Save => return self.save(d),
            Act::Pinning => {
                let b = Book { pinning: !self.book.pinning, ..self.book.clone() };
                match b.pinning.then(|| self.book.hot_taken(b.pin, None)).flatten() {
                    Some(e) => d.say(e),
                    None => self.commit(d, b),
                }
            }
            Act::Free(i) => {
                if let Some(p) = self.pins.get(i) {
                    wins::free(p.0);
                    self.pins.remove(i);
                }
            }
            Act::FreeAll => {
                wins::free_all();
                self.pins.clear();
            }
            Act::Minutes(i) => {
                self.minutes = i;
                if self.awake.on {
                    self.stay_awake(d, true);
                }
                d.store();
            }
            Act::Awake => self.stay_awake(d, !self.awake.on),
            Act::Screen => {
                self.awake.screen ^= true;
                self.awake.apply();
                d.store();
            }
        }
        Ok(())
    }
    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        match e {
            Ev::Wake => self.heard(d),
            Ev::Hot(id) => self.hot(d, id),
            Ev::Timer(GIVE_UP) => self.deaf(d),
            Ev::Timer(PULSE) => {
                self.tray(d);
                if self.machine.as_ref().is_some_and(|m| !m.alive()) {
                    // Travou: solta o que estava apertado e para, em vez de insistir.
                    self.panic(d);
                    self.broken = true;
                    self.alarm = Some(tr!("A escuta do teclado parou de responder e foi desligada.").into());
                    d.paint();
                }
            }
            Ev::Timer(MINUTE) => {
                if self.awake.over(awake::secs()) {
                    self.sleep(d);
                    win::note(d.hwnd, tr!("Acabou o tempo acordado"), tr!("O computador volta a dormir como sempre."));
                }
                self.tray(d);
                d.paint();
            }
            // Com a tela trancada as teclas sobem sem que ninguém veja.
            Ev::Locked => self.machine.iter().for_each(|m| m.reset()),
            Ev::Active(on) => {
                if on {
                    self.pins = wins::pinned();
                } else {
                    self.deaf(d);
                }
                d.paint();
            }
            Ev::Drop => {
                win::dropped();
                self.show(d);
            }
            Ev::Tray(false) => self.show(d),
            Ev::Tray(true) => {
                let (power, awake) = (if self.book.on { tr!("Pausar") } else { tr!("Voltar a valer") }, if self.awake.on { tr!("Deixar o computador dormir") } else { tr!("Manter acordado") });
                d.modal(move |h| win::tray_menu(h, &[tr!("Abrir as Teclas e atalhos"), power, awake, tr!("Sair")]), |a: &mut App, d, i| {
                    match i {
                        Some(0) => a.show(d),
                        Some(1) => {
                            let on = !a.book.on;
                            a.power(d, on);
                        }
                        Some(2) => a.stay_awake(d, !a.awake.on),
                        Some(_) => {
                            a.off(d);
                            unsafe { PostQuitMessage(0) };
                        }
                        None => {}
                    }
                    Ok(())
                });
            }
            Ev::Menu(x, y) if self.page == Page::List && self.tab < PINS => {
                if let Some(i) = self.row_at(d, (x as f32 / d.k, y as f32 / d.k)) {
                    self.at = Some(i);
                    return self.act(d, Act::More(i));
                }
            }
            Ev::Wheel(n, x, y) if self.page == Page::Form => {
                if self.form.wheel(n, (x as f32 / d.k, y as f32 / d.k)) {
                    d.paint();
                }
            }
            Ev::Double(..) if self.page == Page::Form => {
                self.form.fields[self.form.focus].mark_all();
                d.paint();
            }
            Ev::Char(c) if self.ear.is_none() && self.page == Page::Form && !(win::held(VK_CONTROL) && !win::held(VK_MENU)) => {
                if !c.is_control() {
                    self.form.write(&c.to_string());
                    d.paint();
                }
            }
            Ev::Key(k) => return self.typed(d, VIRTUAL_KEY(k)),
            _ => {}
        }
        Ok(())
    }
}
/// Um nome para o menu, que pede textos que não acabam. Cada um é guardado uma vez só.
fn forever(s: &str) -> &'static str {
    static ALL: Mutex<Vec<&'static str>> = Mutex::new(vec![]);
    let mut v = ALL.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(x) = v.iter().find(|x| **x == s) {
        return x;
    }
    let x: &'static str = Box::leak(s.to_string().into_boxed_str());
    v.push(x);
    x
}

impl App {
    fn picked(&mut self, d: &mut Desk<Self>, p: Option<PathBuf>) -> Result<()> {
        if let Some(p) = p {
            self.form.set_path(&p.to_string_lossy());
            d.paint();
        }
        Ok(())
    }
    fn typed(&mut self, d: &mut Desk<Self>, k: VIRTUAL_KEY) -> Result<()> {
        let (ctrl, shift) = (win::held(VK_CONTROL), win::held(VK_SHIFT));
        if let Some(s) = self.ear {
            // Na versão de teste não há gancho: vale a tecla que chegou à janela.
            if TEST {
                self.deaf(d);
                let c = match k {
                    VK_SHIFT => LSHIFT,
                    VK_CONTROL => LCTRL,
                    VK_MENU => LALT,
                    k => k.0,
                };
                let mods = if bit(c) != 0 { 0 } else { ctrl as u8 * CTRL | shift as u8 * SHIFT | if s == FROM && self.tab == SWAPS { 0 } else { std::env::args().any(|a| a == "--ctrl-alt") as u8 * (CTRL | ALT) } };
                self.give(d, s, Chord::new(mods, c));
                d.paint();
            }
            return Ok(());
        }
        if ctrl && k == VK_TAB {
            let n = if shift { self.tab + 4 } else { self.tab + 1 } % 5;
            self.tab(d, n);
            return Ok(());
        }
        if self.page != Page::List {
            return match k {
                VK_ESCAPE => self.act(d, Act::Back),
                _ if self.page != Page::Form => Ok(()),
                VK_S if ctrl => self.save(d),
                VK_RETURN if ctrl || !self.form.multi() => self.save(d),
                VK_RETURN => {
                    self.form.write("\n");
                    d.paint();
                    Ok(())
                }
                VK_V if ctrl => {
                    self.form.write(&ops::text().unwrap_or_default());
                    d.paint();
                    Ok(())
                }
                VK_C | VK_X if ctrl => {
                    let t = self.form.fields[self.form.focus].marked();
                    if !t.is_empty() && ops::put_text(d.hwnd, &t).is_ok() && k == VK_X {
                        self.form.write("");
                    }
                    d.paint();
                    Ok(())
                }
                _ => {
                    self.form.key(k, ctrl, shift);
                    d.paint();
                    Ok(())
                }
            };
        }
        let n = self.rows();
        match k {
            VK_1 | VK_2 | VK_3 | VK_4 | VK_5 if ctrl => self.tab(d, (k.0 - VK_1.0) as usize),
            VK_N if ctrl && self.tab < PINS => return self.act(d, Act::New),
            VK_Z if ctrl => return self.act(d, Act::Undo),
            VK_UP | VK_DOWN if n > 0 => {
                let i = match self.at {
                    None => if k == VK_UP { n - 1 } else { 0 },
                    Some(i) if k == VK_UP => i.saturating_sub(1),
                    Some(i) => (i + 1).min(n - 1),
                };
                self.at = Some(i);
                return self.reveal(d, i);
            }
            VK_ESCAPE if self.at.is_some() => {
                self.at = None;
                d.paint();
            }
            VK_ESCAPE => d.quit(),
            VK_SPACE | VK_RETURN if self.tab == AWAKE => return self.act(d, Act::Awake),
            _ => {
                let Some(i) = self.at.filter(|i| *i < n) else { return Ok(()) };
                match k {
                    VK_RETURN | VK_F2 => return self.act(d, Act::Edit(i)),
                    VK_SPACE => return self.act(d, Act::Toggle(i)),
                    VK_DELETE => return self.act(d, Act::Drop(i)),
                    VK_C if ctrl && self.tab == SNIPS => return self.act(d, Act::Copy(i)),
                    _ => {}
                }
            }
        }
        Ok(())
    }
}

/// Para as fotos: nada do computador de ninguém.
fn sample() -> Book {
    let c = |s: &str| Chord::read(s).unwrap_or_default();
    let swap = |on, a: &str, b: Option<&str>, scope| Swap { on, rule: engine::Rule { from: c(a), to: b.map_or(To::Off, |b| To::Press(c(b))), scope } };
    use engine::Scope::*;
    Book {
        swaps: vec![
            swap(true, "CapsLock", Some("Esc"), All),
            swap(true, "Ctrl+Alt+J", Some("Baixo"), Only(vec!["editor.exe".into()])),
            swap(true, "WinEsq", None, Only(vec!["jogo.exe".into(), "outrojogo.exe".into()])),
            swap(false, "F1", Some("Ctrl+Shift+Esc"), Except(vec!["editor.exe".into()])),
        ],
        hots: vec![
            Hot { on: true, keys: c("Ctrl+Alt+D"), deed: Deed::Open("C:\\Documentos".into()) },
            Hot { on: true, keys: c("Ctrl+Alt+W"), deed: Deed::Open("https://pt.wikipedia.org".into()) },
            Hot { on: false, keys: c("Ctrl+Alt+E"), deed: Deed::Write("Rua das Flores, 100\nCentro".into()) },
        ],
        snips: vec![
            Snip { on: true, short: ";fim".into(), text: "Obrigado pelo contato.\n\nAté logo,\nEquipe Exemplo".into() },
            Snip { on: true, short: ";hoje".into(), text: "{data}, {hora}".into() },
            Snip { on: true, short: ";ola".into(), text: "Olá, {cursor}! Tudo bem?".into() },
        ],
        ..Book::default()
    }
}

fn main() {
    if win::hand_over(App::ABOUT.class, None) {
        return;
    }
    hook::guard();
    shell::run::<App>();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    #[test]
    fn enderecos_e_caminhos() {
        assert_eq!(address("www.exemplo.org").as_deref(), Some("https://www.exemplo.org"));
        assert_eq!(address("HTTPS://exemplo.org").as_deref(), Some("HTTPS://exemplo.org"));
        // Outros começos podem mandar um programa fazer coisas: são só caminhos.
        for s in ["file:///c:/x", "ms-settings:", "C:\\x.exe", "javascript:1"] {
            assert_eq!(address(s), None);
        }
        assert_eq!(path(" \"C:\\Um lugar\\x.exe\" "), Path::new("C:\\Um lugar\\x.exe"));
    }
    #[test]
    fn exemplo_se_guarda() {
        let b = sample();
        assert_eq!(Book::read(&b.text()), Some((b, true)));
    }
    #[test]
    fn troca_ou_acrescenta() {
        let mut v = vec![1, 2];
        assert_eq!((put(&mut v, Some(0), 9), put(&mut v, None, 8), put(&mut v, Some(7), 7)), (0, 2, 3));
        assert_eq!(v, [9, 2, 8, 7]);
    }
}
