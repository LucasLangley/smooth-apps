//! Troca arquivos e textos com o celular pelo Wi-Fi, sem nuvem e sem instalar nada nele: o celular
//! lê o código e abre uma página que mora neste computador.
#![windows_subsystem = "windows"]
mod net;
mod qr;
mod serve;

use smooth_base::tr;
use net::Way;
use qr::Code;
use serve::{Item, Room, Server, Stage, What, TEXT};
use smooth_base::field::Field;
use smooth_base::menu::{Item as Line, Row};
use smooth_base::shell::{self, About, Desk, Program, Reply, Tone, Ui, BAR, MINE, PAD};
use smooth_base::win::{self, Ev};
use smooth_base::{files, ops, pick, style};
use smooth_compose::{Align, Painter};
use smooth_shapes::color::{rgb, Color};
use smooth_shapes::{rect, Rect};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use windows::core::Result;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::{FOLDERID_Downloads, SHGetKnownFolderPath, KF_FLAG_DEFAULT};

/// Vê se a rede mudou, e quem saiu.
const WATCH: usize = MINE;
const SIDE: f32 = 304.0;
const ROW: f32 = 66.0;

#[derive(Clone, Copy, PartialEq)]
enum Act {
    Pick,
    Field,
    Say,
    Address,
    Renew,
    RenewYes,
    More,
    Folder,
    OpenFolder,
    Net(usize),
    Allow(u32, bool),
    Open(u32),
    Reveal(u32),
    Copy(u32),
    Remove(u32),
    Clear,
    Quit,
}
struct Sender {
    room: Arc<Mutex<Room>>,
    server: Option<Server>,
    ways: Vec<Way>,
    /// O endereço escolhido à mão, quando há mais de uma rede.
    chosen: Option<String>,
    code: Option<Code>,
    text: Field,
    focus: bool,
    /// Quem já apareceu na pergunta, para não insistir.
    asked: Vec<u32>,
    leave: bool,
}

fn home() -> PathBuf {
    if cfg!(debug_assertions) {
        return shell::folder(Sender::ABOUT.folder).unwrap_or_default().join("recebidos");
    }
    unsafe { SHGetKnownFolderPath(&FOLDERID_Downloads, KF_FLAG_DEFAULT, None).ok().and_then(|p| p.to_string().ok()) }.map(PathBuf::from).unwrap_or_default().join("Recebidos do celular")
}
fn icon(i: &Item) -> char {
    let What::File { name, .. } = &i.what else { return '\u{E8BD}' };
    match name.rsplit('.').next().unwrap_or("").to_lowercase().as_str() {
        "jpg" | "jpeg" | "png" | "heic" | "webp" | "gif" => '\u{E91B}',
        "mp4" | "mov" | "mkv" | "webm" => '\u{E714}',
        "mp3" | "m4a" | "wav" | "flac" | "ogg" => '\u{E8D6}',
        "pdf" => '\u{EA90}',
        "zip" | "rar" | "7z" => '\u{F012}',
        _ => '\u{E8A5}',
    }
}
/// Um texto que é só um endereço da internet.
fn link(s: &str) -> bool {
    (s.starts_with("https://") || s.starts_with("http://")) && s.len() < 2000 && s.chars().all(|c| c.is_ascii_graphic() && c != '"')
}

impl Sender {
    fn room(&self) -> MutexGuard<'_, Room> {
        self.room.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn way(&self) -> Option<&Way> {
        self.ways.iter().find(|w| Some(&w.name) == self.chosen.as_ref()).or(self.ways.first())
    }
    /// Abre o servidor no endereço de agora, se ele mudou.
    fn listen(&mut self, d: &mut Desk<Self>) {
        self.ways = net::ways();
        let ip = self.way().map(|w| w.ip);
        if ip.is_some() && self.server.as_ref().map(|s| s.at.ip()) == ip.map(Into::into) {
            return;
        }
        self.server = None;
        if let Some(ip) = ip {
            self.server = Server::open(ip, self.room.clone(), d.bell()).ok();
        }
        self.recode();
        d.paint();
    }
    fn recode(&mut self) {
        self.code = self.server.as_ref().and_then(|s| Code::new(&s.url()));
    }
    fn offer(&self, d: &mut Desk<Self>, v: Vec<PathBuf>) {
        let all = v.len();
        let n = v.iter().filter(|p| self.room().offer(p)).count();
        d.say(match (n, all) {
            (0, _) => tr!("Uma pasta não vai inteira; faça um .zip dela antes").to_string(),
            (1, 1) => tr!("Pronto para o celular pegar").into(),
            (n, a) if n == a => tr!("{} arquivos prontos para o celular pegar", n),
            (n, a) => tr!("{} de {} prontos; as pastas ficaram de fora", n, a),
        });
    }
    fn say(&mut self, d: &mut Desk<Self>) {
        let s = self.text.string().trim().to_string();
        if s.is_empty() || s.len() > TEXT {
            return;
        }
        self.room().add(true, What::Text(s), Stage::Done, "");
        self.text = Field::new("");
        d.say(tr!("Já aparece no celular"));
    }
    fn busy(&self) -> bool {
        self.room().items.iter().any(|i| matches!(i.stage, Stage::Going(_)))
    }
    /// Pergunta por quem acabou de ler o código.
    fn knock(&mut self, d: &mut Desk<Self>) -> Result<()> {
        if d.busy() {
            return Ok(());
        }
        let g = self.room().guests.iter().find(|g| g.ok.is_none() && !self.asked.contains(&g.id)).map(|g| (g.id, g.name, g.ip));
        let Some((i, name, ip)) = g else { return Ok(()) };
        self.asked.push(i);
        d.ask(tr!("Permitir este aparelho?"), tr!("{} leu o código e quer trocar arquivos com este computador. O endereço dele é {}.", name, ip), vec![
            Reply { text: tr!("Permitir"), tone: Tone::Accent, act: Some(Act::Allow(i, true)) },
            Reply { text: tr!("Não"), tone: Tone::Plain, act: Some(Act::Allow(i, false)) },
        ])
    }
    fn draw_code(&self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (pal, h) = (ui.pal, ui.size.1);
        let c = rect(PAD, BAR, SIDE - PAD, h - BAR - PAD);
        ui.card(p, c);
        let Some(code) = &self.code else {
            p.icon('\u{EB5E}', rect(c.x, c.y + 60.0, c.w, 50.0), 34.0, pal.dim);
            p.text(tr!("Sem rede"), rect(c.x, c.y + 122.0, c.w, 24.0), style(15.0, 650, pal.text, Align::Center));
            p.text(tr!("Ligue o Wi-Fi ou o cabo."), rect(c.x, c.y + 148.0, c.w, 20.0), style(12.5, 400, pal.dim, Align::Center));
            return;
        };
        let side = 208.0;
        let q = rect(c.cx() - side / 2.0, c.y + 18.0, side, side);
        p.fill(q, 18.0, Color::WHITE);
        // Em pontos inteiros, para a câmera ver quadrados iguais.
        let each = ((side - 24.0) / code.side as f32 * 4.0).floor() / 4.0;
        let from = (side - each * code.side as f32) / 2.0;
        for y in 0..code.side {
            let mut x = 0;
            while x < code.side {
                let run = (x..code.side).take_while(|x| code.at(*x, y)).count();
                if run > 0 {
                    p.fill(rect(q.x + from + x as f32 * each, q.y + from + y as f32 * each, run as f32 * each + 0.15, each + 0.15), 0.0, rgb(0x101114));
                }
                x += run.max(1);
            }
        }
        p.text(tr!("Aponte a câmera do celular"), rect(c.x, q.bottom() + 14.0, c.w, 22.0), style(14.5, 650, pal.text, Align::Center));
        p.text(tr!("Os dois no mesmo Wi-Fi. Nada sai da sua rede."), rect(c.x + 8.0, q.bottom() + 37.0, c.w - 16.0, 18.0), style(11.5, 400, pal.dim, Align::Center));
        let y = q.bottom() + 66.0;
        let half = (c.w - 38.0) / 2.0;
        ui.button(p, rect(c.x + 15.0, y, half, 34.0), tr!("Copiar endereço"), Tone::Plain, Act::Address);
        ui.button(p, rect(c.x + 23.0 + half, y, half, 34.0), tr!("Código novo"), Tone::Plain, Act::Renew);
        // Quem está dentro, e quem espera.
        let mut y = y + 50.0;
        let r = self.room();
        for g in r.guests.iter().filter(|g| g.ok != Some(false)) {
            if y + 34.0 > c.bottom() - 40.0 {
                break;
            }
            let here = g.seen.elapsed() < Duration::from_secs(8);
            p.circle(c.x + 24.0, y + 15.0, 4.0, if g.ok.is_none() { pal.warn } else if here { pal.good } else { pal.faint });
            p.text(g.name, rect(c.x + 38.0, y, 100.0, 30.0), style(13.0, 600, pal.text, Align::Left));
            if g.ok.is_none() {
                ui.button(p, rect(c.right() - 134.0, y, 82.0, 30.0), tr!("Permitir"), Tone::Accent, Act::Allow(g.id, true));
            } else {
                p.text(if here { "conectado" } else { "longe" }, rect(c.right() - 140.0, y, 92.0, 30.0), style(12.0, 400, pal.dim, Align::Right));
            }
            ui.icon(p, rect(c.right() - 44.0, y, 30.0, 30.0), '\u{E711}', false, tr!("Desconectar"), Act::Allow(g.id, false));
            y += 36.0;
        }
        if r.guests.iter().all(|g| g.ok == Some(false)) && y + 64.0 < c.bottom() {
            p.text(tr!("Se a página não abrir, permita o Smooth Send"), rect(c.x, c.bottom() - 46.0, c.w, 16.0), style(11.0, 400, pal.faint, Align::Center));
            p.text(tr!("quando o Windows perguntar sobre a rede."), rect(c.x, c.bottom() - 30.0, c.w, 16.0), style(11.0, 400, pal.faint, Align::Center));
        }
    }
    fn list(&self, size: (f32, f32)) -> Rect {
        let x = SIDE + 10.0;
        rect(x, BAR + 92.0, size.0 - x - PAD, size.1 - BAR - 92.0 - 56.0)
    }
}

impl Program for Sender {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothSend", name: "Enviar", folder: "Smooth Send", icon: '\u{E8EA}', size: (860.0, 600.0), min: (700.0, 520.0) };

    fn new(d: &mut Desk<Self>) -> Result<Self> {
        win::accept(d.hwnd);
        let folder = d.saved("pasta").map(PathBuf::from).filter(|p| p.is_dir()).unwrap_or_else(home);
        let room = Arc::new(Mutex::new(Room::new(folder)));
        let mut s = Sender { room, server: None, ways: vec![], chosen: d.saved("rede").map(String::from).filter(|s| !s.is_empty()), code: None, text: Field::new(""), focus: false, asked: vec![], leave: false };
        s.listen(d);
        let all: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
        if !all.is_empty() {
            s.offer(d, all);
        }
        d.timer(WATCH, 2000);
        // Para o teste chegar à página.
        #[cfg(debug_assertions)]
        if let (Some(p), Some(v)) = (std::env::var_os("SMOOTH_SEND_URL"), &s.server) {
            let _ = std::fs::write(p, v.url());
        }
        Ok(s)
    }
    fn keep(&self) -> Vec<(&'static str, String)> {
        let f = self.room().folder.clone();
        vec![("pasta", if f == home() { String::new() } else { f.display().to_string() }), ("rede", self.chosen.clone().unwrap_or_default())]
    }
    fn closing(&mut self, d: &mut Desk<Self>) -> bool {
        if self.busy() && !self.leave {
            let _ = d.ask(tr!("Fechar agora?"), tr!("Um arquivo ainda está chegando. Fechar corta o envio no meio."), vec![Reply { text: tr!("Fechar"), tone: Tone::Red, act: Some(Act::Quit) }, Reply { text: tr!("Esperar"), tone: Tone::Plain, act: None }]);
            return false;
        }
        self.server = None;
        true
    }
    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        self.draw_code(p, ui);
        let b = ui.bar;
        ui.icon(p, rect(b.right() - 40.0, b.y + 1.0, 32.0, 32.0), '\u{E712}', false, tr!("Mais opções"), Act::More);
        let v = self.list(ui.size);
        let c = rect(v.x, BAR, v.w, 80.0);
        p.fill(c, 16.0, pal.well);
        p.stroke(c, 16.0, 1.0, pal.line);
        p.icon('\u{E896}', rect(c.x + 14.0, c.y, 36.0, c.h), 21.0, pal.accent);
        p.text(tr!("Solte arquivos aqui"), rect(c.x + 60.0, c.y + 19.0, c.w - 190.0, 22.0), style(14.5, 650, pal.text, Align::Left));
        p.text(tr!("Eles aparecem na página do celular"), rect(c.x + 60.0, c.y + 41.0, c.w - 190.0, 18.0), style(12.0, 400, pal.dim, Align::Left));
        ui.button(p, rect(c.right() - 122.0, c.y + 22.0, 106.0, 36.0), tr!("Escolher"), Tone::Accent, Act::Pick);
        if self.room().items.is_empty() {
            p.icon('\u{E8AB}', rect(v.x, v.cy() - 48.0, v.w, 40.0), 28.0, pal.faint);
            p.text(tr!("O que for e o que chegar aparece aqui"), rect(v.x, v.cy() + 2.0, v.w, 22.0), style(13.0, 500, pal.dim, Align::Center));
        }
        let y = ui.size.1 - PAD - 36.0;
        ui.field(p, rect(v.x, y, v.w - 104.0, 36.0), '\u{E8BD}', tr!("Um texto ou link para o celular"), &self.text, self.focus, Act::Field);
        ui.button(p, rect(v.right() - 96.0, y, 96.0, 36.0), tr!("Mandar"), if self.text.is_empty() { Tone::Plain } else { Tone::Accent }, Act::Say);
    }
    fn body(&mut self, size: (f32, f32)) -> Option<(Rect, f32)> {
        let n = self.room().items.len();
        (n > 0).then(|| (self.list(size), n as f32 * ROW + 4.0))
    }
    fn draw_body(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        let r = self.room();
        for (n, i) in r.items.iter().rev().enumerate() {
            let c = rect(0.0, n as f32 * ROW + 2.0, ui.size.0 - 12.0, ROW - 8.0);
            if !p.sees(c) {
                continue;
            }
            p.fill(c, 13.0, pal.card.alpha(pal.card.a * 0.6));
            p.stroke(c, 13.0, 1.0, pal.line);
            p.circle(c.x + 29.0, c.cy(), 18.0, pal.track);
            p.icon(icon(i), rect(c.x + 11.0, c.y, 36.0, c.h), 16.0, if i.out { pal.accent } else { pal.good });
            let mut x = c.right() - 40.0;
            ui.icon(p, rect(x, c.cy() - 16.0, 32.0, 32.0), '\u{E711}', false, if matches!(i.stage, Stage::Going(_)) { tr!("Cancelar") } else { tr!("Tirar da lista") }, Act::Remove(i.id));
            let (title, sub) = match (&i.what, &i.stage) {
                (What::File { name, size, .. }, Stage::Going(done)) => {
                    let (bar, part) = (rect(c.x + 58.0, c.bottom() - 9.0, x - c.x - 68.0, 3.5), *done as f32 / (*size).max(1) as f32);
                    p.fill(bar, 1.8, pal.track);
                    p.fill(rect(bar.x, bar.y, bar.w * part.clamp(0.0, 1.0), bar.h), 1.8, pal.accent);
                    (name.clone(), tr!("Chegando de {} · {} de {}", i.who, files::size(*done), files::size(*size)))
                }
                (What::File { name, .. }, Stage::Failed(s)) => (name.clone(), s.to_string()),
                (What::File { name, size, .. }, Stage::Done) if i.out => (name.clone(), format!("{} · {}", files::size(*size), if i.who.is_empty() { tr!("esperando o celular pegar").into() } else { tr!("{} já pegou", i.who) })),
                (What::File { name, size, .. }, Stage::Done) => (name.clone(), tr!("Veio de {} · {}", i.who, files::size(*size))),
                (What::Text(t), _) => (t.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(200).collect(), if i.out { tr!("Texto para o celular").into() } else { tr!("Texto de {}", i.who) }),
            };
            let mut put = |ui: &mut Ui<Act>, g, tip, a| {
                x -= 34.0;
                ui.icon(p, rect(x, c.cy() - 16.0, 32.0, 32.0), g, false, tip, a);
            };
            if i.stage == Stage::Done {
                match &i.what {
                    What::File { .. } => {
                        put(ui, '\u{E838}', tr!("Mostrar na pasta"), Act::Reveal(i.id));
                        if !i.out {
                            put(ui, '\u{E8A7}', tr!("Abrir"), Act::Open(i.id));
                        }
                    }
                    What::Text(t) => {
                        put(ui, '\u{E8C8}', tr!("Copiar"), Act::Copy(i.id));
                        if link(t) && !i.out {
                            put(ui, '\u{E8A7}', tr!("Abrir no navegador"), Act::Open(i.id));
                        }
                    }
                }
            }
            let failed = matches!(i.stage, Stage::Failed(_));
            p.text(&title, rect(c.x + 58.0, c.y + 9.0, x - c.x - 66.0, 20.0), style(13.5, 600, pal.text, Align::Left));
            p.text(&sub, rect(c.x + 58.0, c.y + 29.0, x - c.x - 66.0, 18.0), style(11.8, 400, if failed { pal.bad } else { pal.dim }, Align::Left));
        }
    }
    fn drag(&mut self, d: &mut Desk<Self>, a: Act, _at: (f32, f32), _end: bool) -> Result<()> {
        if a == Act::Field {
            self.focus = true;
            d.paint();
        }
        Ok(())
    }
    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        d.paint();
        let find = |s: &Self, id| s.room().items.iter().find(|i| i.id == id).cloned();
        match a {
            Act::Pick => d.modal(|h| pick::open(h, &[(tr!("Todos os arquivos"), "*.*")]), |s, d, v| {
                if !v.is_empty() {
                    s.offer(d, v);
                }
                Ok(())
            }),
            Act::Say => self.say(d),
            Act::Address => {
                if let Some(s) = &self.server {
                    d.say(if ops::put_text(d.hwnd, &s.url()).is_ok() { tr!("Endereço copiado; abra no navegador do outro aparelho") } else { tr!("Não foi possível copiar") });
                }
            }
            Act::Renew if self.room().guests.iter().any(|g| g.ok == Some(true)) => d.ask(tr!("Trocar o código?"), tr!("Quem está conectado sai e precisa ler o código novo."), vec![
                Reply { text: tr!("Trocar"), tone: Tone::Accent, act: Some(Act::RenewYes) },
                Reply { text: tr!("Cancelar"), tone: Tone::Plain, act: None },
            ])?,
            Act::Renew | Act::RenewYes => {
                self.room().renew();
                self.recode();
                d.say(tr!("Código novo; o antigo não abre mais"));
            }
            Act::More => {
                let i = |icon, text, act| Row::Item(Line { icon, text, keys: "", on: true, red: false, act });
                let mut v = vec![i('\u{E838}', tr!("Abrir a pasta dos recebidos"), Act::OpenFolder), i('\u{E8DE}', tr!("Escolher outra pasta"), Act::Folder), i('\u{E75C}', tr!("Limpar a lista"), Act::Clear)];
                if self.ways.len() > 1 {
                    v.push(Row::Line);
                    let now = self.way().cloned();
                    for (n, w) in self.ways.iter().enumerate().take(4) {
                        // Os nomes das redes são do Windows; aqui basta saber qual é a primeira.
                        v.push(i(if now.as_ref() == Some(w) { '\u{E73E}' } else { '\u{E839}' }, [tr!("Usar a rede principal"), tr!("Usar a segunda rede"), tr!("Usar a terceira rede"), tr!("Usar a quarta rede")][n], Act::Net(n)));
                    }
                }
                d.menu((d.size.0 - 170.0, BAR), &v)?;
            }
            Act::Folder => d.modal(pick::dir, |s, d, p| {
                if let Some(p) = p {
                    s.room().folder = p;
                    d.store();
                    d.say(tr!("Os próximos vão para esta pasta"));
                }
                Ok(())
            }),
            Act::OpenFolder => {
                let f = self.room().folder.clone();
                if f.is_dir() { ops::open_in("Files", &f) } else { d.say(tr!("A pasta nasce quando o primeiro arquivo chegar")) }
            }
            Act::Net(i) => {
                self.chosen = self.ways.get(i).map(|w| w.name.clone());
                self.listen(d);
            }
            Act::Allow(i, ok) => {
                let mut r = self.room();
                if let Some(g) = r.guests.iter_mut().find(|g| g.id == i) {
                    g.ok = Some(ok);
                }
            }
            Act::Open(id) => match find(self, id).map(|i| i.what) {
                Some(What::File { path, .. }) => ops::open_in("", &path),
                Some(What::Text(t)) if link(&t) => ops::open_in("", &PathBuf::from(t)),
                _ => {}
            },
            Act::Reveal(id) => {
                if let Some(What::File { path, .. }) = find(self, id).map(|i| i.what) {
                    ops::reveal(&path);
                }
            }
            Act::Copy(id) => {
                if let Some(What::Text(t)) = find(self, id).map(|i| i.what) {
                    d.say(if ops::put_text(d.hwnd, &t).is_ok() { tr!("Copiado") } else { tr!("Não foi possível copiar") });
                }
            }
            // Só sai da lista: o arquivo recebido continua na pasta.
            Act::Remove(id) => self.room().items.retain(|i| i.id != id),
            Act::Clear => self.room().items.retain(|i| matches!(i.stage, Stage::Going(_))),
            Act::Quit => {
                self.leave = true;
                d.quit();
            }
            Act::Field => {}
        }
        Ok(())
    }
    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        match e {
            Ev::Wake => {
                self.knock(d)?;
                d.paint();
            }
            Ev::Timer(WATCH) => {
                self.listen(d);
                self.knock(d)?;
                if !self.room().guests.is_empty() {
                    d.paint();
                }
            }
            Ev::Drop => {
                let v = win::dropped();
                if !v.is_empty() {
                    self.offer(d, v);
                }
            }
            Ev::Down(..) => {
                self.focus = false;
                d.paint();
            }
            Ev::Char(c) if !c.is_control() => {
                self.focus = true;
                self.text.insert(&c.to_string());
                d.paint();
            }
            Ev::Key(k) => {
                match VIRTUAL_KEY(k) {
                    VK_RETURN => self.say(d),
                    VK_ESCAPE if !self.text.is_empty() => self.text = Field::new(""),
                    VK_ESCAPE => d.quit(),
                    VK_O if win::held(VK_CONTROL) => self.act(d, Act::Pick)?,
                    k => {
                        // Colar vale em qualquer lugar da janela.
                        self.focus = true;
                        self.text.key(k, win::held(VK_CONTROL), win::held(VK_SHIFT));
                    }
                }
                d.paint();
            }
            _ => {}
        }
        Ok(())
    }
}

fn main() {
    let all: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    if win::hand_over(Sender::ABOUT.class, all.first().map(|p| p.as_path())) {
        for p in all.iter().skip(1) {
            win::hand_over(Sender::ABOUT.class, Some(p));
        }
        return;
    }
    shell::run::<Sender>();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn so_abre_endereco_da_internet() {
        assert!(link("https://exemplo.com/a?b=c"));
        assert!(!link("file:///C:/Windows/x.exe") && !link("https://a b") && !link("C:\\x.exe") && !link("http://a\" /c"));
    }
}
