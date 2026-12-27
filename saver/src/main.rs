//! Proteção de tela: a janela de ajustes, e o que o Windows chama quando ninguém mexe em nada.
#![windows_subsystem = "windows"]
#[path = "../../photos/src/read.rs"]
#[allow(dead_code)]
mod read;
mod scene;
mod show;
mod sys;

use scene::{Scene, Stage, ALL};
use smooth_base::shell::{self, About, Desk, Program, Tone, Ui, BAR, MINE, PAD};
use smooth_base::win::Ev;
use smooth_base::{pick, style, tr};
use smooth_compose::{Align, Painter};
use smooth_shapes::{rect, Rect};
use std::path::PathBuf;
use sys::{Now, State};
use windows::core::{Interface, Result};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::{FOLDERID_Pictures, SHGetKnownFolderPath, KF_FLAG_DEFAULT};
use windows_numerics::Vector3;

#[derive(Clone, Copy, PartialEq)]
enum Act {
    Scene(usize),
    Try,
    Use,
    After(u32),
    Ask,
    Folder,
}
struct App {
    scene: Scene,
    folder: PathBuf,
    state: State,
    stage: Option<Stage>,
    /// Onde a amostra está, em pontos da tela.
    at: Rect,
}
const TICK: usize = MINE;
const REDO: usize = MINE + 1;
const TIMES: [u32; 6] = [1, 3, 5, 10, 15, 30];
const FOLDER: &str = if cfg!(debug_assertions) { "Smooth Saver Teste" } else { "Smooth Saver" };

fn name(s: Scene) -> &'static str {
    match s {
        Scene::Aurora => tr!("Aurora"),
        Scene::Clock => tr!("Relógio"),
        Scene::Photos => tr!("Fotos"),
        Scene::Stars => tr!("Estrelas"),
        Scene::Bubbles => tr!("Bolhas"),
        Scene::Black => tr!("Tela preta"),
    }
}
fn icon(s: Scene) -> char {
    ['\u{E790}', '\u{E823}', '\u{E91B}', '\u{E734}', '\u{EA3A}', '\u{E708}'][s as usize]
}
/// Na versão de teste nunca a pasta de verdade: as fotos da pessoa não aparecem em teste.
fn pictures() -> PathBuf {
    if cfg!(debug_assertions) {
        return std::env::var_os("SMOOTH_SAVER_FOTOS").map(PathBuf::from).unwrap_or_else(|| std::env::temp_dir().join("smooth-saver-sem-fotos"));
    }
    unsafe {
        SHGetKnownFolderPath(&FOLDERID_Pictures, KF_FLAG_DEFAULT, None).map(|p| {
            let s = p.to_string().unwrap_or_default();
            windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as _));
            PathBuf::from(s)
        })
    }
    .unwrap_or_default()
}
/// A cena e a pasta guardadas pela janela de ajustes.
fn saved() -> (Scene, PathBuf) {
    let text = shell::folder(FOLDER).and_then(|f| std::fs::read_to_string(f.join("estado.txt")).ok()).unwrap_or_default();
    let get = |k: &str| text.lines().filter_map(|l| l.split_once('=')).find(|x| x.0 == k).map(|x| x.1.to_string());
    (Scene::of(&get("cena").unwrap_or_default()), get("pasta").filter(|s| !s.is_empty()).map_or_else(pictures, PathBuf::from))
}
impl App {
    /// A amostra: a mesma cena, em miniatura e viva.
    fn sample(&mut self, d: &mut Desk<Self>) -> Result<()> {
        let r = self.at;
        d.front.Children()?.RemoveAll()?;
        self.stage = None;
        if r.w < 8.0 || r.h < 8.0 {
            return Ok(());
        }
        let k = d.k;
        let (w, h) = ((r.w * k).round(), (r.h * k).round());
        let s = Stage::new(&d.gfx, self.scene, (w, h), &self.folder)?;
        let clip = d.gfx.compositor.CreateRectangleClip()?;
        (clip.SetRight(w)?, clip.SetBottom(h)?);
        let round = windows_numerics::Vector2 { X: 14.0 * k, Y: 14.0 * k };
        clip.SetTopLeftRadius(round)?;
        clip.SetTopRightRadius(round)?;
        clip.SetBottomLeftRadius(round)?;
        clip.SetBottomRightRadius(round)?;
        s.root.SetClip(&clip)?;
        s.root.SetOffset(Vector3 { X: (r.x * k).round(), Y: (r.y * k).round(), Z: 0.0 })?;
        d.front.Children()?.InsertAtTop(&s.root.cast::<windows::UI::Composition::Visual>()?)?;
        self.stage = Some(s);
        Ok(())
    }
    fn place(size: (f32, f32)) -> (Rect, Rect) {
        let (x, w) = (PAD + 6.0, size.0 - 2.0 * PAD - 12.0);
        let list = 196.0;
        let h = ((w - list - 14.0) * 9.0 / 16.0).min(size.1 - BAR - 262.0).max(60.0);
        (rect(x, BAR + 2.0, list, 6.0 * 42.0), rect(x + list + 14.0, BAR + 2.0, w - list - 14.0, h.max(6.0 * 42.0)))
    }
    fn go(&mut self, d: &mut Desk<Self>) {
        d.store();
        // Outra cópia deste programa, para a janela continuar viva por baixo.
        d.timer(REDO, 250);
    }
}
impl Program for App {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothSaver", name: "Proteção de tela", folder: FOLDER, icon: '\u{E7F4}', size: (780.0, 640.0), min: (640.0, 590.0) };
    fn new(d: &mut Desk<Self>) -> Result<Self> {
        let (scene, folder) = saved();
        d.timer(TICK, 250);
        Ok(App { scene, folder, state: sys::read(), stage: None, at: rect(0.0, 0.0, 0.0, 0.0) })
    }
    fn placed(&mut self, d: &mut Desk<Self>, fresh: bool) -> Result<()> {
        let r = Self::place(d.size).1;
        if fresh || r != self.at || self.stage.is_none() {
            self.at = r;
            self.sample(d)?;
        }
        Ok(())
    }
    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        let (list, view) = Self::place(ui.size);
        for (i, s) in ALL.into_iter().enumerate() {
            let r = rect(list.x, list.y + i as f32 * 42.0, list.w, 39.0);
            let on = s == self.scene;
            if on {
                p.fill(r, 11.0, pal.accent.alpha(0.2));
            }
            p.icon(icon(s), rect(r.x + 12.0, r.y, 22.0, r.h), 15.0, if on { pal.accent } else { pal.dim });
            p.text(name(s), rect(r.x + 46.0, r.y, r.w - 54.0, r.h), style(13.5, if on { 600 } else { 500 }, pal.text, Align::Left));
            ui.round(r, 11.0, Act::Scene(i));
        }
        p.stroke(view.inset(-1.0, -1.0), 15.0, 1.0, pal.line);
        ui.push_tip(view, Act::Try, tr!("Ver agora"));
        let (x, w) = (list.x, view.right() - list.x);
        let mut y = view.bottom() + 14.0;
        let line = |p: &Painter, glyph: char, title: &str, sub: &str, y: &mut f32| {
            let r = rect(x, *y, w, 56.0);
            p.fill(r, 14.0, pal.card.alpha(pal.card.a * 0.62));
            p.stroke(r, 14.0, 1.0, pal.line);
            p.icon(glyph, rect(r.x + 14.0, r.y, 22.0, r.h), 16.0, pal.accent);
            let two = !sub.is_empty();
            p.text(title, rect(r.x + 50.0, r.y + if two { 9.0 } else { 0.0 }, w * 0.5, if two { 20.0 } else { r.h }), style(13.5, 600, pal.text, Align::Left));
            p.text(sub, rect(r.x + 50.0, r.y + 29.0, w - 150.0, 18.0), style(12.0, 450, pal.dim, Align::Left));
            *y += 62.0;
            r
        };
        if self.scene == Scene::Photos {
            let r = line(p, '\u{E8B7}', tr!("Pasta das fotos"), &self.folder.display().to_string(), &mut y);
            ui.button(p, rect(r.right() - 104.0, r.y + 11.0, 92.0, 34.0), tr!("Trocar"), Tone::Plain, Act::Folder);
        } else {
            let r = line(p, '\u{E768}', tr!("Ver agora"), tr!("Mexa o mouse ou aperte uma tecla para voltar"), &mut y);
            ui.button(p, rect(r.right() - 104.0, r.y + 11.0, 92.0, 34.0), tr!("Abrir"), Tone::Plain, Act::Try);
        }
        let on = self.state.now == Now::Ours;
        let sub = match self.state.now {
            Now::Ours => tr!("Aparece quando ninguém mexe no computador"),
            Now::Other => tr!("Hoje o Windows usa outra proteção de tela"),
            Now::None => tr!("Hoje nenhuma proteção de tela aparece"),
        };
        let r = line(p, '\u{E7F4}', tr!("Usar esta proteção de tela"), sub, &mut y);
        ui.switch(p, r.right() - 58.0, r.cy() - 12.0, on, Act::Use);
        let r = line(p, '\u{E823}', tr!("Começar depois de"), "", &mut y);
        let labels: Vec<String> = TIMES.iter().map(|n| tr!("{} min", n)).collect();
        let all: Vec<(&str, Act)> = labels.iter().zip(TIMES).map(|(s, n)| (s.as_str(), Act::After(n))).collect();
        ui.choice(p, rect(r.right() - 396.0, r.y + 11.0, 384.0, 34.0), &all, TIMES.iter().position(|n| *n == self.state.minutes).unwrap_or(99));
        let r = line(p, '\u{E72E}', tr!("Pedir a senha ao voltar"), tr!("Quem passar pelo computador não entra na sua conta"), &mut y);
        ui.switch(p, r.right() - 58.0, r.cy() - 12.0, self.state.ask, Act::Ask);
    }
    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        let fail = tr!("O Windows não aceitou essa mudança");
        match a {
            Act::Scene(i) => {
                let s = ALL[i];
                if s == self.scene {
                    return Ok(());
                }
                self.scene = s;
                self.sample(d)?;
                d.store();
            }
            Act::Try => self.go(d),
            Act::Use => {
                let on = self.state.now != Now::Ours;
                if sys::turn(on) {
                    self.state = State { now: if on { Now::Ours } else { Now::None }, ..self.state };
                    // Sem tempo marcado, ligar não teria efeito.
                    if on {
                        sys::minutes(self.state.minutes);
                    }
                    d.store();
                } else {
                    d.say(fail);
                }
            }
            Act::After(n) => {
                if sys::minutes(n) {
                    self.state.minutes = n;
                } else {
                    d.say(fail);
                }
            }
            Act::Ask => {
                if sys::ask(!self.state.ask) {
                    self.state.ask = !self.state.ask;
                } else {
                    d.say(fail);
                }
            }
            Act::Folder => d.modal(pick::dir, |s: &mut Self, d, p| {
                if let Some(p) = p {
                    s.folder = p;
                    s.sample(d)?;
                    d.store();
                    d.paint();
                }
                Ok(())
            }),
        }
        d.paint();
        Ok(())
    }
    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        match e {
            Ev::Timer(TICK) => {
                if let Some(s) = &mut self.stage {
                    s.tick()?;
                }
            }
            Ev::Timer(REDO) => {
                d.stop(REDO);
                if let Ok(exe) = std::env::current_exe() {
                    let _ = std::process::Command::new(exe).arg("/s").spawn();
                }
            }
            Ev::Active(true) => {
                self.state = if cfg!(debug_assertions) { self.state } else { sys::read() };
                d.paint();
            }
            Ev::Key(k) => match VIRTUAL_KEY(k) {
                VK_ESCAPE => d.quit(),
                VK_RETURN | VK_F5 => self.go(d),
                k @ (VK_UP | VK_DOWN) => {
                    let i = self.scene as usize;
                    return self.act(d, Act::Scene(if k == VK_DOWN { (i + 1).min(ALL.len() - 1) } else { i.saturating_sub(1) }));
                }
                _ => {}
            },
            _ => {}
        }
        Ok(())
    }
    fn keep(&self) -> Vec<(&'static str, String)> {
        vec![("cena", self.scene.key().into()), ("pasta", self.folder.display().to_string())]
    }
}

#[derive(Debug, PartialEq)]
enum Mode {
    Show,
    Inside(isize),
    Setup,
}
/// O Windows escreve `/s`, `/p 1234`, `/p:1234`, `/c:1234`, em maiúsculas ou não.
fn mode(args: &[String]) -> Mode {
    let Some(a) = args.first() else { return Mode::Setup };
    let a = a.to_lowercase();
    let (head, tail) = a.split_once(':').unwrap_or((&a, ""));
    match head.trim_start_matches(['/', '-']) {
        "s" => Mode::Show,
        "p" | "l" => match tail.parse().ok().or_else(|| args.get(1)?.parse().ok()) {
            Some(h) => Mode::Inside(h),
            None => Mode::Setup,
        },
        _ => Mode::Setup,
    }
}
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (scene, folder) = saved();
    match mode(&args) {
        Mode::Setup => shell::run::<App>(),
        Mode::Show => {
            let _ = show::run(scene, &folder, None);
        }
        Mode::Inside(h) => {
            let _ = show::run(scene, &folder, Some(h));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn como_o_windows_chama() {
        let m = |s: &str| mode(&s.split_whitespace().map(String::from).collect::<Vec<_>>());
        assert_eq!(m(""), Mode::Setup);
        assert_eq!(m("/S"), Mode::Show);
        assert_eq!(m("-s"), Mode::Show);
        assert_eq!(m("/p 4660"), Mode::Inside(4660));
        assert_eq!(m("/P:77"), Mode::Inside(77));
        assert_eq!(m("/p"), Mode::Setup);
        assert_eq!(m("/c:123"), Mode::Setup);
    }
}
