//! Loja: acha, instala, atualiza e tira programas pelo winget, que já vem no Windows.
#![windows_subsystem = "windows"]
mod get;

use get::{Item, Verb};
use smooth_base::field::{Did, Field};
use smooth_base::shell::{self, About, Desk, Program, Reply, Tone, Ui, BAR, MINE, PAD};
use smooth_base::win::{self, Ev};
use smooth_base::{ops, style, tr};
use smooth_compose::{Align, Painter, TextStyle};
use smooth_shapes::color::{rgb, Color};
use smooth_shapes::{rect, Rect};
use std::sync::mpsc::{channel, Receiver, Sender};
use windows::core::{w, Result};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

#[derive(Clone, Copy, PartialEq)]
enum Act {
    Page(usize),
    Field,
    Pick(usize),
    Back,
    Do(Verb, usize),
    Sure(Verb, usize),
    All,
    Again,
    Link(usize),
    Close,
    Winget,
}
#[derive(Clone, PartialEq)]
enum State {
    Waiting,
    Working,
    Done,
    Failed(String),
}
struct Job {
    verb: Verb,
    id: String,
    state: State,
}
enum Got {
    Found(u32, Vec<Item>),
    Mine(Vec<Item>),
    About(String, Vec<(String, String)>),
    Did(std::result::Result<(), String>),
}
const FIND: usize = 0;
const NEWS: usize = 1;
const HERE: usize = 2;
struct App {
    page: usize,
    field: Field,
    found: Vec<Item>,
    /// O que foi pedido por último; resposta de pedido velho não entra.
    turn: u32,
    busy: bool,
    asked: String,
    mine: Option<Vec<Item>>,
    jobs: Vec<Job>,
    pick: Option<usize>,
    about: Option<(String, Vec<(String, String)>)>,
    tx: Sender<Got>,
    rx: Receiver<Got>,
    there: bool,
    leave: bool,
}
const TYPED: usize = MINE;
const TOP: f32 = BAR + 52.0;
const ROW: f32 = 64.0;
const HEAD: f32 = 52.0;
const SIDE: f32 = 340.0;

/// Para quem ainda não sabe o que procurar.
fn ideas() -> [(&'static str, &'static str, &'static str); 18] {
    [
        ("Mozilla.Firefox", "Firefox", tr!("Navegador")),
        ("VideoLAN.VLC", "VLC", tr!("Toca qualquer vídeo")),
        ("TheDocumentFoundation.LibreOffice", "LibreOffice", tr!("Textos, planilhas e apresentações")),
        ("GIMP.GIMP.3", "GIMP", tr!("Edição de fotos")),
        ("KDE.Krita", "Krita", tr!("Pintura e ilustração")),
        ("Inkscape.Inkscape", "Inkscape", tr!("Desenho vetorial")),
        ("BlenderFoundation.Blender", "Blender", tr!("3D e animação")),
        ("OBSProject.OBSStudio", "OBS Studio", tr!("Grava e transmite a tela")),
        ("Audacity.Audacity", "Audacity", tr!("Edição de som")),
        ("HandBrake.HandBrake", "HandBrake", tr!("Converte vídeos")),
        ("Microsoft.VisualStudioCode", "Visual Studio Code", tr!("Editor de código")),
        ("Git.Git", "Git", tr!("Controle de versões")),
        ("KeePassXCTeam.KeePassXC", "KeePassXC", tr!("Cofre de senhas")),
        ("Obsidian.Obsidian", "Obsidian", tr!("Anotações ligadas")),
        ("calibre.calibre", "calibre", tr!("Livros digitais")),
        ("Telegram.TelegramDesktop", "Telegram", tr!("Mensagens")),
        ("Discord.Discord", "Discord", tr!("Conversa por voz e texto")),
        ("Valve.Steam", "Steam", tr!("Jogos")),
    ]
}
/// Uma cor sempre igual para o mesmo programa.
fn tint(id: &str) -> Color {
    let n = id.bytes().fold(7u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32));
    rgb([0x5b8def, 0x9b6cf0, 0xd9608c, 0xdb7a45, 0x4aa672, 0x3b9fb8, 0xb08b2e, 0x7a86a8][n as usize % 8])
}
impl App {
    fn list(&self) -> Vec<Item> {
        match self.page {
            FIND if self.asked.is_empty() => ideas().map(|(id, name, _)| Item { id: id.into(), name: name.into(), ..Default::default() }).into(),
            FIND => self.found.clone(),
            p => {
                let q = self.field.string().trim().to_lowercase();
                self.mine.iter().flatten().filter(|i| (p == HERE || !i.new.is_empty()) && (i.name.to_lowercase().contains(&q) || i.id.to_lowercase().contains(&q))).cloned().collect()
            }
        }
    }
    fn news(&self) -> usize {
        self.mine.iter().flatten().filter(|i| !i.new.is_empty()).count()
    }
    fn here(&self, id: &str) -> Option<&Item> {
        self.mine.iter().flatten().find(|i| i.id == id)
    }
    fn wide(size: (f32, f32)) -> bool {
        size.0 >= 860.0
    }
    fn open(&self, size: (f32, f32)) -> bool {
        self.pick.is_some() && !Self::wide(size)
    }
    fn head(&self) -> f32 {
        if self.page == NEWS && self.news() > 0 || self.page == FIND && self.asked.is_empty() { HEAD } else { 0.0 }
    }
    fn load(&self, d: &Desk<Self>) {
        let (tx, bell) = (self.tx.clone(), d.bell());
        std::thread::spawn(move || {
            let _ = tx.send(Got::Mine(get::mine()));
            bell();
        });
    }
    fn search(&mut self, d: &mut Desk<Self>) {
        d.stop(TYPED);
        let q = self.field.string().trim().to_string();
        if q == self.asked {
            return;
        }
        self.turn += 1;
        (self.asked, self.pick) = (q.clone(), None);
        self.found.clear();
        self.busy = !q.is_empty();
        d.jump(0.0);
        if self.busy {
            let (n, tx, bell) = (self.turn, self.tx.clone(), d.bell());
            std::thread::spawn(move || {
                let _ = tx.send(Got::Found(n, get::find(&q)));
                bell();
            });
        }
    }
    /// Um de cada vez: o Windows não deixa dois instaladores juntos.
    fn next(&mut self, d: &Desk<Self>) {
        if self.jobs.iter().any(|j| j.state == State::Working) {
            return;
        }
        if let Some(j) = self.jobs.iter_mut().find(|j| j.state == State::Waiting) {
            j.state = State::Working;
            let (verb, id, tx, bell) = (j.verb, j.id.clone(), self.tx.clone(), d.bell());
            std::thread::spawn(move || {
                let r = get::act(verb, &id);
                let _ = tx.send(Got::Did(r));
                bell();
            });
        }
    }
    fn add(&mut self, verb: Verb, id: &str) {
        if self.jobs.iter().any(|j| j.id == id && matches!(j.state, State::Waiting | State::Working)) {
            return;
        }
        self.jobs.retain(|j| j.id != id);
        self.jobs.push(Job { verb, id: id.into(), state: State::Waiting });
    }
    fn left(&self) -> usize {
        self.jobs.iter().filter(|j| matches!(j.state, State::Waiting | State::Working)).count()
    }
    fn pick(&mut self, d: &mut Desk<Self>, i: usize) {
        let Some(x) = self.list().get(i).cloned() else { return };
        self.pick = Some(i);
        if self.about.as_ref().is_some_and(|a| a.0 == x.id) {
            return;
        }
        self.about = None;
        let (tx, bell) = (self.tx.clone(), d.bell());
        std::thread::spawn(move || {
            let v = get::about(&x.id);
            let _ = tx.send(Got::About(x.id, v));
            bell();
        });
    }
    /// O botão certo de um programa, ou o que está acontecendo com ele.
    fn button(&self, p: &mut Painter, ui: &mut Ui<Act>, r: Rect, i: usize, x: &Item) {
        let pal = ui.pal;
        let job = self.jobs.iter().find(|j| j.id == x.id);
        let note = |p: &Painter, s: &str, c| p.text(s, r, style(12.5, 600, c, Align::Center));
        match job.map(|j| (&j.state, j.verb)) {
            Some((State::Waiting, _)) => return note(p, tr!("Na fila"), pal.dim),
            Some((State::Working, v)) => return note(p, match v { Verb::Add => tr!("Instalando…"), Verb::Raise => tr!("Atualizando…"), Verb::Drop => tr!("Tirando…") }, pal.accent),
            Some((State::Done, v)) => return note(p, if v == Verb::Drop { tr!("Tirado") } else { tr!("Pronto") }, pal.good),
            _ => {}
        }
        let mine = self.here(&x.id);
        if mine.is_some_and(|m| !m.new.is_empty()) {
            ui.button(p, r, tr!("Atualizar agora"), Tone::Accent, Act::Do(Verb::Raise, i));
        } else if mine.is_some() && self.page == HERE {
            ui.button(p, r, tr!("Tirar"), Tone::Plain, Act::Do(Verb::Drop, i));
        } else if mine.is_some() {
            note(p, tr!("Instalado"), pal.dim);
        } else {
            ui.button(p, r, tr!("Instalar"), if self.page == FIND && !self.asked.is_empty() { Tone::Accent } else { Tone::Plain }, Act::Do(Verb::Add, i));
        }
    }
    fn badge(p: &mut Painter, r: Rect, x: &Item) {
        p.fill(r, r.w * 0.28, tint(&x.id));
        p.text(&x.name.chars().next().unwrap_or('?').to_uppercase().to_string(), r, style(r.w * 0.45, 700, Color::WHITE, Align::Center));
    }
    fn details(&self, p: &mut Painter, ui: &mut Ui<Act>, r: Rect) {
        let pal = ui.pal;
        let (Some(i), list) = (self.pick, self.list()) else { return };
        let Some(x) = list.get(i) else { return };
        ui.card(p, r);
        let (l, w) = (r.x + 18.0, r.w - 36.0);
        let mut y = r.y + 18.0;
        if !Self::wide(ui.size) {
            ui.icon(p, rect(r.right() - 48.0, r.y + 12.0, 34.0, 34.0), '\u{E72B}', false, tr!("Voltar"), Act::Back);
        }
        Self::badge(p, rect(l, y, 48.0, 48.0), x);
        p.text(&x.name, rect(l + 62.0, y + 3.0, w - 62.0 - if Self::wide(ui.size) { 0.0 } else { 36.0 }, 24.0), style(16.5, 650, pal.text, Align::Left));
        p.text(&x.id, rect(l + 62.0, y + 27.0, w - 62.0, 18.0), style(12.0, 450, pal.faint, Align::Left));
        y += 64.0;
        // Quem tem versão nova mostra o botão dela na lista; aqui também se tira.
        let both = self.here(&x.id).is_some_and(|m| !m.new.is_empty()) && !self.jobs.iter().any(|j| j.id == x.id && !matches!(j.state, State::Failed(_)));
        self.button(p, ui, rect(l, y, if both { w - 98.0 } else { w }, 36.0), i, x);
        if both {
            ui.button(p, rect(l + w - 90.0, y, 90.0, 36.0), tr!("Tirar"), Tone::Plain, Act::Do(Verb::Drop, i));
        }
        y += 50.0;
        if let Some(State::Failed(s)) = self.jobs.iter().find(|j| j.id == x.id).map(|j| &j.state) {
            let s = if s.is_empty() { tr!("O Windows não disse o motivo.") } else { s };
            let h = lines(p, s, w) * 18.0;
            p.text(s, rect(l, y, w, h), TextStyle { wrap: true, ..style(12.5, 500, pal.warn, Align::Left) });
            y += h + 10.0;
        }
        let Some((_, v)) = self.about.as_ref().filter(|a| a.0 == x.id) else {
            p.text(tr!("Lendo…"), rect(l, y, w, 20.0), style(12.5, 500, pal.dim, Align::Left));
            return;
        };
        if v.is_empty() {
            p.text(tr!("Quem publica não contou mais nada."), rect(l, y, w, 20.0), style(12.5, 500, pal.dim, Align::Left));
        }
        p.clip(rect(r.x, r.y, r.w, r.h - 10.0));
        for (n, (k, t)) in v.iter().enumerate() {
            let link = t.starts_with("https://") || t.starts_with("http://");
            // Um endereço é uma linha; um texto, até sete.
            let h = if link { 18.0 } else { lines(p, t, w).min(7.0) * 18.0 };
            if y + 18.0 > r.bottom() - 12.0 {
                break;
            }
            p.text(k, rect(l, y, w, 17.0), style(11.5, 600, pal.faint, Align::Left));
            let b = rect(l, y + 17.0, w, h.min(r.bottom() - y - 30.0).max(18.0));
            p.text(t, b, TextStyle { wrap: !link, ..style(12.5, 450, if link { pal.accent } else { pal.text }, Align::Left) });
            if link {
                ui.hit(b, Act::Link(n));
            }
            y += h + 27.0;
        }
        p.unclip();
    }
}
/// Quantas linhas o texto toma nesta largura.
fn lines(p: &Painter, s: &str, w: f32) -> f32 {
    s.lines().map(|l| (p.measure(l, 12.5, 500) * 1.05 / w).ceil().max(1.0)).sum()
}

impl Program for App {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothStore", name: "Loja", folder: "Smooth Store", icon: '\u{E719}', size: (1000.0, 700.0), min: (620.0, 440.0) };
    fn new(d: &mut Desk<Self>) -> Result<Self> {
        let (tx, rx) = channel();
        let there = cfg!(debug_assertions) && !std::env::args().any(|a| a == "--sem") || get::exe().is_some() && !cfg!(debug_assertions);
        let page = if std::env::args().any(|a| a == "--atualizar") { NEWS } else { FIND };
        let mut a = App { page, field: Field::new(""), found: vec![], turn: 0, busy: false, asked: String::new(), mine: None, jobs: vec![], pick: None, about: None, tx, rx, there, leave: false };
        if there {
            a.load(d);
            if let Some(q) = std::env::args().nth(1).filter(|q| !q.starts_with("--")) {
                a.field = Field::new(&q);
                a.search(d);
            }
        }
        Ok(a)
    }
    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let ((w, h), pal) = (ui.size, ui.pal);
        if !self.there {
            p.icon('\u{E719}', rect(0.0, h * 0.5 - 100.0, w, 50.0), 38.0, pal.faint);
            p.text(tr!("Falta o Instalador de Aplicativo do Windows"), rect(20.0, h * 0.5 - 40.0, w - 40.0, 24.0), style(16.0, 650, pal.text, Align::Center));
            p.text(tr!("É ele que traz os programas. Vem da loja da Microsoft, de graça."), rect(20.0, h * 0.5 - 12.0, w - 40.0, 20.0), style(13.0, 450, pal.dim, Align::Center));
            ui.button(p, rect(w * 0.5 - 90.0, h * 0.5 + 24.0, 180.0, 40.0), tr!("Abrir na loja"), Tone::Accent, Act::Winget);
            return;
        }
        let n = self.news();
        let news = if n > 0 { tr!("Atualizações ({})", n) } else { tr!("Atualizações").into() };
        let tabs = 340.0;
        ui.field(p, rect(PAD, BAR, w - tabs - 3.0 * PAD, 40.0), '\u{E721}', if self.page == FIND { tr!("Procurar um programa") } else { tr!("Procurar aqui") }, &self.field, true, Act::Field);
        ui.choice(p, rect(w - tabs - PAD, BAR, tabs, 40.0), &[(tr!("Procurar"), Act::Page(FIND)), (&news, Act::Page(NEWS)), (tr!("Instalados"), Act::Page(HERE))], self.page);
        let wide = Self::wide(ui.size);
        let side = if wide { rect(w - SIDE - PAD, TOP, SIDE, h - TOP - PAD) } else { rect(PAD, TOP, w - 2.0 * PAD, h - TOP - PAD) };
        if self.pick.is_some() {
            self.details(p, ui, side);
        } else if wide {
            ui.card(p, side);
            p.text(tr!("Escolha um programa para saber mais."), side.inset(12.0, 0.0), style(13.0, 500, pal.faint, Align::Center));
        }
        if self.list().is_empty() && !self.open(ui.size) {
            let s = match self.page {
                FIND if self.busy => tr!("Procurando…"),
                FIND => tr!("Nada com esse nome"),
                _ if self.mine.is_none() => tr!("Olhando o que há aqui…"),
                NEWS if self.field.is_empty() => tr!("Tudo em dia"),
                _ => tr!("Nada com esse nome"),
            };
            p.text(s, rect(PAD, TOP + 60.0, if wide { w - SIDE - 3.0 * PAD } else { w - 2.0 * PAD }, 30.0), style(14.0, 500, pal.dim, Align::Center));
        }
    }
    fn body(&mut self, (w, h): (f32, f32)) -> Option<(Rect, f32)> {
        if !self.there || self.open((w, h)) {
            return None;
        }
        let side = if Self::wide((w, h)) { SIDE + PAD } else { 0.0 };
        Some((rect(PAD, TOP, w - 2.0 * PAD - side, h - TOP - PAD), self.head() + self.list().len() as f32 * ROW))
    }
    fn draw_body(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (w, pal) = (ui.size.0 - 6.0, ui.pal);
        // Aqui a largura é a da lista, não a da janela.
        let top = self.head();
        if self.page == NEWS && top > 0.0 {
            p.text(tr!("Ao atualizar, você aceita as licenças de quem publica."), rect(6.0, 0.0, w - 170.0, 40.0), style(12.5, 500, pal.dim, Align::Left));
            ui.button(p, rect(w - 150.0, 3.0, 150.0, 36.0), tr!("Atualizar todos"), Tone::Accent, Act::All);
        } else if top > 0.0 {
            p.text(tr!("Para começar"), rect(6.0, 8.0, w, 34.0), style(13.0, 600, pal.dim, Align::Left));
        }
        let idea = self.page == FIND && self.asked.is_empty();
        for (i, x) in self.list().iter().enumerate() {
            let r = rect(0.0, top + i as f32 * ROW, w, ROW - 6.0);
            if !p.sees(r) {
                continue;
            }
            ui.card(p, r);
            if self.pick == Some(i) {
                p.stroke(r, 14.0, 1.5, pal.accent);
            }
            ui.round(r, 14.0, Act::Pick(i));
            Self::badge(p, rect(r.x + 11.0, r.cy() - 19.0, 38.0, 38.0), x);
            let t = rect(r.x + 62.0, r.y, r.w - 62.0 - 144.0, r.h);
            p.text(&x.name, rect(t.x, t.y + 9.0, t.w, 21.0), style(13.5, 600, pal.text, Align::Left));
            let failed = self.jobs.iter().find(|j| j.id == x.id).and_then(|j| if let State::Failed(s) = &j.state { Some(s) } else { None });
            let (s, c) = match failed {
                Some(s) => (if s.is_empty() { tr!("Não deu certo").to_string() } else { tr!("Não deu certo: {}", s) }, pal.warn),
                None if idea => (ideas()[i].2.to_string(), pal.dim),
                None if !x.new.is_empty() && self.page != FIND => (format!("{}  →  {}", x.ver, x.new), pal.dim),
                None => (if x.ver.is_empty() { x.id.clone() } else { format!("{}  ·  {}", x.ver, x.id) }, pal.dim),
            };
            p.text(&s, rect(t.x, t.y + 30.0, t.w, 18.0), style(12.0, 450, c, Align::Left));
            self.button(p, ui, rect(r.right() - 132.0, r.cy() - 16.0, 120.0, 32.0), i, x);
        }
    }
    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        match a {
            Act::Page(n) => {
                if self.page != n {
                    (self.page, self.pick) = (n, None);
                    self.field.wipe();
                    self.asked.clear();
                    self.found.clear();
                    self.turn += 1;
                    self.busy = false;
                    d.jump(0.0);
                }
            }
            Act::Field => {}
            Act::Pick(i) => self.pick(d, i),
            Act::Back => self.pick = None,
            Act::Do(v, i) => {
                let Some(x) = self.list().get(i).cloned() else { return Ok(()) };
                let r = |text, tone| vec![Reply { text, tone, act: Some(Act::Sure(v, i)) }, Reply { text: tr!("Cancelar"), tone: Tone::Plain, act: None }];
                match v {
                    Verb::Add => d.ask(tr!("Instalar {}?", x.name), tr!("Vem de quem publica o programa. Ao instalar, você aceita a licença dele. O instalador pode pedir a permissão do administrador."), r(tr!("Instalar"), Tone::Accent))?,
                    Verb::Drop => d.ask(tr!("Tirar {}?", x.name), tr!("O programa sai deste computador. O que fazer com os arquivos dele quem decide é o desinstalador do próprio programa."), r(tr!("Tirar"), Tone::Red))?,
                    Verb::Raise => return self.act(d, Act::Sure(v, i)),
                }
            }
            Act::Sure(v, i) => {
                if let Some(x) = self.list().get(i).cloned() {
                    self.add(v, &x.id);
                    self.next(d);
                }
            }
            Act::All => {
                let v: Vec<String> = self.list().into_iter().map(|i| i.id).collect();
                for id in v {
                    self.add(Verb::Raise, &id);
                }
                self.next(d);
            }
            Act::Again => {
                self.mine = None;
                self.jobs.retain(|j| matches!(j.state, State::Waiting | State::Working));
                self.load(d);
            }
            Act::Link(n) => {
                if let Some((_, u)) = self.about.as_ref().and_then(|a| a.1.get(n)) {
                    ops::browse(u);
                }
            }
            Act::Close => {
                self.leave = true;
                d.quit();
            }
            Act::Winget => {
                if !cfg!(debug_assertions) {
                    unsafe { windows::Win32::UI::Shell::ShellExecuteW(None, w!("open"), w!("ms-windows-store://pdp/?productid=9NBLGGH4NNS1"), None, None, windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL) };
                }
            }
        }
        d.paint();
        Ok(())
    }
    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        let (ctrl, shift) = (win::held(VK_CONTROL), win::held(VK_SHIFT));
        match e {
            Ev::Timer(TYPED) => {
                if self.page == FIND {
                    self.search(d);
                }
                d.paint();
            }
            Ev::Wake => {
                while let Ok(g) = self.rx.try_recv() {
                    match g {
                        Got::Found(n, v) if n == self.turn => (self.found, self.busy) = (v, false),
                        Got::Found(..) => {}
                        Got::Mine(v) => {
                            // A lista muda de tamanho: o escolhido segue pelo nome.
                            let was = self.pick.and_then(|i| self.list().get(i).map(|x| x.id.clone()));
                            self.mine = Some(v);
                            self.pick = was.and_then(|id| self.list().iter().position(|x| x.id == id));
                        }
                        Got::About(id, v) => {
                            if self.pick.and_then(|i| self.list().get(i).map(|x| x.id == id)) == Some(true) {
                                self.about = Some((id, v));
                            }
                        }
                        Got::Did(r) => {
                            if let Some(j) = self.jobs.iter_mut().find(|j| j.state == State::Working) {
                                j.state = r.map_or_else(State::Failed, |_| State::Done);
                            }
                            self.next(d);
                            // Com a fila vazia, vê de novo o que há aqui.
                            if self.left() == 0 {
                                self.load(d);
                            }
                        }
                    }
                }
                let n = self.left();
                d.sub = if n > 0 { tr!("{} na fila", n) } else { String::new() };
                d.paint();
            }
            Ev::Char(c) if self.there && !c.is_control() && !(ctrl && !win::held(VK_MENU)) => {
                self.field.insert(&c.to_string());
                self.typed(d);
            }
            Ev::Key(k) if self.there => {
                let k = VIRTUAL_KEY(k);
                match k {
                    VK_ESCAPE if self.pick.is_some() => self.pick = None,
                    VK_ESCAPE if !self.field.is_empty() => {
                        self.field.wipe();
                        self.typed(d);
                    }
                    VK_ESCAPE => d.quit(),
                    VK_RETURN if self.page == FIND && self.field.string().trim() != self.asked => self.search(d),
                    VK_RETURN => {
                        if let Some(i) = self.pick {
                            let x = self.list()[i].clone();
                            let verb = match self.here(&x.id) {
                                None => Some(Verb::Add),
                                Some(m) if !m.new.is_empty() => Some(Verb::Raise),
                                _ => None,
                            };
                            if let Some(v) = verb {
                                return self.act(d, Act::Do(v, i));
                            }
                        }
                    }
                    VK_F5 => return self.act(d, Act::Again),
                    VK_TAB if ctrl => return self.act(d, Act::Page((self.page + if shift { 2 } else { 1 }) % 3)),
                    VK_DOWN | VK_UP => {
                        let n = self.list().len();
                        if n > 0 {
                            let i = match self.pick {
                                None => 0,
                                Some(i) if k == VK_DOWN => (i + 1).min(n - 1),
                                Some(i) => i.saturating_sub(1),
                            };
                            self.pick(d, i);
                            let (y, long) = (self.head() + i as f32 * ROW, d.size.1 - TOP - PAD);
                            if y < d.unrolled() {
                                d.scroll_to(if i == 0 { 0.0 } else { y }, d.theme.motion.sink())?;
                            } else if y + ROW > d.unrolled() + long {
                                d.scroll_to(y + ROW - long, d.theme.motion.sink())?;
                            }
                        }
                    }
                    VK_V if ctrl => {
                        let t: String = ops::text().unwrap_or_default().chars().filter(|c| !c.is_control()).take(80).collect();
                        self.field.insert(&t);
                        self.typed(d);
                    }
                    VK_C if ctrl => {
                        let t = self.field.marked();
                        if !t.is_empty() {
                            let _ = ops::put_text(d.hwnd, &t);
                        }
                    }
                    _ => match self.field.key(k, ctrl, shift) {
                        Did::Nothing => return Ok(()),
                        Did::Changed => self.typed(d),
                        Did::Moved => {}
                    },
                }
                d.paint();
            }
            _ => {}
        }
        Ok(())
    }
    fn closing(&mut self, d: &mut Desk<Self>) -> bool {
        // O que está instalando termina sozinho; o que espera na fila se perderia.
        let n = self.jobs.iter().filter(|j| j.state == State::Waiting).count();
        if n == 0 || self.leave {
            return true;
        }
        let _ = d.ask(tr!("Fechar com {} na fila?", n), tr!("O que já começou termina sozinho. Os da fila não serão feitos."), vec![Reply { text: tr!("Fechar"), tone: Tone::Accent, act: Some(Act::Close) }, Reply { text: tr!("Voltar"), tone: Tone::Plain, act: None }]);
        false
    }
}
impl App {
    fn typed(&mut self, d: &mut Desk<Self>) {
        self.pick = None;
        if self.page == FIND {
            d.timer(TYPED, 450);
        } else {
            d.jump(0.0);
        }
        d.paint();
    }
}
fn main() {
    shell::run::<App>();
}
