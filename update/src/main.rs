//! Diz que versão está instalada, busca a nova, confere e instala. Nada baixa nem troca sem a
//! pessoa pedir; o que chega só vale se for igual ao que foi publicado.
#![windows_subsystem = "windows"]
mod fit;

use smooth_base::tr;
use smooth_base::news::{self, Release, VERSION};
use smooth_base::shell::{self, About, Desk, Program, Reply, Tone, Ui, BAR, PAD};
use smooth_base::style;
use smooth_base::win::Ev;
use smooth_compose::{Align, Painter, TextStyle};
use smooth_shapes::{rect, Rect};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use windows::core::Result;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

#[derive(Clone, Copy, PartialEq)]
enum Act {
    Look,
    Get,
    Stop,
    Put,
    Close,
    Wait,
    Tell,
    Quit,
}
#[derive(Clone, Debug, PartialEq)]
enum State {
    Asking,
    Latest,
    New,
    Coming(f32),
    /// Já conferido e aberto nesta pasta; só falta trocar.
    Ready(PathBuf),
    Failed(String),
    Done,
}
enum Msg {
    Told(std::result::Result<Option<Release>, String>),
    Part(f32),
    Here(std::result::Result<PathBuf, String>),
}
struct Update {
    state: State,
    release: Option<Release>,
    tell: bool,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    stop: Arc<AtomicBool>,
    /// Pedimos que os programas fechem e estamos esperando.
    closing: bool,
    /// Os que ficam no fundo e voltam depois.
    again: Vec<String>,
}
const TICK: usize = shell::MINE;

/// As notas da versão, sem os sinais do Markdown.
#[derive(Debug, PartialEq)]
enum Line {
    Head(String),
    Item(String),
    Text(String),
}
fn lines(md: &str) -> Vec<Line> {
    let clean = |s: &str| s.replace("**", "").replace('`', "").trim().to_string();
    md.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("```") && !l.contains("SHA-256"))
        .map(|l| {
            if l.starts_with('#') {
                Line::Head(clean(l.trim_start_matches('#')))
            } else if let Some(t) = l.strip_prefix("- ").or(l.strip_prefix("* ")) {
                Line::Item(clean(t))
            } else {
                Line::Text(clean(l))
            }
        })
        .collect()
}
fn wrap(size: f32, weight: u16, col: smooth_shapes::color::Color) -> TextStyle {
    TextStyle { wrap: true, ..style(size, weight, col, Align::Left) }
}

impl Update {
    fn look(&mut self, d: &mut Desk<Self>) {
        self.state = State::Asking;
        let (tx, bell) = (self.tx.clone(), d.bell());
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Told(news::look().map_err(|e| e.message())));
            bell();
        });
    }
    fn get(&mut self, d: &mut Desk<Self>) {
        let Some(r) = self.release.clone() else { return };
        self.state = State::Coming(0.0);
        self.stop = Arc::default();
        let (tx, bell, stop) = (self.tx.clone(), d.bell(), self.stop.clone());
        std::thread::spawn(move || {
            let mut told = 0.0;
            let r = fit::bring(&r, |p| {
                if p - told >= 0.01 {
                    told = p;
                    let _ = tx.send(Msg::Part(p));
                    bell();
                }
                !stop.load(Ordering::Relaxed)
            });
            let _ = tx.send(Msg::Here(r));
            bell();
        });
    }
    /// Troca os programas, se já não houver nenhum aberto; senão pergunta.
    fn put(&mut self, d: &mut Desk<Self>) -> Result<()> {
        let State::Ready(dir) = &self.state else { return Ok(()) };
        let open = fit::open();
        if open.is_empty() {
            self.closing = false;
            d.stop(TICK);
            match fit::install(dir, &self.again) {
                Ok(()) => d.quit(),
                Err(e) => self.state = State::Failed(e),
            }
            return Ok(());
        }
        if self.closing {
            return Ok(());
        }
        let mut names: Vec<&str> = open.iter().map(|o| o.0.as_str()).collect();
        names.sort();
        names.dedup();
        let body = tr!("Estão abertos: {}.\n\nQuem tiver algo sem salvar pergunta antes. O que estiver rodando no Terminal para.", names.join(", "));
        d.ask(tr!("Fechar os programas Smooth?"), body, vec![Reply { text: tr!("Fechar e instalar"), tone: Tone::Accent, act: Some(Act::Close) }, Reply { text: tr!("Depois"), tone: Tone::Plain, act: None }])
    }
    fn heads(&self) -> (char, String, String) {
        let v = self.release.as_ref().map_or("", |r| &r.version);
        match &self.state {
            State::Asking => ('\u{E895}', tr!("Procurando…").into(), tr!("Você tem a versão {}", VERSION)),
            State::Latest => ('\u{E73E}', tr!("Tudo em dia").into(), tr!("Você tem a versão {}, a mais nova", VERSION)),
            State::New => ('\u{E896}', tr!("Versão {}", v), tr!("Você tem a {}  ·  {} para baixar", VERSION, smooth_base::files::size(self.release.as_ref().map_or(0, |r| r.size)))),
            State::Coming(p) => ('\u{E896}', tr!("Baixando a versão {}", v), format!("{:.0}%", p * 100.0)),
            State::Ready(_) if self.closing => ('\u{E895}', tr!("Esperando os programas fecharem").into(), tr!("Se algum perguntou se quer salvar, responda lá").into()),
            State::Ready(_) => ('\u{E73E}', tr!("Versão {} pronta", v), tr!("Conferida: é igual à publicada").into()),
            State::Failed(e) => ('\u{E783}', tr!("Não deu certo").into(), e.clone()),
            State::Done => ('\u{E73E}', tr!("Pronto!").into(), tr!("Os programas Smooth agora são a versão {}", VERSION)),
        }
    }
    /// As notas só aparecem quando há o que instalar.
    fn notes(&self) -> Vec<Line> {
        match (&self.state, &self.release) {
            (State::New | State::Coming(_) | State::Ready(_), Some(r)) => lines(&r.notes),
            _ => vec![],
        }
    }
    /// Desenha as notas e devolve a altura; sem pintor, só mede.
    fn tale(&self, m: &dyn Fn(&str, f32, u16, f32) -> f32, w: f32, mut put: impl FnMut(&str, Rect, f32, u16, bool)) -> f32 {
        let mut y = 4.0;
        for l in self.notes() {
            let (s, size, weight, left, gap) = match &l {
                Line::Head(s) => (s, 15.0, 650, 0.0, 12.0),
                Line::Item(s) => (s, 13.0, 400, 16.0, 3.0),
                Line::Text(s) => (s, 13.0, 400, 0.0, 3.0),
            };
            y += gap;
            let h = m(s, size, weight, w - left).ceil();
            put(s, rect(left, y, w - left, h + 2.0), size, weight, matches!(l, Line::Item(_)));
            y += h + 5.0;
        }
        y + 8.0
    }
}
impl Program for Update {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothUpdate", name: "Atualizações", folder: "Smooth Update", icon: '\u{E895}', size: (480.0, 560.0), min: (400.0, 420.0) };
    fn new(d: &mut Desk<Self>) -> Result<Self> {
        let (tx, rx) = channel();
        let mut u = Update { state: State::Asking, release: None, tell: news::on(), tx, rx, stop: Arc::default(), closing: false, again: vec![] };
        let a: Vec<String> = std::env::args().skip(1).collect();
        match a.first().map(String::as_str) {
            Some("--pronto") => {
                fit::clean();
                u.state = State::Done;
            }
            Some("--falhou") => u.state = State::Failed(a.get(1).cloned().unwrap_or_default()),
            // Só para ver a janela nos testes.
            Some("--exemplo") if cfg!(debug_assertions) => {
                let notes = "## Novo\n\n- **Smooth Clip:** corta, junta e exporta vídeos sem sair do computador, com a mesma fluidez dos outros programas.\n- **Smooth Pass:** guarda senhas.\n\n## Melhorou\n\n- O Smooth Files mostra duas pastas lado a lado.\n\nSHA-256 do zip: abc";
                u.release = Some(Release { version: "9.9.9".into(), notes: notes.into(), url: String::new(), size: 8_100_000, sum: String::new() });
                u.state = match a.get(1).map(String::as_str) {
                    Some("baixando") => State::Coming(0.42),
                    Some("pronta") => State::Ready(PathBuf::new()),
                    Some("em-dia") => State::Latest,
                    _ => State::New,
                };
            }
            _ => u.look(d),
        }
        Ok(u)
    }
    fn closing(&mut self, _: &mut Desk<Self>) -> bool {
        self.stop.store(true, Ordering::Relaxed);
        true
    }
    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (pal, (w, h)) = (ui.pal, ui.size);
        let (icon, title, sub) = self.heads();
        let bad = matches!(self.state, State::Failed(_));
        let quiet = self.notes().is_empty();
        // Sem notas, o recado fica no meio.
        let foot = h - PAD - 40.0;
        let top = if quiet { BAR + (foot - 64.0 - BAR - 170.0).max(0.0) / 2.0 } else { BAR + 8.0 };
        let col = if bad { pal.warn } else { pal.accent };
        if quiet {
            p.fill(rect(w / 2.0 - 38.0, top, 76.0, 76.0), 38.0, col.alpha(0.16));
            p.icon(icon, rect(w / 2.0 - 38.0, top, 76.0, 76.0), 30.0, col);
            p.text(&title, rect(24.0, top + 92.0, w - 48.0, 30.0), style(20.0, 650, pal.text, Align::Center));
            p.text(&sub, rect(36.0, top + 126.0, w - 72.0, 60.0), TextStyle { wrap: true, ..style(13.0, 400, pal.dim, Align::Center) });
        } else {
            p.fill(rect(PAD + 8.0, top, 52.0, 52.0), 26.0, col.alpha(0.16));
            p.icon(icon, rect(PAD + 8.0, top, 52.0, 52.0), 21.0, col);
            let x = PAD + 74.0;
            p.text(&title, rect(x, top + 3.0, w - x - PAD, 26.0), style(18.0, 650, pal.text, Align::Left));
            p.text(&sub, rect(x, top + 29.0, w - x - PAD, 20.0), style(12.5, 400, pal.dim, Align::Left));
            if let State::Coming(v) = self.state {
                let b = rect(PAD + 8.0, top + 62.0, w - PAD * 2.0 - 16.0, 5.0);
                p.fill(b, 2.5, pal.track);
                p.fill(rect(b.x, b.y, (b.w * v).max(5.0), b.h), 2.5, pal.accent);
            }
        }
        // Avisar quando sair outra.
        p.text(tr!("Avisar quando sair uma versão nova"), rect(PAD + 8.0, foot - 44.0, w - 90.0, 24.0), style(13.0, 450, pal.dim, Align::Left));
        ui.switch(p, w - PAD - 52.0, foot - 44.0, self.tell, Act::Tell);
        let r = rect(PAD, foot, w - PAD * 2.0, 40.0);
        match &self.state {
            State::New => ui.button(p, r, tr!("Baixar"), Tone::Accent, Act::Get),
            State::Coming(_) => ui.button(p, r, tr!("Parar"), Tone::Plain, Act::Stop),
            State::Ready(_) if self.closing => ui.button(p, r, tr!("Cancelar"), Tone::Plain, Act::Wait),
            State::Ready(_) => ui.button(p, r, tr!("Instalar"), Tone::Accent, Act::Put),
            State::Done => ui.button(p, r, tr!("Fechar"), Tone::Accent, Act::Quit),
            State::Asking => ui.button(p, r, tr!("Fechar"), Tone::Plain, Act::Quit),
            State::Latest | State::Failed(_) => ui.button(p, r, tr!("Procurar de novo"), Tone::Plain, Act::Look),
        }
    }
    fn body(&mut self, (w, h): (f32, f32)) -> Option<(Rect, f32)> {
        if self.notes().is_empty() {
            return None;
        }
        let r = rect(PAD + 10.0, BAR + 84.0, w - PAD * 2.0 - 20.0, h - BAR - 84.0 - PAD - 96.0);
        // Uma conta por alto basta para saber até onde rola: letras por linha.
        let m = |s: &str, size: f32, _: u16, w: f32| (s.chars().count() as f32 * size * 0.54 / w).ceil().max(1.0) * size * 1.4;
        Some((r, self.tale(&m, r.w - 8.0, |_, _, _, _, _| {})))
    }
    fn draw_body(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        let p = &*p;
        self.tale(&|s, size, weight, w| p.height(s, size, weight, w), ui.size.0 - 8.0, |s, r, size, weight, dot| {
            if dot {
                p.circle(r.x - 9.0, r.y + 9.0, 2.2, pal.accent);
            }
            p.text(s, r, wrap(size, weight, if weight > 600 { pal.text } else { pal.dim }));
        });
    }
    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        match a {
            Act::Look => self.look(d),
            Act::Get => self.get(d),
            Act::Stop => {
                self.stop.store(true, Ordering::Relaxed);
                self.state = State::New;
            }
            Act::Put => self.put(d)?,
            Act::Close => {
                let open = fit::open();
                self.again = fit::behind(&open);
                fit::close(&open);
                self.closing = true;
                d.timer(TICK, 300);
            }
            Act::Wait => {
                self.closing = false;
                d.stop(TICK);
            }
            Act::Tell => {
                self.tell = !self.tell;
                news::set(self.tell);
            }
            Act::Quit => d.quit(),
        }
        d.paint();
        Ok(())
    }
    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        match e {
            Ev::Wake => {
                while let Ok(m) = self.rx.try_recv() {
                    self.state = match m {
                        Msg::Told(Ok(r)) => {
                            let new = r.as_ref().is_some_and(|r| news::newer(&r.version, VERSION));
                            self.release = r.filter(|_| new);
                            if new { State::New } else { State::Latest }
                        }
                        Msg::Told(Err(e)) => State::Failed(tr!("Não consegui falar com o GitHub: {}", e)),
                        // Restos de uma busca que a pessoa parou.
                        Msg::Part(_) | Msg::Here(_) if !matches!(self.state, State::Coming(_)) => continue,
                        Msg::Part(v) => State::Coming(v),
                        Msg::Here(Ok(dir)) => State::Ready(dir),
                        Msg::Here(Err(e)) => State::Failed(e),
                    };
                    d.paint();
                }
            }
            Ev::Timer(TICK) => {
                self.put(d)?;
                d.paint();
            }
            Ev::Key(k) if k == VK_ESCAPE.0 => d.quit(),
            _ => {}
        }
        Ok(())
    }
}
fn main() {
    if smooth_base::win::hand_over("SmoothUpdate", None) {
        return;
    }
    shell::run::<Update>();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn notas_sem_markdown() {
        let v = lines("## Novo\n\n- **Clip:** corta `vídeo`\ntexto\n\nSHA-256 do zip: 00");
        assert_eq!(v, [Line::Head("Novo".into()), Line::Item("Clip: corta vídeo".into()), Line::Text("texto".into())]);
    }
}
