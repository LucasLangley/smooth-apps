//! Uma equipe de agentes do Claude Code e do Codex, em canais e conversas, sem servidor nenhum.
#![windows_subsystem = "windows"]
mod brain;
mod chart;
mod chief;
mod draw;
#[cfg(debug_assertions)]
mod fake;
mod json;
mod mind;
mod model;
mod office;
mod store;
mod t3;
mod team;
mod text;
mod web;
mod when;

use brain::{Ask, Out};
use draw::Row as Line;
use smooth_base::area::Area;
use smooth_base::field::{Did, Field};
use smooth_base::menu::{Item, Row};
use smooth_base::shell::{self, About, Desk, Program, Reply, Tone, Ui, BAR, MINE, PAD};
use smooth_base::win::{self, Ev};
use smooth_base::{boot, files, ops, pic::Image, pick, tr};
use smooth_compose::{Bitmap, Painter};
use smooth_shapes::Rect;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use store::{Agent, Book, Brain, Chat, Kind, Leave, Msg, Room, Routine, State, Step, Web, ME};
use text::{Click, Page, Spot};
use windows::core::Result;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::WindowsAndMessaging::{IsIconic, IsWindow, PostQuitMessage};

/// O que se marcou no texto de um balão.
#[derive(Clone, Copy, PartialEq)]
struct Mark {
    id: u64,
    side: bool,
    from: Spot,
    to: Spot,
}
/// Uma conversa segurada na lista da esquerda.
#[derive(Clone, Copy)]
struct Lift {
    room: u32,
    /// Onde foi pega, onde o ponteiro está, e a que distância do alto da linha.
    from: (f32, f32),
    at: (f32, f32),
    grab: f32,
    moved: bool,
    /// Desistiu com Esc: soltar não faz mais nada.
    off: bool,
}
const TICK: usize = MINE;
const HAUL: usize = MINE + 5;
const TUG: usize = MINE + 3;
const SAVE: usize = MINE + 1;
const TIDY: usize = MINE + 40;
const CLOCK: usize = MINE + 2;
const STAGE: usize = MINE + 4;
/// O quanto da conversa se lê ao abrir.
const TAIL: u64 = 96 << 10;

const SAY: usize = 0;
const REPLY: usize = 1;
const NAME: usize = 2;
const ROLE: usize = 3;
const TEXT: usize = 4;
const FIELDS: usize = 5;
/// O lado maior de uma imagem na conversa.
pub const PIC: f32 = 420.0;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Look {
    Chat,
    Agent,
    Room,
    Routine,
    /// As conversas do T3 Code.
    Bring,
    /// O que um agente guardou.
    Mind,
    /// O nome de um espaço.
    Space,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Say {
    Yes,
    /// Daqui em diante, nesta conversa, mudar arquivos não pergunta mais.
    Always,
    No,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    Field(usize),
    Room(u32),
    RoomMenu(u32),
    /// Fixa a conversa no alto da lista, ou solta.
    Fix(u32),
    NewAgent,
    EditAgent(u32),
    Crown(u32),
    NewRoom,
    EditRoom(u32),
    Save,
    Cancel,
    DropAgent(u32),
    DropAgentNow(u32),
    DropRoom(u32),
    DropRoomNow(u32),
    Brain(Brain),
    Model(&'static str),
    /// As versões do modelo, e uma delas; `None` é sempre a mais nova.
    Versions,
    Version(Option<usize>),
    Effort(&'static str),
    Leave(Leave),
    Folder,
    OpenFolder(u32),
    Full,
    /// As ferramentas que ele usa sem perguntar, e tirar uma delas (ou todas).
    Trusted,
    Distrust(Option<usize>),
    Web(Web),
    Browser(u32),
    Member(u32),
    Send(usize),
    Mention(u32),
    Stop(usize),
    Answer(usize, Say),
    Wide(usize),
    /// O navegador de quem trabalha, maior ou menor.
    Zoom(usize),
    /// A pessoa assume o navegador dele, devolve, ou diz que não vai.
    Hand(usize, web::Order),
    /// Tira o navegador da conversa.
    Fold,
    Steps(u64),
    /// Todas as imagens de uma mensagem, ou só as quatro primeiras.
    Spread(u64),
    /// O que quem respondeu nesta mensagem falou com um colega.
    Told(u64, u32),
    Thread(u64),
    CloseThread,
    Older,
    Click(u64, bool, Click),
    Follow(u64, bool, usize, usize),
    MsgMenu(u64),
    CopyMsg(u64),
    /// Marcar o texto de um balão, no tópico ou fora dele, e o que se faz com o trecho.
    Words(u64, bool),
    CopyMark,
    QuoteMark,
    /// Cita a mensagem inteira, e desiste de citar.
    Quote(u64, bool),
    Unquote(usize, usize),
    DropMsg(u64),
    DropMsgNow(u64),
    Pic(u64, u8),
    CopyPic(u64, u8),
    SavePic(u64, u8),
    ShowPic(u64, u8),
    NewRoutine,
    EditRoutine(u32),
    RoutineMenu(u32),
    RoutineNow(u32),
    RoutineOn(u32),
    DropRoutine(u32),
    DropRoutineNow(u32),
    Every(u16),
    Day(u8),
    Place(u32),
    Boot,
    Bring,
    Talk(usize),
    /// Abre a pasta de um agente no T3 Code.
    ToT3(u32),
    /// Escolhe o que anexar, e tira um dos escolhidos.
    Clip(usize),
    Unclip(usize, usize),
    OpenFile(u64, u8),
    Quiet,
    Mind(u32),
    DropNote(u64),
    DropNoteNow(u64),
    OpenSkill(usize),
    DropSkill(usize),
    DropSkillNow(usize),
    Spaces,
    /// `None` mostra tudo.
    Space(Option<usize>),
    /// Um espaço novo, já com esta conversa se não for 0.
    NewSpace(u32),
    RenameSpace,
    DropSpace,
    MoveMenu(u32),
    Move(u32, Option<usize>),
}
struct Run {
    id: usize,
    agent: u32,
    room: u32,
    thread: u64,
    hop: u8,
    /// Até que mensagem ele leu para responder.
    upto: u64,
    line: Option<brain::Line>,
    text: String,
    steps: Vec<(String, Step)>,
    pics: Vec<String>,
    chats: Vec<Chat>,
    asks: Vec<Ask>,
    start: Instant,
    /// A mensagem da rotina calada que o chamou; 0 é nenhuma.
    quiet: u64,
    mine: bool,
    ended: bool,
    stopped: bool,
    /// A sessão se perdeu, e ele vai recomeçar sem ela.
    again: bool,
    wide: bool,
    /// O que ele vê no navegador, e a foto no tamanho em que aparece.
    view: Option<web::View>,
    lens: RefCell<Option<(u32, Rc<Bitmap>)>>,
    big: bool,
    /// Com quem está o navegador dele, e o que ele pediu à pessoa.
    hand: (web::Hand, String),
}
#[derive(Clone, Copy, PartialEq, Debug)]
struct Wait {
    agent: u32,
    room: u32,
    thread: u64,
    hop: u8,
    quiet: u64,
    /// Foi a pessoa que escreveu agora: só assim o principal muda a equipe.
    mine: bool,
}
/// O navegador de um agente, que está com a pessoa, dentro da conversa.
struct Stage {
    agent: u32,
    room: u32,
    since: Instant,
    /// A janela que já se viu.
    win: Option<HWND>,
    /// O agente parou com ela na mão: abre um comum no lugar, assim que o dele fechar.
    again: bool,
}
/// Uma mensagem do principal a um colega, e o que ele respondeu.
struct Owed {
    run: usize,
    agent: u32,
    room: u32,
    msg: u64,
    said: Option<String>,
}
/// O principal esperando por respostas: onde pôr o que vier, e até quando.
struct Hold {
    run: usize,
    back: PathBuf,
    until: Instant,
    /// Só espera pelas mensagens a partir desta.
    since: u64,
}
pub struct Crew {
    dir: PathBuf,
    book: Book,
    /// O arquivo da equipe existe e não deu para ler: nada se grava por cima.
    broken: bool,
    real: bool,
    look: Look,
    room: u32,
    msgs: Vec<Msg>,
    more: bool,
    read: u64,
    thread: Option<u64>,
    runs: Vec<Run>,
    waits: Vec<Wait>,
    owed: Vec<Owed>,
    holds: Vec<Hold>,
    stage: Option<Stage>,
    /// Chegou um pedido na pasta deles.
    knock: Arc<AtomicBool>,
    count: usize,
    always: HashSet<(u32, u32, String)>,
    tx: Sender<(usize, Out)>,
    rx: Receiver<(usize, Out)>,
    fields: [Field; FIELDS],
    left: [f32; FIELDS],
    areas: [Area; FIELDS],
    focus: usize,
    held: bool,
    drafts: HashMap<u32, String>,
    /// O que vai junto da próxima mensagem de cada conversa e tópico.
    clips: HashMap<(u32, u64), Vec<PathBuf>>,
    /// Os trechos que cada uma cita, na ordem em que foram escolhidos: de quem é, e ele.
    quotes: HashMap<(u32, u64), Vec<(u32, String)>>,
    mark: Option<Mark>,
    lift: Option<Lift>,
    /// Onde está o texto de cada balão à vista, no tópico ou fora dele.
    words: RefCell<Vec<(bool, u64, f32, f32)>>,
    /// O que se edita: um agente, ou um canal.
    agent: Agent,
    place: Room,
    routine: Routine,
    talks: Vec<t3::Talk>,
    /// O espaço à vista; vazio mostra todos.
    space: String,
    /// O espaço a renomear (vazio é um novo), e a conversa que vai para ele.
    naming: (String, u32),
    /// De quem é a memória aberta, e ela.
    mind: (u32, Vec<mind::Note>, Vec<mind::Skill>),
    /// A altura de cada linha dela, para uma largura.
    mind_h: (f32, Vec<f32>),
    /// O T3 Code está neste computador, e abrir algo nele avisa por aqui.
    t3: bool,
    opened: (Sender<bool>, Receiver<bool>),
    /// As imagens à vista, do tamanho em que aparecem.
    pics: RefCell<HashMap<(PathBuf, u32, u32), Option<Rc<Bitmap>>>>,
    sizes: RefCell<HashMap<PathBuf, (f32, f32)>>,
    /// Onde cada uma está, no tópico ou fora dele.
    spots: RefCell<Vec<(bool, u64, u8, Rect)>>,
    pages: HashMap<(u64, bool), Page>,
    types: Option<text::Types>,
    paras: HashMap<usize, (f32, bool, smooth_compose::painter::Para)>,
    rows: [Vec<Line>; 2],
    tall: [f32; 2],
    open: HashSet<u64>,
    /// As mensagens com todas as imagens à vista, e as conversas com colegas abertas.
    spread: HashSet<u64>,
    told: HashSet<(u64, u32)>,
    /// O quanto rolaram a lista da esquerda, o tópico e a lista de quem está no canal.
    slide: [f32; 3],
    slack: [f32; 3],
    say_h: [f32; 2],
    /// A altura da conversa no último desenho.
    high: f32,
    /// Quantas vezes se desenhou desde que a memória do desenho foi devolvida.
    drawn: u32,
    over: Option<(bool, u64)>,
    active: bool,
    called: Option<u32>,
    tray: bool,
    have: [bool; 2],
}

fn trim(s: &str, n: usize) -> String {
    let s: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() > n { s.chars().take(n).collect::<String>() + "…" } else { s }
}
/// O texto como está, até um tamanho.
fn long(s: &str, n: usize) -> String {
    if s.chars().count() > n { s.chars().take(n).collect::<String>() + "… (continua na conversa)" } else { s.into() }
}
/// Com que nome as ferramentas do principal pedem por um trabalho.
fn pass(run: usize) -> String {
    format!("{}-{run}", std::process::id())
}
/// Quantos anexos numa mensagem, e o tamanho de cada um.
const CLIPS: usize = 12;
const HEAVY: u64 = 100 << 20;
const RUNS: [&str; 16] = ["exe", "com", "scr", "msi", "bat", "cmd", "ps1", "vbs", "js", "jse", "wsf", "hta", "reg", "lnk", "url", "jar"];
/// A pasta passageira de uma imagem colada.
const STUCK: &str = "smooth-crew-colada-";
fn unstick(p: &Path) {
    if let Some(d) = p.parent().filter(|d| d.file_name().is_some_and(|n| n.to_string_lossy().starts_with(STUCK))) {
        let _ = std::fs::remove_dir_all(d);
    }
}
impl Crew {
    fn name(&self, id: u32) -> String {
        if let Some(g) = store::GUESTS.iter().find(|g| g.0 == id) {
            return if g.1 == "outro" { tr!("Outro programa").into() } else { g.2.into() };
        }
        if id == ME { tr!("Você").into() } else { self.book.agent(id).map_or_else(|| tr!("Agente apagado").into(), |a| a.name.clone()) }
    }
    fn title(&self, r: &Room) -> String {
        if r.direct && r.name.is_empty() { r.who.first().map_or(String::new(), |a| self.name(*a)) } else { r.name.clone() }
    }
    fn team(&self, r: &Room) -> Vec<&Agent> {
        r.who.iter().filter_map(|a| self.book.agent(*a)).collect()
    }
    fn here(&self) -> Option<&Room> {
        self.book.room(self.room)
    }
    /// Quem vai responder a este texto.
    fn targets(&self, text: &str, thread: u64) -> Vec<u32> {
        self.here().map_or(vec![], |r| self.picked(r, text, thread))
    }
    fn picked(&self, r: &Room, text: &str, thread: u64) -> Vec<u32> {
        if r.direct {
            return r.who.clone();
        }
        let v = team::called(text, &self.team(r), true);
        if v.is_empty() { team::default(r, if r.id == self.room { &self.msgs } else { &[] }, thread).into_iter().collect() } else { v }
    }
    /// O nome que se escreve depois do `@`, e quem serve.
    fn hint(&self, f: usize) -> Vec<u32> {
        let Some(r) = self.here().filter(|_| self.look == Look::Chat && self.focus == f) else { return vec![] };
        let s = self.fields[f].part(0, self.fields[f].caret);
        let Some((a, q)) = s.rsplit_once('@').filter(|x| x.1.chars().count() < 24 && !x.1.contains('\n')) else { return vec![] };
        if a.chars().last().is_some_and(char::is_alphanumeric) {
            return vec![];
        }
        let q = files::plain(q);
        // Na conversa com um só, o @ é de quem ele alcança.
        let v = if r.direct { r.who.first().map_or(vec![], |a| chief::mates(&self.book, *a)) } else { self.team(r) };
        v.iter().filter(|x| files::plain(&x.name).starts_with(&q) && files::plain(&x.name) != q).map(|x| x.id).take(6).collect()
    }
    /// Os colegas que a pessoa citou na conversa com um só: os que ele alcança, e os que não.
    fn cited(&self, r: &Room, text: &str) -> (Vec<String>, Vec<String>) {
        let Some(me) = r.who.first().copied().filter(|_| r.direct) else { return Default::default() };
        let all: Vec<&Agent> = self.book.agents.iter().filter(|a| a.id != me).collect();
        let mates: Vec<u32> = chief::mates(&self.book, me).iter().map(|a| a.id).collect();
        let (a, b): (Vec<u32>, Vec<u32>) = team::called(text, &all, false).into_iter().partition(|a| mates.contains(a));
        let names = |v: Vec<u32>| v.into_iter().map(|a| self.name(a)).collect();
        (names(a), names(b))
    }
    /// Quem responde ao que está escrito neste campo. Citar um agente num canal é falar com ele.
    fn aims(&self, f: usize, text: &str, thread: u64) -> Vec<u32> {
        if let Some(r) = self.here().filter(|r| !r.direct && team::called(text, &self.team(r), true).is_empty()) {
            let mut who = vec![];
            for (from, _) in self.quotes(f) {
                if r.who.contains(from) && !who.contains(from) {
                    who.push(*from);
                }
            }
            if !who.is_empty() {
                return who;
            }
        }
        self.targets(text, thread)
    }
    fn quotes(&self, f: usize) -> &[(u32, String)] {
        self.quotes.get(&(self.room, if f == REPLY { self.thread.unwrap_or(0) } else { 0 })).map_or(&[], |v| v)
    }
    fn cite(&mut self, d: &mut Desk<Self>, id: u64, side: bool, s: String) {
        let (at, n) = draw::part(id).map_or((id, None), |(m, n)| (m, Some(n)));
        let from = self.msgs.iter().find(|m| m.id == at).map(|m| (m.from, &m.chats)).or_else(|| self.runs.iter().find(|r| draw::live(r.id) == at).map(|r| (r.agent, &r.chats)));
        // Numa conversa com um colega, as pares são de quem escreveu e as ímpares, do colega.
        let from = from.map(|(a, v)| n.filter(|n| n % 2 == 1).and_then(|n| v.get(n / 2)).map_or(a, |c| c.with));
        let Some(from) = from.filter(|_| !s.trim().is_empty()) else { return };
        // As colunas de uma tabela não se alinham numa citação.
        let s = s.replace('\t', " · ");
        let s = if s.chars().count() > 3000 { s.chars().take(3000).collect::<String>() + "…" } else { s };
        let (was, f) = (self.stuck(d), if side { REPLY } else { SAY });
        let high = self.tower(d.size, side);
        let v = self.quotes.entry((self.room, if side { self.thread.unwrap_or(0) } else { 0 })).or_default();
        if !v.iter().any(|q| q.0 == from && q.1 == s) {
            v.push((from, s));
            // A caixa cresce, e quem estava no fim da conversa continua no fim.
            self.say_h[side as usize] += self.tower(d.size, side) - high;
        }
        self.focus = f;
        self.follow(d, was);
    }
    /// A resposta que chegou depois de a mensagem ser gravada está na conversa do colega.
    fn catch_up(&mut self, id: u64) {
        let Some(m) = self.msgs.iter_mut().find(|m| m.id == id) else { return };
        for c in m.chats.iter_mut().filter(|c| c.said.is_empty()) {
            let v = store::tail(&self.dir, c.room, TAIL * 6).0;
            c.said = v.into_iter().find(|m| m.id > c.msg && m.from == c.with && m.thread == 0).map(|m| m.text).unwrap_or_default();
        }
    }
    /// O trecho marcado neste balão.
    fn marks(&self, id: u64, side: bool) -> Option<(Spot, Spot)> {
        self.mark.filter(|m| (m.id, m.side) == (id, side)).map(|m| (m.from.min(m.to), m.from.max(m.to)))
    }
    fn marked(&self) -> Option<(u64, bool, String)> {
        let m = self.mark?;
        let s = self.pages.get(&(m.id, m.side))?.marked(self.marks(m.id, m.side)?);
        (!s.is_empty()).then_some((m.id, m.side, s))
    }
    /// O lugar do texto de um balão mais perto de um ponto da janela.
    fn word(&self, d: &Desk<Self>, (id, side): (u64, bool), (x, y): (f32, f32)) -> Option<Spot> {
        let (px, py) = self.words.borrow().iter().find(|s| (s.0, s.1) == (side, id)).map(|s| (s.2, s.3))?;
        let f = self.feed(d.size);
        let (x, y) = if side { (x, y) } else { (x - f.x, y - f.y + d.unrolled()) };
        self.pages.get(&(id, side))?.at(x - px, y - py)
    }
    /// Marcando além da borda, a conversa anda junto.
    fn tug(&mut self, d: &mut Desk<Self>) -> Result<()> {
        let (Some(m), Some(at), true) = (self.mark, d.mouse, self.held) else {
            d.stop(TUG);
            return Ok(());
        };
        let f = if m.side { self.replies(d.size).unwrap_or_default() } else { self.feed(d.size) };
        let by = (at.1 - f.bottom() + 12.0).max(0.0) - (f.y + 12.0 - at.1).max(0.0);
        // Até a mensagem acabar: as outras não entram no trecho.
        let y = self.words.borrow().iter().find(|s| (s.0, s.1) == (m.side, m.id)).map(|s| if m.side { s.3 } else { s.3 + f.y - d.unrolled() });
        let more = y.zip(self.pages.get(&(m.id, m.side))).is_some_and(|(y, p)| if by > 0.0 { y + p.h > f.bottom() - 40.0 } else { y < f.y + 40.0 });
        if by == 0.0 || !more {
            d.stop(TUG);
            return Ok(());
        }
        let by = by.clamp(-60.0, 60.0) * 0.5;
        if m.side { self.slide[1] = (self.slide[1] + by).clamp(0.0, self.slack[1]) } else { d.scroll_to(d.unrolled() + by, None)? }
        if let Some(s) = self.word(d, (m.id, m.side), at) {
            self.mark = Some(Mark { to: s, ..m });
        }
        d.timer(TUG, 30);
        d.paint();
        Ok(())
    }
    /// Uma conversa segurada na lista: parada é um clique; andando, vai para onde for solta.
    fn haul(&mut self, d: &mut Desk<Self>, room: u32, at: (f32, f32), end: bool) -> Result<()> {
        let mut l = match self.lift.take().filter(|l| l.room == room) {
            Some(l) => l,
            None if end => return Ok(()),
            None => {
                let grab = self.row(room).map_or(0.0, |y| at.1 - y);
                Lift { room, from: at, at, grab, moved: false, off: false }
            }
        };
        l.at = at;
        l.moved |= (at.1 - l.from.1).abs() > 5.0 || (at.0 - l.from.0).abs() > 12.0;
        self.lift = Some(l);
        if !end {
            if l.moved {
                self.nudge(d);
            }
            return Ok(());
        }
        d.stop(HAUL);
        let v = self.siblings(room);
        self.lift = None;
        if l.off {
            return Ok(());
        }
        if !l.moved {
            return self.act(d, Act::Room(room));
        }
        if v != self.siblings(room) {
            self.book.arrange(&v);
            self.save(d);
        }
        Ok(())
    }
    /// Arrastando perto da borda, a lista anda junto.
    fn nudge(&mut self, d: &mut Desk<Self>) {
        let s = self.shelf_rect(d.size);
        let by = self.lift.filter(|l| l.moved && !l.off).map_or(0.0, |l| (l.at.1 - s.bottom() + 34.0).max(0.0) - (s.y + 34.0 - l.at.1).max(0.0));
        let to = (self.slide[0] + by.clamp(-60.0, 60.0) * 0.25).clamp(0.0, self.slack[0]);
        if by == 0.0 || to == self.slide[0] {
            return d.stop(HAUL);
        }
        self.slide[0] = to;
        d.timer(HAUL, 30);
        d.paint();
    }
    fn mention(&mut self, id: u32) {
        let (f, name) = (self.focus, self.name(id));
        let s = self.fields[f].part(0, self.fields[f].caret);
        let Some((a, _)) = s.rsplit_once('@') else { return };
        let (from, to) = (a.chars().count(), self.fields[f].caret);
        self.fields[f].mark(from, to);
        self.fields[f].insert(&format!("@{name} "));
    }

    fn profile(&self, agent: u32) -> PathBuf {
        self.dir.join("navegador").join(agent.to_string())
    }
    fn save(&mut self, d: &mut Desk<Self>) {
        d.stop(SAVE);
        if !self.broken && !self.book.save(&self.dir) {
            d.say(tr!("Não foi possível gravar a equipe"));
        }
    }
    fn later(&self, d: &Desk<Self>) {
        d.timer(SAVE, 400);
    }
    fn stuck(&self, d: &Desk<Self>) -> bool {
        d.unrolled() >= self.tall[0] - self.feed(d.size).h - 60.0
    }
    fn follow(&mut self, d: &mut Desk<Self>, was: bool) {
        if was {
            d.jump(1e9);
        }
        d.paint();
    }
    fn load(&mut self) {
        (self.msgs, self.more) = store::tail(&self.dir, self.room, self.read);
    }
    fn within(&self, r: &Room) -> bool {
        // O principal cuida de todos os espaços e aparece em todos.
        self.space.is_empty() || r.space == self.space || self.leads(r)
    }
    fn leads(&self, r: &Room) -> bool {
        r.direct && r.who.first().and_then(|a| self.book.agent(*a)).is_some_and(|a| a.chief)
    }
    fn go(&mut self, d: &mut Desk<Self>, room: u32) {
        // Uma conversa de outro espaço traz o espaço dela.
        if let Some(s) = self.book.room(room).filter(|r| !self.within(r)).map(|r| r.space.clone()) {
            self.space = s;
        }
        let old = self.fields[SAY].string();
        self.drafts.insert(self.room, old);
        self.fields[SAY] = Field::new(&self.drafts.remove(&room).unwrap_or_default());
        self.fields[REPLY] = Field::default();
        (self.room, self.look, self.thread, self.focus, self.read, self.mark) = (room, Look::Chat, None, SAY, TAIL, None);
        // O que era da outra conversa sai da memória.
        self.pages = HashMap::new();
        self.pics = Default::default();
        self.sizes = Default::default();
        self.paras.clear();
        (self.open, self.spread, self.told) = Default::default();
        self.load();
        self.sync(d);
        self.seen(d);
        d.jump(1e9);
        d.store();
        d.paint();
    }
    /// O que se falou no T3 Code desde a última vez, quando a conversa veio de lá.
    fn sync(&mut self, d: &Desk<Self>) {
        let Some(r) = self.here().filter(|r| !r.link.is_empty() && !self.broken && !self.runs.iter().any(|x| x.room == r.id)).cloned() else { return };
        let v = t3::said(&t3::home(), &r.link, &r.synced);
        let Some(when) = v.last().map(|s| s.when.clone()) else { return };
        let agent = r.who.first().copied().unwrap_or(0);
        for s in v {
            let from = if s.me { ME } else { agent };
            // O T3 Code também relê do Claude e do Codex o que se escreveu por aqui.
            if self.msgs.iter().any(|m| m.from == from && m.text.trim() == s.text) {
                continue;
            }
            let m = Msg { id: self.book.id(), from, at: when::iso(&s.when), text: s.text, ..Msg::default() };
            store::add(&self.dir, r.id, &m);
            self.msgs.push(m);
        }
        let last = self.msgs.last().map_or(0, |m| m.id);
        // A sessão é a mesma: ele já sabe de tudo isso.
        self.book.lane(agent, r.id, 0).seen = last;
        if let Some(x) = self.book.room_mut(r.id) {
            x.synced = when;
        }
        self.later(d);
    }
    fn bring(&mut self, d: &mut Desk<Self>, t: t3::Talk) {
        if let Some(r) = self.book.rooms.iter().find(|r| r.link == t.id).map(|r| r.id) {
            return self.go(d, r);
        }
        // Um agente por pasta: as conversas do mesmo projeto ficam com o mesmo.
        let same = |a: &&Agent| a.brain == t.brain && a.folder.eq_ignore_ascii_case(&t.folder);
        let agent = self.book.agents.iter().find(same).map(|a| a.id).unwrap_or_else(|| {
            let base = trim(&t.project.replace(['@', '[', ']'], ""), 30);
            let base = if base.is_empty() { draw::brain_name(t.brain).to_string() } else { base };
            let all: Vec<String> = [base.clone(), format!("{base} {}", if t.brain == Brain::Claude { "Claude" } else { "Codex" })].into_iter().chain((2..99).map(|n| format!("{base} {n}"))).collect();
            let name = all.into_iter().find(|n| !self.book.agents.iter().any(|a| files::plain(&a.name) == files::plain(n))).unwrap_or(base);
            let model = if t.brain == Brain::Claude { model::family(&t.model).unwrap_or("") } else { "" };
            let id = self.book.id() as u32;
            // Com as regras do projeto, como lá.
            self.book.agents.push(Agent { id, name, brain: t.brain, model: model.into(), folder: t.folder.clone(), full: true, ..Agent::default() });
            id
        });
        let id = self.book.id() as u32;
        self.book.rooms.push(Room { id, name: trim(&t.title, 60), who: vec![agent], direct: true, at: t.at, link: t.id, ..Room::default() });
        self.book.lane(agent, id, 0).session = t.session;
        self.go(d, id);
        let last = self.msgs.last().map(|m| trim(&m.text, 80)).unwrap_or_default();
        if let Some(r) = self.book.room_mut(id) {
            r.last = last;
        }
        self.save(d);
    }
    /// Acorda só na hora da próxima rotina; sem nenhuma, não acorda.
    fn wind(&self, d: &Desk<Self>) {
        match self.book.routines.iter().filter(|r| r.on).filter_map(when::next).min() {
            // De hora em hora confere de novo: o computador dorme, e o relógio muda.
            Some(t) => d.timer(CLOCK, (t - store::now()).clamp(1, 3600) as u32 * 1000),
            None => d.stop(CLOCK),
        }
    }
    fn chime(&mut self, d: &mut Desk<Self>) {
        let now = store::now();
        let due: Vec<u32> = self.book.routines.iter().filter(|r| r.on && when::next(r).is_some_and(|t| t <= now)).map(|r| r.id).collect();
        due.into_iter().for_each(|r| self.run_routine(d, r));
        self.wind(d);
    }
    fn run_routine(&mut self, d: &mut Desk<Self>, id: u32) {
        let Some(r) = self.book.routines.iter_mut().find(|r| r.id == id) else { return };
        r.last = store::now();
        let r = r.clone();
        self.later(d);
        let Some(room) = self.book.room(r.room).cloned().filter(|_| !self.broken) else { return };
        let to = self.picked(&room, &r.text, 0);
        // A da vez passada ainda não terminou: não se empilha outra.
        if to.is_empty() || self.waits.iter().any(|w| w.room == r.room && to.contains(&w.agent)) {
            return;
        }
        let id = self.book.id();
        self.push(d, r.room, Msg { id, from: ME, at: r.last, text: r.text, by: r.name, ..Msg::default() });
        let quiet = if r.quiet { id } else { 0 };
        self.queue(to.into_iter().map(|agent| Wait { agent, room: r.room, thread: 0, hop: 0, quiet, mine: false }));
        self.pump(d);
    }
    fn seen(&mut self, d: &Desk<Self>) {
        let id = self.room;
        if let Some(r) = self.book.room_mut(id).filter(|r| r.unread > 0) {
            r.unread = 0;
            self.later(d);
        }
    }
    fn push(&mut self, d: &mut Desk<Self>, room: u32, m: Msg) {
        if !store::add(&self.dir, room, &m) {
            d.say(tr!("Não foi possível gravar a mensagem"));
        }
        let who = if m.from == ME { String::new() } else { format!("{}: ", self.name(m.from)) };
        let shown = room == self.room && self.look == Look::Chat && self.active;
        if let Some(r) = self.book.room_mut(room) {
            let said = if let (true, Some(n)) = (m.text.is_empty(), m.files.first()) { n.clone() } else if m.text.is_empty() && !m.pics.is_empty() { tr!("fez uma imagem").into() } else { Some(team::own(&m.text)).filter(|s| !s.trim().is_empty()).unwrap_or_else(|| m.text.clone()).replace(['*', '`', '#'], "") };
            r.last = trim(&format!("{}{said}", if r.direct { "" } else { &who }), 80);
            r.at = m.at;
            r.unread += (!shown && m.from != ME) as u32;
        }
        self.later(d);
        if room == self.room {
            let was = self.stuck(d) || m.from == ME;
            if m.thread > 0 {
                self.slide[1] = f32::MAX;
            }
            self.msgs.push(m);
            self.follow(d, was);
        }
    }
    fn send(&mut self, d: &mut Desk<Self>, f: usize) {
        let text = self.fields[f].string().trim().to_string();
        let thread = if f == REPLY { self.thread.unwrap_or(0) } else { 0 };
        let clips = self.clips(f).to_vec();
        if text.is_empty() && clips.is_empty() || self.here().is_none() || self.broken {
            return;
        }
        let (id, room) = (self.book.id(), self.room);
        let (files, bad) = store::attach(&self.dir, room, id, &clips);
        if let Some(p) = bad.first() {
            // Nada é mandado pela metade: ela tira o que falhou ou tenta de novo.
            let _ = std::fs::remove_dir_all(store::attached(&self.dir, room, id, ""));
            return d.say(tr!("Não foi possível anexar “{}”", p.file_name().unwrap_or_default().to_string_lossy()));
        }
        clips.iter().for_each(|p| unstick(p));
        self.clips.remove(&(room, thread));
        let to = self.aims(f, &text, thread);
        let direct = self.here().is_some_and(|r| r.direct);
        let cited: Vec<(String, String)> = self.quotes.remove(&(room, thread)).unwrap_or_default().into_iter().map(|(from, s)| (if from == ME || direct { String::new() } else { self.name(from) }, s)).collect();
        let text = team::quoted(&cited, &text);
        self.fields[f] = Field::default();
        self.push(d, room, Msg { id, from: ME, at: store::now(), text, thread, files, ..Msg::default() });
        self.queue(to.into_iter().map(|agent| Wait { agent, room, thread, hop: 0, quiet: 0, mine: true }));
        self.pump(d);
    }
    /// O que está para ir na próxima mensagem deste campo.
    fn clips(&self, f: usize) -> &[PathBuf] {
        let thread = if f == REPLY { self.thread.unwrap_or(0) } else { 0 };
        self.clips.get(&(self.room, thread)).map_or(&[], |v| v)
    }
    fn clip(&mut self, d: &mut Desk<Self>, f: usize, new: Vec<PathBuf>) {
        if self.here().is_none() || self.look != Look::Chat {
            return;
        }
        let thread = if f == REPLY { self.thread.unwrap_or(0) } else { 0 };
        let was = self.stuck(d);
        let v = self.clips.entry((self.room, thread)).or_default();
        let (mut why, bare) = (None, v.is_empty());
        for p in new {
            let m = std::fs::metadata(&p);
            if m.as_ref().is_ok_and(|m| m.is_dir()) {
                why = Some(tr!("Uma pasta não vai como anexo. Escolha os arquivos dela"));
            } else if m.is_ok_and(|m| m.len() > HEAVY) {
                why = Some(tr!("Cada anexo pode ter até 100 MB"));
            } else if v.len() >= CLIPS {
                why = Some(tr!("Uma mensagem leva até 12 anexos"));
            } else if !v.contains(&p) {
                v.push(p);
            }
        }
        // A caixa cresce, e quem estava no fim da conversa continua no fim.
        if bare && !v.is_empty() {
            self.say_h[(f == REPLY) as usize] += 38.0;
        }
        if let Some(s) = why {
            d.say(s);
        }
        self.focus = f;
        self.follow(d, was);
    }
    /// O que foi copiado: arquivos, ou uma imagem, que vira um arquivo.
    fn paste(&mut self, d: &mut Desk<Self>, f: usize) -> bool {
        if let Some((v, _)) = ops::any_held().then(ops::held).flatten() {
            self.clip(d, f, v);
            return true;
        }
        let Some(i) = Image::paste() else { return false };
        self.count += 1;
        let dir = std::env::temp_dir().join(format!("{STUCK}{}-{}", std::process::id(), self.count));
        let p = dir.join(format!("{}.png", tr!("Imagem colada")));
        if std::fs::create_dir_all(&dir).is_ok() && i.save(&p).is_ok() {
            self.clip(d, f, vec![p]);
        } else {
            d.say(tr!("Não foi possível colar a imagem"));
        }
        true
    }
    /// As imagens de uma mensagem: as que o agente fez e as que a pessoa mandou.
    fn shown(&self, m: &Msg) -> Vec<PathBuf> {
        let sent = m.files.iter().filter(|n| store::is_pic(n)).map(|n| store::attached(&self.dir, self.room, m.id, n));
        m.pics.iter().map(|n| store::pic(&self.dir, n)).chain(sent).collect()
    }
    fn queue(&mut self, v: impl Iterator<Item = Wait>) {
        for w in v {
            match self.waits.iter_mut().find(|x| (x.agent, x.room, x.thread) == (w.agent, w.room, w.thread)) {
                Some(x) => {
                    x.hop = x.hop.min(w.hop);
                    x.mine |= w.mine;
                    // Com uma pergunta da pessoa junto, há o que responder.
                    x.quiet = if x.quiet == w.quiet { w.quiet } else { 0 };
                }
                None => self.waits.push(w),
            }
        }
    }
    /// Pega as páginas novas de quem trabalha na conversa aberta.
    fn peek(&mut self, d: &mut Desk<Self>) {
        if self.look != Look::Chat || self.tray {
            return;
        }
        let was = self.stuck(d);
        let mut any = false;
        for r in self.runs.iter_mut().filter(|r| r.room == self.room && !r.ended) {
            if let Some(v) = web::peek(&web::view(&self.dir, &pass(r.id)), r.view.as_ref()) {
                any |= r.view.is_none();
                (r.view, r.lens) = (Some(v), Default::default());
            }
        }
        if any {
            self.follow(d, was);
        }
    }
    /// Vê quem passou o navegador para a pessoa ou precisa dela.
    fn hands(&mut self, d: &mut Desk<Self>) {
        let was = self.stuck(d);
        let mut new = vec![];
        for r in self.runs.iter_mut().filter(|r| !r.ended) {
            let h = web::hand(&web::view(&self.dir, &pass(r.id)));
            if h != r.hand {
                r.hand = h;
                new.push((r.agent, r.room, r.hand.0));
            }
        }
        if new.is_empty() {
            return;
        }
        for (agent, room, h) in new {
            match h {
                web::Hand::Agent if self.stage.as_ref().is_some_and(|s| s.agent == agent) => self.fold(d, false),
                web::Hand::Loose | web::Hand::Person if self.stage.is_none() => self.unfold(d, agent, room),
                _ => {}
            }
            match h {
                // Quem abre é esta janela: a do navegador continua aberta mesmo se ele terminar.
                web::Hand::Loose if !web::held(&self.profile(agent)) && !web::show(&self.profile(agent)) => d.say(tr!("O navegador não abriu")),
                web::Hand::Call => {
                    let s = tr!("{} precisa de você no navegador", self.name(agent));
                    self.notify(d, room, &s);
                }
                _ => {}
            }
        }
        self.status(d);
        self.follow(d, was);
        d.paint();
    }
    /// Abre lugar na conversa para o navegador de um agente.
    fn unfold(&mut self, d: &mut Desk<Self>, agent: u32, room: u32) {
        if self.stage.as_ref().is_some_and(|s| s.agent != agent) {
            self.fold(d, true);
        }
        if self.stage.is_none() {
            self.stage = Some(Stage { agent, room, since: Instant::now(), win: None, again: false });
        }
        d.timer(STAGE, 100);
        d.paint();
    }
    /// Quem trabalha e deixou o navegador com a pessoa.
    fn lent(&self, agent: u32) -> Option<&Run> {
        self.runs.iter().find(|r| r.agent == agent && !r.ended && matches!(r.hand.0, web::Hand::Loose | web::Hand::Person))
    }
    /// Tira o navegador da conversa. Com `back`, a pessoa o devolve a quem trabalha, ou o fecha.
    fn fold(&mut self, d: &mut Desk<Self>, back: bool) {
        let Some(s) = self.stage.take() else { return };
        win::guest(d.hwnd, None);
        d.stop(STAGE);
        // A janela do próprio agente continua com ele; a comum se fecha.
        let own = self.lent(s.agent).filter(|r| !r.hand.1.is_empty()).map(|r| r.id);
        if let Some(h) = web::window(&self.profile(s.agent)) {
            web::release(h, back && own.is_none());
        }
        if let Some(id) = own.filter(|_| back) {
            web::tell(&web::view(&self.dir, &pass(id)), web::Order::Give);
        }
        d.paint();
    }
    /// A conversa à vista é a do navegador aberto.
    fn staged(&self) -> Option<&Stage> {
        self.stage.as_ref().filter(|s| self.look == Look::Chat && s.room == self.room)
    }
    /// Mantém a janela do navegador no lugar dela, ou longe quando se vê outra coisa.
    fn stand(&mut self, d: &mut Desk<Self>) {
        let Some(agent) = self.stage.as_ref().map(|s| s.agent) else { return };
        let p = self.profile(agent);
        let lent = self.lent(agent).is_some();
        let r = self.pit(d.size);
        let on = self.staged().is_some() && !self.tray && !self.shut(d.size.0) && !d.over().is_some_and(|o| o.x < r.right() && o.right() > r.x && o.y < r.bottom() && o.bottom() > r.y) && !unsafe { IsIconic(d.hwnd) }.as_bool();
        let Some(s) = &mut self.stage else { return };
        if let Some(h) = web::window(&p) {
            if s.win != Some(h) {
                s.win = Some(h);
                d.paint();
            }
            if !on {
                win::guest(d.hwnd, None);
                return web::aside(h);
            }
            let k = d.k;
            let mut o = POINT::default();
            let _ = unsafe { ClientToScreen(d.hwnd, &mut o) };
            let at = |x: f32, o: i32| (x * k).round() as i32 + o;
            web::dock(h, d.hwnd, RECT { left: at(r.x, o.x), top: at(r.y, o.y), right: at(r.right(), o.x), bottom: at(r.bottom(), o.y) });
            return win::guest(d.hwnd, Some(h));
        }
        win::guest(d.hwnd, None);
        if s.again {
            if !web::busy(&p) {
                (s.again, s.win, s.since) = (false, None, Instant::now());
                web::show(&p);
            }
        } else if s.win.is_some_and(|h| !unsafe { IsWindow(Some(h)) }.as_bool()) && !lent {
            // Ela fechou a janela.
            self.stage = None;
            d.stop(STAGE);
            d.paint();
        } else if s.win.is_none() && s.since.elapsed() > Duration::from_secs(30) {
            self.stage = None;
            d.stop(STAGE);
            d.say(tr!("O navegador não abriu"));
        }
    }
    /// Põe para trabalhar quem foi chamado, sem limite de quantos. Só espera quem ainda trabalha nessa mesma conversa.
    fn pump(&mut self, d: &mut Desk<Self>) {
        while let Some(i) = self.waits.iter().position(|w| !self.runs.iter().any(|r| (r.agent, r.room, r.thread) == (w.agent, w.room, w.thread))) {
            let w = self.waits.remove(i);
            self.begin(d, w, false);
        }
        if self.runs.is_empty() { d.stop(TICK) } else { d.timer(TICK, 500) }
        self.status(d);
        d.paint();
    }
    fn begin(&mut self, d: &mut Desk<Self>, w: Wait, again: bool) {
        let (Some(agent), Some(room)) = (self.book.agent(w.agent).cloned(), self.book.room(w.room).cloned()) else { return };
        let lane = self.book.lane(w.agent, w.room, w.thread).clone();
        let other;
        let msgs = if w.room == self.room {
            &self.msgs
        } else {
            other = store::tail(&self.dir, w.room, TAIL).0;
            &other
        };
        let (prompt, upto) = team::news(msgs, w.agent, w.thread, lane.seen, room.direct, |i| self.name(i), |m| {
            let at = |n: &String| store::attached(&self.dir, w.room, m.id, n).to_string_lossy().into_owned();
            let text = |n: &String| Some(store::attached_text(&self.dir, w.room, m.id, n)).filter(|p| p.is_file()).map(|p| p.to_string_lossy().into_owned());
            team::files(&m.files.iter().map(|n| (at(n), text(n))).collect::<Vec<_>>())
        });
        if prompt.is_empty() {
            return;
        }
        let looks: Vec<PathBuf> = msgs.iter().flat_map(|m| m.files.iter().filter(|n| store::is_pic(n)).map(|n| store::attached(&self.dir, w.room, m.id, n))).filter(|p| prompt.contains(&*p.to_string_lossy())).collect();
        let prompt = if w.quiet > 0 { prompt + &team::hush() } else { prompt };
        let cited: Vec<String> = msgs.iter().filter(|m| m.id > lane.seen && m.from == ME && m.thread == w.thread).flat_map(|m| self.cited(&room, &m.text).0).fold(vec![], |mut v, n| {
            if !v.contains(&n) {
                v.push(n);
            }
            v
        });
        let prompt = if cited.is_empty() { prompt } else { prompt + &team::nudge(&cited) };
        let out = msgs.iter().rev().find(|m| m.id > lane.seen && m.thread == w.thread && store::guest(m.from)).map(|m| self.name(m.from));
        let prompt = out.map_or(prompt.clone(), |n| prompt + &team::outside(&n));
        self.count += 1;
        let id = self.count;
        let mut run = Run { id, agent: w.agent, room: w.room, thread: w.thread, hop: w.hop, quiet: w.quiet, mine: w.mine, upto, line: None, text: String::new(), steps: vec![], pics: vec![], chats: vec![], asks: vec![], start: Instant::now(), ended: false, stopped: false, again, wide: false, view: None, lens: Default::default(), big: false, hand: Default::default() };
        let mut fail = None;
        if self.real {
            let _ = std::fs::create_dir_all(&agent.folder);
            let (tx, bell) = (self.tx.clone(), d.bell());
            // O que ele envia a um site sai da pasta dele, do que a pessoa anexou ou das imagens que ele fez.
            let from = [PathBuf::from(&agent.folder), store::room_files(&self.dir, w.room), store::pic(&self.dir, "")];
            let web = web::args(&self.profile(agent.id), &web::view(&self.dir, &pass(id)), agent.web, agent.leave, &from);
            let system = team::system(&agent, &room, &self.team(&room)) + &mind::told(&mind::dir(&self.dir, agent.id)) + &self.ties(&agent, &room);
            let mind = mind::args(&self.dir, agent.id);
            let chief = if agent.chief || self.book.agents.len() > 1 { chief::args(&self.dir, &pass(id), agent.chief) } else { vec![] };
            let files = Some(store::room_files(&self.dir, w.room)).filter(|p| p.is_dir());
            match brain::start(brain::Job { agent, system, session: lane.session, prompt, web, mind, chief, files, looks }, move |o| {
                let _ = tx.send((id, o));
                bell();
            }) {
                Ok(l) => run.line = Some(l),
                Err(e) => fail = Some(e),
            }
        }
        let was = w.room == self.room && self.stuck(d);
        self.runs.push(run);
        if let Some(e) = fail {
            self.heard(d, id, Out::End(Err(e)));
            self.heard(d, id, Out::Gone);
        }
        self.follow(d, was);
    }
    /// O que o principal pediu para mudar na equipe.
    fn orders(&mut self, d: &mut Desk<Self>) {
        for (who, tool, data, back) in chief::asked(&self.dir) {
            if let Some((run, from)) = chief::stranger(&who) {
                if let Some(r) = self.visit(d, run, from, &tool, &data, &back) {
                    chief::answer(&back, &r);
                }
                continue;
            }
            let run = self.runs.iter().find(|r| !r.ended && pass(r.id) == who).map(|r| (r.id, r.agent, r.mine, r.hop));
            let r = match run {
                // O principal alcança todos, então só anda pelo que a pessoa escreveu, agora ou numa rotina.
                Some((id, a, mine, hop)) if !self.broken && if self.book.agent(a).is_some_and(|a| a.chief) { (mine || hop == 0) && chief::TALK.contains(&tool.as_str()) } else { chief::EVERY.contains(&tool.as_str()) } => match self.relay(d, (id, a, hop), &tool, &data, &back) {
                    Some(r) => r.map(|s| (s, None)),
                    None => continue,
                },
                Some((_, a, mine, _)) if !self.broken && self.book.agent(a).is_some_and(|a| a.chief) => {
                    if mine || tool == chief::TOOLS[0] { chief::run(&mut self.book, &self.dir, a, &tool, &data) } else { Err("Este pedido veio de uma rotina ou de um colega, e a equipe só muda quando a própria pessoa escreve na conversa. Conte a ela o que você mudaria.".into()) }
                }
                _ => Err("Você não é o agente principal.".into()),
            };
            let (r, act) = match r {
                Ok((s, act)) => (Ok(s), act),
                Err(e) => (Err(e), None),
            };
            chief::answer(&back, &r);
            if r.is_ok() && tool != chief::TOOLS[0] && !chief::TALK.contains(&tool.as_str()) {
                // Um formulário aberto não desfaz o que mudou agora.
                if let Some(a) = self.book.agent(self.agent.id) {
                    self.agent = a.clone();
                }
                if let Some(r) = self.book.routines.iter().find(|r| r.id == self.routine.id) {
                    self.routine = r.clone();
                }
                self.save(d);
                self.wind(d);
            }
            if let Some(a) = act {
                self.show(d);
                let _ = self.act(d, a);
            }
        }
    }
    /// O que um agente sabe sobre a equipe: que cuida dela, ou com quem pode falar.
    fn ties(&self, a: &Agent, room: &Room) -> String {
        if a.chief { chief::told().into() } else { chief::known(&self.book, a.id, room.direct) }
    }
    /// Quem está esperando por um agente, direto ou por meio de outro. Escrever a um deles seria
    /// esperar por quem espera.
    fn waiting(&self, me: u32) -> HashSet<u32> {
        let mut all = HashSet::from([me]);
        loop {
            let n = all.len();
            let up: Vec<u32> = self.owed.iter().filter(|o| o.said.is_none() && all.contains(&o.agent)).filter_map(|o| self.runs.iter().find(|r| r.id == o.run)).map(|r| r.agent).collect();
            all.extend(up);
            if all.len() == n {
                return all;
            }
        }
    }
    /// Um agente fala com um colega, na conversa dele. `None` quando a resposta vem depois.
    fn relay(&mut self, d: &mut Desk<Self>, (run, me, hop): (usize, u32, u8), tool: &str, j: &json::J, back: &Path) -> Option<std::result::Result<String, String>> {
        if tool == "ver_conversa" {
            return Some(self.recent(j));
        }
        let send = tool == "mandar_mensagem";
        if send {
            let text = j.get("texto").str().trim().to_string();
            let mates: Vec<Agent> = chief::mates(&self.book, me).into_iter().cloned().collect();
            let who = match chief::named(j.get("agentes"), &mates, |a| (a.id, &a.name)) {
                Ok(v) => v,
                Err(_) => return Some(Err(format!("Só dá para escrever a estes: {}.", mates.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", ")))),
            };
            if !self.book.agent(me).is_some_and(|a| a.chief) && (who.len() > chief::FEW || hop >= chief::DEEP) {
                return Some(Err(if hop >= chief::DEEP { "Este pedido já passou por colegas demais: responda com o que você sabe.".into() } else { format!("Escreva a no máximo {} de cada vez.", chief::FEW) }));
            }
            let busy = self.waiting(me);
            if let Some(a) = mates.iter().find(|a| who.contains(&a.id) && busy.contains(&a.id)) {
                return Some(Err(format!("{} está esperando a sua resposta: termine e responda, sem escrever a ele.", a.name)));
            }
            if text.is_empty() {
                return Some(Err("Diga o que escrever.".into()));
            }
            let wait = !chief::has(j, "esperar") || j.get("esperar").yes();
            self.write(d, (run, me, hop + 1), &who, &text, wait);
            if !wait {
                self.pump(d);
                return Some(Ok("Mandada. A resposta fica na conversa de cada um.".into()));
            }
        } else if !self.owed.iter().any(|o| o.run == run) {
            return Some(Err("Não há resposta a esperar.".into()));
        }
        self.holds.push(Hold { run, back: back.into(), until: Instant::now() + chief::PATIENCE, since: 0 });
        self.pump(d);
        self.deliver();
        None
    }
    /// Põe a mensagem de `me` na conversa de cada um, e ele na fila.
    fn write(&mut self, d: &mut Desk<Self>, (run, me, hop): (usize, u32, u8), who: &[u32], text: &str, owed: bool) {
        for &agent in who {
            let (room, msg) = (chief::direct(&mut self.book, agent), self.book.id());
            self.push(d, room, Msg { id: msg, from: me, at: store::now(), text: text.into(), ..Msg::default() });
            if let Some(r) = self.runs.iter_mut().find(|r| r.id == run) {
                r.chats.push(Chat { with: agent, room, msg, sent: long(text, 12_000), said: String::new() });
            }
            if owed {
                self.owed.push(Owed { run, agent, room, msg, said: None });
            }
            self.queue(std::iter::once(Wait { agent, room, thread: 0, hop, quiet: 0, mine: false }));
        }
    }
    /// O Claude Code ou o Codex da pessoa fala com a equipe. Vale como um colega, nunca como ela.
    fn visit(&mut self, d: &mut Desk<Self>, run: usize, me: u32, tool: &str, j: &json::J, back: &Path) -> Option<std::result::Result<String, String>> {
        if self.broken {
            return Some(Err("O arquivo da equipe está com defeito. Conte à pessoa.".into()));
        }
        let mut since = 0;
        match tool {
            "ver_agentes" => return Some(Ok(chief::list(&self.book, |a| self.runs.iter().any(|r| r.agent == a && !r.ended)))),
            "mandar_mensagem" => {
                let text = j.get("texto").str().trim().to_string();
                let Ok(who) = chief::named(j.get("agentes"), &self.book.agents, |a| (a.id, &a.name)) else {
                    return Some(Err(format!("Só dá para escrever a estes: {}.", self.book.agents.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", "))));
                };
                if who.len() > chief::FEW {
                    return Some(Err(format!("Escreva a no máximo {} de cada vez.", chief::FEW)));
                }
                if text.is_empty() {
                    return Some(Err("Diga o que escrever.".into()));
                }
                since = self.book.id();
                self.write(d, (run, me, 1), &who, &text, true);
                if chief::has(j, "esperar") && !j.get("esperar").yes() {
                    self.pump(d);
                    return Some(Ok("Mandada. A resposta fica na conversa de cada um; para ler daqui, use esperar_resposta.".into()));
                }
            }
            "esperar_resposta" if self.owed.iter().any(|o| o.run == run) => {}
            "esperar_resposta" => return Some(Err("Não há resposta a esperar.".into())),
            _ => return Some(Err("Não existe.".into())),
        }
        self.holds.push(Hold { run, back: back.into(), until: Instant::now() + chief::patience(me), since });
        self.pump(d);
        self.deliver();
        None
    }
    /// Entrega ao principal o que os colegas responderam, quando todos responderam ou o tempo acabou.
    fn deliver(&mut self) {
        let here = |id: usize| if id >= chief::GUEST { chief::alive(id) } else { self.runs.iter().any(|r| r.id == id && !r.ended) };
        self.holds.retain(|h| here(h.run));
        self.owed.retain(|o| here(o.run));
        for o in self.owed.iter_mut().filter(|o| o.said.is_none()) {
            let on = self.waits.iter().any(|w| (w.agent, w.room, w.thread) == (o.agent, o.room, 0)) || self.runs.iter().any(|r| (r.agent, r.room, r.thread) == (o.agent, o.room, 0) && (!r.ended || r.again));
            if !on {
                o.said = Some("(não respondeu: a mensagem saiu da fila)".into());
            }
        }
        for h in std::mem::take(&mut self.holds) {
            let mine = || self.owed.iter().filter(|o| o.run == h.run && o.msg >= h.since);
            if mine().any(|o| o.said.is_none()) && Instant::now() < h.until {
                self.holds.push(h);
                continue;
            }
            let v: Vec<String> = mine().map(|o| {
                let n = self.name(o.agent);
                match &o.said {
                    Some(s) => format!("{n} respondeu:\n{s}"),
                    None if self.runs.iter().any(|r| (r.agent, r.room) == (o.agent, o.room) && !r.asks.is_empty()) => format!("{n}: parado, esperando a permissão da pessoa na conversa dele."),
                    None => format!("{n}: ainda trabalhando. Use esperar_resposta para continuar esperando."),
                }
            }).collect();
            chief::answer(&h.back, &Ok(v.join("\n\n")));
            self.owed.retain(|o| o.run != h.run || o.msg < h.since || o.said.is_none());
        }
    }
    fn recent(&self, j: &json::J) -> std::result::Result<String, String> {
        let room = chief::spot(&self.book, j.get("conversa").str()).ok_or("Não há agente nem canal com esse nome.")?;
        let n = if chief::has(j, "quantas") { (j.get("quantas").num() as usize).clamp(1, 30) } else { 10 };
        let v = store::tail(&self.dir, room, TAIL).0;
        let v: Vec<String> = v.iter().rev().take(n).map(|m| format!("[{}, {}]: {}", if m.from == ME { "a pessoa".into() } else { self.name(m.from) }, format!("{} {}", when::date(m.at, store::now()), when::clock(m.at)), long(&m.text, 2000))).collect();
        Ok(if v.is_empty() { "Ainda não há mensagens.".into() } else { v.into_iter().rev().collect::<Vec<_>>().join("\n\n") })
    }
    fn heard(&mut self, d: &mut Desk<Self>, id: usize, o: Out) {
        let Some(i) = self.runs.iter().position(|r| r.id == id) else { return };
        let (agent, room, thread) = (self.runs[i].agent, self.runs[i].room, self.runs[i].thread);
        let was = room == self.room && self.stuck(d);
        let r = &mut self.runs[i];
        // O que ele tinha dito não era a resposta: foi no caminho.
        let along = |r: &mut Run| {
            let s = std::mem::take(&mut r.text);
            if !s.trim().is_empty() {
                r.steps.push((String::new(), Step { kind: Kind::Say, text: s.trim().into(), bad: false }));
            }
        };
        match o {
            Out::Session(s) => {
                self.book.lane(agent, room, thread).session = s;
                self.later(d);
            }
            Out::Model(m) => {
                if let Some(a) = self.book.agents.iter_mut().find(|a| a.id == agent && a.used != m) {
                    a.used = m;
                    self.later(d);
                }
            }
            Out::Text(s) => {
                r.text += &s;
                if thread > 0 {
                    self.slide[1] = f32::MAX;
                }
            }
            Out::Fresh => along(r),
            Out::Step(key, kind, text) => {
                along(r);
                r.steps.push((key, Step { kind, text, bad: false }));
            }
            Out::StepEnd(key, good) => r.steps.iter_mut().filter(|s| s.0 == key).for_each(|s| s.1.bad = !good),
            Out::Pic(path, raw) => {
                let n = self.book.id();
                match store::keep_pic(&self.dir, n, &path, &raw) {
                    Some(p) => self.runs[i].pics.push(p),
                    None => d.say(tr!("Não foi possível guardar a imagem")),
                }
            }
            Out::Ask(a) => {
                let trusted = self.book.agent(agent).is_some_and(|g| g.leave == Leave::All || lasting(&a, g.leave) && g.trust.contains(&a.tool));
                if trusted || habit(&a).is_some_and(|k| self.always.contains(&(agent, room, k))) {
                    if let Some(l) = &r.line {
                        l.answer(&a, true);
                    }
                } else {
                    r.asks.push(a);
                    if thread > 0 {
                        self.slide[1] = f32::MAX;
                    }
                    let s = tr!("{} pede a sua permissão", self.name(agent));
                    self.notify(d, room, &s);
                    // Enquanto ele espera a pessoa, outro trabalha.
                    self.pump(d);
                }
            }
            Out::End(e) if !r.ended => {
                r.ended = true;
                r.asks.clear();
                if let Err(e) = &e {
                    if team::lost(e) && !r.again {
                        // Recomeça do zero, contando de novo o que se falou.
                        let l = self.book.lane(agent, room, thread);
                        (l.session, l.seen) = (String::new(), 0);
                        r.again = true;
                        return;
                    }
                }
                r.again = false;
                if r.text.trim().is_empty() && e.is_ok() {
                    // Terminou com uma ferramenta: a resposta é a última coisa que disse.
                    if let Some(n) = r.steps.iter().rposition(|s| s.1.kind == Kind::Say) {
                        r.text = r.steps.remove(n).1.text;
                    }
                }
                let (hop, upto, secs, quiet) = (r.hop, r.upto, r.start.elapsed().as_secs() as u32, r.quiet);
                let steps = std::mem::take(&mut r.steps).into_iter().map(|s| s.1).collect();
                let pics = std::mem::take(&mut r.pics);
                let mut text = std::mem::take(&mut r.text).trim().to_string();
                let state = if r.stopped { State::Stopped } else if e.is_err() { State::Failed } else { State::Good };
                if let (Err(e), State::Failed) = (&e, state) {
                    along(&mut self.runs[i]);
                    text = team::sorry(e, self.book.agent(agent).is_some_and(|a| a.brain == Brain::Claude));
                }
                if state != State::Failed {
                    let l = self.book.lane(agent, room, thread);
                    l.seen = l.seen.max(upto);
                }
                if quiet > 0 && state == State::Good && pics.is_empty() && team::calm(&text) {
                    self.hushed(d, room, quiet);
                    self.status(d);
                    return self.follow(d, was);
                }
                let mid = self.book.id();
                let next: Vec<u32> = match self.book.room(room) {
                    Some(r) if !r.direct && state == State::Good && hop + 1 < team::HOPS => team::called(&text, &self.team(r), false).into_iter().filter(|a| *a != agent).collect(),
                    _ => vec![],
                };
                let mut told = false;
                for o in self.owed.iter_mut().filter(|o| o.said.is_none() && thread == 0 && (o.agent, o.room) == (agent, room) && o.msg <= upto) {
                    let s = pics.iter().fold(long(&text, 12_000), |s, n| format!("{s}\n(imagem: {})", store::pic(&self.dir, n).display()));
                    o.said = Some(match state {
                        State::Good => s,
                        State::Stopped => format!("(a pessoa parou o trabalho dele) {s}"),
                        State::Failed => format!("(deu erro) {s}"),
                    });
                    // Se quem é de fora não ficou esperando, a pessoa é que precisa saber.
                    told |= o.run < chief::GUEST || self.holds.iter().any(|h| h.run == o.run);
                }
                if thread == 0 && !text.is_empty() {
                    // Quem escreveu para ele mostra a resposta na própria conversa, tenha esperado ou não.
                    let mine = |c: &&mut Chat| c.said.is_empty() && (c.with, c.room) == (agent, room) && c.msg <= upto;
                    self.runs.iter_mut().flat_map(|r| &mut r.chats).filter(mine).for_each(|c| c.said = long(&text, 12_000));
                    self.msgs.iter_mut().flat_map(|m| &mut m.chats).filter(mine).for_each(|c| c.said = long(&text, 12_000));
                }
                // O que a pessoa abriu enquanto ele trabalhava continua aberto.
                if self.spread.remove(&draw::live(id)) {
                    self.spread.insert(mid);
                }
                self.told = std::mem::take(&mut self.told).into_iter().map(|(m, a)| (if m == draw::live(id) { mid } else { m }, a)).collect();
                let chats = std::mem::take(&mut self.runs[i].chats);
                let head = format!("{}: {}", self.name(agent), trim(if text.is_empty() && !pics.is_empty() { tr!("fez uma imagem") } else { &text }, 120));
                self.push(d, room, Msg { id: mid, from: agent, at: store::now(), text, thread, steps, state, secs, pics, chats, ..Msg::default() });
                self.queue(next.into_iter().map(|agent| Wait { agent, room, thread, hop: hop + 1, quiet: 0, mine: false }));
                // O que vai para o principal, é ele quem conta.
                if state != State::Stopped && !told {
                    self.notify(d, room, &head);
                }
            }
            Out::End(_) => {}
            Out::Gone => {
                let r = self.runs.remove(i);
                self.paras.remove(&id);
                self.pages.retain(|k, _| k.0 != draw::live(id) && draw::part(k.0).is_none_or(|p| p.0 != draw::live(id)));
                web::clean(&web::view(&self.dir, &pass(id)));
                if r.hand.0 == web::Hand::Person && !r.hand.1.is_empty() {
                    if let Some(s) = self.stage.as_mut().filter(|s| s.agent == agent) {
                        (s.again, s.since) = (true, Instant::now());
                    }
                }
                if r.again && !r.stopped {
                    self.begin(d, Wait { agent, room, thread, hop: r.hop, quiet: r.quiet, mine: r.mine }, true);
                }
                self.pump(d);
            }
        }
        self.deliver();
        self.status(d);
        self.follow(d, was);
    }
    /// Uma rotina calada não achou nada: o pedido dela sai da conversa, se ninguém falou depois.
    fn hushed(&mut self, d: &mut Desk<Self>, room: u32, id: u64) {
        let v = store::tail(&self.dir, room, TAIL).0;
        let Some(by) = v.iter().find(|m| m.id == id).map(|m| m.by.clone()) else { return };
        for r in self.book.routines.iter_mut().filter(|r| r.room == room && r.name == by) {
            r.calm = store::now();
        }
        self.later(d);
        if v.last().is_some_and(|m| m.id == id) && store::drop(&self.dir, room, id) {
            if let Some(r) = self.book.room_mut(room) {
                let m = v.iter().rev().nth(1);
                r.last = m.map_or(String::new(), |m| trim(&m.text.replace(['*', '`', '#'], ""), 80));
                r.at = m.map_or(r.at, |m| m.at);
            }
            if room == self.room {
                self.msgs.retain(|m| m.id != id);
            }
        }
    }
    fn status(&mut self, d: &mut Desk<Self>) {
        let asks = self.runs.iter().filter(|r| !r.asks.is_empty()).count();
        let n = self.runs.iter().filter(|r| !r.ended).count();
        d.sub = match (asks, n) {
            (0, _) if self.runs.iter().any(|r| !r.ended && r.hand.0 != web::Hand::Agent) => tr!("Esperando você").into(),
            (0, 0) => tr!("Ninguém trabalhando").into(),
            (0, 1) => tr!("1 trabalhando").into(),
            (0, _) => tr!("{} trabalhando", n),
            (1, _) => tr!("1 pede a sua permissão").into(),
            _ => tr!("{} pedem a sua permissão", asks),
        };
        if self.tray {
            win::tray(d.hwnd, Some(&format!("{} · {}", tr!("Equipe"), d.sub)));
        }
    }
    fn notify(&mut self, d: &mut Desk<Self>, room: u32, text: &str) {
        if self.active && win::seen(d.hwnd) {
            return;
        }
        let title = self.book.room(room).map(|r| self.title(r)).unwrap_or_default();
        win::tray(d.hwnd, Some(tr!("Equipe")));
        self.tray = true;
        win::note(d.hwnd, &title, text);
        self.called = Some(room);
    }
    fn show(&mut self, d: &mut Desk<Self>) {
        win::show(d.hwnd);
        if std::mem::take(&mut self.tray) {
            win::tray(d.hwnd, None);
        }
        d.paint();
    }
    /// As versões de uma família, com as que os agentes já usaram.
    fn versions(&self, family: &str) -> Vec<String> {
        model::versions(family, self.book.agents.iter().map(|a| a.used.as_str()))
    }
    fn stop(&mut self, id: usize) {
        if let Some(r) = self.runs.iter_mut().find(|r| r.id == id) {
            r.stopped = true;
            r.asks.clear();
            if let Some(l) = &r.line {
                l.stop();
            } else {
                let _ = self.tx.send((id, Out::End(Ok(()))));
                let _ = self.tx.send((id, Out::Gone));
            }
        }
    }
    /// Para o que servir ao filtro, e tira da fila.
    fn halt(&mut self, f: impl Fn(u32, u32) -> bool) {
        self.waits.retain(|w| !f(w.agent, w.room));
        let v: Vec<usize> = self.runs.iter().filter(|r| f(r.agent, r.room)).map(|r| r.id).collect();
        v.into_iter().for_each(|i| self.stop(i));
    }
    fn edit(&mut self, a: Agent) {
        for (i, s) in [(NAME, &a.name), (ROLE, &a.role), (TEXT, &a.text)] {
            self.fields[i] = Field::new(s);
        }
        self.areas[TEXT] = Area::default();
        (self.agent, self.look, self.focus, self.thread) = (a, Look::Agent, NAME, None);
        self.have = [Brain::Claude, Brain::Codex].map(|b| brain::exe(b).is_some());
    }
    fn arrange(&mut self, r: Room) {
        self.fields[NAME] = Field::new(&r.name);
        (self.place, self.look, self.focus, self.thread, self.slide[2]) = (r, Look::Room, NAME, None, 0.0);
    }
    /// Toda equipe tem um principal, até a pessoa não querer.
    fn lead(&mut self) {
        let brain = if self.have[0] || !self.have[1] { Brain::Claude } else { Brain::Codex };
        chief::first(&mut self.book, &self.dir, brain);
    }
    fn keep_agent(&mut self, d: &mut Desk<Self>) {
        let s = |i: usize| self.fields[i].string().trim().to_string();
        let (name, role, text) = (s(NAME).replace(['@', '[', ']'], ""), s(ROLE), s(TEXT));
        if name.is_empty() {
            self.focus = NAME;
            return d.say(tr!("Dê um nome ao agente"));
        }
        let me = self.agent.id;
        if self.book.agents.iter().any(|a| a.id != me && files::plain(&a.name) == files::plain(&name)) {
            self.focus = NAME;
            return d.say(tr!("Já existe um agente com esse nome"));
        }
        let mut a = Agent { name, role, text, ..self.agent.clone() };
        if a.folder.is_empty() {
            a.folder = chief::folder(&self.dir, &a.name);
        }
        if me == 0 {
            a.id = self.book.id() as u32;
            let id = self.book.id() as u32;
            self.book.rooms.push(Room { id, who: vec![a.id], direct: true, at: store::now(), space: self.space.clone(), ..Room::default() });
            self.book.agents.push(a);
            self.lead();
            self.save(d);
            return self.go(d, id);
        }
        chief::put(&mut self.book, a);
        self.look = Look::Chat;
        self.focus = SAY;
        self.save(d);
    }
    fn keep_room(&mut self, d: &mut Desk<Self>) {
        let name = self.fields[NAME].string().trim().trim_start_matches('#').to_string();
        if name.is_empty() {
            self.focus = NAME;
            return d.say(tr!("Dê um nome ao canal"));
        }
        if self.place.who.is_empty() {
            return d.say(tr!("Escolha pelo menos um agente"));
        }
        let mut r = Room { name, ..self.place.clone() };
        if r.id == 0 {
            r.id = self.book.id() as u32;
            r.at = store::now();
            r.space = self.space.clone();
            let id = r.id;
            self.book.rooms.push(r);
            self.save(d);
            return self.go(d, id);
        }
        let (id, who) = (r.id, r.who.clone());
        if let Some(x) = self.book.room_mut(id) {
            // Pode ter sido fixada enquanto se editava.
            *x = Room { fixed: x.fixed, ..r };
        }
        self.halt(|a, r| r == id && !who.contains(&a));
        self.look = Look::Chat;
        self.focus = SAY;
        self.save(d);
    }
    fn schedule(&mut self, r: Routine) {
        self.fields[NAME] = Field::new(&r.name);
        self.fields[ROLE] = Field::new(&when::listed(&r.at));
        self.fields[TEXT] = Field::new(&r.text);
        self.areas[TEXT] = Area::default();
        (self.routine, self.look, self.focus, self.thread, self.slide[2]) = (r, Look::Routine, NAME, None, 0.0);
    }
    fn keep_routine(&mut self, d: &mut Desk<Self>) {
        let s = |i: usize| self.fields[i].string().trim().to_string();
        let (name, text, at) = (s(NAME), s(TEXT), when::hours(&s(ROLE)));
        let wrong = if name.is_empty() {
            Some((NAME, tr!("Dê um nome à rotina")))
        } else if text.is_empty() {
            Some((TEXT, tr!("Escreva o que o agente deve fazer")))
        } else if self.routine.every == 0 && at.is_none() {
            Some((ROLE, tr!("Escreva a hora assim: 09:00, ou várias: 09:00, 18:00")))
        } else {
            None
        };
        if let Some((f, s)) = wrong {
            self.focus = f;
            return d.say(s);
        }
        if self.routine.days == 0 {
            return d.say(tr!("Escolha pelo menos um dia"));
        }
        if !self.book.room(self.routine.room).is_some_and(|r| !r.who.is_empty()) {
            return d.say(tr!("Escolha em que conversa ela roda"));
        }
        let at = at.unwrap_or(self.routine.at.clone());
        // Corrigir uma rotina desligada não a liga.
        let on = self.routine.id == 0 || self.routine.on;
        let mut r = Routine { name, text, at, on, last: store::now(), ..self.routine.clone() };
        if r.id == 0 {
            r.id = self.book.id() as u32;
            self.book.routines.push(r.clone());
        } else if let Some(x) = self.book.routines.iter_mut().find(|x| x.id == r.id) {
            *x = r.clone();
        }
        (self.look, self.focus) = (Look::Chat, SAY);
        self.save(d);
        self.wind(d);
        if let Some(t) = when::next(&r).filter(|_| on) {
            d.say(tr!("Próxima vez: {}", format!("{}, {}", when::date(t, store::now()), when::clock(t))));
        }
    }
    /// Lê de novo a memória que está aberta.
    fn remind(&mut self, id: u32) {
        let p = mind::dir(&self.dir, id);
        self.mind = (id, mind::notes(&p), mind::skills(&p));
        self.mind_h.0 = 0.0;
    }
    fn skill(&self, i: usize) -> Option<PathBuf> {
        mind::skill_file(&mind::dir(&self.dir, self.mind.0), &self.mind.2.get(i)?.name)
    }
    /// Os espaços como linhas de um menu.
    fn spaces(&self, f: impl Fn(usize, &str) -> (bool, Act)) -> Vec<Row<Act>> {
        self.book.spaces.iter().enumerate().map(|(i, s)| {
            let (on, act) = f(i, s);
            Row::Item(Item { icon: if on { '\u{E73E}' } else { ' ' }, text: s.clone().leak(), keys: "", on: true, red: false, act })
        }).collect()
    }
    fn christen(&mut self, old: String, room: u32) {
        self.fields[NAME] = Field::new(&old);
        (self.naming, self.look, self.focus, self.thread) = ((old, room), Look::Space, NAME, None);
    }
    fn keep_space(&mut self, d: &mut Desk<Self>) {
        let name = self.fields[NAME].string().trim().to_string();
        let (old, room) = self.naming.clone();
        if name.is_empty() {
            return d.say(tr!("Dê um nome ao espaço"));
        }
        if self.book.spaces.iter().any(|s| *s != old && files::plain(s) == files::plain(&name)) {
            return d.say(tr!("Já existe um espaço com esse nome"));
        }
        if old.is_empty() {
            self.book.spaces.push(name.clone());
        } else {
            self.book.spaces.iter_mut().filter(|s| **s == old).for_each(|s| *s = name.clone());
            self.book.rooms.iter_mut().filter(|r| r.space == old).for_each(|r| r.space = name.clone());
        }
        if let Some(r) = self.book.room_mut(room) {
            r.space = name.clone();
        }
        (self.space, self.look, self.focus) = (name, Look::Chat, SAY);
        if !self.here().is_some_and(|r| self.within(r)) {
            if let Some(r) = self.shelf().first().copied() {
                self.go(d, r);
            }
        }
        self.save(d);
        d.store();
    }
    fn drop_room(&mut self, id: u32) {
        self.halt(|_, r| r == id);
        self.book.rooms.retain(|r| r.id != id);
        self.book.lanes.retain(|l| l.room != id);
        self.book.routines.retain(|r| r.room != id);
        self.drafts.remove(&id);
        store::forget(&self.dir, id);
    }
    fn first(&mut self, d: &mut Desk<Self>) {
        let id = self.shelf().first().copied().or(self.book.rooms.first().map(|r| r.id)).unwrap_or(0);
        self.go(d, id);
    }
    /// A mensagem em cima da qual está o ponteiro.
    fn under(&self, d: &Desk<Self>) -> Option<(bool, u64)> {
        let (x, y) = d.mouse.filter(|_| self.look == Look::Chat && !d.busy())?;
        let id = |rows: &[Line], y: f32| rows.iter().find(|r| y >= r.y && y < r.y + r.h).and_then(|r| if let draw::What::Msg(i) = r.what { self.msgs.get(i).map(|m| m.id) } else { None });
        let f = self.feed(d.size);
        if !self.shut(d.size.0) && f.contains(x, y) {
            return id(&self.rows[0], y - f.y + d.unrolled()).map(|i| (false, i));
        }
        let t = self.replies(d.size)?;
        t.contains(x, y).then(|| id(&self.rows[1], y - t.y + self.slide[1])).flatten().map(|i| (true, i))
    }
}

impl Program for Crew {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothCrew", name: "Equipe", folder: if cfg!(debug_assertions) { "Smooth Crew Teste" } else { "Smooth Crew" }, icon: '\u{E902}', size: (1180.0, 780.0), min: (860.0, 620.0) };
    fn new(d: &mut Desk<Self>) -> Result<Self> {
        let (tx, rx) = channel();
        let dir = shell::folder(Self::ABOUT.folder).unwrap_or_default();
        let real = cfg!(not(debug_assertions)) || std::env::var_os("SMOOTH_CREW_REAL").is_some();
        let book = Book::load(&dir);
        let mut s = Crew {
            broken: book.is_none(), book: book.unwrap_or_default(), dir, real, look: Look::Chat, room: 0, msgs: vec![], more: false, read: TAIL, thread: None, runs: vec![], waits: vec![], owed: vec![], holds: vec![], stage: None, knock: Default::default(), count: 0, always: HashSet::new(), tx, rx,
            fields: Default::default(), left: [0.0; FIELDS], areas: Default::default(), focus: SAY, held: false, drafts: HashMap::new(), clips: HashMap::new(), quotes: HashMap::new(), mark: None, lift: None, words: Default::default(), agent: Agent::default(), place: Room::default(), pages: HashMap::new(), types: None, paras: HashMap::new(),
            rows: Default::default(), tall: [0.0; 2], routine: Routine::default(), talks: vec![], space: d.saved("espaco").unwrap_or_default().to_string(), naming: Default::default(), mind: Default::default(), mind_h: Default::default(), t3: t3::here(), opened: channel(), pics: Default::default(), sizes: Default::default(), spots: Default::default(), open: HashSet::new(), spread: HashSet::new(), told: HashSet::new(), slide: [0.0; 3], slack: [0.0; 3], say_h: [42.0; 2], high: 0.0, drawn: 0, over: None, active: true, called: None, tray: false, have: [Brain::Claude, Brain::Codex].map(|b| brain::exe(b).is_some()),
        };
        #[cfg(debug_assertions)]
        if !real {
            let _ = std::fs::remove_dir_all(s.dir.join("conversas"));
            if std::env::var_os("SMOOTH_CREW_VAZIO").is_none() {
                s.book = fake::book();
                s.t3 = true;
                fake::pictures(&s.dir);
                fake::mind(&s.dir);
                fake::talk().iter().for_each(|m| _ = store::add(&s.dir, 10, m));
            }
        }
        chief::sweep(&s.dir);
        web::sweep(&s.dir);
        if real {
            let (knock, bell) = (s.knock.clone(), d.bell());
            chief::watch(&s.dir, move || {
                knock.store(true, Ordering::Release);
                bell();
            });
        }
        if !s.broken && !s.book.led {
            s.lead();
            if s.real && s.book.led {
                s.book.save(&s.dir);
            }
        }
        let room = d.saved("conversa").and_then(|r| r.parse().ok()).filter(|r| s.book.room(*r).is_some());
        if !s.book.spaces.contains(&s.space) {
            s.space.clear();
        }
        // Uma imagem colada e nunca enviada não fica para trás.
        std::thread::spawn(|| {
            let old = std::fs::read_dir(std::env::temp_dir()).into_iter().flatten().flatten();
            old.filter(|e| e.file_name().to_string_lossy().starts_with(STUCK)).for_each(|e| _ = std::fs::remove_dir_all(e.path()));
        });
        s.room = room.or(s.book.rooms.first().map(|r| r.id)).unwrap_or(0);
        s.load();
        d.jump(1e9);
        #[cfg(debug_assertions)]
        if !real && s.room == 10 {
            s.demo(d);
        }
        s.status(d);
        if std::env::args().any(|a| a == boot::QUIET) {
            d.late = true;
            (s.tray, s.active) = (true, false);
            win::tray(d.hwnd, Some(tr!("Equipe")));
        }
        s.sync(d);
        // O que era para rodar com o computador desligado roda agora, uma vez só.
        s.chime(d);
        if s.broken {
            d.say(tr!("O arquivo da equipe está com defeito. Nada será gravado por cima dele"));
        }
        Ok(s)
    }
    fn keep(&self) -> Vec<(&'static str, String)> {
        vec![("conversa", self.room.to_string()), ("espaco", self.space.clone())]
    }
    fn closing(&mut self, d: &mut Desk<Self>) -> bool {
        self.save(d);
        let busy = self.book.routines.iter().any(|r| r.on) || self.waits.len() + self.runs.iter().filter(|r| !r.ended).count() > 0;
        if cfg!(debug_assertions) || win::leaving() || !busy {
            win::tray(d.hwnd, None);
            return true;
        }
        // Fechar a janela não interrompe quem está no meio de um trabalho, nem cala uma rotina.
        self.tray = true;
        win::hide(d.hwnd);
        self.status(d);
        d.store();
        false
    }
    fn placed(&mut self, d: &mut Desk<Self>, fresh: bool) -> Result<()> {
        d.free = 200.0;
        // Quem estava no fim da conversa continua no fim.
        if d.unrolled() >= self.tall[0] - self.high - 60.0 {
            d.jump(1e9);
        }
        if fresh {
            self.types = None;
            self.pages.clear();
            self.pics = Default::default();
            self.paras.clear();
            self.areas = Default::default();
        }
        d.paint();
        Ok(())
    }
    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        self.paint(p, ui);
        self.high = self.feed(ui.size).h;
        self.drawn += 1;
    }
    fn body(&mut self, size: (f32, f32)) -> Option<(Rect, f32)> {
        (self.look == Look::Chat && self.here().is_some() && !self.shut(size.0) && self.staged().is_none()).then(|| (self.feed(size), self.tall[0].max(1.0)))
    }
    fn draw_body(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        self.paint_feed(p, ui, false, (0.0, 0.0), None);
    }
    fn drag(&mut self, d: &mut Desk<Self>, a: Act, at: (f32, f32), end: bool) -> Result<()> {
        if let Act::Room(id) = a {
            return self.haul(d, id, at, end);
        }
        if let Act::Words(id, side) = a {
            if end && !self.held {
                // Soltou o segundo clique: a palavra já está marcada.
                return Ok(());
            }
            let now = self.word(d, (id, side), at);
            self.mark = match (self.mark.filter(|m| self.held && (m.id, m.side) == (id, side)), now) {
                (Some(m), Some(to)) => Some(Mark { to, ..m }),
                (Some(m), None) => Some(m),
                (None, s) => s.map(|s| Mark { id, side, from: s, to: s }),
            };
            self.held = !end;
            if end {
                self.mark = self.mark.filter(|m| m.from != m.to);
            }
            d.paint();
            return self.tug(d);
        }
        if let Act::Field(n) = a {
            self.mark = None;
            let i = if [SAY, REPLY, TEXT].contains(&n) { self.areas[n].at(at, &self.fields[n]) } else { d.gfx.shared.char_at(&self.fields[n].string(), 13.0, 400, at.0 - self.left[n]) };
            self.focus = n;
            if self.held { self.fields[n].caret = i } else { self.fields[n].mark(i, i) }
            self.held = !end;
            self.areas[n].follow = true;
        }
        Ok(())
    }
    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        d.paint();
        let no = || Reply { text: tr!("Cancelar"), tone: Tone::Plain, act: None };
        let row = |icon, text, on, red, act| Row::Item(Item { icon, text, keys: "", on, red, act });
        if !matches!(a, Act::MsgMenu(_) | Act::CopyMark | Act::QuoteMark) {
            self.mark = None;
        }
        match a {
            Act::Field(i) => self.focus = i,
            Act::Room(r) => self.go(d, r),
            Act::RoomMenu(id) => {
                let Some(r) = self.book.room(id) else { return Ok(()) };
                let at = d.mouse.unwrap_or_default();
                let who = r.who.first().copied().unwrap_or(0);
                let pin = if r.fixed { row('\u{E77A}', tr!("Desafixar"), true, false, Act::Fix(id)) } else { row('\u{E718}', tr!("Fixar no topo"), true, false, Act::Fix(id)) };
                if r.direct {
                    return d.menu(at, &[
                        pin,
                        row('\u{E70F}', tr!("Editar o agente"), true, false, Act::EditAgent(who)),
                        row('\u{E8B7}', tr!("Abrir a pasta dele"), true, false, Act::OpenFolder(who)),
                        row('\u{E774}', tr!("Abrir o navegador dele"), self.book.agent(who).is_some_and(|a| a.web != Web::Off), false, Act::Browser(who)),
                        row('\u{E8A7}', tr!("Abrir no T3 Code"), self.t3, false, Act::ToT3(who)),
                        row('\u{E82D}', tr!("Ver a memória dele"), true, false, Act::Mind(who)),
                        row('\u{E8DE}', tr!("Mover para outro espaço"), true, false, Act::MoveMenu(id)),
                        row('\u{E735}', if self.leads(r) { tr!("Deixar de ser o principal") } else { tr!("Tornar o principal") }, true, false, Act::Crown(who)),
                        Row::Line,
                        row('\u{E74D}', tr!("Apagar esta conversa…"), !r.name.is_empty(), true, Act::DropRoom(id)),
                        row('\u{E74D}', tr!("Apagar o agente…"), true, true, Act::DropAgent(who)),
                    ]);
                }
                return d.menu(at, &[pin, row('\u{E70F}', tr!("Editar o canal"), true, false, Act::EditRoom(id)), row('\u{E8DE}', tr!("Mover para outro espaço"), true, false, Act::MoveMenu(id)), Row::Line, row('\u{E74D}', tr!("Apagar o canal…"), true, true, Act::DropRoom(id))]);
            }
            Act::Fix(id) => {
                if let Some(r) = self.book.room_mut(id) {
                    r.fixed = !r.fixed;
                }
                self.save(d);
            }
            Act::NewAgent => {
                let brain = if self.have[0] || !self.have[1] { Brain::Claude } else { Brain::Codex };
                self.edit(Agent { brain, ..Agent::default() });
            }
            Act::EditAgent(id) => {
                if let Some(a) = self.book.agent(id).cloned() {
                    self.edit(a);
                }
            }
            Act::Crown(id) => {
                chief::crown(&mut self.book, id);
                self.save(d);
            }
            Act::NewRoom => self.arrange(Room::default()),
            Act::EditRoom(id) => {
                if let Some(r) = self.book.room(id).cloned() {
                    self.arrange(r);
                }
            }
            Act::Save if self.look == Look::Agent => self.keep_agent(d),
            Act::Save if self.look == Look::Routine => self.keep_routine(d),
            Act::Save if self.look == Look::Room => self.keep_room(d),
            Act::Save if self.look == Look::Space => self.keep_space(d),
            Act::Save => {}
            Act::Cancel => (self.look, self.focus) = (Look::Chat, SAY),
            Act::DropAgent(id) => {
                let s = tr!("“{}” sai da equipe, e a conversa direta com ele e a memória dele são apagadas. A pasta em que ele trabalha fica como está.", self.name(id));
                return d.ask(tr!("Apagar o agente?"), s, vec![Reply { text: tr!("Apagar"), tone: Tone::Red, act: Some(Act::DropAgentNow(id)) }, no()]);
            }
            Act::DropAgentNow(id) => {
                self.halt(|a, _| a == id);
                let v: Vec<u32> = self.book.rooms.iter().filter(|r| r.direct && r.who == [id]).map(|r| r.id).collect();
                v.into_iter().for_each(|r| self.drop_room(r));
                self.book.rooms.iter_mut().for_each(|r| r.who.retain(|a| *a != id));
                self.book.lanes.retain(|l| l.agent != id);
                self.book.agents.retain(|a| a.id != id);
                // As contas em que ele entrou e o que ele guardou vão junto.
                for p in [self.profile(id), mind::dir(&self.dir, id)] {
                    std::thread::spawn(move || std::fs::remove_dir_all(p));
                }
                self.save(d);
                if self.here().is_none() || self.look != Look::Chat {
                    self.first(d);
                }
            }
            Act::DropRoom(id) => {
                let direct = self.book.room(id).is_some_and(|r| r.direct);
                let name = self.book.room(id).map_or("", |r| &r.name);
                let s = if direct { tr!("“{}” sai daqui. No T3 Code ela continua como está.", name) } else { tr!("As mensagens de “{}” são apagadas. Os agentes continuam na equipe.", name) };
                return d.ask(if direct { tr!("Apagar a conversa?") } else { tr!("Apagar o canal?") }, s, vec![Reply { text: tr!("Apagar"), tone: Tone::Red, act: Some(Act::DropRoomNow(id)) }, no()]);
            }
            Act::DropRoomNow(id) => {
                self.drop_room(id);
                self.save(d);
                self.wind(d);
                if self.here().is_none() {
                    self.first(d);
                }
            }
            Act::Brain(b) => {
                if self.agent.brain != b {
                    (self.agent.brain, self.agent.model) = (b, String::new());
                }
            }
            Act::Model(m) => {
                // Tocar na família em que já está não perde a versão escolhida.
                if m.is_empty() || model::family(&self.agent.model) != Some(m) {
                    self.agent.model = m.into();
                }
            }
            Act::Versions => {
                let Some(f) = model::family(&self.agent.model) else { return Ok(()) };
                let now = model::version(&self.agent.model);
                let row = |s: String, on: bool, act| Row::Item(Item { icon: if on { '\u{E73E}' } else { ' ' }, text: s.leak(), keys: "", on: true, red: false, act });
                let mut v = vec![row(tr!("Sempre a mais nova").into(), now.is_empty(), Act::Version(None)), Row::Line];
                v.extend(self.versions(f).into_iter().enumerate().map(|(i, s)| row(model::name(&model::full(f, &s), ""), s == now, Act::Version(Some(i)))));
                return d.menu(d.mouse.unwrap_or_default(), &v);
            }
            Act::Version(i) => {
                let Some(f) = model::family(&self.agent.model) else { return Ok(()) };
                self.agent.model = i.and_then(|i| self.versions(f).get(i).map(|v| model::full(f, v))).unwrap_or(f.into());
            }
            Act::Effort(e) => self.agent.effort = e.into(),
            Act::Leave(l) => self.agent.leave = l,
            Act::Web(w) => self.agent.web = w,
            Act::Full => self.agent.full = !self.agent.full,
            Act::Trusted => {
                // As últimas liberadas; as outras saem com a opção de baixo.
                let mut v: Vec<Row<Act>> = self.agent.trust.iter().enumerate().rev().take(14).map(|(i, t)| Row::Item(Item { icon: '\u{E711}', text: brain::plain(t).leak(), keys: "", on: true, red: false, act: Act::Distrust(Some(i)) })).collect();
                v.extend([Row::Line, Row::Item(Item { icon: '\u{E7BA}', text: tr!("Voltar a perguntar em todas"), keys: "", on: true, red: true, act: Act::Distrust(None) })]);
                return d.menu(d.mouse.unwrap_or_default(), &v);
            }
            Act::Distrust(None) => self.agent.trust.clear(),
            Act::Distrust(Some(i)) => {
                if i < self.agent.trust.len() {
                    self.agent.trust.remove(i);
                }
            }
            Act::Folder => d.modal(pick::dir, |app, d, f| {
                if let Some(f) = f {
                    app.agent.folder = f.display().to_string();
                    d.paint();
                }
                Ok(())
            }),
            Act::Browser(id) => {
                let p = self.profile(id);
                if self.stage.as_ref().is_some_and(|s| s.agent == id) {
                    let room = self.stage.as_ref().map_or(self.room, |s| s.room);
                    if room != self.room || self.look != Look::Chat {
                        self.go(d, room);
                    }
                    return Ok(());
                }
                self.unfold(d, id, self.room);
                if web::held(&p) {
                    return Ok(());
                } else if web::busy(&p) {
                    // Ele está numa página agora: é essa que vem para a tela.
                    self.runs.iter().filter(|r| r.agent == id && !r.ended).for_each(|r| web::tell(&web::view(&self.dir, &pass(r.id)), web::Order::Take));
                } else if !self.real || !web::show(&p) {
                    self.fold(d, false);
                    d.say(tr!("O navegador não abriu"));
                }
            }
            Act::Fold => self.fold(d, true),
            Act::Hand(id, o) => {
                let Some((agent, room, h)) = self.runs.iter().find(|r| r.id == id).map(|r| (r.agent, r.room, r.hand.0)) else { return Ok(()) };
                match o {
                    web::Order::Give => self.fold(d, true),
                    web::Order::Take => {
                        self.unfold(d, agent, room);
                        if h == web::Hand::Person {
                            return self.act(d, Act::Browser(agent));
                        }
                        web::tell(&web::view(&self.dir, &pass(id)), o);
                    }
                    _ => web::tell(&web::view(&self.dir, &pass(id)), o),
                }
            }
            Act::OpenFolder(id) => {
                if let Some(a) = self.book.agent(id) {
                    let p = PathBuf::from(&a.folder);
                    let _ = std::fs::create_dir_all(&p);
                    ops::open_in("Files", &p);
                }
            }
            Act::Member(id) => {
                let w = &mut self.place.who;
                match w.iter().position(|x| *x == id) {
                    Some(i) => drop(w.remove(i)),
                    None => w.push(id),
                }
            }
            Act::Send(f) => self.send(d, f),
            Act::Mention(id) => self.mention(id),
            Act::Stop(id) => self.stop(id),
            Act::Answer(id, say) => {
                let mut failed = false;
                if let Some(r) = self.runs.iter_mut().find(|r| r.id == id).filter(|r| !r.asks.is_empty()) {
                    let a = r.asks.remove(0);
                    r.wide = false;
                    if say == Say::Always {
                        self.always.extend(habit(&a).map(|k| (r.agent, r.room, k)));
                        // A de um conector fica guardada no agente: uma rotina precisa dela amanhã.
                        if let Some(g) = self.book.agents.iter_mut().find(|g| g.id == r.agent).filter(|g| lasting(&a, g.leave) && !g.trust.contains(&a.tool)) {
                            g.trust.push(a.tool.clone());
                            d.timer(SAVE, 400);
                        }
                    }
                    failed = r.line.as_ref().is_some_and(|l| !l.answer(&a, say != Say::No));
                }
                self.paras.remove(&id);
                if failed {
                    d.say(tr!("O agente já tinha fechado"));
                }
                self.status(d);
            }
            Act::Zoom(id) => self.runs.iter_mut().filter(|r| r.id == id).for_each(|r| r.big = !r.big),
            Act::Wide(id) => self.runs.iter_mut().filter(|r| r.id == id).for_each(|r| r.wide = !r.wide),
            Act::Steps(id) => {
                if !self.open.remove(&id) {
                    self.open.insert(id);
                }
            }
            Act::Spread(id) => {
                if !self.spread.remove(&id) {
                    self.spread.insert(id);
                }
            }
            Act::Told(id, with) => {
                if !self.told.remove(&(id, with)) {
                    self.told.insert((id, with));
                    self.catch_up(id);
                }
            }
            Act::Thread(id) => {
                if self.thread != Some(id) {
                    self.fields[REPLY] = Field::default();
                }
                (self.thread, self.focus, self.slide[1]) = (Some(id), REPLY, f32::MAX);
                self.pages.retain(|k, _| !k.1);
            }
            Act::CloseThread => (self.thread, self.focus) = (None, SAY),
            Act::Older => {
                let tall = self.tall[0];
                self.read *= 6;
                self.load();
                self.tall[0] = tall;
                d.jump(0.0);
            }
            Act::Click(id, side, Click::Copy(i)) => {
                if let Some(s) = self.pages.get(&(id, side)).and_then(|p| p.code(i)) {
                    let ok = ops::put_text(d.hwnd, &s.replace('\n', "\r\n")).is_ok();
                    d.say(if ok { tr!("Copiado") } else { tr!("Não foi possível copiar") });
                }
            }
            Act::Click(id, side, Click::Link(i, n)) => {
                let Some((shown, url)) = self.pages.get(&(id, side)).and_then(|p| p.link(i, n)) else { return Ok(()) };
                if shown != url {
                    // Quem escreveu foi um agente: a pessoa vê aonde vai antes de ir.
                    let s = tr!("“{}” abre este endereço:\n{}", shown, trim(url, 200));
                    return d.ask(tr!("Abrir o link?"), s, vec![Reply { text: tr!("Abrir"), tone: Tone::Accent, act: Some(Act::Follow(id, side, i, n)) }, no()]);
                }
                ops::browse(url);
            }
            Act::Follow(id, side, i, n) => {
                if let Some((_, url)) = self.pages.get(&(id, side)).and_then(|p| p.link(i, n)) {
                    ops::browse(url);
                }
            }
            Act::Pic(id, n) | Act::ShowPic(id, n) => {
                if let Some(p) = self.pic(id, n) {
                    if matches!(a, Act::Pic(..)) { ops::open_in("Photos", &p) } else { ops::reveal(&p) }
                }
            }
            Act::CopyPic(id, n) => {
                if let Some(p) = self.pic(id, n) {
                    let ok = Image::load(&p).is_ok_and(|i| i.copy(d.hwnd).is_ok());
                    d.say(if ok { tr!("Imagem copiada") } else { tr!("Não foi possível copiar") });
                }
            }
            Act::SavePic(id, n) => {
                let Some(p) = self.pic(id, n) else { return Ok(()) };
                let ext = p.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
                let from = p.clone();
                d.modal(move |h| pick::save(h, &[(tr!("Imagem"), &format!("*.{ext}"))], &ext, tr!("imagem")), move |_, d, to| {
                    if let Some(to) = to {
                        d.say(if std::fs::copy(&from, &to).is_ok() { tr!("Imagem salva") } else { tr!("Não foi possível salvar") });
                    }
                    Ok(())
                });
            }
            Act::NewRoutine => {
                let room = self.here().map_or(0, |r| r.id);
                self.schedule(Routine { room, days: 0b0111110, at: vec![540], ..Routine::default() });
            }
            Act::EditRoutine(id) => {
                if let Some(r) = self.book.routines.iter().find(|r| r.id == id).cloned() {
                    self.schedule(r);
                }
            }
            Act::RoutineMenu(id) => {
                let Some(r) = self.book.routines.iter().find(|r| r.id == id) else { return Ok(()) };
                let at = d.mouse.unwrap_or_default();
                return d.menu(at, &[
                    row('\u{E768}', tr!("Rodar agora"), true, false, Act::RoutineNow(id)),
                    row('\u{E7E8}', if r.on { tr!("Desligar") } else { tr!("Ligar") }, true, false, Act::RoutineOn(id)),
                    row('\u{E70F}', tr!("Editar a rotina"), true, false, Act::EditRoutine(id)),
                    Row::Line,
                    row('\u{E74D}', tr!("Apagar a rotina…"), true, true, Act::DropRoutine(id)),
                ]);
            }
            Act::RoutineNow(id) => {
                if let Some(r) = self.book.routines.iter().find(|r| r.id == id).map(|r| r.room) {
                    self.go(d, r);
                }
                self.run_routine(d, id);
                self.wind(d);
            }
            Act::RoutineOn(id) => {
                for r in self.book.routines.iter_mut().filter(|r| r.id == id) {
                    (r.on, r.last) = (!r.on, store::now());
                }
                self.save(d);
                self.wind(d);
            }
            Act::DropRoutine(id) => {
                let s = tr!("“{}” não roda mais. O que ela já mandou continua na conversa.", self.book.routines.iter().find(|r| r.id == id).map_or("", |r| &r.name));
                return d.ask(tr!("Apagar a rotina?"), s, vec![Reply { text: tr!("Apagar"), tone: Tone::Red, act: Some(Act::DropRoutineNow(id)) }, no()]);
            }
            Act::DropRoutineNow(id) => {
                self.book.routines.retain(|r| r.id != id);
                if self.look == Look::Routine {
                    (self.look, self.focus) = (Look::Chat, SAY);
                }
                self.save(d);
                self.wind(d);
            }
            Act::Every(n) => self.routine.every = n,
            Act::Day(n) => self.routine.days ^= 1 << n,
            Act::Place(r) => self.routine.room = r,
            Act::Boot => {
                if !boot::set(Self::ABOUT.folder, !boot::on(Self::ABOUT.folder)) {
                    d.say(tr!("O Windows não deixou mudar"));
                }
            }
            Act::Bring => {
                self.talks = if self.real { t3::talks(&t3::home()).unwrap_or_default() } else { self.pretend() };
                self.fields[NAME] = Field::default();
                (self.look, self.focus, self.thread, self.slide[2]) = (Look::Bring, NAME, None, 0.0);
            }
            Act::Talk(i) => {
                if let Some(t) = self.talks.get(i).cloned() {
                    self.talks = vec![];
                    self.bring(d, t);
                }
            }
            Act::ToT3(id) => {
                let Some(f) = self.book.agent(id).map(|a| PathBuf::from(&a.folder)).filter(|_| self.real) else { return Ok(()) };
                d.say(tr!("Abrindo no T3 Code…"));
                let (tx, bell) = (self.opened.0.clone(), d.bell());
                std::thread::spawn(move || {
                    let _ = tx.send(t3::open(&f));
                    bell();
                });
            }
            Act::Clip(f) => {
                let v = smooth_base::pick::open(d.hwnd, &[("Todos os arquivos", "*.*")]);
                self.clip(d, f, v);
            }
            Act::Unclip(f, i) => {
                let thread = if f == REPLY { self.thread.unwrap_or(0) } else { 0 };
                if let Some(v) = self.clips.get_mut(&(self.room, thread)).filter(|v| i < v.len()) {
                    unstick(&v.remove(i));
                }
            }
            Act::OpenFile(id, i) => {
                let p = self.msgs.iter().find(|m| m.id == id).and_then(|m| m.files.get(i as usize)).map(|n| store::attached(&self.dir, self.room, id, n));
                if let Some(p) = p {
                    // Um programa ou script anexado não roda com um clique: mostra onde está.
                    let e = p.extension().map_or(String::new(), |e| e.to_string_lossy().to_lowercase());
                    if RUNS.contains(&e.as_str()) { ops::reveal(&p) } else { ops::open_in("", &p) }
                }
            }
            Act::Quiet => self.routine.quiet = !self.routine.quiet,
            Act::Mind(id) => {
                self.remind(id);
                self.fields[NAME] = Field::default();
                (self.look, self.focus, self.thread, self.slide[2]) = (Look::Mind, NAME, None, 0.0);
            }
            Act::DropNote(id) => {
                let s = self.mind.1.iter().find(|n| n.id == id).map_or(String::new(), |n| trim(&n.text, 160));
                return d.ask(tr!("Apagar esta nota?"), s, vec![Reply { text: tr!("Apagar"), tone: Tone::Red, act: Some(Act::DropNoteNow(id)) }, no()]);
            }
            Act::DropNoteNow(id) => {
                if !mind::forget(&mind::dir(&self.dir, self.mind.0), id) {
                    d.say(tr!("Não foi possível apagar"));
                }
                self.remind(self.mind.0);
            }
            Act::OpenSkill(i) => {
                if let Some(p) = self.skill(i) {
                    ops::open_in("", &p);
                }
            }
            Act::DropSkill(i) => {
                let s = self.mind.2.get(i).map_or(String::new(), |k| k.name.clone());
                return d.ask(tr!("Apagar esta habilidade?"), s, vec![Reply { text: tr!("Apagar"), tone: Tone::Red, act: Some(Act::DropSkillNow(i)) }, no()]);
            }
            Act::DropSkillNow(i) => {
                if !self.skill(i).is_some_and(|p| std::fs::remove_file(p).is_ok()) {
                    d.say(tr!("Não foi possível apagar"));
                }
                self.remind(self.mind.0);
            }
            Act::Spaces => {
                let here = !self.space.is_empty();
                let mut v = vec![row(if here { ' ' } else { '\u{E73E}' }, tr!("Todos os espaços"), true, false, Act::Space(None))];
                v.extend(self.spaces(|i, s| (s == self.space, Act::Space(Some(i)))));
                v.extend([Row::Line, row('\u{E710}', tr!("Novo espaço…"), true, false, Act::NewSpace(0))]);
                if here {
                    v.extend([row('\u{E70F}', tr!("Renomear este espaço…"), true, false, Act::RenameSpace), row('\u{E74D}', tr!("Desfazer este espaço"), true, true, Act::DropSpace)]);
                }
                return d.menu(d.mouse.unwrap_or_default(), &v);
            }
            Act::Space(i) => {
                self.space = i.and_then(|i| self.book.spaces.get(i).cloned()).unwrap_or_default();
                self.slide[0] = 0.0;
                if !self.here().is_some_and(|r| self.within(r)) || self.look != Look::Chat {
                    if let Some(r) = self.shelf().first().copied() {
                        self.go(d, r);
                    }
                }
                d.store();
            }
            Act::NewSpace(room) => self.christen(String::new(), room),
            Act::RenameSpace => self.christen(self.space.clone(), 0),
            Act::DropSpace => {
                // As conversas continuam, só que sem espaço.
                let s = std::mem::take(&mut self.space);
                self.book.spaces.retain(|x| *x != s);
                self.book.rooms.iter_mut().filter(|r| r.space == s).for_each(|r| r.space.clear());
                self.save(d);
                d.say(tr!("Espaço desfeito. As conversas dele continuam aqui"));
            }
            Act::MoveMenu(id) => {
                let now = self.book.room(id).map_or(String::new(), |r| r.space.clone());
                let mut v = self.spaces(|i, s| (s == now, Act::Move(id, Some(i))));
                if !now.is_empty() {
                    v.push(row('\u{E711}', tr!("Tirar do espaço"), true, false, Act::Move(id, None)));
                }
                v.push(row('\u{E710}', tr!("Novo espaço…"), true, false, Act::NewSpace(id)));
                return d.menu(d.mouse.unwrap_or_default(), &v);
            }
            Act::Move(id, i) => {
                let s = i.and_then(|i| self.book.spaces.get(i).cloned()).unwrap_or_default();
                if let Some(r) = self.book.room_mut(id) {
                    r.space = s;
                }
                self.save(d);
            }
            Act::MsgMenu(id) => {
                let Some(m) = self.msgs.iter().find(|m| m.id == id) else { return Ok(()) };
                let at = d.mouse.unwrap_or_default();
                let to = if m.thread > 0 { m.thread } else { id };
                let side = self.under(d).is_some_and(|u| u.0);
                if self.mark.is_some_and(|m| m.id == id) {
                    return d.menu(at, &[row('\u{E8C8}', tr!("Copiar o trecho"), true, false, Act::CopyMark), row('\u{E97A}', tr!("Citar o trecho"), true, false, Act::QuoteMark), Row::Line, row('\u{E8C8}', tr!("Copiar o texto"), true, false, Act::CopyMsg(id)), row('\u{E8BD}', tr!("Responder no tópico"), true, false, Act::Thread(to))]);
                }
                if !self.shown(m).is_empty() {
                    // Com o ponteiro em cima de uma delas, é dela que se fala.
                    let n = self.pic_at(d, id).unwrap_or(0);
                    return d.menu(at, &[row('\u{EB9F}', tr!("Copiar a imagem"), true, false, Act::CopyPic(id, n)), row('\u{E74E}', tr!("Salvar a imagem…"), true, false, Act::SavePic(id, n)), row('\u{E8B7}', tr!("Mostrar na pasta"), true, false, Act::ShowPic(id, n)), Row::Line, row('\u{E8C8}', tr!("Copiar o texto"), !m.text.is_empty(), false, Act::CopyMsg(id)), row('\u{E97A}', tr!("Citar"), !m.text.is_empty(), false, Act::Quote(id, side)), row('\u{E8BD}', tr!("Responder no tópico"), true, false, Act::Thread(to)), Row::Line, row('\u{E74D}', tr!("Apagar a mensagem…"), true, true, Act::DropMsg(id))]);
                }
                return d.menu(at, &[row('\u{E8C8}', tr!("Copiar o texto"), true, false, Act::CopyMsg(id)), row('\u{E97A}', tr!("Citar"), !m.text.is_empty(), false, Act::Quote(id, side)), row('\u{E8BD}', tr!("Responder no tópico"), true, false, Act::Thread(to)), Row::Line, row('\u{E74D}', tr!("Apagar a mensagem…"), true, true, Act::DropMsg(id))]);
            }
            Act::CopyMsg(id) => {
                if let Some(m) = self.msgs.iter().find(|m| m.id == id) {
                    let ok = ops::put_text(d.hwnd, &m.text.replace('\n', "\r\n")).is_ok();
                    d.say(if ok { tr!("Copiado") } else { tr!("Não foi possível copiar") });
                }
            }
            Act::Words(..) => {}
            Act::CopyMark => {
                if let Some((.., s)) = self.marked() {
                    let ok = ops::put_text(d.hwnd, &s.replace('\n', "\r\n")).is_ok();
                    d.say(if ok { tr!("Copiado") } else { tr!("Não foi possível copiar") });
                }
                self.mark = None;
            }
            Act::QuoteMark => {
                if let Some((id, side, s)) = self.marked() {
                    self.cite(d, id, side, s);
                }
                self.mark = None;
            }
            Act::Quote(id, side) => {
                if let Some(s) = self.pages.get(&(id, side)).map(|p| p.marked(p.all())) {
                    self.cite(d, id, side, s);
                }
            }
            Act::Unquote(f, i) => {
                if let Some(v) = self.quotes.get_mut(&(self.room, if f == REPLY { self.thread.unwrap_or(0) } else { 0 })).filter(|v| i < v.len()) {
                    v.remove(i);
                }
                self.focus = f;
            }
            Act::DropMsg(id) => {
                let s = if self.msgs.iter().any(|m| m.thread == id) { tr!("As respostas do tópico dela também saem. O agente ainda pode se lembrar do que já leu.") } else { tr!("Ela sai da conversa. O agente ainda pode se lembrar do que já leu.") };
                return d.ask(tr!("Apagar a mensagem?"), s, vec![Reply { text: tr!("Apagar"), tone: Tone::Red, act: Some(Act::DropMsgNow(id)) }, no()]);
            }
            Act::DropMsgNow(id) => {
                if !store::drop(&self.dir, self.room, id) {
                    d.say(tr!("Não foi possível apagar"));
                    return Ok(());
                }
                self.msgs.retain(|m| m.id != id && m.thread != id);
                if self.thread == Some(id) {
                    (self.thread, self.focus) = (None, SAY);
                }
            }
        }
        Ok(())
    }
    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        // Cada desenho deixa alguns MB guardados para o próximo. Devolve quando tudo se aquieta, e
        // de tempos em tempos numa resposta comprida.
        let quiet = matches!(e, Ev::Timer(TIDY));
        if quiet || self.drawn >= 30 {
            self.drawn = 0;
            d.gfx.trim();
        }
        if quiet {
            d.stop(TIDY);
            return Ok(());
        }
        if self.drawn > 0 {
            d.timer(TIDY, 1200);
        }
        if matches!(e, Ev::Char(_)) && self.look == Look::Chat && self.stuck(d) {
            // O campo cresce com o texto, e o fim da conversa acompanha.
            d.jump(1e9);
        }
        match e {
            Ev::Wake => {
                if self.knock.swap(false, Ordering::AcqRel) {
                    self.orders(d);
                }
                while let Ok((id, o)) = self.rx.try_recv() {
                    self.heard(d, id, o);
                }
                while let Ok(ok) = self.opened.1.try_recv() {
                    if !ok {
                        d.say(tr!("Não foi possível abrir o T3 Code"));
                    }
                }
            }
            Ev::Timer(CLOCK) => self.chime(d),
            Ev::Timer(TICK) => {
                self.orders(d);
                self.deliver();
                self.hands(d);
                self.peek(d);
                d.paint();
            }
            Ev::Timer(STAGE) | Ev::Size(..) | Ev::Covered => self.stand(d),
            Ev::Timer(SAVE) => self.save(d),
            Ev::Timer(TUG) => return self.tug(d),
            Ev::Timer(HAUL) => self.nudge(d),
            Ev::Down(..) if self.mark.take().is_some() => d.paint(),
            Ev::Active(on) => {
                self.active = on;
                if on {
                    self.seen(d);
                    let was = self.stuck(d);
                    self.sync(d);
                    self.follow(d, was);
                    if std::mem::take(&mut self.tray) {
                        win::tray(d.hwnd, None);
                    }
                    d.paint();
                }
            }
            Ev::Tray(false) => {
                self.show(d);
                if let Some(r) = self.called.take().filter(|r| self.book.room(*r).is_some() && *r != self.room) {
                    self.go(d, r);
                }
            }
            Ev::Tray(true) => d.modal(|h| win::tray_menu(h, &[tr!("Abrir a equipe"), tr!("Parar todos e sair")]), |app, d, i| {
                match i {
                    Some(0) => app.show(d),
                    Some(_) => {
                        app.fold(d, true);
                        app.save(d);
                        win::tray(d.hwnd, None);
                        unsafe { PostQuitMessage(0) };
                    }
                    None => {}
                }
                Ok(())
            }),
            Ev::Drop => {
                let v = win::dropped();
                self.show(d);
                if !v.is_empty() {
                    let f = if self.thread.is_some() && self.focus == REPLY { REPLY } else { SAY };
                    self.clip(d, f, v);
                }
            }
            Ev::Leave | Ev::Move(..) => {
                let new = self.under(d);
                if std::mem::replace(&mut self.over, new) != new {
                    d.paint();
                }
            }
            Ev::Wheel(n, x, y) => {
                let at = (x as f32 / d.k, y as f32 / d.k);
                if let Some(i) = [SAY, REPLY, TEXT].into_iter().find(|i| self.areas[*i].room().contains(at.0, at.1) && self.areas[*i].slack().0 > 0.0) {
                    self.areas[i].wheel(n);
                } else {
                    let i = if at.0 < PAD + draw::SIDE { 0 } else if [Look::Room, Look::Routine, Look::Bring, Look::Mind].contains(&self.look) { 2 } else { 1 };
                    self.slide[i] = (self.slide[i] - n as f32 / 120.0 * 66.0).clamp(0.0, self.slack[i]);
                }
                d.paint();
            }
            Ev::Right(..) if self.lift.is_some() => {}
            Ev::Right(..) => {
                if let Some((_, id)) = self.under(d) {
                    return self.act(d, Act::MsgMenu(id));
                }
                match d.mouse.and_then(|m| self.shelf_at(d.size, m)) {
                    Some(draw::On::Room(r)) => return self.act(d, Act::RoomMenu(r)),
                    Some(draw::On::Routine(r)) => return self.act(d, Act::RoutineMenu(r)),
                    _ => {}
                }
            }
            Ev::Double(..) => {
                let on = self.words.borrow().iter().map(|s| (s.1, s.0)).collect::<Vec<_>>();
                if let (Some((side, id)), Some(at)) = (self.under(d), d.mouse) {
                    if on.contains(&(id, side)) {
                        let w = self.word(d, (id, side), at).and_then(|s| self.pages.get(&(id, side))?.word(s));
                        (self.mark, self.held) = (w.map(|(from, to)| Mark { id, side, from, to }), false);
                        d.paint();
                        return Ok(());
                    }
                }
                self.fields[self.focus].mark_all();
                d.paint();
            }
            Ev::Char(c) if !(win::held(VK_CONTROL) && !win::held(VK_MENU)) && !c.is_control() && self.ready() => {
                self.fields[self.focus].insert(&c.to_string());
                self.areas[self.focus].follow = true;
                d.paint();
            }
            Ev::Key(k) => return self.key(d, VIRTUAL_KEY(k)),
            _ => {}
        }
        Ok(())
    }
}
impl Crew {
    /// Se há onde escrever.
    fn ready(&self) -> bool {
        match self.look {
            Look::Chat => self.here().is_some() && (self.staged().is_none() || self.focus == REPLY) && (self.focus == SAY && !self.broken || self.focus == REPLY && self.thread.is_some()),
            Look::Agent => [NAME, ROLE, TEXT].contains(&self.focus),
            Look::Room | Look::Bring | Look::Mind | Look::Space => self.focus == NAME,
            Look::Routine => [NAME, ROLE, TEXT].contains(&self.focus),
        }
    }
    fn key(&mut self, d: &mut Desk<Self>, k: VIRTUAL_KEY) -> Result<()> {
        let (ctrl, shift) = (win::held(VK_CONTROL) && !win::held(VK_MENU), win::held(VK_SHIFT));
        let f = self.focus;
        let long = [SAY, REPLY, TEXT].contains(&f);
        d.paint();
        match k {
            VK_ESCAPE if self.lift.is_some() => self.lift = self.lift.map(|l| Lift { off: true, ..l }),
            VK_ESCAPE if self.mark.take().is_some() => {}
            VK_C if ctrl && self.mark.is_some() => return self.act(d, Act::CopyMark),
            VK_ESCAPE if self.look != Look::Chat => return self.act(d, Act::Cancel),
            VK_ESCAPE if self.thread.is_some() => return self.act(d, Act::CloseThread),
            VK_N if ctrl && shift => return self.act(d, Act::NewRoom),
            VK_R if ctrl && shift && !self.book.rooms.is_empty() => return self.act(d, Act::NewRoutine),
            VK_N if ctrl => return self.act(d, Act::NewAgent),
            VK_S if ctrl && self.look != Look::Chat => return self.act(d, Act::Save),
            VK_W if ctrl => d.quit(),
            VK_TAB if ctrl => {
                let v = self.shelf();
                if let (Some(i), n @ 1..) = (v.iter().position(|r| *r == self.room), v.len()) {
                    self.go(d, v[(i + if shift { n - 1 } else { 1 }) % n]);
                }
            }
            VK_TAB if [Look::Agent, Look::Routine].contains(&self.look) => {
                let v = [NAME, ROLE, TEXT];
                let i = v.iter().position(|x| *x == f).unwrap_or(0);
                self.focus = v[(i + if shift { 2 } else { 1 }) % 3];
                self.areas[TEXT].follow = true;
            }
            VK_TAB | VK_RETURN if !self.hint(f).is_empty() && !shift => {
                let id = self.hint(f)[0];
                self.mention(id);
            }
            VK_TAB if self.thread.is_some() => self.focus = if f == SAY { REPLY } else { SAY },
            _ if !self.ready() => {}
            VK_RETURN if [SAY, REPLY].contains(&f) && !shift => self.send(d, f),
            VK_RETURN if long => {
                self.fields[f].insert("\n");
                self.areas[f].follow = true;
            }
            VK_RETURN => return self.act(d, Act::Save),
            VK_V if ctrl => {
                let t = ops::text().unwrap_or_default().replace("\r\n", "\n");
                // Uma célula de planilha vem como texto e como imagem: vale o texto.
                if [SAY, REPLY].contains(&f) && (t.is_empty() || ops::any_held()) && self.paste(d, f) {
                    return Ok(());
                }
                let t: String = if long { t.chars().filter(|c| matches!(c, '\n' | '\t') || !c.is_control()).take(50_000).collect() } else { t.chars().map(|c| if c.is_control() { ' ' } else { c }).take(200).collect::<String>().trim().into() };
                self.fields[f].insert(&t);
                self.areas[f].follow = true;
            }
            VK_C | VK_X if ctrl => {
                let t = self.fields[f].marked();
                if !t.is_empty() && ops::put_text(d.hwnd, &t.replace('\n', "\r\n")).is_ok() && k == VK_X {
                    self.fields[f].insert("");
                }
            }
            VK_UP | VK_DOWN | VK_HOME | VK_END if long && !ctrl => {
                let Crew { areas, fields, .. } = self;
                areas[f].step(&mut fields[f], k, shift);
            }
            VK_PRIOR | VK_NEXT if self.look == Look::Chat => {
                let by = self.feed(d.size).h * 0.85;
                let on = d.theme.motion.follow();
                return d.scroll_to(d.unrolled() + if k == VK_PRIOR { -by } else { by }, on);
            }
            _ => self.areas[f].follow = self.fields[f].key(k, ctrl, shift) != Did::Nothing,
        }
        Ok(())
    }
    fn pic(&self, id: u64, n: u8) -> Option<PathBuf> {
        let v = match self.msgs.iter().find(|m| m.id == id) {
            Some(m) => self.shown(m),
            None => self.runs.iter().find(|r| draw::live(r.id) == id)?.pics.iter().map(|n| store::pic(&self.dir, n)).collect(),
        };
        v.into_iter().nth(n as usize)
    }
    fn pic_at(&self, d: &Desk<Self>, id: u64) -> Option<u8> {
        let (x, y) = d.mouse?;
        let f = self.feed(d.size);
        self.spots.borrow().iter().find(|s| s.1 == id && if s.0 { s.3.contains(x, y) } else { s.3.contains(x - f.x, y - f.y + d.unrolled()) }).map(|s| s.2)
    }
    #[cfg(debug_assertions)]
    fn pretend(&self) -> Vec<t3::Talk> {
        fake::talks()
    }
    #[cfg(not(debug_assertions))]
    fn pretend(&self) -> Vec<t3::Talk> {
        vec![]
    }
    /// Um pedido e uma resposta ao vivo inventados, para as fotos.
    #[cfg(debug_assertions)]
    fn demo(&mut self, d: &mut Desk<Self>) {
        self.waits.push(Wait { agent: 1, room: 10, thread: 0, hop: 0, quiet: 0, mine: true });
        self.pump(d);
        let Some(id) = self.runs.first().map(|r| r.id) else { return };
        self.heard(d, id, Out::Text("Vou juntar os arquivos e mandar para o endereço de teste.".into()));
        self.heard(d, id, Out::Step("a".into(), Kind::Read, "package.json".into()));
        self.heard(d, id, Out::Step("b".into(), Kind::Run, "npm run build".into()));
        let ask = r#"{"type":"control_request","request_id":"r","request":{"subtype":"can_use_tool","tool_name":"Bash","input":{"command":"npm run publicar -- --destino teste","description":"Publica a versão de teste"}}}"#;
        if let Some(a) = brain::pretend(ask) {
            self.heard(d, id, Out::Ask(a));
        }
    }
}

/// Se dá para liberar de vez a ferramenta deste pedido. Quem só lê pergunta sempre.
fn lasting(a: &Ask, leave: Leave) -> bool {
    a.kind == Kind::Other && a.tool.starts_with(brain::MCP) && leave != Leave::Read
}
/// O que "permitir sempre aqui" cobre: os arquivos, ou o navegador num site.
fn habit(a: &Ask) -> Option<String> {
    match a.kind {
        Kind::Edit => Some(String::new()),
        Kind::Web if a.tool.strip_prefix(web::NAME).is_some_and(|s| s.len() > 1) => Some(a.tool.clone()),
        _ => None,
    }
}

fn main() {
    if web::serve() || mind::serve() || chief::serve() || chief::serve_out(Crew::ABOUT.folder) {
        return;
    }
    if win::hand_over(Crew::ABOUT.class, None) {
        return;
    }
    shell::run::<Crew>();
}
