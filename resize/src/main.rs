//! Muda o tamanho e o formato de muitas imagens de uma vez. O original fica como está.
#![windows_subsystem = "windows"]
#[path = "../../photos/src/read.rs"]
#[allow(dead_code)]
mod read;
mod work;

use smooth_base::field::{Did, Field};
use smooth_base::menu::{Item, Row};
use smooth_base::pic::Image;
use smooth_base::shell::{self, About, Desk, Program, Tone, Ui, BAR, PAD};
use smooth_base::win::{self, Ev};
use smooth_base::{files, ops, pick, style, tr};
use smooth_compose::{Align, Bitmap, Painter};
use smooth_shapes::{rect, Rect};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{channel, Receiver, Sender};
use windows::core::Result;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use work::{Kind, Plan, Run, Size};

#[derive(Clone, Copy, PartialEq)]
enum Act {
    Add,
    Go,
    Stop,
    Way(usize),
    Preset(u32),
    Percent(u32),
    Field(usize),
    Cut,
    Kind(usize),
    Fine,
    Grow,
    Beside(usize),
    Drop(usize),
    Clear,
    Show(usize),
    Open,
}
enum Fate {
    Wait,
    Done(PathBuf, u64),
    Bad(String),
}
struct Pic {
    path: PathBuf,
    bytes: u64,
    /// Zero até a imagem ser lida.
    w: u32,
    h: u32,
    clear: bool,
    moves: bool,
    bad: bool,
    thumb: Option<Rc<Bitmap>>,
    fate: Fate,
}
struct Look {
    path: PathBuf,
    photo: Option<(u32, u32, bool, bool, Image)>,
}
const LONG: usize = 0;
const PART: usize = 1;
const WIDE: usize = 2;
const TALL: usize = 3;
struct App {
    pics: Vec<Pic>,
    ask: Sender<PathBuf>,
    got: Receiver<Look>,
    run: Option<Run>,
    left: usize,
    plan: Plan,
    way: usize,
    fields: [Field; 4],
    lefts: [f32; 4],
    at: usize,
    held: bool,
    cut: bool,
    made: Option<PathBuf>,
}
const ROW: f32 = 60.0;
const SIDE: f32 = 292.0;
const EXTS: [&str; 13] = ["jpg", "jpeg", "png", "bmp", "webp", "heic", "heif", "avif", "tif", "tiff", "gif", "ico", "jxl"];
const MANY: usize = 5000;

fn image(p: &Path) -> bool {
    p.extension().is_some_and(|x| EXTS.contains(&x.to_string_lossy().to_lowercase().as_str()))
}
impl App {
    fn add(&mut self, d: &mut Desk<Self>, v: Vec<PathBuf>) {
        let mut all = vec![];
        for p in v {
            // Uma pasta traz as imagens que estão nela, sem entrar nas de dentro.
            if p.is_dir() {
                let mut e: Vec<PathBuf> = std::fs::read_dir(&p).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| image(p) && p.is_file()).collect();
                e.sort();
                all.extend(e);
            } else if image(&p) {
                all.push(p);
            }
        }
        let was = self.pics.len();
        for p in all {
            if self.pics.len() >= MANY {
                break;
            }
            if !self.pics.iter().any(|x| x.path == p) {
                let bytes = std::fs::metadata(&p).map_or(0, |m| m.len());
                let _ = self.ask.send(p.clone());
                self.pics.push(Pic { path: p, bytes, w: 0, h: 0, clear: false, moves: false, bad: false, thumb: None, fate: Fate::Wait });
            }
        }
        if self.pics.len() == was {
            d.say(tr!("Nada de novo para acrescentar"));
        }
        d.paint();
    }
    fn number(&self, i: usize) -> Option<u32> {
        self.fields[i].string().parse().ok().filter(|n| *n > 0)
    }
    fn plan(&self) -> Option<Plan> {
        let size = match self.way {
            0 => Size::Long(self.number(LONG)?),
            1 => Size::Percent(self.number(PART)?),
            _ => Size::Box(self.number(WIDE)?, self.number(TALL)?, self.cut),
        };
        Some(Plan { size, ..self.plan })
    }
    fn mine(&self) -> &'static [usize] {
        [&[LONG][..], &[PART], &[WIDE, TALL]][self.way]
    }
    fn ready(&self) -> usize {
        self.pics.iter().filter(|p| p.w > 0).count()
    }
    fn go(&mut self, d: &mut Desk<Self>) {
        let (Some(plan), None) = (self.plan(), &self.run) else {
            d.say(tr!("Escreva o tamanho"));
            return;
        };
        if self.ready() == 0 {
            return;
        }
        let all: Vec<_> = self.pics.iter().map(|p| (p.path.clone(), p.w, p.h, p.clear)).collect();
        let jobs: Vec<_> = work::jobs(&all, &plan).into_iter().filter(|j| self.pics[j.at].w > 0).collect();
        self.pics.iter_mut().for_each(|p| p.fate = Fate::Wait);
        self.left = jobs.len();
        self.made = None;
        d.store();
        self.run = Some(work::start(jobs, plan, d.bell()));
    }
    fn list(&self, (w, h): (f32, f32)) -> Rect {
        rect(PAD, BAR + 4.0, w - SIDE - PAD * 3.0, h - BAR - PAD - 4.0)
    }
}
impl Program for App {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothResize", name: "Redimensionar imagens", folder: if cfg!(debug_assertions) { "Smooth Resize Teste" } else { "Smooth Resize" }, icon: '\u{E740}', size: (860.0, 640.0), min: (640.0, 580.0) };
    fn new(d: &mut Desk<Self>) -> Result<Self> {
        let (ask, asked) = channel::<PathBuf>();
        let (tx, got) = channel();
        let bell = d.bell();
        std::thread::spawn(move || {
            unsafe {
                let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
            }
            for path in asked {
                let photo = read::read(&path, read::Want::Fit(120, 120)).ok().map(|x| (x.w, x.h, x.clear, x.moves, Image { w: x.px.w, h: x.px.h, px: x.px.bgra }));
                if tx.send(Look { path, photo }).is_err() {
                    return;
                }
                bell();
            }
        });
        let num = |k: &str, v: u32, low: u32, high: u32| d.saved(k).and_then(|s| s.parse().ok()).unwrap_or(v).clamp(low, high);
        let field = |k: &str, v: u32| Field::new(&num(k, v, 1, work::MOST).to_string());
        let mut a = App {
            pics: vec![],
            ask,
            got,
            run: None,
            left: 0,
            plan: Plan { size: Size::Long(1920), kind: [Kind::Same, Kind::Jpeg, Kind::Png][num("formato", 0, 0, 2) as usize], fine: num("qualidade", 85, 40, 100), grow: num("aumentar", 0, 0, 1) == 1, beside: num("junto", 0, 0, 1) == 1 },
            way: num("jeito", 0, 0, 2) as usize,
            fields: [field("lado", 1920), field("parte", 50), field("largura_caixa", 1920), field("altura_caixa", 1080)],
            lefts: [0.0; 4],
            at: 0,
            held: false,
            cut: num("cortar", 0, 0, 1) == 1,
            made: None,
        };
        a.at = a.mine()[0];
        let mut v: Vec<PathBuf> = std::env::args_os().skip(1).filter(|s| s != "--lista").map(PathBuf::from).collect();
        // Muitas imagens não cabem na linha de comando: quem chama as escreve na entrada.
        if std::env::args().any(|s| s == "--lista") {
            v.extend(std::io::stdin().lines().map_while(std::result::Result::ok).map(PathBuf::from));
        }
        if !v.is_empty() {
            a.add(d, v);
        }
        Ok(a)
    }
    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (pal, size) = (ui.pal, ui.size);
        let l = self.list(size);
        ui.card(p, l);
        if self.pics.is_empty() {
            let c = rect(l.x, l.cy() - 90.0, l.w, 170.0);
            p.icon('\u{E91B}', rect(c.x, c.y, c.w, 60.0), 40.0, pal.accent);
            p.text(tr!("Solte as imagens aqui"), rect(c.x, c.y + 66.0, c.w, 26.0), style(16.0, 600, pal.text, Align::Center));
            p.text(tr!("ou uma pasta com elas"), rect(c.x, c.y + 92.0, c.w, 20.0), style(13.0, 450, pal.dim, Align::Center));
            ui.button(p, rect(c.cx() - 80.0, c.y + 126.0, 160.0, 38.0), tr!("Escolher imagens"), Tone::Accent, Act::Add);
        } else {
            let n = self.pics.len();
            p.text(&if n == 1 { tr!("1 imagem").to_string() } else { tr!("{} imagens", n) }, rect(l.x + 16.0, l.y + 6.0, 200.0, 32.0), style(12.5, 600, pal.dim, Align::Left));
            ui.icon(p, rect(l.right() - 78.0, l.y + 6.0, 32.0, 32.0), '\u{E710}', false, tr!("Acrescentar"), Act::Add);
            ui.icon(p, rect(l.right() - 42.0, l.y + 6.0, 32.0, 32.0), '\u{E74D}', false, tr!("Tirar todas da lista"), Act::Clear);
        }
        // Os ajustes.
        let r = rect(size.0 - SIDE - PAD, l.y, SIDE, l.h);
        ui.card(p, r);
        let (x, w) = (r.x + 14.0, r.w - 28.0);
        let mut y = r.y + 12.0;
        let title = |p: &Painter, s: &str, y: f32| p.text(s, rect(x + 2.0, y, w, 18.0), style(12.0, 600, pal.dim, Align::Left));
        title(p, tr!("Tamanho"), y);
        y += 23.0;
        ui.choice(p, rect(x, y, w, 34.0), &[(tr!("Lado maior"), Act::Way(0)), (tr!("Parte"), Act::Way(1)), (tr!("Caixa"), Act::Way(2))], self.way);
        y += 42.0;
        let focus = self.run.is_none();
        let chips = |p: &Painter, ui: &mut Ui<Act>, y: f32, all: &[(String, bool, Act)]| {
            let cw = (w - 6.0 * (all.len() - 1) as f32) / all.len() as f32;
            for (i, (s, on, a)) in all.iter().enumerate() {
                let c = rect(x + i as f32 * (cw + 6.0), y, cw, 30.0);
                p.fill(c, 10.0, if *on { pal.accent.alpha(0.24) } else { pal.track });
                p.text(s, c, style(12.0, if *on { 600 } else { 500 }, if *on { pal.accent } else { pal.text }, Align::Center));
                ui.hit(c, *a);
            }
        };
        match self.way {
            0 => {
                self.lefts[LONG] = ui.field(p, rect(x, y, w, 36.0), '\u{E740}', tr!("pontos"), &self.fields[LONG], focus && self.at == LONG, Act::Field(LONG));
                let now = self.number(LONG);
                chips(p, ui, y + 44.0, &[854, 1280, 1920, 3840].map(|n| (n.to_string(), now == Some(n), Act::Preset(n))));
            }
            1 => {
                self.lefts[PART] = ui.field(p, rect(x, y, w, 36.0), '\u{E9E9}', tr!("por cento"), &self.fields[PART], focus && self.at == PART, Act::Field(PART));
                let now = self.number(PART);
                chips(p, ui, y + 44.0, &[25, 33, 50, 75].map(|n| (format!("{n}%"), now == Some(n), Act::Percent(n))));
            }
            _ => {
                let half = (w - 26.0) / 2.0;
                self.lefts[WIDE] = ui.field(p, rect(x, y, half, 36.0), '\0', tr!("largura"), &self.fields[WIDE], focus && self.at == WIDE, Act::Field(WIDE));
                p.text("×", rect(x + half, y, 26.0, 36.0), style(15.0, 500, pal.dim, Align::Center));
                self.lefts[TALL] = ui.field(p, rect(x + half + 26.0, y, half, 36.0), '\0', tr!("altura"), &self.fields[TALL], focus && self.at == TALL, Act::Field(TALL));
                p.text(tr!("Cortar para encher a caixa"), rect(x + 2.0, y + 44.0, w - 56.0, 30.0), style(13.0, 500, pal.text, Align::Left));
                ui.switch(p, x + w - 44.0, y + 47.0, self.cut, Act::Cut);
            }
        }
        y += 84.0;
        p.text(tr!("Aumentar as pequenas"), rect(x + 2.0, y, w - 56.0, 30.0), style(13.0, 500, pal.text, Align::Left));
        ui.switch(p, x + w - 44.0, y + 3.0, self.plan.grow, Act::Grow);
        y += 42.0;
        title(p, tr!("Formato"), y);
        y += 23.0;
        let kind = [Kind::Same, Kind::Jpeg, Kind::Png].iter().position(|k| *k == self.plan.kind).unwrap_or(0);
        ui.choice(p, rect(x, y, w, 34.0), &[(tr!("O mesmo"), Act::Kind(0)), ("JPG", Act::Kind(1)), ("PNG", Act::Kind(2))], kind);
        y += 44.0;
        if self.plan.kind != Kind::Png {
            p.text(tr!("Qualidade do JPG"), rect(x + 2.0, y, w - 60.0, 20.0), style(13.0, 500, pal.text, Align::Left));
            p.text(&format!("{}%", self.plan.fine), rect(x + w - 60.0, y, 58.0, 20.0), style(12.5, 550, pal.dim, Align::Right));
            ui.slider(p, rect(x + 8.0, y + 22.0, w - 16.0, 22.0), (self.plan.fine as f32 - 40.0) / 60.0, Act::Fine);
        }
        y += 56.0;
        title(p, tr!("Gravar"), y);
        y += 23.0;
        ui.choice(p, rect(x, y, w, 34.0), &[(tr!("Numa pasta nova"), Act::Beside(0)), (tr!("Ao lado"), Act::Beside(1))], self.plan.beside as usize);
        y += 40.0;
        let foot = rect(x, r.bottom() - 54.0, w, 40.0);
        if y + 34.0 < foot.y {
            let t = style(11.5, 450, pal.faint, Align::Left);
            p.text(tr!("O original não muda. A cópia não leva o"), rect(x + 2.0, y, w, 16.0), t);
            p.text(tr!("lugar nem os dados da câmera."), rect(x + 2.0, y + 16.0, w, 16.0), t);
        }
        let done = self.pics.iter().filter(|p| matches!(p.fate, Fate::Done(..))).count();
        let n = self.ready();
        if self.run.is_some() {
            let all = done + self.left + self.pics.iter().filter(|p| matches!(p.fate, Fate::Bad(_))).count();
            p.fill(foot, 11.0, pal.track);
            p.fill(rect(foot.x, foot.y, (foot.w * (all - self.left) as f32 / all.max(1) as f32).max(22.0), foot.h), 11.0, pal.accent.alpha(0.45));
            p.text(&tr!("{} de {}. Parar", all - self.left, all), foot, style(13.0, 600, pal.text, Align::Center));
            ui.hit(foot, Act::Stop);
        } else if self.made.is_some() {
            let half = (w - 8.0) / 2.0;
            ui.button(p, rect(foot.x, foot.y, half, foot.h), tr!("Fazer de novo"), Tone::Plain, Act::Go);
            ui.button(p, rect(foot.x + half + 8.0, foot.y, half, foot.h), tr!("Abrir a pasta"), Tone::Accent, Act::Open);
        } else {
            let s = match n {
                1 => tr!("Redimensionar 1 imagem").to_string(),
                0 => tr!("Redimensionar").to_string(),
                _ => tr!("Redimensionar {} imagens", n),
            };
            ui.button(p, foot, &s, if n > 0 && self.plan().is_some() { Tone::Accent } else { Tone::Plain }, Act::Go);
        }
    }
    fn body(&mut self, size: (f32, f32)) -> Option<(Rect, f32)> {
        let l = self.list(size);
        (!self.pics.is_empty()).then(|| (rect(l.x + 1.0, l.y + 42.0, l.w - 2.0, l.h - 48.0), self.pics.len() as f32 * ROW + 4.0))
    }
    fn draw_body(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (pal, w, plan) = (ui.pal, ui.size.0, self.plan());
        for (i, x) in self.pics.iter().enumerate() {
            let r = rect(8.0, i as f32 * ROW, w - 22.0, ROW - 4.0);
            if !p.sees(r) {
                continue;
            }
            let t = rect(r.x + 6.0, r.y + 6.0, 44.0, 44.0);
            match &x.thumb {
                Some(b) => p.image_fit(b, t, 1.0),
                None => p.icon(if x.bad { '\u{E783}' } else { '\u{E91B}' }, t, 18.0, pal.faint),
            }
            let name = x.path.file_name().unwrap_or_default().to_string_lossy();
            p.text(&name, rect(r.x + 62.0, r.y + 9.0, r.w - 104.0, 20.0), style(13.0, 600, pal.text, Align::Left));
            let (s, c) = match (&x.fate, plan) {
                _ if x.bad => (tr!("Esta imagem não abre").to_string(), pal.warn),
                (Fate::Bad(e), _) => (e.clone(), pal.warn),
                (Fate::Done(_, n), _) => (tr!("Pronta: de {} para {}", files::size(x.bytes), files::size(*n)), pal.accent),
                _ if x.w == 0 => (tr!("Lendo…").to_string(), pal.faint),
                (_, Some(q)) => {
                    let (_, (nw, nh)) = work::target(x.w, x.h, &q);
                    let s = if (nw, nh) == (x.w, x.h) { tr!("{} × {}, sem mudar", x.w, x.h) } else { format!("{} × {}  →  {nw} × {nh}", x.w, x.h) };
                    (if x.moves { tr!("{} · só o primeiro quadro", s) } else { s }, pal.dim)
                }
                _ => (format!("{} × {}", x.w, x.h), pal.dim),
            };
            p.text(&s, rect(r.x + 62.0, r.y + 29.0, r.w - 104.0, 18.0), style(12.0, 450, c, Align::Left));
            ui.hit(r, Act::Show(i));
            if self.run.is_none() {
                ui.icon(p, rect(r.right() - 36.0, r.cy() - 15.0, 30.0, 30.0), '\u{E711}', false, tr!("Tirar da lista"), Act::Drop(i));
            }
        }
    }
    fn drag(&mut self, d: &mut Desk<Self>, a: Act, at: (f32, f32), end: bool) -> Result<()> {
        match a {
            Act::Fine => {
                let x = d.size.0 - SIDE - PAD + 22.0;
                self.plan.fine = 40 + (((at.0 - x) / (SIDE - 44.0)).clamp(0.0, 1.0) * 60.0).round() as u32;
                self.made = None;
            }
            Act::Field(n) => {
                let i = d.gfx.shared.char_at(&self.fields[n].string(), 13.0, 400, at.0 - self.lefts[n]);
                if self.held {
                    self.fields[n].caret = i;
                } else {
                    self.fields[n].mark(i, i);
                }
                (self.at, self.held) = (n, !end);
            }
            _ => {}
        }
        d.paint();
        Ok(())
    }
    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        if self.run.is_some() && !matches!(a, Act::Stop | Act::Show(_)) {
            return Ok(());
        }
        if !matches!(a, Act::Show(_) | Act::Open | Act::Stop) {
            self.made = None;
        }
        let mut put = |i: usize, n: u32| {
            self.fields[i] = Field::new(&n.to_string());
            self.at = i;
        };
        match a {
            Act::Add => d.modal(|h| pick::open(h, &[(tr!("Imagens"), &EXTS.map(|x| format!("*.{x}")).join(";"))]), |s: &mut Self, d, v| {
                if !v.is_empty() {
                    s.add(d, v);
                }
                Ok(())
            }),
            Act::Go => self.go(d),
            Act::Stop => {
                if let Some(r) = &self.run {
                    r.stop.store(true, Ordering::Relaxed);
                }
                self.run = None;
                d.say(tr!("Parou. As que já estavam prontas ficaram na pasta."));
            }
            Act::Way(i) => {
                self.way = i;
                self.at = self.mine()[0];
                self.fields[self.at].mark_all();
            }
            Act::Preset(n) => put(LONG, n),
            Act::Percent(n) => put(PART, n),
            Act::Field(i) => self.at = i,
            Act::Cut => self.cut = !self.cut,
            Act::Kind(i) => self.plan.kind = [Kind::Same, Kind::Jpeg, Kind::Png][i],
            Act::Fine => {}
            Act::Grow => self.plan.grow = !self.plan.grow,
            Act::Beside(i) => self.plan.beside = i == 1,
            Act::Drop(i) => {
                if i < self.pics.len() {
                    self.pics.remove(i);
                }
            }
            Act::Clear => self.pics.clear(),
            Act::Show(i) => {
                if let (Some(x), false) = (self.pics.get(i), cfg!(debug_assertions)) {
                    ops::open_in("Smooth Photos", if let Fate::Done(p, _) = &x.fate { p } else { &x.path });
                }
            }
            Act::Open => {
                if let (Some(p), false) = (&self.made, cfg!(debug_assertions)) {
                    ops::reveal(p);
                }
            }
        }
        d.paint();
        Ok(())
    }
    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        let (ctrl, shift) = (win::held(VK_CONTROL), win::held(VK_SHIFT));
        let was = self.fields[self.at].string();
        match e {
            Ev::Drop if self.run.is_none() => {
                self.made = None;
                self.add(d, win::dropped());
            }
            Ev::Wake => {
                for l in self.got.try_iter() {
                    let Some(x) = self.pics.iter_mut().find(|x| x.path == l.path) else { continue };
                    match l.photo {
                        Some((w, h, clear, moves, i)) => (x.w, x.h, x.clear, x.moves, x.thumb) = (w, h, clear, moves, Some(i.bitmap())),
                        None => x.bad = true,
                    }
                }
                let new: Vec<_> = self.run.iter().flat_map(|r| r.got.try_iter()).collect();
                for (i, r) in new {
                    self.left -= 1;
                    self.pics[i].fate = match r {
                        Ok((p, n)) => {
                            self.made = Some(p.clone());
                            Fate::Done(p, n)
                        }
                        Err(e) => Fate::Bad(e),
                    };
                }
                if self.run.is_some() && self.left == 0 {
                    self.run = None;
                    let bad = self.pics.iter().filter(|p| matches!(p.fate, Fate::Bad(_))).count();
                    d.say(if bad == 0 { tr!("Tudo pronto").to_string() } else { tr!("{} não deram certo", bad) });
                }
            }
            Ev::Menu(x, y) => {
                let l = self.list(d.size);
                let (x, y) = (x as f32 / d.k, y as f32 / d.k);
                let i = (y - l.y - 42.0 + d.unrolled()) / ROW;
                if self.run.is_some() || x > l.right() || y < l.y + 42.0 || i as usize >= self.pics.len() {
                    return Ok(());
                }
                let item = |icon, text, red, act| Row::Item(Item { icon, text, keys: "", on: true, red, act });
                return d.menu((x, y), &[item('\u{E8E5}', tr!("Abrir"), false, Act::Show(i as usize)), Row::Line, item('\u{E711}', tr!("Tirar da lista"), false, Act::Drop(i as usize)), item('\u{E74D}', tr!("Tirar todas da lista"), false, Act::Clear)]);
            }
            Ev::Char(c) if c.is_ascii_digit() && self.run.is_none() && (was.len() < 5 || !self.fields[self.at].marked().is_empty()) => self.fields[self.at].insert(&c.to_string()),
            Ev::Double(..) => self.fields[self.at].mark_all(),
            Ev::Key(k) => match VIRTUAL_KEY(k) {
                VK_ESCAPE if self.run.is_some() => return self.act(d, Act::Stop),
                VK_ESCAPE => d.quit(),
                VK_RETURN if self.run.is_none() => self.go(d),
                VK_O if ctrl => return self.act(d, Act::Add),
                VK_TAB if ctrl => return self.act(d, Act::Way((self.way + if shift { 2 } else { 1 }) % 3)),
                VK_TAB => {
                    if let Some(i) = self.mine().iter().find(|i| **i != self.at) {
                        self.at = *i;
                        self.fields[self.at].mark_all();
                    }
                }
                VK_V if ctrl => {
                    if let Some((v, _)) = ops::held().filter(|v| !v.0.is_empty()) {
                        self.add(d, v);
                    } else {
                        let t: String = ops::text().unwrap_or_default().chars().filter(|c| c.is_ascii_digit()).take(5).collect();
                        self.fields[self.at].insert(&t);
                    }
                }
                k => {
                    if self.fields[self.at].key(k, ctrl, shift) == Did::Nothing {
                        return Ok(());
                    }
                }
            },
            _ => return Ok(()),
        }
        if self.fields[self.at].string() != was {
            self.made = None;
        }
        d.paint();
        Ok(())
    }
    fn closing(&mut self, _: &mut Desk<Self>) -> bool {
        if let Some(r) = &self.run {
            r.stop.store(true, Ordering::Relaxed);
        }
        true
    }
    fn keep(&self) -> Vec<(&'static str, String)> {
        let f = |i: usize| self.fields[i].string();
        vec![
            ("jeito", self.way.to_string()),
            ("lado", f(LONG)),
            ("parte", f(PART)),
            ("largura_caixa", f(WIDE)),
            ("altura_caixa", f(TALL)),
            ("cortar", (self.cut as u8).to_string()),
            ("formato", [Kind::Same, Kind::Jpeg, Kind::Png].iter().position(|k| *k == self.plan.kind).unwrap_or(0).to_string()),
            ("qualidade", self.plan.fine.to_string()),
            ("aumentar", (self.plan.grow as u8).to_string()),
            ("junto", (self.plan.beside as u8).to_string()),
        ]
    }
}
fn main() {
    shell::run::<App>();
}
