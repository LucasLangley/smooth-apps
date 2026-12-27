//! O motor: entra uma tecla do teclado, sai se ela passa e o que mandar no lugar. Não conhece o
//! Windows: quem escuta e manda é o `hook`, e os testes põem outro computador no lugar.
//!
//! Tudo se decide quando a tecla desce e fica anotado em `held`; ao subir, desfaz-se o que foi
//! anotado, mesmo que a janela da frente ou as trocas tenham mudado no meio.
use crate::key::*;

/// Uma tecla que o teclado mandou.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct In {
    pub key: Key,
    /// O lugar da tecla no teclado; é ele que casa o descer com o subir.
    pub scan: u16,
    pub down: bool,
    /// Mandada por outro programa. Passa sempre: dois programas trocando a mesma tecla fariam um laço.
    pub foreign: bool,
}
impl In {
    fn id(&self) -> u32 {
        // Teclas de som e de navegador não têm lugar.
        if self.scan & 0xff == 0 { 0x10000 | self.key as u32 } else { self.scan as u32 }
    }
}
/// O Ctrl que o Windows inventa junto com o AltGr, e os Shifts que inventa em volta do teclado numérico.
pub const GHOST: u16 = 0x200;
/// Não é tecla nenhuma. Apertada no meio, o Windows não toma um Win ou Alt solto por um pedido de menu.
pub const BLANK: Key = 0xe8;
/// Quanto tempo segurar os dois Shifts.
pub const PANIC: u32 = 3000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Do {
    Key(Key, bool),
    /// Apagar tantas letras e escrever o texto deste número. As teclas esperam até `finish`.
    Text(usize, usize),
    /// O foco pode ter mudado: conferir de novo se não é um campo de senha.
    Look,
    /// A saída de emergência: parar tudo.
    Panic,
    /// A tecla que o painel esperava.
    Heard(Chord),
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum To {
    Off,
    Press(Chord),
}
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Scope {
    #[default]
    All,
    /// Os nomes dos programas, em minúsculas.
    Only(Vec<String>),
    Except(Vec<String>),
}
impl Scope {
    pub fn has(&self, exe: &str) -> bool {
        match self {
            Scope::All => true,
            Scope::Only(v) => v.iter().any(|x| x == exe),
            Scope::Except(v) => !v.iter().any(|x| x == exe),
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Rule {
    pub from: Chord,
    pub to: To,
    pub scope: Scope,
}
/// O que a tecla escreve.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sign {
    None,
    /// Um acento, que espera a próxima letra.
    Dead,
    Char(char),
}
/// O que o motor pergunta ao computador.
#[derive(Clone, Copy)]
pub struct World {
    /// Se para o Windows a tecla está apertada agora.
    pub down: fn(Key) -> bool,
    /// O que ela escreve, com Shift e com AltGr.
    pub sign: fn(Key, bool, bool) -> Sign,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum What {
    /// Passou como veio.
    Pass,
    /// Foi trocada por esta, que está apertada no lugar dela.
    Sent(Key),
    /// Virou um atalho: enquanto `active` for ela, ainda está valendo.
    Combo,
    /// Não vale nada até subir.
    Mute,
}
#[derive(Clone, Copy, Debug)]
struct Held {
    id: u32,
    key: Key,
    what: What,
    /// Solta por nós por um instante, embora o dedo continue nela.
    lifted: bool,
    /// O Alt direito que veio com o Ctrl inventado: é AltGr.
    gr: bool,
}
impl Held {
    /// A tecla que o Windows vê apertada por causa desta.
    fn gives(&self) -> Option<Key> {
        match self.what {
            What::Pass => Some(self.key),
            What::Sent(k) => Some(k),
            _ => None,
        }
    }
    fn bit(&self) -> u8 {
        if self.id == (GHOST | 0x1d) as u32 {
            return 0;
        }
        if self.gr { GR } else { self.gives().map_or(0, bit) }
    }
}
struct Active {
    id: u32,
    key: Key,
    /// As que foram apertadas junto e não estavam.
    added: Vec<Key>,
}
struct Wait {
    /// As teclas que chegaram enquanto o texto é escrito; a primeira é a que completou a abreviação.
    queue: Vec<In>,
}

const LONGEST: usize = 32;
pub struct Engine {
    world: World,
    rules: Vec<Rule>,
    /// As que valem no programa da frente.
    on: Vec<bool>,
    /// As abreviações, em minúsculas.
    short: Vec<Vec<char>>,
    exe: String,
    held: Vec<Held>,
    active: Option<Active>,
    wait: Option<Wait>,
    /// As últimas letras. Só existe aqui, e se esvazia o tempo todo.
    typed: Vec<char>,
    dead: bool,
    /// Num campo de senha, ou sem saber se é um: nada é anotado.
    blind: bool,
    /// Os dedos, sem as trocas: para a saída de emergência.
    fingers: Vec<(u32, Key)>,
    both: Option<u32>,
    off: bool,
    replay: bool,
    ear: Ear,
    pub out: Vec<Do>,
}

/// O painel esperando que se aperte uma tecla ou um atalho.
#[derive(Default)]
struct Ear {
    on: bool,
    /// As que desceram enquanto ouvia: sobem sem que ninguém saiba.
    seen: Vec<(u32, Key)>,
    mods: u8,
    last: Option<Key>,
}

impl Engine {
    pub fn new(world: World) -> Engine {
        Engine {
            world,
            rules: vec![],
            on: vec![],
            short: vec![],
            exe: String::new(),
            // Já com lugar, para não pedir memória no meio de uma tecla.
            held: Vec::with_capacity(32),
            active: None,
            wait: None,
            typed: Vec::with_capacity(LONGEST),
            dead: false,
            blind: true,
            fingers: Vec::with_capacity(32),
            both: None,
            off: false,
            replay: false,
            ear: Ear::default(),
            out: Vec::with_capacity(64),
        }
    }
    /// Outras trocas. O que estava apertado é solto antes, com as de antes.
    pub fn load(&mut self, rules: Vec<Rule>, short: &[String]) {
        self.reset();
        self.off = false;
        self.short = short.iter().map(|s| s.chars().flat_map(char::to_lowercase).collect()).collect();
        self.rules = rules;
        self.sift();
    }
    fn sift(&mut self) {
        self.on.clear();
        self.on.extend(self.rules.iter().map(|r| r.scope.has(&self.exe)));
    }
    /// Outra janela na frente; o nome do programa vem em minúsculas.
    pub fn front(&mut self, exe: &str) {
        self.forget();
        if self.exe != exe {
            self.exe.clear();
            self.exe.push_str(exe);
            self.sift();
        }
    }
    pub fn blind(&mut self, on: bool) {
        if on {
            self.forget();
        }
        self.blind = on;
    }
    /// Esvazia, e apaga da memória o que estava lá.
    pub fn forget(&mut self) {
        for c in &mut self.typed {
            unsafe { std::ptr::write_volatile(c, '\0') };
        }
        self.typed.clear();
        self.dead = false;
    }
    pub fn listen(&mut self, on: bool) {
        if on {
            // A tecla que apertou o botão, se foi trocada, ainda vai subir.
            self.ear.seen.extend(self.held.iter().filter(|h| h.what != What::Pass).map(|h| (h.id, h.key)));
            self.reset();
        }
        self.ear.on = on;
        (self.ear.mods, self.ear.last) = (0, None);
    }
    /// Solta tudo o que nós apertamos e esquece o resto: a tela foi trancada, as trocas mudaram.
    pub fn reset(&mut self) {
        // Sem abreviações, para as teclas que esperavam não começarem outro texto.
        let short = std::mem::take(&mut self.short);
        self.finish(false);
        self.short = short;
        // Quem estava solta por nós fica solta: o dedo pode já não estar lá.
        self.held.iter_mut().filter(|h| h.lifted).for_each(|h| h.what = What::Mute);
        self.settle();
        for i in 0..self.held.len() {
            if let What::Sent(k) = self.held[i].what {
                self.held[i].what = What::Mute;
                if !self.live(k) {
                    self.out.push(Do::Key(k, false));
                }
            }
        }
        self.held.clear();
        self.fingers.clear();
        self.both = None;
        self.forget();
    }
    /// Solta tudo e para de trocar.
    pub fn stop(&mut self) {
        self.reset();
        self.off = true;
    }
    pub fn waiting(&self) -> bool {
        self.wait.is_some()
    }
    /// Se os dois Shifts estão apertados, e desde quando: quem chama volta com `tick`.
    pub fn both(&self) -> bool {
        self.both.is_some() && !self.off
    }
    pub fn tick(&mut self, now: u32) {
        if self.both() && self.both.is_some_and(|t| now.wrapping_sub(t) >= PANIC) {
            self.stop();
            self.out.push(Do::Panic);
        }
    }

    /// Se a tecla passa. O que estiver em `out` vai antes dela.
    pub fn key(&mut self, e: In, now: u32) -> bool {
        if e.foreign {
            self.forget();
            return true;
        }
        if self.watch(&e, now) {
            self.stop();
            self.out.push(Do::Panic);
            return false;
        }
        if let Some(pass) = self.hear(&e) {
            return pass;
        }
        self.off || self.step(e)
    }
    /// A saída de emergência olha os dedos, e não as trocas.
    fn watch(&mut self, e: &In, now: u32) -> bool {
        let id = e.id();
        let at = self.fingers.iter().position(|f| f.0 == id);
        match (at, e.down) {
            (None, true) if self.fingers.len() < 32 => self.fingers.push((id, e.key)),
            (Some(i), false) => {
                self.fingers.swap_remove(i);
            }
            _ => {}
        }
        if self.off {
            return false;
        }
        let real = |k: Key| self.fingers.iter().any(|f| f.1 == k && f.0 & GHOST as u32 == 0);
        let any = |b: u8| self.fingers.iter().any(|f| bit(f.1) == b);
        match (real(LSHIFT) && real(RSHIFT), self.both) {
            (true, None) => self.both = Some(now),
            (true, Some(t)) if now.wrapping_sub(t) >= PANIC => return true,
            (false, _) => self.both = None,
            _ => {}
        }
        e.down && matches!(e.key, PAUSE | BREAK) && any(CTRL) && any(ALT)
    }
    fn hear(&mut self, e: &In) -> Option<bool> {
        let id = e.id();
        let at = self.ear.seen.iter().position(|s| s.0 == id);
        if !self.ear.on {
            // O que sobrou de quando ouvia: a repetição e o subir também não são de ninguém.
            let i = at?;
            if !e.down {
                self.ear.seen.swap_remove(i);
            }
            return Some(false);
        }
        if !e.down {
            let Some(i) = at else { return Some(true) };
            self.ear.seen.swap_remove(i);
            // Só as de segurar: vale quando a última sobe.
            if let (Some(k), true) = (self.ear.last, self.ear.seen.is_empty()) {
                self.ear.on = false;
                self.out.push(Do::Heard(Chord::new(0, k)));
            }
            return Some(false);
        }
        // O botão pode ter sido apertado com o Enter, que ainda está embaixo.
        if at.is_some() || (self.world.down)(e.key) {
            return Some(at.is_none());
        }
        self.ear.seen.push((id, e.key));
        let ghost = e.scan & GHOST != 0;
        if bit(e.key) != 0 {
            if !ghost {
                let gr = e.key == RALT && self.ear.seen.iter().any(|s| s.0 & GHOST as u32 != 0);
                self.ear.mods |= if gr { GR } else { bit(e.key) };
                self.ear.last = Some(e.key);
            }
            return Some(false);
        }
        let real = |s: &&(u32, Key)| s.0 & GHOST as u32 == 0;
        let gr = self.ear.mods & GR != 0;
        let mods = self.ear.seen.iter().filter(real).fold(0, |m, s| m | if s.1 == RALT && gr { GR } else { bit(s.1) });
        self.ear.on = false;
        self.out.push(Do::Heard(Chord::new(mods, if e.key == BREAK { PAUSE } else { e.key })));
        Some(false)
    }

    fn step(&mut self, e: In) -> bool {
        if let Some(w) = &mut self.wait {
            // A repetição não faz falta; o resto espera a vez.
            if w.queue.len() < 400 && !(e.down && w.queue.iter().rev().find(|q| q.id() == e.id()).is_some_and(|q| q.down)) {
                w.queue.push(e);
            }
            return false;
        }
        if e.scan & GHOST != 0 && bit(e.key) == SHIFT {
            // Segue o Shift de verdade: se ele foi trocado, este também não aparece.
            return !self.held.iter().any(|h| h.key == e.key && (h.what != What::Pass || h.lifted));
        }
        match (self.held.iter().position(|h| h.id == e.id()), e.down) {
            (Some(i), true) => self.again(i),
            (Some(i), false) => self.release(i),
            (None, true) => self.press(e),
            // Desceu antes de nós. Se outra tecla ainda a segura, espera por ela.
            (None, false) => !self.live(e.key),
        }
    }
    /// Se algo ainda a mantém apertada.
    pub fn live(&self, k: Key) -> bool {
        self.held.iter().any(|h| !h.lifted && h.gives() == Some(k)) || self.active.as_ref().is_some_and(|a| a.key == k || a.added.contains(&k))
    }
    fn send(&mut self, k: Key, down: bool) {
        self.out.push(Do::Key(k, down));
        // O Ctrl que o Windows solta junto com o AltGr não pode levar o de verdade.
        if k == RALT && !down && self.live(LCTRL) {
            self.out.push(Do::Key(LCTRL, true));
        }
    }
    fn blank(&mut self) {
        self.send(BLANK, true);
        self.send(BLANK, false);
    }
    fn mods(&self, lifted: bool) -> u8 {
        self.held.iter().filter(|h| lifted || !h.lifted).fold(0, |m, h| m | h.bit())
    }
    fn hold(&mut self, e: &In, what: What) {
        let gr = e.key == RALT && what == What::Pass && self.held.iter().any(|h| h.id == (GHOST | 0x1d) as u32);
        self.held.push(Held { id: e.id(), key: e.key, what, lifted: false, gr });
    }

    fn again(&mut self, i: usize) -> bool {
        let h = self.held[i];
        match h.what {
            What::Pass => {
                if bit(h.key) == 0 && !h.lifted {
                    self.type_again(h.key);
                }
                !h.lifted
            }
            What::Sent(k) => {
                self.type_again(k);
                if !h.lifted {
                    self.send(k, true);
                }
                false
            }
            What::Combo => {
                if let Some(k) = self.active.as_ref().filter(|a| a.id == h.id).map(|a| a.key) {
                    self.send(k, true);
                }
                false
            }
            What::Mute => false,
        }
    }
    /// Uma letra repetida pelo teclado também está escrita, mas não completa uma abreviação.
    fn type_again(&mut self, k: Key) {
        if k == BACK {
            self.typed.pop();
        } else if bit(k) == 0 {
            self.forget();
        }
    }
    fn release(&mut self, i: usize) -> bool {
        let h = self.held.swap_remove(i);
        match h.what {
            // Outra tecla a mantém apertada.
            What::Pass => !h.lifted && !self.live(h.key),
            What::Sent(k) => {
                if !h.lifted && !self.live(k) {
                    self.send(k, false);
                }
                false
            }
            What::Combo => {
                if self.active.as_ref().is_some_and(|a| a.id == h.id) {
                    self.settle();
                }
                false
            }
            What::Mute => false,
        }
    }
    /// Termina o atalho que está valendo e devolve o que foi solto por causa dele.
    fn settle(&mut self) {
        if let Some(a) = self.active.take() {
            for k in [a.key].into_iter().chain(a.added.into_iter().rev()) {
                if !self.live(k) {
                    self.send(k, false);
                }
            }
        }
        self.restore();
    }
    fn restore(&mut self) {
        for i in 0..self.held.len() {
            if self.held[i].lifted {
                let k = self.held[i].gives().filter(|k| !self.live(*k));
                self.held[i].lifted = false;
                if let Some(k) = k {
                    self.send(k, true);
                    if bit(k) & (WIN | ALT) != 0 {
                        self.blank();
                    }
                }
            }
        }
    }
    /// Solta por um instante as que estão seguradas e não estão em `keep`.
    fn lift(&mut self, keep: u8) {
        let gr = self.mods(false) & GR & !keep != 0;
        if self.mods(false) & (WIN | ALT | GR) & !keep != 0 {
            self.blank();
        }
        for i in 0..self.held.len() {
            let h = self.held[i];
            let ghost = h.id == (GHOST | 0x1d) as u32;
            if !h.lifted && (h.bit() & !keep != 0 || ghost && gr) {
                self.held[i].lifted = true;
                if let Some(k) = h.gives().filter(|k| !self.live(*k)) {
                    self.send(k, false);
                }
            }
        }
    }
    /// O que passou e o Windows já não vê apertado foi solto por outro, ou subiu com a tela trancada.
    fn truth(&mut self) {
        if !self.replay {
            let down = self.world.down;
            self.held.retain(|h| h.lifted || h.what != What::Pass || bit(h.key) == 0 || down(h.key));
        }
    }
    fn find(&self, mods: u8, k: Key) -> Option<(To, bool)> {
        // Primeiro o mais exato: o atalho antes da tecla, e só neste programa antes de em todos.
        let score = |r: &Rule| (r.from.mods != 0) as u8 * 2 + (r.scope != Scope::All) as u8;
        let fits = |r: &Rule| r.from.key == k && (r.from.mods == 0 || r.from.mods == mods);
        let all = self.rules.iter().zip(&self.on).filter(|(r, on)| **on && fits(r));
        all.map(|x| x.0).max_by_key(|r| score(r)).map(|r| (r.to, r.from.mods != 0))
    }

    fn press(&mut self, e: In) -> bool {
        self.truth();
        if e.id() == (GHOST | 0x1d) as u32 {
            // Vem logo antes do Alt direito e tem o mesmo destino dele. Se fomos nós que o apertamos, passa.
            if self.live(RALT) {
                return true;
            }
            let mute = self.find(self.mods(true), RALT).is_some() && (self.replay || !(self.world.down)(RALT));
            self.hold(&e, if mute { What::Mute } else { What::Pass });
            return !mute;
        }
        // Já estava apertada antes de as trocas valerem: continua sendo ela até subir.
        if !self.replay && (self.world.down)(e.key) && !self.live(e.key) {
            self.hold(&e, What::Pass);
            self.forget();
            return true;
        }
        let mods = self.mods(true);
        self.settle();
        let (k, pass) = match self.find(mods, e.key) {
            None => (e.key, true),
            Some((To::Press(c), false)) if c.mods == 0 => (c.key, false),
            Some((To::Off, exact)) => {
                if exact && mods & (WIN | ALT | GR) != 0 {
                    self.blank();
                }
                self.hold(&e, What::Mute);
                return false;
            }
            Some((To::Press(c), exact)) => {
                self.forget();
                self.combo(&e, c, exact);
                return false;
            }
        };
        if let Some((i, n)) = self.note(k, mods) {
            self.lift(0);
            // Com lugar para as próximas.
            let mut queue = Vec::with_capacity(64);
            queue.push(e);
            self.wait = Some(Wait { queue });
            self.out.push(Do::Text(i, n - 1));
            return false;
        }
        self.hold(&e, if pass { What::Pass } else { What::Sent(k) });
        if !pass {
            self.send(k, true);
        }
        pass
    }
    fn combo(&mut self, e: &In, c: Chord, exact: bool) {
        if exact {
            self.lift(c.mods);
        }
        let have = self.mods(false);
        let mut added = vec![];
        for (b, _, keys) in MODS {
            if c.mods & b != 0 && have & b == 0 {
                for k in keys {
                    if !self.live(*k) && !added.contains(k) {
                        self.send(*k, true);
                        added.push(*k);
                    }
                }
            }
        }
        self.send(c.key, true);
        self.hold(e, What::Combo);
        self.active = Some(Active { id: e.id(), key: c.key, added });
    }
    /// Anota o que a tecla escreve. Devolve a abreviação que se completou, e quantas letras tem.
    fn note(&mut self, k: Key, mods: u8) -> Option<(usize, usize)> {
        if self.short.is_empty() || bit(k) != 0 {
            return None;
        }
        if self.blind {
            self.forget();
            if !matches!(k, LEFT..=DOWN) && (self.world.sign)(k, false, false) == Sign::None {
                self.out.push(Do::Look);
            }
            return None;
        }
        if k == BACK && mods & !SHIFT == 0 {
            self.typed.pop();
            self.dead = false;
            return None;
        }
        let sign = if mods & (CTRL | ALT | WIN) != 0 { Sign::None } else { (self.world.sign)(k, mods & SHIFT != 0, mods & GR != 0) };
        match sign {
            Sign::Char(_) if std::mem::take(&mut self.dead) => self.forget(),
            Sign::Char(c) => {
                if self.typed.len() == LONGEST {
                    self.typed.remove(0);
                }
                self.typed.push(c.to_lowercase().next().unwrap_or(c));
                let i = self.short.iter().position(|s| s.len() > 1 && self.typed.ends_with(s))?;
                self.forget();
                return Some((i, self.short[i].len()));
            }
            Sign::Dead => {
                self.forget();
                self.dead = true;
            }
            Sign::None => {
                self.forget();
                // Enter, Tab e atalhos levam o foco para outro campo; as setas, não.
                if !matches!(k, 0x21..=0x28) {
                    self.out.push(Do::Look);
                }
            }
        }
        None
    }
    /// O texto foi escrito, ou desistiram dele: as teclas que esperavam seguem, na ordem.
    pub fn finish(&mut self, done: bool) {
        let Some(w) = self.wait.take() else { return };
        self.restore();
        let mut q = w.queue;
        if done {
            let e = q.remove(0);
            self.hold(&e, What::Mute);
        }
        self.play(q);
    }
    fn play(&mut self, q: Vec<In>) {
        self.replay = true;
        for e in q {
            if self.step(e) {
                self.send(e.key, e.down);
            }
        }
        self.replay = false;
    }
}

#[cfg(test)]
#[path = "engine_tests.rs"]
mod tests;
