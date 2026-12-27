//! Abrir, salvar, rascunho e papel. O trabalho pesado vai para outra thread, e nada se perde calado.
use crate::draft::{self, Den, Note};
use crate::form::{self, Form, Loaded, Stamp, Why};
use crate::model::{Pic, Text};
use crate::{print, Act, Write};
use smooth_base::pic::{Format, Image};
use smooth_base::shell::{self, Desk, Program, Reply, Tone};
use smooth_base::{ops, pick, tr};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use windows::core::Result;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

const OPEN: [(&str, &str); 2] = [("Documentos", "*.docx;*.rtf;*.txt;*.html;*.htm"), ("Todos os arquivos", "*.*")];
const DOCX: (&str, &str) = ("Documento do Word", "*.docx");
const RTF: (&str, &str) = ("Texto com formatação", "*.rtf");
const TXT: (&str, &str) = ("Texto", "*.txt");
const PICS: [(&str, &str); 1] = [("Imagens", "*.png;*.jpg;*.jpeg;*.gif;*.bmp;*.webp;*.tif;*.tiff")];
/// Um documento muito aninhado precisa de pilha.
const STACK: usize = 32 << 20;

/// O que fazer depois de salvar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Then {
    Stay,
    Leave,
    New,
    Open,
    Recover,
}
/// O que as outras threads respondem.
pub enum Tell {
    Opened(PathBuf, Stamp, std::result::Result<Loaded, Why>),
    Saved(PathBuf, Form, u64, std::result::Result<Stamp, String>),
    Drafted(u64, bool),
    Orphans(Vec<PathBuf>, String),
    Recovered(PathBuf, Option<(Text, Note)>),
    Pics(Vec<Pic>, usize),
    Out(std::result::Result<(), String>, &'static str),
}
pub struct Hold {
    pub note: Note,
    pub then: Then,
    pub den: Den,
    /// Rascunhos de janelas que caíram.
    pub orphans: Vec<PathBuf>,
    /// O rascunho recuperado: só sai do disco quando o texto estiver em outro lugar.
    from: Option<PathBuf>,
    next: Option<PathBuf>,
    /// Para onde vai o que se está salvando, enquanto uma pergunta espera, e o que já se respondeu.
    goal: Option<(PathBuf, Form)>,
    sure: u8,
    opening: bool,
    saving: bool,
    out: Option<&'static str>,
    drafting: bool,
    drafted: u64,
    tx: Sender<Tell>,
    rx: Receiver<Tell>,
}
const OUTSIDE: u8 = 1;
const LOST: u8 = 2;
const PLAIN: u8 = 4;

fn same(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}
fn dir() -> PathBuf {
    shell::folder(Write::ABOUT.folder).unwrap_or_else(std::env::temp_dir).join("rascunhos")
}
fn reply(text: &'static str, tone: Tone, act: Option<Act>) -> Reply<Act> {
    Reply { text, tone, act }
}
/// O formato de um nome escolhido em "Salvar como". `None`: esse tipo não se grava aqui.
fn chosen(p: &Path, now: Form) -> Option<Form> {
    match (Form::of(p), now) {
        (Some(Form::Txt(..)), Form::Txt(..)) => Some(now),
        (Some(f @ (Form::Docx | Form::Rtf | Form::Txt(..))), _) => Some(f),
        (None, Form::Txt(..)) if p.extension().is_some() => Some(now),
        _ => None,
    }
}
/// Dá para gravar no mesmo arquivo de onde veio.
fn home(n: &Note) -> Option<(PathBuf, Form)> {
    let p = n.path.clone()?;
    match n.form {
        Form::Html => None,
        // Um .docm ou .dotx com o conteúdo de um .docx não abriria mais no Word.
        Form::Docx if Form::of(&p) != Some(Form::Docx) => None,
        f => Some((p, f)),
    }
}
fn image(p: &Path) -> Option<Pic> {
    let b = std::fs::metadata(p).ok().filter(|m| m.len() < form::MOST).and_then(|_| std::fs::read(p).ok())?;
    if let Some(q) = form::picture(b.clone(), 0, 0, String::new()) {
        return form::fits(&q.data).then_some(q);
    }
    form::picture(Image::read(&b).ok()?.encode(Format::Png).ok()?, 0, 0, String::new())
}
fn is_image(p: &Path) -> bool {
    let e = p.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    PICS[0].1.split(';').any(|t| t[2..] == e)
}

impl Hold {
    pub fn new(d: &Desk<Write>) -> Hold {
        let (tx, rx) = channel();
        let h = Hold { note: Note { path: None, form: Form::Docx, lost: 0, stamp: None }, then: Then::Stay, den: Den::new(&dir()), orphans: vec![], from: None, next: None, goal: None, sure: 0, opening: false, saving: false, out: None, drafting: false, drafted: 0, tx, rx };
        h.work(d, |tell| {
            let good: Vec<(PathBuf, String)> = draft::orphans(&dir()).into_iter().filter_map(|p| {
                let (t, n) = draft::read(&p)?;
                Some((p, n.path.and_then(|p| Some(p.file_name()?.to_string_lossy().into_owned())).unwrap_or_else(|| form::title(&t))))
            }).collect();
            let name = good.first().map(|g| g.1.clone()).unwrap_or_default();
            tell(Tell::Orphans(good.into_iter().map(|g| g.0).collect(), name));
        });
        h
    }
    /// Faz `f` em outra thread; o que ela disser chega em `heard`.
    fn work(&self, d: &Desk<Write>, f: impl FnOnce(&dyn Fn(Tell)) + Send + 'static) {
        let (tx, bell) = (self.tx.clone(), d.bell());
        let go = move || {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            }
            f(&|t| {
                let _ = tx.send(t);
                bell();
            });
        };
        let _ = std::thread::Builder::new().stack_size(STACK).spawn(go);
    }
    pub fn opening(&self) -> bool {
        self.opening
    }
    pub fn saving(&self) -> bool {
        self.saving
    }
    pub fn busy(&self) -> Option<&'static str> {
        if self.opening {
            return Some(tr!("Abrindo o arquivo…"));
        }
        if self.saving { Some(tr!("Salvando…")) } else { self.out }
    }
    pub fn name(&self) -> String {
        self.note.path.as_ref().and_then(|p| p.file_name()).map_or(tr!("Sem título").into(), |n| n.to_string_lossy().into_owned())
    }
    pub fn place(&self) -> String {
        self.note.path.as_ref().and_then(|p| p.parent()).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()
    }
    /// Cola a imagem que estiver na área de transferência.
    pub fn paste(&self, d: &Desk<Write>) {
        let Some(i) = Image::paste() else { return };
        self.work(d, move |tell| {
            let p = i.encode(Format::Png).ok().and_then(|b| form::picture(b, 0, 0, String::new()));
            tell(Tell::Pics(p.into_iter().collect(), 0));
        });
    }
}

impl Write {
    pub fn file_act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        match a {
            Act::New => self.leave(d, Then::New),
            Act::Open => {
                d.modal(|h| pick::open(h, &OPEN), |app, d, all| match all.into_iter().next() {
                    Some(p) => app.open(d, p),
                    None => Ok(()),
                });
                Ok(())
            }
            Act::Save => self.save(d, false, Then::Stay),
            Act::SaveAs => self.save(d, true, Then::Stay),
            Act::SaveNext => self.save(d, false, self.files.then),
            Act::DropNext => {
                self.doc.mark_saved(self.doc.state());
                self.files.den.drop_file();
                self.next(d)
            }
            Act::Sure(n) => {
                self.files.sure |= n;
                match self.files.goal.take() {
                    Some((p, f)) => self.store(d, p, f),
                    None => Ok(()),
                }
            }
            Act::Reload => match self.files.note.path.clone() {
                Some(p) => self.load(d, p),
                None => Ok(()),
            },
            Act::KeepMine => {
                let n = &mut self.files.note;
                n.stamp = n.path.as_ref().and_then(|p| form::stamp(p));
                self.doc.mark_changed();
                self.show(d)
            }
            Act::Losses => {
                let s = form::names(self.files.note.lost).join("; ");
                d.ask(tr!("Parte deste arquivo não cabe aqui"), tr!("O arquivo tem: {}. Nele, tudo continua como estava. Só se perde se você salvar por cima.", s), vec![reply(tr!("Entendi"), Tone::Accent, None), reply(tr!("Salvar uma cópia"), Tone::Plain, Some(Act::SaveAs))])
            }
            Act::Recover => {
                if self.doc.dirty() {
                    return self.unsaved(d, Then::Recover);
                }
                let Some(p) = self.files.orphans.first().cloned() else { return Ok(()) };
                self.files.opening = true;
                self.files.work(d, move |tell| {
                    let t = draft::read(&p);
                    tell(Tell::Recovered(p, t));
                });
                self.show(d)
            }
            Act::Forget => d.ask(tr!("Apagar o que não foi salvo?"), tr!("Os textos guardados quando o programa fechou de repente saem do computador. Não dá para desfazer."), vec![reply(tr!("Cancelar"), Tone::Plain, None), reply(tr!("Apagar"), Tone::Red, Some(Act::ForgetNow))]),
            Act::ForgetNow => {
                self.files.orphans.drain(..).for_each(|p| {
                    let _ = std::fs::remove_file(p);
                });
                d.say(tr!("Apagado"));
                Ok(())
            }
            Act::Picture => {
                d.modal(|h| pick::open(h, &PICS), |app, d, all| {
                    app.pictures(d, all);
                    Ok(())
                });
                Ok(())
            }
            Act::Print => {
                if ops::pretend() {
                    d.say(tr!("A versão de teste não imprime"));
                    return Ok(());
                }
                if self.files.out.is_some() {
                    return Ok(());
                }
                let paper = self.doc.text.paper;
                d.modal(move |h| print::ask(h, paper), |app, d, j| {
                    let Some(j) = j else { return Ok(()) };
                    let (t, name) = (app.doc.text.clone(), app.files.name());
                    app.files.out = Some(tr!("Imprimindo…"));
                    app.files.work(d, move |tell| tell(Tell::Out(print::run(j, &t, &name), tr!("Enviado para a impressora"))));
                    app.show(d)
                });
                Ok(())
            }
            Act::Pdf => {
                if self.files.out.is_some() {
                    return Ok(());
                }
                let name = format!("{}.pdf", self.stem());
                d.modal(move |h| pick::save(h, &[("PDF", "*.pdf")], "pdf", &name), |app, d, p| {
                    let Some(p) = p else { return Ok(()) };
                    let (t, name) = (app.doc.text.clone(), app.files.name());
                    app.files.out = Some(tr!("Criando o PDF…"));
                    app.files.work(d, move |tell| tell(Tell::Out(print::pdf(&t, &p, &name), tr!("PDF criado"))));
                    app.show(d)
                });
                Ok(())
            }
            _ => Ok(()),
        }
    }
    /// O nome sem o tipo; de um documento novo, o começo do texto.
    fn stem(&self) -> String {
        let s = match &self.files.note.path {
            Some(p) => p.file_stem().unwrap_or_default().to_string_lossy().into_owned(),
            None => form::title(&self.doc.text),
        };
        if s.is_empty() { tr!("Sem título").into() } else { s }
    }

    // ---- abrir -----------------------------------------------------------------------------

    pub fn open(&mut self, d: &mut Desk<Self>, p: PathBuf) -> Result<()> {
        self.files.next = Some(p);
        self.leave(d, Then::Open)
    }
    /// Troca de documento: se há o que salvar, pergunta antes.
    fn leave(&mut self, d: &mut Desk<Self>, then: Then) -> Result<()> {
        if self.files.saving || self.files.opening {
            d.say(tr!("Espere terminar"));
            return Ok(());
        }
        if self.doc.dirty() {
            return self.unsaved(d, then);
        }
        self.files.then = then;
        self.next(d)
    }
    pub fn unsaved(&mut self, d: &mut Desk<Self>, then: Then) -> Result<()> {
        self.files.then = then;
        d.ask(tr!("Salvar {}?", self.files.name()), tr!("O que você mudou ainda não está no arquivo."), vec![
            reply(tr!("Salvar"), Tone::Accent, Some(Act::SaveNext)),
            reply(tr!("Não salvar"), Tone::Plain, Some(Act::DropNext)),
            reply(tr!("Cancelar"), Tone::Plain, None),
        ])
    }
    fn next(&mut self, d: &mut Desk<Self>) -> Result<()> {
        match std::mem::replace(&mut self.files.then, Then::Stay) {
            Then::Stay => self.show(d),
            Then::Leave => {
                d.quit();
                Ok(())
            }
            Then::New => {
                self.files.den.drop_file();
                self.files.note = Note { path: None, form: Form::Docx, lost: 0, stamp: None };
                self.fresh(d, Text::default())
            }
            Then::Open => match self.files.next.take() {
                Some(p) => self.load(d, p),
                None => Ok(()),
            },
            Then::Recover => self.file_act(d, Act::Recover),
        }
    }
    fn load(&mut self, d: &mut Desk<Self>, p: PathBuf) -> Result<()> {
        let p = std::path::absolute(&p).unwrap_or(p);
        if p.is_dir() {
            d.say(tr!("Isso é uma pasta, não um arquivo"));
            return Ok(());
        }
        self.files.opening = true;
        self.files.work(d, move |tell| {
            // Primeiro o carimbo: se alguém gravar durante a leitura, a diferença aparece depois.
            let mark = form::stamp(&p);
            let read = || -> std::result::Result<Loaded, Why> {
                let Some((_, len)) = mark else { return Err(Why::Unknown) };
                if len > form::MOST {
                    return Err(Why::Big);
                }
                form::read(&std::fs::read(&p).map_err(|_| Why::Unknown)?, &p)
            };
            let r = catch_unwind(AssertUnwindSafe(read)).unwrap_or(Err(Why::Broken));
            tell(Tell::Opened(p, mark, r));
        });
        self.show(d)
    }
    pub fn dropped(&mut self, d: &mut Desk<Self>, all: Vec<PathBuf>) -> Result<()> {
        let (pics, docs): (Vec<PathBuf>, Vec<PathBuf>) = all.into_iter().partition(|p| is_image(p));
        match docs.into_iter().next() {
            Some(p) => self.open(d, p),
            None => {
                self.pictures(d, pics);
                Ok(())
            }
        }
    }
    fn pictures(&mut self, d: &mut Desk<Self>, all: Vec<PathBuf>) {
        if !all.is_empty() {
            self.files.work(d, move |tell| {
                let v: Vec<Pic> = all.iter().filter_map(|p| image(p)).collect();
                let bad = all.len() - v.len();
                tell(Tell::Pics(v, bad));
            });
        }
    }

    // ---- salvar ----------------------------------------------------------------------------

    fn save(&mut self, d: &mut Desk<Self>, other: bool, then: Then) -> Result<()> {
        if self.files.saving {
            d.say(tr!("Espere terminar"));
            return Ok(());
        }
        (self.files.then, self.files.sure) = (then, 0);
        if let Some((p, f)) = home(&self.files.note).filter(|_| !other) {
            return self.store(d, p, f);
        }
        let (types, ext) = match self.files.note.form {
            Form::Rtf => ([RTF, DOCX, TXT], "rtf"),
            Form::Txt(..) => ([TXT, DOCX, RTF], "txt"),
            _ => ([DOCX, RTF, TXT], "docx"),
        };
        let name = format!("{}.{ext}", self.stem());
        d.modal(move |h| pick::save(h, &types, ext, &name), |app, d, p| {
            let Some(p) = p else { return Ok(()) };
            match chosen(&p, app.files.note.form) {
                Some(f) => app.store(d, p, f),
                None => {
                    // Outro tipo, ou nenhum: vira .docx com o nome inteiro na frente, sem trocar o que já existe.
                    let p = PathBuf::from(format!("{}.docx", p.display()));
                    if p.exists() {
                        d.say(tr!("Já existe um {}. Escolha outro nome", p.file_name().unwrap_or_default().to_string_lossy()));
                        return Ok(());
                    }
                    app.store(d, p, Form::Docx)
                }
            }
        });
        Ok(())
    }
    /// Pergunta tudo o que for preciso, e só então grava.
    fn store(&mut self, d: &mut Desk<Self>, p: PathBuf, f: Form) -> Result<()> {
        let (n, sure) = (&self.files.note, self.files.sure);
        let here = n.path.as_ref().is_some_and(|q| same(q, &p));
        let cancel = || reply(tr!("Cancelar"), Tone::Plain, None);
        if here && sure & OUTSIDE == 0 && n.stamp.is_some() && p.exists() && form::stamp(&p) != n.stamp {
            self.files.goal = Some((p, f));
            return d.ask(tr!("O arquivo mudou fora daqui"), tr!("Outro programa salvou este arquivo depois que você o abriu. Salvar por cima apaga o que ele escreveu. Uma cópia guarda os dois."), vec![
                reply(tr!("Salvar uma cópia"), Tone::Accent, Some(Act::SaveAs)),
                reply(tr!("Salvar por cima"), Tone::Red, Some(Act::Sure(OUTSIDE))),
                cancel(),
            ]);
        }
        if here && sure & LOST == 0 && n.lost != 0 {
            let s = form::names(n.lost).join("; ");
            self.files.goal = Some((p, f));
            return d.ask(tr!("Salvar por cima perde uma parte"), tr!("O arquivo tem coisas que não cabem aqui: {}. Salvar por cima apaga isso dele. Uma cópia deixa o original como está.", s), vec![
                reply(tr!("Salvar uma cópia"), Tone::Accent, Some(Act::SaveAs)),
                reply(tr!("Salvar por cima"), Tone::Red, Some(Act::Sure(LOST))),
                cancel(),
            ]);
        }
        if matches!(f, Form::Txt(..)) && sure & PLAIN == 0 && self.doc.text.rich() {
            self.files.goal = Some((p, f));
            // "Salvar como" sugere o formato de agora: o documento volta a ser um .docx.
            return d.ask(tr!("Texto simples não guarda formatos"), tr!("Num .txt ficam só as letras: títulos, cores, listas e imagens se perdem. Num .docx fica tudo."), vec![
                reply(tr!("Escolher outro tipo"), Tone::Accent, Some(Act::SaveAs)),
                reply(tr!("Salvar só o texto"), Tone::Red, Some(Act::Sure(PLAIN))),
                cancel(),
            ]);
        }
        self.files.saving = true;
        let (t, state) = (self.doc.text.clone(), self.doc.state());
        self.doc.seal();
        self.files.work(d, move |tell| {
            let go = || form::write(&t, f).and_then(|b| form::commit(&p, &b).map_err(|e| form::trouble(&e))).map(|_| form::stamp(&p));
            let r = catch_unwind(AssertUnwindSafe(go)).unwrap_or_else(|_| Err(tr!("A cópia conferida não ficou igual ao texto, e nada foi gravado").into()));
            tell(Tell::Saved(p, f, state, r));
        });
        self.show(d)
    }
    /// Alguém mexeu no arquivo por fora: pergunta qual dos dois vale.
    pub fn check(&mut self, d: &mut Desk<Self>) -> Result<()> {
        let n = &mut self.files.note;
        let Some(p) = &n.path else { return Ok(()) };
        if d.busy() || self.files.saving || self.files.opening || n.stamp.is_none() {
            return Ok(());
        }
        let now = form::stamp(p);
        if now == n.stamp {
            return Ok(());
        }
        if now.is_none() {
            n.stamp = None;
            self.doc.mark_changed();
            d.say(tr!("O arquivo foi apagado ou mudou de lugar; o texto continua aqui"));
            return self.show(d);
        }
        let title = tr!("O arquivo mudou fora daqui");
        if self.doc.dirty() {
            return d.ask(title, tr!("Outro programa salvou este arquivo. Abrir o novo joga fora o que você mudou aqui."), vec![reply(tr!("Manter o meu"), Tone::Accent, Some(Act::KeepMine)), reply(tr!("Abrir o novo"), Tone::Red, Some(Act::Reload))]);
        }
        d.ask(title, tr!("Outro programa salvou este arquivo. Quer ver o que ele escreveu?"), vec![reply(tr!("Abrir o novo"), Tone::Accent, Some(Act::Reload)), reply(tr!("Manter o meu"), Tone::Plain, Some(Act::KeepMine))])
    }

    // ---- rascunho --------------------------------------------------------------------------

    /// Guarda o que mudou desde o último rascunho.
    pub fn draft(&mut self, d: &mut Desk<Self>) {
        let f = &mut self.files;
        if !self.doc.dirty() || f.drafting || f.opening || f.drafted == self.doc.state() {
            return;
        }
        f.drafting = true;
        let (t, n, state, w) = (self.doc.text.clone(), f.note.clone(), self.doc.state(), f.den.writer());
        f.work(d, move |tell| {
            let ok = catch_unwind(AssertUnwindSafe(|| w.write(&t, &n))).unwrap_or(false);
            tell(Tell::Drafted(state, ok));
        });
    }
    /// O texto recuperado já está em outro lugar: o rascunho velho pode sair.
    fn drop_from(&mut self) {
        if let Some(p) = self.files.from.take() {
            let _ = std::fs::remove_file(p);
        }
    }

    // ---- o que as outras threads dizem -----------------------------------------------------

    pub fn heard(&mut self, d: &mut Desk<Self>) -> Result<()> {
        while let Ok(t) = self.files.rx.try_recv() {
            match t {
                Tell::Opened(p, mark, r) => {
                    self.files.opening = false;
                    let missing = mark.is_none();
                    match r {
                        Ok(l) => {
                            self.files.den.drop_file();
                            self.files.note = Note { path: Some(p), form: l.form, lost: l.lost, stamp: mark };
                            if l.lost != 0 {
                                d.say(tr!("Este arquivo tem coisas que não cabem aqui. Veja no aviso embaixo"));
                            }
                            self.fresh(d, l.text)?;
                        }
                        // Um nome que ainda não existe, dito ao abrir o programa: o documento nasce com ele.
                        Err(_) if missing && !p.exists() && chosen(&p, Form::Docx).is_some() => {
                            self.files.den.drop_file();
                            self.files.note = Note { form: chosen(&p, Form::Docx).unwrap_or(Form::Docx), path: Some(p), lost: 0, stamp: None };
                            self.fresh(d, Text::default())?;
                        }
                        Err(e) => {
                            let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
                            let why = if missing { tr!("O lugar não existe mais") } else { e.text() };
                            d.ask(tr!("{} não abriu", name), format!("{why}."), vec![reply(tr!("Entendi"), Tone::Accent, None)])?;
                        }
                    }
                }
                Tell::Saved(p, f, state, r) => {
                    self.files.saving = false;
                    match r {
                        Ok(mark) => {
                            self.files.note = Note { path: Some(p), form: f, lost: 0, stamp: mark };
                            self.doc.mark_saved(state);
                            self.drop_from();
                            if !self.doc.dirty() {
                                self.files.den.drop_file();
                            } else if self.files.then != Then::Stay {
                                // Escreveram mais enquanto salvava.
                                let then = self.files.then;
                                self.unsaved(d, then)?;
                                continue;
                            }
                            if self.files.then == Then::Stay {
                                d.say(tr!("Salvo"));
                            }
                            self.next(d)?;
                        }
                        Err(e) => {
                            self.files.then = Then::Stay;
                            d.ask(tr!("Não foi salvo"), tr!("{}. O texto continua aqui.", e), vec![reply(tr!("Salvar em outro lugar"), Tone::Accent, Some(Act::SaveAs)), reply(tr!("Fechar este aviso"), Tone::Plain, None)])?;
                        }
                    }
                }
                Tell::Drafted(state, ok) => {
                    self.files.drafting = false;
                    if ok {
                        self.files.drafted = state;
                        self.drop_from();
                    }
                    if !self.doc.dirty() {
                        self.files.den.drop_file();
                        self.files.drafted = 0;
                    }
                }
                Tell::Orphans(v, name) => {
                    self.files.orphans = v;
                    if !self.files.orphans.is_empty() && !d.busy() {
                        let what = if name.is_empty() { tr!("Sem título").into() } else { name };
                        d.ask(tr!("Há um texto que não foi salvo"), tr!("O programa fechou de repente com “{}” aberto. O que estava escrito ficou guardado.", what), vec![
                            reply(tr!("Recuperar"), Tone::Accent, Some(Act::Recover)),
                            reply(tr!("Agora não"), Tone::Plain, None),
                            reply(tr!("Apagar"), Tone::Plain, Some(Act::Forget)),
                        ])?;
                    }
                }
                Tell::Recovered(p, r) => {
                    self.files.opening = false;
                    self.files.orphans.retain(|q| *q != p);
                    match r {
                        Some((t, n)) => {
                            self.files.den.drop_file();
                            (self.files.note, self.files.from) = (n, Some(p));
                            self.fresh(d, t)?;
                            self.doc.mark_changed();
                            self.files.drafted = 0;
                            self.draft(d);
                            d.say(tr!("Recuperado. Falta salvar"));
                        }
                        None => d.say(tr!("Este rascunho está estragado e não abriu")),
                    }
                }
                Tell::Pics(v, bad) => {
                    if !self.files.opening {
                        for p in v {
                            self.picture(d, p)?;
                        }
                    }
                    if bad > 0 {
                        d.say(tr!("Este arquivo não é uma imagem que o Windows saiba abrir"));
                    }
                }
                Tell::Out(r, done) => {
                    self.files.out = None;
                    match r {
                        Ok(()) => d.say(done),
                        Err(e) => d.ask(tr!("Não deu certo"), format!("{e}."), vec![reply(tr!("Entendi"), Tone::Accent, None)])?,
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::form::Enc;
    fn note(p: &str, form: Form) -> Note {
        Note { path: Some(p.into()), form, lost: 0, stamp: None }
    }
    #[test]
    fn onde_da_para_gravar() {
        let txt = Form::Txt(Enc::Ansi, false);
        assert_eq!(home(&note("a.docx", Form::Docx)), Some(("a.docx".into(), Form::Docx)));
        // Outro tipo por dentro, ou só de leitura: pede um nome.
        assert_eq!((home(&note("a.docm", Form::Docx)), home(&note("a.html", Form::Html))), (None, None));
        assert_eq!(home(&note("a.log", txt)), Some(("a.log".into(), txt)));
        assert_eq!(home(&Note { path: None, ..note("", Form::Docx) }), None);
        let c = |p: &str, f| chosen(Path::new(p), f);
        assert_eq!((c("a.rtf", Form::Docx), c("a.md", txt), c("a.txt", txt)), (Some(Form::Rtf), Some(txt), Some(txt)));
        assert_eq!((c("a", Form::Docx), c("a.html", Form::Docx), c("a.pdf", Form::Rtf)), (None, None, None));
        assert!(is_image(Path::new("x.JPG")) && !is_image(Path::new("x.docx")) && !is_image(Path::new("x")));
        assert!(same(Path::new("C:\\A\\b.docx"), Path::new("c:\\a\\B.DOCX")));
    }
}
