//! Os menus de tamanho qualquer: o completo do Windows e o dos tipos de arquivo.
use smooth_base::tr;
use super::*;
use smooth_base::native::{self, Shell};
use smooth_base::sheet::{Row as Line, Sheet};

const SORTS: [(&str, Sort); 3] = [("Nome", Sort::Name), ("Data", Sort::Time), ("Tamanho", Sort::Size)];

pub(super) enum Deck {
    /// Cada nível é um menu do Windows; o de fora não tem nome.
    Shell(Rc<Shell>, Vec<(String, Vec<native::Entry>)>),
    Kinds,
    Sorts,
}

impl App {
    fn lay(&mut self, rows: &[Line], at: (f32, f32), deck: Deck) -> Result<()> {
        self.unmenu()?;
        let m = self.theme.motion;
        let s = Sheet::new(&self.gfx, &self.theme.pal, &m, self.theme.glass, self.k, rect(0.0, 0.0, self.size.0, self.size.1), at, rows)?;
        self.root.Children()?.InsertAtTop(s.root())?;
        self.sheet = Some((s, deck));
        self.over(None)?;
        if let Some(p) = &self.page {
            p.over(None, &m, Instant::now())?;
        }
        Ok(())
    }
    /// Mostra o nível de cima da pilha.
    pub(super) fn lay_shell(&mut self, shell: Rc<Shell>, stack: Vec<(String, Vec<native::Entry>)>) -> Result<()> {
        let Some((name, all)) = stack.last() else { return self.unmenu() };
        let mut rows = vec![];
        if stack.len() > 1 {
            rows.push(Line { text: name.clone(), icon: Some('\u{E76B}'), on: true, bold: true, ..Default::default() });
            rows.push(Line { line: true, ..Default::default() });
        }
        rows.extend(all.iter().map(|e| Line { text: e.text.clone(), keys: e.keys.clone(), icon: None, image: e.image.clone(), on: e.on, bold: e.bold, check: e.check, deep: e.deep(), line: e.line }));
        let at = self.origin;
        self.lay(&rows, at, Deck::Shell(shell, stack))
    }
    /// O conteúdo de um item foi lido.
    pub(super) fn deeper(&mut self, name: String, v: Vec<native::Entry>) -> Result<()> {
        if v.is_empty() {
            self.say(tr!("Não há nada aí dentro"));
            return Ok(());
        }
        let Some((_, Deck::Shell(shell, stack))) = &mut self.sheet else { return Ok(()) };
        let (shell, mut stack) = (shell.clone(), std::mem::take(stack));
        stack.push((name, v));
        self.lay_shell(shell, stack)
    }
    pub(super) fn shallower(&mut self) -> Result<()> {
        if let Some((_, Deck::Shell(shell, stack))) = &mut self.sheet {
            if stack.len() > 1 {
                let (shell, mut stack) = (shell.clone(), std::mem::take(stack));
                stack.pop();
                return self.lay_shell(shell, stack);
            }
        }
        Ok(())
    }
    pub(super) fn lay_kinds(&mut self, r: Rect) -> Result<()> {
        let Some(p) = &self.pick else { return Ok(()) };
        let rows: Vec<Line> = p.req.types.iter().enumerate().map(|(i, t)| Line { text: choose::short(&t.0), on: true, check: i == p.at, bold: i == p.at, ..Default::default() }).collect();
        self.lay(&rows, (r.x, r.y), Deck::Kinds)
    }
    pub(super) fn lay_sorts(&mut self, r: Rect) -> Result<()> {
        let rows: Vec<Line> = SORTS.iter().map(|(t, s)| Line { text: smooth_base::lang::t(t).to_string(), on: true, check: self.sort.0 == *s, bold: self.sort.0 == *s, ..Default::default() }).collect();
        self.lay(&rows, (r.x, r.bottom() + 4.0), Deck::Sorts)
    }
    pub(super) fn choose_sheet(&mut self, i: usize) -> Result<()> {
        let Some((s, deck)) = &self.sheet else { return Ok(()) };
        let mut i = s.row(i);
        match deck {
            Deck::Kinds => {
                self.unmenu()?;
                self.set_kind(i)
            }
            Deck::Sorts => {
                self.unmenu()?;
                match SORTS.get(i) {
                    Some(s) => self.act(Act::Sort(s.1)),
                    None => Ok(()),
                }
            }
            Deck::Shell(shell, stack) => {
                if stack.len() > 1 {
                    if i == 0 {
                        return self.shallower();
                    }
                    i -= 2;
                }
                let Some(e) = stack.last().and_then(|s| s.1.get(i)).cloned() else { return Ok(()) };
                let shell = shell.clone();
                if e.deep() {
                    self.job = Some(Job::Deeper(shell, e));
                    return Ok(());
                }
                self.job = Some(Job::Run(shell, e));
                self.unmenu()
            }
        }
    }
    pub(super) fn sheet_key(&mut self, k: VIRTUAL_KEY) -> Result<()> {
        let m = self.theme.motion;
        let Some((s, _)) = &mut self.sheet else { return Ok(()) };
        match k {
            VK_UP | VK_DOWN => s.step(k == VK_DOWN, &m),
            VK_RETURN | VK_RIGHT => match s.at {
                Some(i) => self.choose_sheet(i),
                None => Ok(()),
            },
            VK_LEFT => self.shallower(),
            _ => self.unmenu(),
        }
    }
}
