//! O formulário de uma troca, de um atalho ou de um texto: o que está escrito nele e se serve.
use crate::book::{hot_error, names, Book, Deed, Hot, Snip, Swap, LONG};
use crate::engine::{Rule, Scope, To};
use crate::key::*;
use crate::{App, FROM, HOTKEYS, INTO, SNIPS, SWAPS};
use smooth_base::area::Area;
use smooth_base::field::{Did, Field};
use smooth_base::shell::Desk;
use smooth_base::tr;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

pub const EXE: usize = 0;
pub const PATH: usize = 1;
pub const SHORT: usize = 2;
pub const BODY: usize = 3;
pub const TOKENS: [(&str, &str); 4] = [("{data}", "{date}"), ("{hora}", "{time}"), ("{copiado}", "{copied}"), ("{cursor}", "{cursor}")];

#[derive(Default)]
pub struct Form {
    pub tab: usize,
    /// A que se edita; sem ela, é uma nova.
    pub but: Option<usize>,
    on: bool,
    pub keys: [Option<Chord>; 2],
    /// Desligar a tecla, em vez de trocar.
    pub off: bool,
    pub scope: usize,
    /// Escrever, em vez de abrir.
    pub write: bool,
    pub fields: [Field; 4],
    pub left: [f32; 4],
    pub focus: usize,
    held: bool,
    pub area: Area,
    pub wrong: String,
    /// O Windows já faz algo com estas teclas.
    pub warn: Option<String>,
    /// Outro programa já tem este atalho.
    pub busy: bool,
}
impl Form {
    pub fn new(tab: usize) -> Form {
        Form { tab, on: true, focus: [EXE, PATH, SHORT][tab.min(2)], ..Form::default() }
    }
    pub fn of_swap(i: usize, s: &Swap) -> Form {
        let (to, off) = match s.rule.to {
            To::Off => (None, true),
            To::Press(c) => (Some(c), false),
        };
        let (scope, v) = match &s.rule.scope {
            Scope::All => (0, &[][..]),
            Scope::Only(v) => (1, &v[..]),
            Scope::Except(v) => (2, &v[..]),
        };
        let mut f = Form { but: Some(i), on: s.on, keys: [Some(s.rule.from), to], off, scope, ..Form::new(SWAPS) };
        f.fields[EXE] = Field::new(&v.join("; "));
        f
    }
    pub fn of_hot(i: usize, h: &Hot) -> Form {
        let mut f = Form { but: Some(i), on: h.on, keys: [Some(h.keys), None], ..Form::new(HOTKEYS) };
        match &h.deed {
            Deed::Open(p) => f.fields[PATH] = Field::new(p),
            Deed::Write(t) => (f.fields[BODY], f.write, f.focus) = (Field::new(t), true, BODY),
        }
        f
    }
    pub fn of_snip(i: usize, s: &Snip) -> Form {
        let mut f = Form { but: Some(i), on: s.on, ..Form::new(SNIPS) };
        (f.fields[SHORT], f.fields[BODY]) = (Field::new(&s.short), Field::new(&s.text));
        f
    }
    /// Os campos à vista, na ordem do Tab.
    fn mine(&self) -> &'static [usize] {
        match self.tab {
            SWAPS if self.scope > 0 => &[EXE],
            SWAPS => &[],
            HOTKEYS if self.write => &[BODY],
            HOTKEYS => &[PATH],
            _ => &[SHORT, BODY],
        }
    }
    /// Se o Enter escreve uma linha nova.
    pub fn multi(&self) -> bool {
        self.focus == BODY && self.mine().contains(&BODY)
    }
    fn most(&self) -> usize {
        [400, 1000, 24, LONG][self.focus]
    }
    pub fn write(&mut self, s: &str) {
        if !self.mine().contains(&self.focus) {
            return;
        }
        let multi = self.focus == BODY;
        let s: String = s.replace("\r\n", "\n").chars().filter(|c| !c.is_control() || multi && "\n\t".contains(*c)).collect();
        let most = self.most();
        let f = &mut self.fields[self.focus];
        let (a, b) = f.span();
        let room = most.saturating_sub(f.string().chars().count() - (b - a));
        f.insert(&s.chars().take(room).collect::<String>());
        self.area.follow = true;
        self.wrong.clear();
    }
    pub fn key(&mut self, k: VIRTUAL_KEY, ctrl: bool, shift: bool) {
        let mine = self.mine();
        if k == VK_TAB {
            if let Some(i) = mine.iter().position(|i| *i == self.focus) {
                self.focus = mine[(i + 1) % mine.len()];
                self.area.follow = true;
            } else if let Some(i) = mine.first() {
                self.focus = *i;
            }
            return;
        }
        if !mine.contains(&self.focus) {
            return;
        }
        if self.focus == BODY && !ctrl && [VK_UP, VK_DOWN, VK_HOME, VK_END].contains(&k) {
            return self.area.step(&mut self.fields[BODY], k, shift);
        }
        if self.fields[self.focus].key(k, ctrl, shift) == Did::Changed {
            self.wrong.clear();
        }
        self.area.follow = true;
    }
    pub fn drag(&mut self, d: &Desk<App>, n: usize, at: (f32, f32), end: bool) {
        self.focus = n;
        let f = &mut self.fields[n];
        let i = if n == BODY { self.area.at(at, f) } else { d.gfx.shared.char_at(&f.string(), 13.0, 400, at.0 - self.left[n]) };
        if self.held {
            f.caret = i;
        } else {
            f.mark(i, i);
        }
        self.held = !end;
        self.area.follow = n == BODY;
    }
    pub fn wheel(&mut self, n: i32, at: (f32, f32)) -> bool {
        self.mine().contains(&BODY) && self.area.room().contains(at.0, at.1) && self.area.wheel(n)
    }
    pub fn token(&mut self, i: usize) {
        self.focus = BODY;
        self.write(if smooth_base::lang::english() { TOKENS[i].1 } else { TOKENS[i].0 });
    }
    pub fn add_exe(&mut self, s: &str) {
        let mut v = names(&self.fields[EXE].string());
        if !v.iter().any(|x| x == s) {
            v.push(s.into());
        }
        self.fields[EXE] = Field::new(&v.join("; "));
        (self.focus, self.wrong) = (EXE, String::new());
    }
    pub fn set_path(&mut self, s: &str) {
        self.fields[PATH] = Field::new(s);
        (self.focus, self.write, self.wrong) = (PATH, false, String::new());
    }

    /// Avisa logo do que se sabe das teclas escolhidas, sem esperar o botão de guardar.
    pub fn check(&mut self, b: &Book) {
        self.busy = false;
        self.warn = self.keys[FROM].and_then(|c| windows_uses(c).map(|s| tr!("O Windows usa {} para {}.", c.shown(), s)));
        self.wrong = match (self.tab, self.keys[FROM]) {
            (HOTKEYS, Some(c)) => hot_error(c).or_else(|| b.hot_taken(c, self.but)),
            (SWAPS, Some(_)) if self.off || self.keys[INTO].is_some() => self.rule().ok().and_then(|r| b.swap_error(&r, self.but)),
            _ => None,
        }
        .unwrap_or_default();
    }
    fn rule(&self) -> Result<Rule, String> {
        let from = self.keys[FROM].ok_or(tr!("Escolha a tecla que vai mudar"))?;
        let to = if self.off { To::Off } else { To::Press(self.keys[INTO].ok_or(tr!("Escolha o que ela vai fazer"))?) };
        let v = names(&self.fields[EXE].string());
        if self.scope > 0 && v.is_empty() {
            return Err(tr!("Diga em quais programas").into());
        }
        Ok(Rule { from, to, scope: [Scope::All, Scope::Only(v.clone()), Scope::Except(v)][self.scope].clone() })
    }
    pub fn swap(&self, b: &Book) -> Result<Swap, String> {
        let rule = self.rule()?;
        b.swap_error(&rule, self.but).map_or(Ok(Swap { on: self.on, rule }), Err)
    }
    pub fn hot(&self, b: &Book) -> Result<Hot, String> {
        let keys = self.keys[FROM].ok_or(tr!("Escolha o atalho"))?;
        if let Some(e) = hot_error(keys).or_else(|| b.hot_taken(keys, self.but)) {
            return Err(e);
        }
        let deed = if self.write { Deed::Write(self.fields[BODY].string()) } else { Deed::Open(self.fields[PATH].string().trim().into()) };
        match &deed {
            Deed::Open(p) if p.is_empty() => Err(tr!("Diga o que abrir").into()),
            Deed::Write(t) if t.is_empty() => Err(tr!("Escreva o texto").into()),
            _ => Ok(Hot { on: self.on, keys, deed }),
        }
    }
    pub fn snip(&self, b: &Book) -> Result<Snip, String> {
        let short = self.fields[SHORT].string().trim().to_string();
        if let Some(e) = b.short_error(&short, self.but) {
            return Err(e);
        }
        let text = self.fields[BODY].string();
        if text.is_empty() { Err(tr!("Escreva o texto").into()) } else { Ok(Snip { on: self.on, short, text }) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn c(s: &str) -> Chord {
        Chord::read(s).unwrap()
    }
    #[test]
    fn le_o_que_editou() {
        let b = crate::sample();
        for (i, s) in b.swaps.iter().enumerate() {
            assert_eq!(Form::of_swap(i, s).swap(&b).as_ref(), Ok(s));
        }
        for (i, h) in b.hots.iter().enumerate() {
            assert_eq!(Form::of_hot(i, h).hot(&b).as_ref(), Ok(h));
        }
        for (i, s) in b.snips.iter().enumerate() {
            assert_eq!(Form::of_snip(i, s).snip(&b).as_ref(), Ok(s));
        }
    }
    #[test]
    fn diz_o_que_falta() {
        let b = crate::sample();
        let mut f = Form::new(SWAPS);
        assert!(f.swap(&b).is_err());
        f.keys[FROM] = Some(c("A"));
        assert!(f.swap(&b).is_err());
        f.off = true;
        assert!(f.swap(&b).is_ok_and(|s| s.on && s.rule.to == To::Off));
        f.scope = 1;
        assert!(f.swap(&b).is_err());
        f.add_exe("a.exe");
        f.add_exe("a.exe");
        assert_eq!(f.swap(&b).unwrap().rule.scope, Scope::Only(vec!["a.exe".into()]));
        let mut f = Form::new(HOTKEYS);
        f.keys[FROM] = Some(c("Win+E"));
        f.check(&b);
        assert!(f.warn.is_some() && f.wrong.is_empty() && f.hot(&b).is_err());
        f.set_path("C:\\x");
        assert!(f.hot(&b).is_ok());
        f.keys[FROM] = Some(c("Ctrl+Alt+D"));
        f.check(&b);
        assert!(!f.wrong.is_empty() && f.hot(&b).is_err());
    }
    #[test]
    fn escreve_ate_o_limite() {
        let mut f = Form::new(SNIPS);
        f.write(&";abcdefg".repeat(9));
        assert_eq!(f.fields[SHORT].string().len(), 24);
        f.write("\n");
        assert!(!f.fields[SHORT].string().contains('\n'));
        f.key(VK_TAB, false, false);
        assert!(f.multi());
        f.write(&"a\r\n".repeat(LONG));
        assert_eq!(f.fields[BODY].string().chars().count(), LONG);
        // Trocar o que está marcado não esbarra no limite.
        f.fields[BODY].mark_all();
        f.write("fim\n");
        f.token(0);
        assert_eq!(f.fields[BODY].string(), "fim\n{data}");
    }
}
