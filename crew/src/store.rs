//! O que fica guardado: a equipe num arquivo só, e cada conversa no seu, uma mensagem por linha.
//! Só a conversa aberta vem para a memória, e dela só o fim.
use crate::json::J;
use smooth_base::lock::swap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// Quem usa o programa.
pub const ME: u32 = 0;
/// Quem escreve de fora, pelo MCP: o número com que assina, como se apresenta e o nome dele.
/// Não é a pessoa nem alguém da equipe.
pub const GUESTS: [(u32, &str, &str); 3] = [(u32::MAX - 4, "claude", "Claude Code"), (u32::MAX, "codex", "Codex"), (u32::MAX - 1, "outro", "Outro programa")];
pub fn guest(id: u32) -> bool {
    GUESTS.iter().any(|g| g.0 == id)
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Brain {
    #[default]
    Claude,
    Codex,
}
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Leave {
    /// Só lê e conversa.
    Read,
    /// Pergunta antes de mudar ou rodar qualquer coisa.
    #[default]
    Ask,
    /// Muda arquivos da pasta sozinho; o resto pergunta.
    Edit,
    /// Faz tudo sem perguntar. Só quem a pessoa escolheu.
    All,
}
/// O navegador que é só dele.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Web {
    Off,
    /// Abre e lê sozinho; clicar e escrever, pergunta.
    #[default]
    Ask,
    /// Usa sem perguntar: é o que uma rotina precisa quando não há ninguém olhando.
    Free,
}
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Agent {
    pub id: u32,
    pub name: String,
    pub role: String,
    pub text: String,
    pub brain: Brain,
    /// Vazio é o que o próprio programa escolhe.
    pub model: String,
    pub effort: String,
    pub leave: Leave,
    pub folder: String,
    /// Com as regras e os conectores da pessoa: sabe mais e gasta mais memória.
    pub full: bool,
    pub web: Web,
    /// As ferramentas dos conectores que ele usa sem perguntar, uma por uma.
    pub trust: Vec<String>,
    /// O principal: muda a equipe quando a pessoa pede.
    pub chief: bool,
    /// O modelo que o programa disse ter usado da última vez, com a versão.
    pub used: String,
}
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Room {
    pub id: u32,
    pub name: String,
    pub who: Vec<u32>,
    /// Conversa só com um agente.
    pub direct: bool,
    pub last: String,
    pub at: i64,
    pub unread: u32,
    /// A conversa do T3 Code de que esta é a continuação, e a data da última mensagem que veio de lá.
    pub link: String,
    pub synced: String,
    /// O espaço em que aparece; vazio é nenhum.
    pub space: String,
    /// Fica no alto da lista, antes das outras.
    pub fixed: bool,
}
/// Uma mensagem que se manda sozinha.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Routine {
    pub id: u32,
    pub name: String,
    pub room: u32,
    pub text: String,
    /// Um bit por dia da semana, a partir do domingo.
    pub days: u8,
    /// As horas em que roda, em minutos desde a meia-noite.
    pub at: Vec<u16>,
    /// De tantos em tantos minutos; 0 é na hora marcada.
    pub every: u16,
    pub on: bool,
    /// Quando rodou, ou quando foi ligada.
    pub last: i64,
    /// Sem nada de novo, não aparece na conversa.
    pub quiet: bool,
    /// Quando rodou e não havia nada de novo.
    pub calm: i64,
}
/// O fio de um agente numa conversa: a sessão do programa dele e até onde já leu.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Lane {
    pub agent: u32,
    pub room: u32,
    pub thread: u64,
    pub session: String,
    pub seen: u64,
}
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Book {
    pub agents: Vec<Agent>,
    pub rooms: Vec<Room>,
    pub lanes: Vec<Lane>,
    pub routines: Vec<Routine>,
    pub spaces: Vec<String>,
    /// Já se criou o principal; se a pessoa o apagar, ele não volta.
    pub led: bool,
    pub next: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Kind {
    /// O que o agente disse antes de terminar.
    #[default]
    Say,
    Read,
    Edit,
    Run,
    Web,
    /// Fez uma imagem.
    Pic,
    /// Mexeu na própria memória.
    Mind,
    Other,
}
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Step {
    pub kind: Kind,
    pub text: String,
    pub bad: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum State {
    #[default]
    Good,
    Failed,
    Stopped,
}/// Uma mensagem a um colega, e o que ele respondeu, se já respondeu.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Chat {
    pub with: u32,
    pub room: u32,
    pub msg: u64,
    pub sent: String,
    pub said: String,
}
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Msg {
    pub id: u64,
    pub from: u32,
    pub at: i64,
    pub text: String,
    /// A mensagem de que esta é resposta; 0 na conversa principal.
    pub thread: u64,
    pub steps: Vec<Step>,
    pub state: State,
    pub secs: u32,
    /// Imagens feitas pelo agente, na pasta `imagens`.
    pub pics: Vec<String>,
    /// O que ele falou com os colegas enquanto respondia.
    pub chats: Vec<Chat>,
    /// Os arquivos que a pessoa mandou, na pasta desta mensagem em `anexos`.
    pub files: Vec<String>,
    /// A rotina que mandou.
    pub by: String,
}

const BRAINS: [(Brain, &str); 2] = [(Brain::Claude, "claude"), (Brain::Codex, "codex")];
const LEAVES: [(Leave, &str); 4] = [(Leave::Read, "ler"), (Leave::Ask, "perguntar"), (Leave::Edit, "editar"), (Leave::All, "tudo")];
const WEBS: [(Web, &str); 3] = [(Web::Ask, "perguntar"), (Web::Off, "nao"), (Web::Free, "sozinho")];
const KINDS: [(Kind, &str); 8] = [(Kind::Say, "fala"), (Kind::Read, "leu"), (Kind::Edit, "mudou"), (Kind::Run, "rodou"), (Kind::Web, "web"), (Kind::Pic, "imagem"), (Kind::Mind, "memoria"), (Kind::Other, "outro")];
const STATES: [(State, &str); 3] = [(State::Good, ""), (State::Failed, "falhou"), (State::Stopped, "parou")];
fn name<T: PartialEq + Copy>(all: &[(T, &'static str)], v: T) -> J {
    all.iter().find(|x| x.0 == v).map_or("", |x| x.1).into()
}
fn find<T: Copy + Default>(all: &[(T, &str)], j: &J) -> T {
    all.iter().find(|x| x.1 == j.str()).map_or(T::default(), |x| x.0)
}
fn n(v: impl TryInto<u64>) -> J {
    J::Num(v.try_into().unwrap_or(0) as f64)
}

/// Até a 1.9 era uma hora só.
fn hours(j: &J) -> Vec<u16> {
    let v = j.list();
    let mut v: Vec<u16> = if v.is_empty() { std::slice::from_ref(j) } else { v }.iter().map(|t| (t.num() as u16).min(1439)).collect();
    v.sort();
    v.dedup();
    v
}
impl Agent {
    fn json(&self) -> J {
        J::map([
            ("id", n(self.id)), ("nome", self.name.as_str().into()), ("papel", self.role.as_str().into()), ("texto", self.text.as_str().into()),
            ("programa", name(&BRAINS, self.brain)), ("modelo", self.model.as_str().into()), ("esforco", self.effort.as_str().into()),
            ("pode", name(&LEAVES, self.leave)), ("pasta", self.folder.as_str().into()), ("tudo", self.full.into()), ("navegador", name(&WEBS, self.web)),
            ("livres", J::List(self.trust.iter().map(|t| t.as_str().into()).collect())), ("principal", self.chief.into()), ("usou", self.used.as_str().into()),
        ])
    }
    fn read(j: &J) -> Agent {
        let s = |k| j.get(k).str().to_string();
        Agent { id: j.get("id").num() as u32, name: s("nome"), role: s("papel"), text: s("texto"), brain: find(&BRAINS, j.get("programa")), model: s("modelo"), effort: s("esforco"), leave: find(&LEAVES, j.get("pode")), folder: s("pasta"), full: j.get("tudo").yes(), web: find(&WEBS, j.get("navegador")), trust: j.get("livres").list().iter().map(|t| t.str().to_string()).filter(|t| !t.is_empty()).collect(), chief: j.get("principal").yes(), used: s("usou") }
    }
}
impl Book {
    pub fn id(&mut self) -> u64 {
        self.next += 1;
        self.next
    }
    pub fn agent(&self, id: u32) -> Option<&Agent> {
        self.agents.iter().find(|a| a.id == id)
    }
    pub fn room(&self, id: u32) -> Option<&Room> {
        self.rooms.iter().find(|r| r.id == id)
    }
    pub fn room_mut(&mut self, id: u32) -> Option<&mut Room> {
        self.rooms.iter_mut().find(|r| r.id == id)
    }
    pub fn lane(&mut self, agent: u32, room: u32, thread: u64) -> &mut Lane {
        let i = self.lanes.iter().position(|l| (l.agent, l.room, l.thread) == (agent, room, thread)).unwrap_or_else(|| {
            self.lanes.push(Lane { agent, room, thread, ..Lane::default() });
            self.lanes.len() - 1
        });
        &mut self.lanes[i]
    }
    /// Põe estas conversas nesta ordem, nos lugares que já eram delas: as que não estão à vista não saem de onde estão.
    pub fn arrange(&mut self, v: &[u32]) {
        let spots: Vec<usize> = (0..self.rooms.len()).filter(|i| v.contains(&self.rooms[*i].id)).collect();
        let new: Vec<Room> = v.iter().filter_map(|id| self.room(*id).cloned()).collect();
        if new.len() == spots.len() {
            spots.into_iter().zip(new).for_each(|(i, r)| self.rooms[i] = r);
        }
    }
    fn json(&self) -> J {
        let rooms = self.rooms.iter().map(|r| {
            J::map([
                ("id", n(r.id)), ("nome", r.name.as_str().into()), ("quem", J::List(r.who.iter().map(|w| n(*w)).collect())), ("direta", r.direct.into()),
                ("ultima", r.last.as_str().into()), ("quando", J::Num(r.at as f64)), ("novas", n(r.unread)), ("t3", r.link.as_str().into()), ("t3ate", r.synced.as_str().into()), ("espaco", r.space.as_str().into()), ("fixa", r.fixed.into()),
            ])
        });
        let lanes = self.lanes.iter().map(|l| J::map([("agente", n(l.agent)), ("conversa", n(l.room)), ("topico", n(l.thread)), ("sessao", l.session.as_str().into()), ("leu", n(l.seen))]));
        let routines = self.routines.iter().map(|r| {
            J::map([
                ("id", n(r.id)), ("nome", r.name.as_str().into()), ("conversa", n(r.room)), ("texto", r.text.as_str().into()), ("dias", n(r.days)),
                ("hora", J::List(r.at.iter().map(|t| n(*t)).collect())), ("cada", n(r.every)), ("ligada", r.on.into()), ("ultima", J::Num(r.last as f64)), ("calada", r.quiet.into()), ("semnada", J::Num(r.calm as f64)),
            ])
        });
        J::map([("proximo", n(self.next)), ("teve_principal", self.led.into()), ("agentes", J::List(self.agents.iter().map(Agent::json).collect())), ("conversas", J::List(rooms.collect())), ("sessoes", J::List(lanes.collect())), ("rotinas", J::List(routines.collect())), ("espacos", J::List(self.spaces.iter().map(|s| s.as_str().into()).collect()))])
    }
    fn read(j: &J) -> Book {
        let u = |j: &J, k: &str| j.get(k).num() as u32;
        let s = |j: &J, k: &str| j.get(k).str().to_string();
        Book {
            next: j.get("proximo").num() as u64,
            led: j.get("teve_principal").yes(),
            agents: j.get("agentes").list().iter().map(Agent::read).collect(),
            rooms: j.get("conversas").list().iter().map(|r| Room { id: u(r, "id"), name: s(r, "nome"), who: r.get("quem").list().iter().map(|w| w.num() as u32).collect(), direct: r.get("direta").yes(), last: s(r, "ultima"), at: r.get("quando").num() as i64, unread: u(r, "novas"), link: s(r, "t3"), synced: s(r, "t3ate"), space: s(r, "espaco"), fixed: r.get("fixa").yes() }).collect(),
            lanes: j.get("sessoes").list().iter().map(|l| Lane { agent: u(l, "agente"), room: u(l, "conversa"), thread: l.get("topico").num() as u64, session: s(l, "sessao"), seen: l.get("leu").num() as u64 }).collect(),
            routines: j.get("rotinas").list().iter().map(|r| Routine { id: u(r, "id"), name: s(r, "nome"), room: u(r, "conversa"), text: s(r, "texto"), days: u(r, "dias") as u8, at: hours(r.get("hora")), every: u(r, "cada") as u16, on: r.get("ligada").yes(), last: r.get("ultima").num() as i64, quiet: r.get("calada").yes(), calm: r.get("semnada").num() as i64 }).collect(),
            spaces: j.get("espacos").list().iter().map(|s| s.str().to_string()).filter(|s| !s.is_empty()).collect(),
        }
    }
    /// `None` quando o arquivo existe mas não dá para entender: não se grava por cima dele.
    pub fn load(dir: &Path) -> Option<Book> {
        match std::fs::read_to_string(dir.join("equipe.json")) {
            Ok(s) => J::read(&s).map(|j| Book::read(&j)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(Book::default()),
            Err(_) => None,
        }
    }
    pub fn save(&self, dir: &Path) -> bool {
        swap(&dir.join("equipe.json"), self.json().write().as_bytes())
    }
}
impl Msg {
    fn json(&self) -> J {
        let mut v = vec![("id", n(self.id)), ("de", n(self.from)), ("quando", J::Num(self.at as f64)), ("texto", self.text.as_str().into())];
        if self.thread > 0 {
            v.push(("topico", n(self.thread)));
        }
        if !self.steps.is_empty() {
            v.push(("passos", J::List(self.steps.iter().map(|s| J::map([("o", name(&KINDS, s.kind)), ("texto", s.text.as_str().into()), ("erro", s.bad.into())])).collect())));
        }
        if self.state != State::Good {
            v.push(("fim", name(&STATES, self.state)));
        }
        if self.secs > 0 {
            v.push(("segundos", n(self.secs)));
        }
        if !self.pics.is_empty() {
            v.push(("imagens", J::List(self.pics.iter().map(|p| p.as_str().into()).collect())));
        }
        if !self.chats.is_empty() {
            v.push(("conversas", J::List(self.chats.iter().map(|c| J::map([("com", n(c.with)), ("sala", n(c.room)), ("mensagem", n(c.msg)), ("disse", c.sent.as_str().into()), ("respondeu", c.said.as_str().into())])).collect())));
        }
        if !self.files.is_empty() {
            v.push(("anexos", J::List(self.files.iter().map(|p| p.as_str().into()).collect())));
        }
        if !self.by.is_empty() {
            v.push(("rotina", self.by.as_str().into()));
        }
        J::Map(v.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
    }
    fn read(j: &J) -> Msg {
        Msg {
            id: j.get("id").num() as u64,
            from: j.get("de").num() as u32,
            at: j.get("quando").num() as i64,
            text: j.get("texto").str().into(),
            thread: j.get("topico").num() as u64,
            steps: j.get("passos").list().iter().map(|s| Step { kind: find(&KINDS, s.get("o")), text: s.get("texto").str().into(), bad: s.get("erro").yes() }).collect(),
            state: find(&STATES, j.get("fim")),
            secs: j.get("segundos").num() as u32,
            // Só o nome: um arquivo mexido não aponta para fora da pasta.
            pics: names(j.get("imagens")),
            chats: j.get("conversas").list().iter().map(|c| Chat { with: c.get("com").num() as u32, room: c.get("sala").num() as u32, msg: c.get("mensagem").num() as u64, sent: c.get("disse").str().into(), said: c.get("respondeu").str().into() }).collect(),
            files: names(j.get("anexos")),
            by: j.get("rotina").str().into(),
        }
    }
}
fn names(j: &J) -> Vec<String> {
    j.list().iter().map(J::str).filter(|p| !p.is_empty() && !p.contains(['/', '\\', ':']) && !p.starts_with("..")).map(String::from).collect()
}
/// Os anexos de uma conversa.
pub fn room_files(dir: &Path, room: u32) -> PathBuf {
    dir.join("anexos").join(room.to_string())
}
fn msg_files(dir: &Path, room: u32, id: u64) -> PathBuf {
    room_files(dir, room).join(id.to_string())
}
pub fn attached(dir: &Path, room: u32, id: u64, name: &str) -> PathBuf {
    msg_files(dir, room, id).join(name)
}
/// O texto que se tirou de um anexo, se ele é de Word, Excel ou PowerPoint.
pub fn attached_text(dir: &Path, room: u32, id: u64, name: &str) -> PathBuf {
    msg_files(dir, room, id).join(TEXTS).join(format!("{name}.txt"))
}
const TEXTS: &str = "texto";
/// Copia os anexos de uma mensagem: os da pessoa podem mudar de lugar depois. Devolve os nomes
/// e os que não deram certo.
pub fn attach(dir: &Path, room: u32, id: u64, from: &[PathBuf]) -> (Vec<String>, Vec<PathBuf>) {
    let (mut names, mut bad) = (vec![TEXTS.to_string()], vec![]);
    let to = msg_files(dir, room, id);
    for p in from {
        let stem = p.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let ext = p.extension().map_or(String::new(), |e| format!(".{}", e.to_string_lossy()));
        let free = |n: &String| !names.iter().any(|x| x.to_lowercase() == n.to_lowercase());
        let name = std::iter::once(format!("{stem}{ext}")).chain((2..).map(|i| format!("{stem} ({i}){ext}"))).find(free).unwrap_or_default();
        if !p.is_file() || std::fs::create_dir_all(&to).is_err() || std::fs::copy(p, to.join(&name)).is_err() {
            bad.push(p.clone());
            continue;
        }
        if let Some(t) = crate::office::text(&to.join(&name)) {
            let t_file = attached_text(dir, room, id, &name);
            let _ = std::fs::create_dir_all(to.join(TEXTS)).and_then(|_| std::fs::write(t_file, t));
        }
        names.push(name);
    }
    names.remove(0);
    (names, bad)
}
/// Se é uma imagem que se mostra na conversa.
pub fn is_pic(name: &str) -> bool {
    let e = name.rsplit_once('.').map_or(String::new(), |x| x.1.to_lowercase());
    ["png", "jpg", "jpeg", "webp", "gif", "bmp"].contains(&e.as_str())
}
fn file(dir: &Path, room: u32) -> PathBuf {
    dir.join("conversas").join(format!("{room}.jsonl"))
}
/// Acrescenta uma mensagem no fim.
pub fn add(dir: &Path, room: u32, m: &Msg) -> bool {
    let p = file(dir, room);
    let _ = std::fs::create_dir_all(p.parent().unwrap_or(dir));
    let go = || -> std::io::Result<()> {
        let mut f = std::fs::File::options().create(true).append(true).read(true).open(&p)?;
        let mut line = m.json().write();
        line.push('\n');
        // Uma queda de luz pode ter deixado a última linha pela metade.
        let mut b = [b'\n'];
        if f.metadata()?.len() > 0 {
            f.seek(SeekFrom::End(-1))?;
            f.read_exact(&mut b)?;
        }
        if b[0] != b'\n' {
            line.insert(0, '\n');
        }
        f.write_all(line.as_bytes())
    };
    go().is_ok()
}
/// O fim da conversa, em até tantos bytes, e se há mais para trás.
pub fn tail(dir: &Path, room: u32, most: u64) -> (Vec<Msg>, bool) {
    let go = || -> std::io::Result<(Vec<u8>, bool)> {
        let mut f = std::fs::File::open(file(dir, room))?;
        let from = f.metadata()?.len().saturating_sub(most);
        f.seek(SeekFrom::Start(from))?;
        let mut b = vec![];
        f.read_to_end(&mut b)?;
        if from > 0 {
            // O primeiro pedaço é de uma linha que começou antes.
            let at = b.iter().position(|c| *c == b'\n').map_or(b.len(), |i| i + 1);
            b.drain(..at);
        }
        Ok((b, from > 0))
    };
    let Ok((b, more)) = go() else { return (vec![], false) };
    let v: Vec<Msg> = String::from_utf8_lossy(&b).lines().filter_map(J::read).map(|j| Msg::read(&j)).filter(|m| m.id > 0).collect();
    // Uma mensagem maior que o pedaço: volta mais.
    if v.is_empty() && more { tail(dir, room, most * 4) } else { (v, more) }
}
pub fn pic(dir: &Path, name: &str) -> PathBuf {
    dir.join("imagens").join(name)
}
/// Guarda uma imagem que o agente fez: do arquivo dele, ou do texto que veio no lugar.
pub fn keep_pic(dir: &Path, id: u64, from: &Path, raw: &str) -> Option<String> {
    let ext = from.extension().map(|e| e.to_string_lossy().to_lowercase()).filter(|e| ["png", "jpg", "jpeg", "webp"].contains(&e.as_str())).unwrap_or(if raw.starts_with("/9j/") { "jpg" } else { "png" }.into());
    let name = format!("{id}.{ext}");
    let to = pic(dir, &name);
    std::fs::create_dir_all(to.parent()?).ok()?;
    // O mesmo arquivo com dois nomes não ocupa o dobro do disco.
    let ok = from.is_file() && (std::fs::hard_link(from, &to).is_ok() || std::fs::copy(from, &to).is_ok());
    (ok || std::fs::write(&to, base64(raw)?).is_ok()).then_some(name)
}
pub fn base64(s: &str) -> Option<Vec<u8>> {
    let s = s.rsplit_once("base64,").map_or(s, |x| x.1);
    let (mut out, mut acc, mut bits) = (Vec::with_capacity(s.len() / 4 * 3), 0u32, 0);
    for c in s.bytes().filter(|c| !c.is_ascii_whitespace() && *c != b'=') {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        };
        acc = acc << 6 | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    (!out.is_empty()).then_some(out)
}
fn lose(dir: &Path, room: u32, v: &[Msg]) {
    v.iter().flat_map(|m| &m.pics).for_each(|p| std::mem::drop(std::fs::remove_file(pic(dir, p))));
    v.iter().filter(|m| !m.files.is_empty()).for_each(|m| std::mem::drop(std::fs::remove_dir_all(msg_files(dir, room, m.id))));
}
/// Tira uma mensagem e as respostas dela.
pub fn drop(dir: &Path, room: u32, id: u64) -> bool {
    let (mut v, _) = tail(dir, room, u64::MAX);
    let gone: Vec<Msg> = v.extract_if(.., |m| m.id == id || m.thread == id).collect();
    let s: String = v.iter().map(|m| m.json().write() + "\n").collect();
    let ok = swap(&file(dir, room), s.as_bytes());
    if ok {
        lose(dir, room, &gone);
    }
    ok
}
pub fn forget(dir: &Path, room: u32) {
    lose(dir, room, &tail(dir, room, u64::MAX).0);
    let _ = std::fs::remove_dir_all(room_files(dir, room));
    let _ = std::fs::remove_file(file(dir, room));
}
/// Segundos desde 1970.
pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn anexos_ficam_com_a_mensagem() {
        let d = dir("anexos");
        let (a, b) = (d.join("a"), d.join("b"));
        for p in [&a, &b] {
            std::fs::create_dir_all(p).unwrap();
            std::fs::write(p.join("Lista.txt"), p.to_string_lossy().as_bytes()).unwrap();
        }
        let (v, bad) = attach(&d, 3, 7, &[a.join("Lista.txt"), b.join("Lista.txt"), d.join("nada.pdf"), a.clone()]);
        assert_eq!((v.clone(), bad.len()), (vec!["Lista.txt".to_string(), "Lista (2).txt".into()], 2), "nem o que sumiu nem uma pasta");
        assert!(add(&d, 3, &Msg { id: 7, files: v.clone(), ..Msg::default() }));
        assert_eq!(tail(&d, 3, 1 << 20).0[0].files, v);
        assert_eq!(names(&J::List(["..\\x", "..", "C:a", "a/b", "ok.txt"].map(J::from).to_vec())), ["ok.txt"]);
        assert!(drop(&d, 3, 7) && !attached(&d, 3, 7, "Lista.txt").exists() && a.join("Lista.txt").exists(), "o original fica");
        let _ = std::fs::remove_dir_all(&d);
    }
    fn dir(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("smooth-crew-{n}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }
    #[test]
    fn a_equipe_volta_igual() {
        let d = dir("equipe");
        assert_eq!(Book::load(&d), Some(Book::default()));
        let mut b = Book { next: 9, ..Book::default() };
        b.agents.push(Agent { id: 1, name: "Nina \"N\"".into(), text: "uma\nduas".into(), brain: Brain::Codex, leave: Leave::Edit, full: true, web: Web::Free, trust: vec!["mcp__loja__ver_pedidos".into()], ..Agent::default() });
        b.rooms.push(Room { id: 2, name: "site".into(), who: vec![1], at: 1_800_000_000, unread: 3, link: "t".into(), synced: "2026".into(), space: "Loja".into(), fixed: true, ..Room::default() });
        b.routines.push(Routine { id: 5, name: "manhã".into(), room: 2, text: "resuma".into(), days: 0b111110, at: vec![540, 1080], every: 0, on: true, last: 1_800_000_000, quiet: true, calm: 9 });
        b.spaces.push("Loja".into());
        assert_eq!((hours(&J::Num(540.0)), hours(&J::List(vec![J::Num(9.0), J::Num(3.0), J::Num(9.0)]))), (vec![540], vec![3, 9]));
        b.lane(1, 2, 0).session = "abc".into();
        b.lane(1, 2, 0).seen = 7;
        assert!(b.save(&d));
        assert_eq!(Book::load(&d), Some(b));
        std::fs::write(d.join("equipe.json"), "{quebrado").unwrap();
        assert_eq!(Book::load(&d), None);
        let _ = std::fs::remove_dir_all(&d);
    }
    #[test]
    fn what_was_said_to_a_mate_comes_back() {
        let m = Msg { id: 3, chats: vec![Chat { with: 2, room: 9, msg: 1, sent: "oi \"você\"\n1".into(), said: String::new() }, Chat { with: 4, room: 8, msg: 2, sent: "e aí".into(), said: "tudo".into() }], ..Msg::default() };
        assert_eq!(Msg::read(&m.json()), m);
        assert!(Msg::read(&Msg { id: 1, ..Msg::default() }.json()).chats.is_empty(), "as mensagens de antes não têm");
    }
    #[test]
    fn a_ordem_so_muda_entre_as_que_se_ve() {
        let mut b = Book { rooms: (1..=5).map(|id| Room { id, ..Room::default() }).collect(), ..Book::default() };
        let ids = |b: &Book| b.rooms.iter().map(|r| r.id).collect::<Vec<_>>();
        b.arrange(&[5, 2, 3]);
        assert_eq!(ids(&b), [1, 5, 2, 4, 3]);
        // Uma que já foi apagada, ou repetida, não estraga a lista.
        b.arrange(&[9, 3, 1]);
        assert_eq!(ids(&b), [3, 5, 2, 4, 1]);
        b.arrange(&[3, 3, 1]);
        assert_eq!(ids(&b), [3, 5, 2, 4, 1]);
    }
    #[test]
    fn as_imagens_vao_com_a_mensagem() {
        let d = dir("imagens");
        assert_eq!(base64("data:image/png;base64,b2zDoQ==").unwrap(), "olá".as_bytes());
        assert_eq!(base64("não é"), None);
        let a = keep_pic(&d, 7, Path::new(""), "b2k=").unwrap();
        let b = keep_pic(&d, 8, &pic(&d, &a), "").unwrap();
        assert_eq!((a.as_str(), std::fs::read(pic(&d, &b)).unwrap()), ("7.png", b"oi".to_vec()));
        assert!(add(&d, 1, &Msg { id: 1, pics: vec![a.clone()], by: "manhã".into(), ..Msg::default() }));
        assert!(add(&d, 1, &Msg { id: 2, pics: vec!["..\\equipe.json".into(), b.clone()], ..Msg::default() }));
        let v = tail(&d, 1, u64::MAX).0;
        assert_eq!((v[0].by.as_str(), &v[1].pics), ("manhã", &vec![b.clone()]), "nada de fora da pasta");
        assert!(super::drop(&d, 1, 1) && !pic(&d, &a).exists() && pic(&d, &b).exists());
        forget(&d, 1);
        assert!(!pic(&d, &b).exists());
        let _ = std::fs::remove_dir_all(&d);
    }
    #[test]
    fn a_conversa_pelo_fim() {
        let d = dir("conversa");
        for i in 1..=50 {
            assert!(add(&d, 4, &Msg { id: i, text: format!("mensagem {i}\ncom duas linhas"), thread: if i == 50 { 10 } else { 0 }, steps: vec![Step { kind: Kind::Run, text: "dir".into(), bad: true }], state: State::Stopped, secs: 3, ..Msg::default() }));
        }
        let (all, more) = tail(&d, 4, u64::MAX);
        assert_eq!((all.len(), more, all[4].text.as_str(), all[4].state), (50, false, "mensagem 5\ncom duas linhas", State::Stopped));
        assert_eq!(all[0].steps[0], Step { kind: Kind::Run, text: "dir".into(), bad: true });
        let (end, more) = tail(&d, 4, 500);
        assert!(more && !end.is_empty() && end.len() < 10 && end.last().unwrap().id == 50);
        // Menor que uma mensagem, ainda acha a última.
        assert_eq!(tail(&d, 4, 20).0.last().unwrap().id, 50);
        // Uma linha pela metade se perde sozinha, sem levar a seguinte.
        std::fs::File::options().append(true).open(file(&d, 4)).unwrap().write_all(b"{\"id\":51,\"te").unwrap();
        assert!(add(&d, 4, &Msg { id: 52, ..Msg::default() }));
        assert_eq!(tail(&d, 4, u64::MAX).0.last().unwrap().id, 52);
        assert!(super::drop(&d, 4, 10));
        let v = tail(&d, 4, u64::MAX).0;
        assert!(v.len() == 49 && v.iter().all(|m| m.id != 10 && m.thread != 10));
        let _ = std::fs::remove_dir_all(&d);
    }
}
