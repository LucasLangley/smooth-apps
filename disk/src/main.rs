#![windows_subsystem = "windows"]
//! Smooth Disk: mostra em blocos o que ocupa espaço. Só sai do disco o que a pessoa separar e
//! mandar, e vai para a Lixeira.
mod clean;
mod map;
mod scan;

use smooth_base::lang;
use smooth_base::tr;
use clean::{Guard, Tip};
use scan::{At, Kind, Scan, Tree, KINDS};
use smooth_base::files::{self, Drive, Place};
use smooth_base::halo::Halo;
use smooth_base::menu::{Item, Row};
use smooth_base::ops::{self, Op};
use smooth_base::shell::{self, About, Desk, Program, Reply, Tone, Ui, BAR, MINE, PAD};
use smooth_base::win::{self, Ev};
use smooth_base::{pick, style};
use smooth_compose::glass::{fade, go, put};
use smooth_compose::{Align, Layer, Painter};
use smooth_shapes::color::{Color, Palette};
use smooth_shapes::{rect, Rect};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::Duration;
use windows::core::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::SHEmptyRecycleBinW;
use windows::UI::Composition::{ContainerVisual, RectangleClip};
use windows_numerics::Vector2;

const TICK: usize = MINE;
const SIDE: f32 = 332.0;
const FOOT: f32 = 60.0;
const ROW: f32 = 48.0;
const LEAST: u64 = if cfg!(debug_assertions) { 100_000 } else { 20 * clean::MB };

#[derive(Clone, Copy, PartialEq, Debug)]
enum Rows {
    Folder,
    Biggest,
    Clean,
    Cart,
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum Act {
    Drive(usize),
    Place(usize),
    Choose,
    Home,
    Again,
    Up,
    Crumb(u32),
    Show(Rows),
    Line(usize),
    Put(usize),
    Advice(usize),
    Empty,
    Loose,
    Throw,
    ThrowYes,
    // Do menu.
    Enter,
    Open,
    Reveal,
    PutThis,
}
enum Found {
    Drives(Vec<Drive>),
    Bin((u64, u64)),
}
struct Block {
    r: Rect,
    at: At,
    /// Qual item da pasta à vista contém este.
    top: At,
}
struct Cut {
    path: PathBuf,
    size: u64,
}
struct Stage {
    hold: ContainerVisual,
    clip: RectangleClip,
    /// O mapa à vista, e o que está saindo.
    maps: [Layer; 2],
    halo: Halo,
}
struct Disk {
    guard: Guard,
    places: Vec<Place>,
    drives: Vec<Drive>,
    bin: (u64, u64),
    scan: Option<Arc<Scan>>,
    over: bool,
    here: u32,
    rows: Rows,
    list: Vec<At>,
    blocks: Vec<Block>,
    hover: Option<At>,
    cart: Vec<Cut>,
    tips: Vec<Tip>,
    target: Option<At>,
    stage: Stage,
    shown: bool,
    k: f32,
    tx: Sender<Found>,
    found: Receiver<Found>,
}

fn stage(d: &Desk<Disk>) -> Result<Stage> {
    let c = &d.gfx.compositor;
    let p = d.theme.pal;
    let line = if p.dark { Color::WHITE } else { Color::BLACK };
    let s = Stage { hold: c.CreateContainerVisual()?, clip: c.CreateRectangleClip()?, maps: [d.gfx.layer()?, d.gfx.layer()?], halo: Halo::new(&d.gfx, 7.0 * d.k, line.alpha(0.12), line.alpha(0.75))? };
    s.hold.SetClip(&s.clip)?;
    for m in &s.maps {
        s.hold.Children()?.InsertAtTop(&m.visual)?;
    }
    s.hold.Children()?.InsertAtTop(&s.halo.visual)?;
    d.back.Children()?.InsertAtTop(&s.hold)?;
    Ok(s)
}
fn area(size: (f32, f32)) -> Rect {
    let y = BAR + 40.0;
    rect(PAD, y, (size.0 - PAD * 3.0 - SIDE).max(60.0), (size.1 - y - FOOT).max(60.0))
}
fn paint_of(k: Kind, dark: bool) -> Color {
    let (h, s) = match k {
        Kind::Video => (262.0, 0.46),
        Kind::Photo => (328.0, 0.44),
        Kind::Music => (186.0, 0.48),
        Kind::Paper => (216.0, 0.52),
        Kind::Pack => (38.0, 0.58),
        Kind::App => (148.0, 0.36),
        Kind::Code => (12.0, 0.52),
        Kind::Other => (220.0, 0.07),
    };
    if dark { Color::from_hsl(h, s, 0.47) } else { Color::from_hsl(h, s + 0.08, 0.74) }
}
/// A cor de quem manda numa pasta pequena demais para abrir.
fn main_kind(k: &[u64; 8]) -> Kind {
    KINDS[(0..8).max_by_key(|i| k[*i]).unwrap_or(7)].0
}
fn name_of(t: &Tree, a: At) -> String {
    match a {
        At::Dir(d) => {
            let n = &t.dirs[d as usize].name;
            files::known_as(n, || t.path(a)).map_or_else(|| n.to_string(), str::to_string)
        }
        At::File(d, f) => t.dirs[d as usize].files[f as usize].name.to_string(),
        At::Small(d) => match t.dirs[d as usize].small.0 {
            1 => tr!("1 arquivo pequeno").into(),
            n => tr!("{} arquivos pequenos", count(n as u64)),
        },
    }
}
/// 12345 vira "12.345".
fn count(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push('.');
        }
        out.push(c);
    }
    out
}
fn things(n: u64) -> String {
    if n == 1 { tr!("1 arquivo").into() } else { tr!("{} arquivos", count(n)) }
}

struct Draw<'a, 'b> {
    p: &'a mut Painter<'b>,
    t: &'a Tree,
    pal: Palette,
    out: Vec<Block>,
}
impl Draw<'_, '_> {
    fn folder(&mut self, d: u32, r: Rect, top: Option<At>, deep: u32) {
        let v = self.t.inside(d);
        let sizes: Vec<f64> = v.iter().map(|a| self.t.size(*a) as f64).collect();
        for (a, q) in v.into_iter().zip(map::blocks(&sizes, r)) {
            // Uma folga entre os blocos, que some nos muito pequenos.
            let gap = if q.w > 12.0 && q.h > 12.0 { 1.25 } else { 0.4 };
            let q = q.inset(gap, gap);
            if q.w < 1.4 || q.h < 1.4 || self.out.len() > 6000 {
                continue;
            }
            let top = top.unwrap_or(a);
            self.out.push(Block { r: q, at: a, top });
            let round = (q.w.min(q.h) * 0.18).clamp(0.8, 8.0);
            let ink = if self.pal.dark { Color::WHITE } else { Color::BLACK };
            let label = q.w > 52.0 && q.h > 24.0;
            match a {
                At::Dir(k) if q.w > 34.0 && q.h > 34.0 => {
                    self.p.fill(q, round, ink.alpha(if self.pal.dark { 0.075 } else { 0.055 }));
                    self.p.stroke(q, round, 1.0, self.pal.line);
                    let head = if label && q.h > 46.0 { 21.0 } else { 0.0 };
                    if head > 0.0 {
                        self.title(a, rect(q.x + 8.0, q.y + 2.0, q.w - 14.0, 19.0), self.pal.text, if deep == 0 { 650 } else { 550 });
                    }
                    let inner = rect(q.x + 3.0, q.y + 3.0 + head, q.w - 6.0, q.h - 6.0 - head);
                    self.folder(k, inner, Some(top), deep + 1);
                }
                _ => {
                    let kind = match a {
                        At::Dir(k) => main_kind(&self.t.dirs[k as usize].kinds),
                        At::File(..) => Kind::of(&name_of(self.t, a)),
                        At::Small(_) => Kind::Other,
                    };
                    let c = paint_of(kind, self.pal.dark);
                    self.p.fill_gradient(q, round, &[(0.0, c.mix(Color::WHITE, 0.10)), (1.0, c.mix(Color::BLACK, 0.10))], false);
                    if label {
                        let ink = if self.pal.dark { Color::WHITE } else { smooth_shapes::color::rgb(0x16161a) };
                        if q.h > 40.0 {
                            self.p.text(&name_of(self.t, a), rect(q.x + 8.0, q.y + 5.0, q.w - 14.0, 16.0), style(11.5, 600, ink, Align::Left));
                            self.p.text(&files::size(self.t.size(a)), rect(q.x + 8.0, q.y + 20.0, q.w - 14.0, 15.0), style(11.0, 450, ink.alpha(0.78), Align::Left));
                        } else {
                            self.p.text(&name_of(self.t, a), rect(q.x + 8.0, q.y, q.w - 14.0, q.h), style(11.0, 550, ink, Align::Left));
                        }
                    }
                }
            }
        }
    }
    /// Nome à esquerda e tamanho à direita, se couber.
    fn title(&mut self, a: At, r: Rect, ink: Color, weight: u16) {
        let s = files::size(self.t.size(a));
        let w = self.p.measure(&s, 11.0, 450) + 8.0;
        let room = if r.w > w + 60.0 { r.w - w } else { r.w };
        self.p.text(&name_of(self.t, a), rect(r.x, r.y, room, r.h), style(11.5, weight, ink, Align::Left));
        if room < r.w {
            self.p.text(&s, rect(r.right() - w, r.y, w, r.h), style(11.0, 450, self.pal.dim, Align::Right));
        }
    }
}

impl Disk {
    fn look(&self, d: &Desk<Self>) {
        let (tx, bell) = (self.tx.clone(), d.bell());
        std::thread::spawn(move || {
            let _ = tx.send(Found::Drives(files::drives()));
            bell();
            let _ = tx.send(Found::Bin(clean::bin()));
            bell();
        });
    }
    fn begin(&mut self, d: &mut Desk<Self>, p: PathBuf) -> Result<()> {
        if let Some(s) = self.scan.take() {
            s.stop();
        }
        d.sub = tr!("Lendo…").into();
        self.scan = Some(Scan::start(p, d.bell()));
        (self.here, self.over, self.rows, self.hover) = (0, false, Rows::Folder, None);
        self.cart.clear();
        self.tips.clear();
        d.timer(TICK, 350);
        d.scroll_to(0.0, None)?;
        self.fill();
        self.show(d, None)
    }
    fn leave(&mut self, d: &mut Desk<Self>) -> Result<()> {
        if let Some(s) = self.scan.take() {
            s.stop();
        }
        d.stop(TICK);
        d.sub.clear();
        self.cart.clear();
        self.hover = None;
        self.stage.halo.hide(Duration::ZERO)?;
        self.look(d);
        self.show(d, None)
    }
    /// O que está na lista da direita.
    fn fill(&mut self) {
        let Some(s) = &self.scan else { return };
        let t = s.tree();
        self.list = match self.rows {
            Rows::Folder => t.inside(self.here),
            Rows::Biggest => t.biggest(200),
            _ => vec![],
        };
        self.list.truncate(400);
    }
    /// Redesenha o mapa. `from`: de onde o novo cresce e para onde o velho vai, com o zoom.
    fn show(&mut self, d: &mut Desk<Self>, from: Option<(Rect, bool)>) -> Result<()> {
        d.paint();
        let a = area(d.size);
        let k = d.k;
        self.k = k;
        let c = a.scale(k);
        put(&self.stage.hold, h!("Offset.X"), c.x.round())?;
        put(&self.stage.hold, h!("Offset.Y"), c.y.round())?;
        self.stage.clip.SetRight(c.w)?;
        self.stage.clip.SetBottom(c.h)?;
        let q = Vector2 { X: 12.0 * k, Y: 12.0 * k };
        self.stage.clip.SetTopLeftRadius(q)?;
        self.stage.clip.SetTopRightRadius(q)?;
        self.stage.clip.SetBottomLeftRadius(q)?;
        self.stage.clip.SetBottomRightRadius(q)?;
        let Some(s) = self.scan.clone() else {
            self.shown = false;
            self.blocks.clear();
            return self.stage.maps.iter().try_for_each(|m| fade(&m.visual, None, 0.0, d.theme.motion.content_out(), Duration::ZERO));
        };
        if from.is_some() {
            self.stage.maps.swap(0, 1);
        }
        let (here, pal) = (self.here, d.theme.pal);
        let mut out = vec![];
        {
            let t = s.tree();
            self.stage.maps[0].paint(a.w, a.h, k, |p| {
                let mut w = Draw { p, t: &t, pal, out: vec![] };
                w.folder(here, rect(0.0, 0.0, a.w, a.h), None, 0);
                out = w.out;
            })?;
        }
        self.blocks = out;
        let [new, old] = &self.stage.maps;
        let time = d.theme.motion.popover();
        let Some((r, deeper)) = from else {
            for (n, v) in [(h!("Offset.X"), 0.0), (h!("Offset.Y"), 0.0), (h!("Scale.X"), 1.0), (h!("Scale.Y"), 1.0)] {
                put(&new.visual, n, v)?;
            }
            if !std::mem::replace(&mut self.shown, true) {
                fade(&new.visual, Some(0.0), 1.0, time, Duration::ZERO)?;
            }
            return fade(&old.visual, None, 0.0, Duration::ZERO, Duration::ZERO);
        };
        self.stage.halo.hide(Duration::ZERO)?;
        // Pequeno: o mapa inteiro dentro do bloco. Grande: o bloco do tamanho do mapa inteiro.
        let (w, h) = (a.w, a.h);
        let small = [r.x * k, r.y * k, r.w / w, r.h / h];
        let large = [-r.x * k * w / r.w, -r.y * k * h / r.h, w / r.w, h / r.h];
        let on = d.theme.motion.panel();
        let (start, end) = if deeper { (small, large) } else { (large, small) };
        let still = [0.0, 0.0, 1.0, 1.0];
        for (i, n) in [h!("Offset.X"), h!("Offset.Y"), h!("Scale.X"), h!("Scale.Y")].iter().enumerate() {
            go(&new.visual, n, Some(start[i]), still[i], on, Duration::ZERO)?;
            go(&old.visual, n, Some(still[i]), end[i], on, Duration::ZERO)?;
        }
        fade(&new.visual, Some(0.0), 1.0, time, Duration::ZERO)?;
        fade(&old.visual, Some(1.0), 0.0, time, Duration::ZERO)
    }
    /// Entra numa pasta, ou volta para uma de cima.
    fn enter(&mut self, d: &mut Desk<Self>, to: u32) -> Result<()> {
        if to == self.here {
            return Ok(());
        }
        let Some(s) = self.scan.clone() else { return Ok(()) };
        let was = self.here;
        let seen = |v: &[Block], id: u32| v.iter().find(|b| b.at == At::Dir(id)).map(|b| b.r);
        self.here = to;
        self.hover = None;
        if self.rows != Rows::Cart {
            self.rows = Rows::Folder;
        }
        self.fill();
        d.scroll_to(0.0, None)?;
        let down = {
            let t = s.tree();
            let mut i = to;
            while i != was && i != 0 {
                i = t.dirs[i as usize].up;
            }
            i == was
        };
        if down {
            let r = seen(&self.blocks, to).unwrap_or(area(d.size).center(40.0, 40.0));
            return self.show(d, Some((r, true)));
        }
        // Para saber onde a pasta de agora aparece no mapa de cima, ele é feito primeiro.
        self.show(d, None)?;
        match seen(&self.blocks, was) {
            Some(r) => {
                let old = self.here;
                self.here = was;
                self.show(d, None)?;
                self.here = old;
                self.show(d, Some((r, false)))
            }
            None => Ok(()),
        }
    }
    fn block(&self, d: &Desk<Self>, x: f32, y: f32) -> Option<&Block> {
        self.scan.as_ref()?;
        let a = area(d.size);
        if !a.contains(x, y) {
            return None;
        }
        self.blocks.iter().rev().find(|b| b.r.contains(x - a.x, y - a.y))
    }
    fn point(&mut self, d: &mut Desk<Self>) -> Result<()> {
        let b = d.mouse.filter(|_| !d.busy()).and_then(|(x, y)| self.block(d, x, y)).map(|b| (b.at, b.r));
        if b.map(|b| b.0) == self.hover {
            return Ok(());
        }
        self.hover = b.map(|b| b.0);
        d.paint();
        match b {
            Some((_, r)) => self.stage.halo.go(r.scale(d.k), d.theme.motion.follow(), d.theme.motion.content_in()),
            None => self.stage.halo.hide(d.theme.motion.content_out()),
        }
    }
    fn in_cart(&self, p: &std::path::Path) -> bool {
        self.cart.iter().any(|c| p.starts_with(&c.path))
    }
    /// Separa ou solta. Nada sai do lugar aqui.
    fn toss(&mut self, d: &mut Desk<Self>, v: Vec<(PathBuf, u64)>) {
        if v.iter().all(|x| self.cart.iter().any(|c| c.path == x.0)) {
            self.cart.retain(|c| !v.iter().any(|x| x.0 == c.path));
        } else {
            for (path, size) in v {
                if let Some(why) = self.guard.why(&path).map(lang::t) {
                    d.say(why);
                } else if self.in_cart(&path) {
                    d.say(tr!("Já vai junto com a pasta em que está"));
                } else {
                    self.cart.retain(|c| !c.path.starts_with(&path));
                    self.cart.push(Cut { path, size });
                }
            }
        }
        if self.cart.is_empty() && self.rows == Rows::Cart {
            self.rows = Rows::Folder;
            self.fill();
        }
        d.paint();
    }
    fn toss_at(&mut self, d: &mut Desk<Self>, a: At) {
        let Some(s) = self.scan.clone() else { return };
        if matches!(a, At::Small(_)) {
            return d.say(tr!("Entre na pasta para escolher arquivos pequenos"));
        }
        let x = {
            let t = s.tree();
            (t.path(a), t.size(a))
        };
        self.toss(d, vec![x]);
    }
    fn finish(&mut self) {
        let Some(s) = &self.scan else { return };
        self.tips = clean::tips(&s.tree(), &self.guard, LEAST);
        self.fill();
    }
    fn sub(&self, d: &mut Desk<Self>) {
        let Some(s) = &self.scan else { return };
        let t = s.tree();
        let r = &t.dirs[0];
        d.sub = if s.done() {
            let shut = match t.denied {
                0 => String::new(),
                1 => tr!(" · 1 pasta que o Windows não deixa ler").into(),
                n => tr!(" · {} pastas que o Windows não deixa ler", count(n as u64)),
            };
            tr!("{} em {}{}", files::size(r.size), things(r.count), shut)
        } else {
            tr!("Lendo… {} em {}", files::size(r.size), things(r.count))
        };
    }
    fn open_menu(&mut self, d: &mut Desk<Self>, a: At, at: (f32, f32)) -> Result<()> {
        let Some(s) = self.scan.clone() else { return Ok(()) };
        self.target = Some(a);
        let p = s.tree().path(a);
        let item = |icon, text, on, red, act| Row::Item(Item { icon, text, keys: "", on, red, act });
        let mut v = vec![];
        match a {
            At::Dir(i) => {
                v.push(item('\u{E838}', tr!("Entrar"), i != self.here, false, Act::Enter));
                v.push(item('\u{E8B7}', tr!("Abrir a pasta"), true, false, Act::Open));
            }
            At::File(..) => {
                v.push(item('\u{E8E5}', tr!("Abrir"), true, false, Act::Open));
                v.push(item('\u{E8B7}', tr!("Mostrar na pasta"), true, false, Act::Reveal));
            }
            At::Small(_) => v.push(item('\u{E8B7}', tr!("Abrir a pasta"), true, false, Act::Open)),
        }
        if !matches!(a, At::Small(_)) {
            v.push(Row::Line);
            let has = self.cart.iter().any(|c| c.path == p);
            v.push(item(if has { '\u{E711}' } else { '\u{E74D}' }, if has { tr!("Soltar") } else { tr!("Separar para apagar") }, true, false, Act::PutThis));
        }
        d.menu(at, &v)
    }
    fn throw(&mut self, d: &mut Desk<Self>) -> Result<()> {
        let v: Vec<PathBuf> = self.cart.iter().map(|c| c.path.clone()).collect();
        d.modal(
            move |h| {
                if ops::pretend() {
                    // As versões de teste só apagam o que elas mesmas criaram.
                    let mine = std::env::temp_dir();
                    for p in v.iter().filter(|p| p.starts_with(&mine) && p.to_string_lossy().contains("smooth-disk-")) {
                        let _ = if p.is_dir() { std::fs::remove_dir_all(p) } else { std::fs::remove_file(p) };
                    }
                    return Ok(true);
                }
                ops::run(&Op::Recycle(v), h.0 as isize, false)
            },
            |s, d, r| {
                let (mut gone, mut size) = (0, 0);
                if let Some(scan) = s.scan.clone() {
                    let mut t = scan.tree();
                    s.cart.retain(|c| {
                        if ops::exists(&c.path) {
                            return true;
                        }
                        (gone, size) = (gone + 1, size + c.size);
                        if let Some(a) = t.find(&c.path) {
                            t.forget(a);
                        }
                        false
                    });
                }
                match r {
                    Err(e) => d.say(tr!("Não deu para apagar: {}", e.message())),
                    Ok(_) if gone == 0 => d.say(tr!("Nada saiu do lugar")),
                    Ok(_) if s.cart.is_empty() => d.say(tr!("{} na Lixeira; o espaço volta quando ela for esvaziada", files::size(size))),
                    Ok(_) => d.say(tr!("{} na Lixeira; o que ficou está em uso", files::size(size))),
                }
                if s.cart.is_empty() && s.rows == Rows::Cart {
                    s.rows = Rows::Folder;
                }
                // A pasta à vista pode ter ido junto.
                if s.scan.as_ref().is_some_and(|x| s.here != 0 && x.tree().dirs[s.here as usize].name.is_empty()) {
                    s.here = 0;
                }
                s.hover = None;
                s.look(d);
                s.finish();
                s.show(d, None)
            },
        );
        Ok(())
    }
    fn foot(&self, size: (f32, f32)) -> Rect {
        let a = area(size);
        rect(a.x, a.bottom() + 8.0, a.w, FOOT - 8.0 - PAD)
    }
    fn draw_start(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        let (w, _) = ui.size;
        let wide = (w - PAD * 2.0).min(900.0);
        let x = (w - wide) / 2.0;
        let mut y = BAR + 10.0;
        p.text(tr!("Discos"), rect(x + 4.0, y, wide, 24.0), style(16.0, 650, pal.text, Align::Left));
        y += 32.0;
        let n = ((wide / 300.0) as usize).max(1);
        for (i, v) in self.drives.iter().enumerate() {
            let c = rect(x, y, wide, 96.0).columns(n, 12.0)[i % n].offset(0.0, (i / n) as f32 * 108.0);
            ui.card(p, c);
            let used = v.room.map_or(0.0, |(f, t)| 1.0 - f as f32 / t as f32);
            let tone = if used > 0.92 { pal.bad } else if used > 0.8 { pal.warn } else { pal.accent };
            p.ring(c.x + 50.0, c.cy(), 29.0, 7.0, used, tone, pal.track);
            p.text(&format!("{:.0}%", used * 100.0), rect(c.x + 20.0, c.y, 60.0, c.h), style(13.0, 650, pal.text, Align::Center));
            p.text(&v.name, rect(c.x + 98.0, c.y + 26.0, c.w - 110.0, 22.0), style(14.5, 600, pal.text, Align::Left));
            let s = v.room.map_or(tr!("Sem resposta").into(), |(f, t)| tr!("{} livres de {}", files::size(f), files::size(t)));
            p.text(&s, rect(c.x + 98.0, c.y + 48.0, c.w - 110.0, 18.0), style(12.0, 450, pal.dim, Align::Left));
            ui.round(c, 16.0, Act::Drive(i));
        }
        y += self.drives.len().div_ceil(n).max(1) as f32 * 108.0 + 14.0;
        p.text(tr!("Pastas"), rect(x + 4.0, y, wide, 24.0), style(16.0, 650, pal.text, Align::Left));
        y += 32.0;
        let n = ((wide / 200.0) as usize).max(1);
        for i in 0..=self.places.len() {
            let c = rect(x, y, wide, 54.0).columns(n, 12.0)[i % n].offset(0.0, (i / n) as f32 * 66.0);
            ui.card(p, c);
            let (icon, name, act) = self.places.get(i).map_or(('\u{E712}', tr!("Escolher outra…"), Act::Choose), |v| (v.icon, &*v.name, Act::Place(i)));
            p.icon(icon, rect(c.x + 12.0, c.y, 30.0, c.h), 16.0, pal.accent);
            p.text(name, rect(c.x + 50.0, c.y, c.w - 60.0, c.h), style(13.5, 550, pal.text, Align::Left));
            ui.round(c, 16.0, act);
        }
    }
    fn draw_crumbs(&self, p: &Painter, ui: &mut Ui<Act>, t: &Tree) {
        let pal = ui.pal;
        let a = area(ui.size);
        ui.icon(p, rect(a.x, BAR, 32.0, 32.0), '\u{E72B}', false, tr!("Voltar"), Act::Up);
        let mut v = vec![self.here];
        while *v.last().unwrap() != 0 {
            v.push(t.dirs[*v.last().unwrap() as usize].up);
        }
        v.reverse();
        let long = |i: u32| (p.measure(&name_of(t, At::Dir(i)), 13.0, 650).ceil() + 20.0).min(240.0);
        let size = files::size(t.dirs[self.here as usize].size);
        let own = p.measure(&size, 13.0, 500) + 14.0;
        let room = a.w - 38.0 - own;
        // Sem lugar para todas, somem as do meio.
        let mut from = 0;
        while from + 1 < v.len() && v[from..].iter().map(|i| long(*i) + 14.0).sum::<f32>() > room {
            from += 1;
        }
        let mut x = a.x + 38.0;
        for (n, i) in v.iter().enumerate().skip(from) {
            if n > from {
                p.icon('\u{E76C}', rect(x, BAR, 14.0, 32.0), 8.0, pal.faint);
                x += 14.0;
            }
            let last = n + 1 == v.len();
            let w = long(*i).min((a.right() - own - x).max(20.0));
            let r = rect(x, BAR + 1.0, w, 30.0);
            p.text(&name_of(t, At::Dir(*i)), r.inset(9.0, 0.0), style(13.0, if last { 650 } else { 500 }, if last { pal.text } else { pal.dim }, Align::Left));
            if !last {
                ui.hit(r, Act::Crumb(*i));
            }
            x += w;
        }
        p.text(&size, rect(a.right() - own, BAR, own, 32.0), style(13.0, 500, pal.dim, Align::Right));
    }
    fn draw_foot(&self, p: &Painter, ui: &mut Ui<Act>, t: &Tree) {
        let pal = ui.pal;
        let f = self.foot(ui.size);
        if !self.cart.is_empty() {
            let sum: u64 = self.cart.iter().map(|c| c.size).sum();
            p.fill(f, 13.0, pal.accent.alpha(0.16));
            let n = self.cart.len();
            let what = match (n == 1, f.w < 560.0) {
                (true, false) => tr!("item separado"),
                (false, false) => tr!("itens separados"),
                (true, true) => tr!("item"),
                (false, true) => tr!("itens"),
            };
            p.text(&format!("{n} {what}  ·  {}", files::size(sum)), rect(f.x + 16.0, f.y, f.w - 306.0, f.h), style(13.5, 600, pal.text, Align::Left));
            ui.button(p, rect(f.right() - 196.0, f.y + 5.0, 190.0, f.h - 10.0), tr!("Mandar para a Lixeira"), Tone::Accent, Act::Throw);
            ui.button(p, rect(f.right() - 284.0, f.y + 5.0, 80.0, f.h - 10.0), tr!("Soltar"), Tone::Plain, Act::Loose);
            return;
        }
        if let Some(a) = self.hover {
            let full = t.path(a).to_string_lossy().into_owned();
            p.text(&format!("{}  ·  {}", name_of(t, a), files::size(t.size(a))), rect(f.x + 6.0, f.y + 2.0, f.w - 12.0, 20.0), style(13.0, 600, pal.text, Align::Left));
            p.text(&full, rect(f.x + 6.0, f.y + 21.0, f.w - 12.0, 17.0), style(11.5, 400, pal.dim, Align::Left));
            return;
        }
        // De que é feito o que está à vista.
        let k = &t.dirs[self.here as usize].kinds;
        let sum = k.iter().sum::<u64>().max(1) as f32;
        let mut v: Vec<usize> = (0..8).filter(|i| k[*i] > 0).collect();
        v.sort_by_key(|i| std::cmp::Reverse(k[*i]));
        let mut x = f.x;
        for (n, i) in v.iter().enumerate() {
            let w = k[*i] as f32 / sum * f.w;
            let last = n + 1 == v.len();
            if w > 1.5 {
                p.fill(rect(x, f.y + 2.0, if last { w } else { w - 1.5 }, 8.0), 3.0, paint_of(KINDS[*i].0, pal.dark));
            }
            x += w;
        }
        let mut x = f.x + 4.0;
        for i in v {
            let s = format!("{} {}", lang::t(KINDS[i].1), files::size(k[i]));
            let w = p.measure(&s, 11.5, 500) + 34.0;
            if x + w > f.right() + 14.0 {
                break;
            }
            p.circle(x + 4.0, f.y + 27.0, 4.0, paint_of(KINDS[i].0, pal.dark));
            p.text(&s, rect(x + 13.0, f.y + 17.0, w, 20.0), style(11.5, 500, pal.dim, Align::Left));
            x += w;
        }
    }
}

/// Em que pasta está, contando a partir da que foi lida.
fn near(p: &std::path::Path, root: &std::path::Path) -> String {
    let up = p.parent().unwrap_or(p);
    match up.strip_prefix(root) {
        Ok(r) if !r.as_os_str().is_empty() => r.to_string_lossy().into_owned(),
        Ok(_) => root.file_name().unwrap_or(root.as_os_str()).to_string_lossy().into_owned(),
        _ => up.to_string_lossy().into_owned(),
    }
}
/// Uma linha da lista: o que é igual em todas.
fn line(p: &Painter, ui: &Ui<Act>, r: Rect, icon: (char, Color), name: &str, sub: &str, size: u64, share: Option<f32>) {
    let pal = ui.pal;
    p.icon(icon.0, rect(r.x + 8.0, r.y, 26.0, r.h), 15.0, icon.1);
    let s = files::size(size);
    let w = p.measure(&s, 12.5, 600) + 6.0;
    let right = r.right() - 40.0;
    p.text(name, rect(r.x + 42.0, r.y + 6.0, right - w - r.x - 48.0, 18.0), style(12.5, 550, pal.text, Align::Left));
    p.text(&s, rect(right - w, r.y + 6.0, w, 18.0), style(12.5, 600, pal.text, Align::Right));
    if let Some(v) = share {
        let b = rect(r.x + 42.0, r.y + 30.0, right - r.x - 42.0, 4.0);
        p.fill(b, 2.0, pal.track);
        p.fill(rect(b.x, b.y, (b.w * v).max(4.0), b.h), 2.0, icon.1);
    } else {
        p.text(sub, rect(r.x + 42.0, r.y + 23.0, right - r.x - 42.0, 16.0), style(11.0, 400, pal.dim, Align::Left));
    }
}

impl Program for Disk {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothDisk", name: "Disco", folder: "Smooth Disk", icon: '\u{EDA2}', size: (1120.0, 740.0), min: (820.0, 520.0) };

    fn new(d: &mut Desk<Self>) -> Result<Self> {
        let (tx, found) = channel();
        let mut s = Disk {
            guard: Guard::new(),
            places: files::places(),
            drives: vec![],
            bin: (0, 0),
            scan: None,
            over: false,
            here: 0,
            rows: Rows::Folder,
            list: vec![],
            blocks: vec![],
            hover: None,
            cart: vec![],
            tips: vec![],
            target: None,
            stage: stage(d)?,
            shown: false,
            k: d.k,
            tx,
            found,
        };
        d.free = 80.0;
        s.look(d);
        if let Some(p) = std::env::args_os().nth(1).map(|p| PathBuf::from(p.to_string_lossy().replace('/', "\\"))).filter(|p| p.is_dir()) {
            s.begin(d, p)?;
        }
        Ok(s)
    }
    fn closing(&mut self, _: &mut Desk<Self>) -> bool {
        if let Some(s) = &self.scan {
            s.stop();
        }
        true
    }
    fn placed(&mut self, d: &mut Desk<Self>, fresh: bool) -> Result<()> {
        if fresh {
            self.stage = stage(d)?;
            self.shown = false;
        }
        self.hover = None;
        self.stage.halo.hide(Duration::ZERO)?;
        self.show(d, None)
    }

    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let Some(s) = self.scan.clone() else { return self.draw_start(p, ui) };
        let pal = ui.pal;
        ui.icon(p, rect(ui.bar.right() - 34.0, 11.0, 34.0, 34.0), '\u{E72C}', false, tr!("Ler de novo (F5)"), Act::Again);
        ui.icon(p, rect(ui.bar.right() - 72.0, 11.0, 34.0, 34.0), '\u{E80F}', false, tr!("Discos e pastas"), Act::Home);
        let t = s.tree();
        self.draw_crumbs(p, ui, &t);
        self.draw_foot(p, ui, &t);
        let a = area(ui.size);
        p.stroke(a, 12.0, 1.0, pal.line);
        if self.blocks.is_empty() {
            let s = if s.done() { tr!("Nada ocupa espaço aqui") } else { tr!("Lendo…") };
            p.text(s, a, style(15.0, 550, pal.dim, Align::Center));
        }
        let c = rect(a.right() + PAD, BAR, SIDE, 34.0);
        let mut v = vec![(tr!("Aqui"), Act::Show(Rows::Folder)), (tr!("Maiores"), Act::Show(Rows::Biggest)), (tr!("Limpeza"), Act::Show(Rows::Clean))];
        let n = tr!("Separados ({})", self.cart.len());
        if !self.cart.is_empty() {
            v.push((&n, Act::Show(Rows::Cart)));
        }
        ui.choice(p, c, &v, v.iter().position(|x| x.1 == Act::Show(self.rows)).unwrap_or(0));
        let b = rect(c.x, c.bottom() + 6.0, SIDE, ui.size.1 - c.bottom() - 6.0 - PAD);
        if self.rows == Rows::Clean && self.tips.is_empty() && self.bin.0 == 0 {
            p.text(if s.done() { tr!("Nada sobrando por aqui") } else { tr!("Quando a leitura terminar, as sugestões aparecem aqui") }, rect(b.x, b.y + 30.0, b.w, 20.0), style(12.5, 500, pal.dim, Align::Center));
        }
    }
    fn body(&mut self, size: (f32, f32)) -> Option<(Rect, f32)> {
        self.scan.as_ref()?;
        let a = area(size);
        let y = BAR + 42.0;
        let n = match self.rows {
            Rows::Clean => self.tips.len() + (self.bin.0 > 0) as usize,
            Rows::Cart => self.cart.len(),
            _ => self.list.len(),
        };
        (n > 0).then_some((rect(a.right() + PAD, y, SIDE, size.1 - y - PAD), n as f32 * ROW))
    }
    fn draw_body(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let Some(s) = self.scan.clone() else { return };
        let pal = ui.pal;
        let w = ui.size.0 - 9.0;
        let at = |i: usize| rect(0.0, i as f32 * ROW, w, ROW - 3.0);
        let side = |r: Rect| rect(r.right() - 36.0, r.cy() - 16.0, 32.0, 32.0);
        let mark = |p: &Painter, ui: &mut Ui<Act>, r: Rect, on: bool, a: Act| {
            let q = side(r);
            if on {
                p.circle(q.cx(), q.cy(), 10.0, pal.accent);
                p.icon('\u{E73E}', q, 10.0, pal.on_accent);
            } else {
                p.oval(rect(q.cx() - 9.5, q.cy() - 9.5, 19.0, 19.0), 1.3, pal.faint);
            }
            ui.push_tip(q, a, if on { tr!("Soltar") } else { tr!("Separar para apagar") });
        };
        let t = s.tree();
        match self.rows {
            Rows::Folder | Rows::Biggest => {
                let most = self.list.first().map_or(1, |a| t.size(*a)).max(1) as f32;
                for (i, a) in self.list.iter().enumerate() {
                    let r = at(i);
                    if !p.sees(r) {
                        continue;
                    }
                    let size = t.size(*a);
                    let (icon, tone) = match a {
                        At::Dir(k) => ('\u{E8B7}', main_kind(&t.dirs[*k as usize].kinds)),
                        At::File(..) => ('\u{E8A5}', Kind::of(&name_of(&t, *a))),
                        At::Small(_) => ('\u{E8C8}', Kind::Other),
                    };
                    let tone = paint_of(tone, pal.dark).mix(if pal.dark { Color::WHITE } else { Color::BLACK }, if pal.dark { 0.18 } else { 0.22 });
                    ui.round(r, 11.0, Act::Line(i));
                    if self.rows == Rows::Folder {
                        line(p, ui, r, (icon, tone), &name_of(&t, *a), "", size, Some(size as f32 / most));
                    } else {
                        let of = t.path(*a);
                        line(p, ui, r, (icon, tone), &name_of(&t, *a), &near(&of, &t.root), size, None);
                    }
                    if !matches!(a, At::Small(_)) {
                        let on = !self.cart.is_empty() && self.in_cart(&t.path(*a));
                        mark(p, ui, r, on, Act::Put(i));
                    }
                }
            }
            Rows::Clean => {
                let first = (self.bin.0 > 0) as usize;
                if first == 1 {
                    let r = at(0);
                    ui.round(r, 11.0, Act::Empty);
                    line(p, ui, r, ('\u{E74D}', pal.accent), tr!("Esvaziar a Lixeira"), &tr!("{} · o Windows pergunta antes", if self.bin.0 == 1 { tr!("1 item").into() } else { tr!("{} itens", count(self.bin.0)) }), self.bin.1, None);
                    p.icon('\u{E76C}', side(r), 11.0, pal.dim);
                }
                for (i, x) in self.tips.iter().enumerate() {
                    let r = at(i + first);
                    if p.sees(r) {
                        ui.round(r, 11.0, Act::Advice(i));
                        line(p, ui, r, (x.icon, pal.accent), &x.name, &x.about, x.size, None);
                        let on = x.paths.iter().all(|p| self.in_cart(p));
                        mark(p, ui, r, on, Act::Advice(i));
                    }
                }
            }
            Rows::Cart => {
                for (i, c) in self.cart.iter().enumerate() {
                    let r = at(i);
                    if p.sees(r) {
                        let up = near(&c.path, &t.root);
                        ui.round(r, 11.0, Act::Line(i));
                        line(p, ui, r, ('\u{E74D}', pal.accent), &c.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), &up, c.size, None);
                        mark(p, ui, r, true, Act::Put(i));
                    }
                }
            }
        }
    }

    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        match a {
            Act::Drive(i) => {
                let p = self.drives[i].path.clone();
                self.begin(d, p)
            }
            Act::Place(i) => {
                let p = self.places[i].path.clone();
                self.begin(d, p)
            }
            Act::Choose => {
                d.modal(pick::dir, |s, d, p| p.map_or(Ok(()), |p| s.begin(d, p)));
                Ok(())
            }
            Act::Home => self.leave(d),
            Act::Again => {
                let Some(s) = &self.scan else { return Ok(()) };
                let p = s.tree().root.clone();
                self.begin(d, p)
            }
            Act::Up => {
                if self.here == 0 {
                    return self.leave(d);
                }
                let up = self.scan.as_ref().map_or(0, |s| s.tree().dirs[self.here as usize].up);
                self.enter(d, up)
            }
            Act::Crumb(i) => self.enter(d, i),
            Act::Show(r) => {
                self.rows = r;
                self.fill();
                d.scroll_to(0.0, None)
            }
            Act::Line(i) if self.rows == Rows::Cart => {
                let p = self.cart[i].path.clone();
                match self.scan.as_ref().and_then(|s| s.tree().find(&p)) {
                    Some(At::Dir(k)) => self.enter(d, k),
                    Some(At::File(k, _)) => self.enter(d, k),
                    _ => Ok(()),
                }
            }
            Act::Line(i) => match self.list[i] {
                At::Dir(k) => self.enter(d, k),
                At::File(k, _) if self.rows == Rows::Biggest && k != self.here => self.enter(d, k),
                a => {
                    let at = d.mouse.unwrap_or_default();
                    self.open_menu(d, a, at)
                }
            },
            Act::Put(i) if self.rows == Rows::Cart => {
                let c = &self.cart[i];
                let v = vec![(c.path.clone(), c.size)];
                self.toss(d, v);
                Ok(())
            }
            Act::Put(i) => {
                self.toss_at(d, self.list[i]);
                Ok(())
            }
            Act::Advice(i) => {
                let Some(s) = self.scan.clone() else { return Ok(()) };
                let v = {
                    let t = s.tree();
                    self.tips[i].paths.iter().map(|p| (p.clone(), t.find(p).map_or(0, |a| t.size(a)))).collect()
                };
                self.toss(d, v);
                Ok(())
            }
            Act::Empty => {
                d.modal(
                    |h| {
                        if !ops::pretend() {
                            // Sem opções: o Windows mostra a pergunta dele antes de apagar de vez.
                            let _ = unsafe { SHEmptyRecycleBinW(Some(h), PCWSTR::null(), 0) };
                        }
                    },
                    |s, d, _| {
                        s.look(d);
                        Ok(())
                    },
                );
                Ok(())
            }
            Act::Loose => {
                self.cart.clear();
                if self.rows == Rows::Cart {
                    self.rows = Rows::Folder;
                    self.fill();
                }
                Ok(())
            }
            Act::Throw => {
                let sum: u64 = self.cart.iter().map(|c| c.size).sum();
                let n = self.cart.len();
                let mut s: Vec<String> = self.cart.iter().take(5).map(|c| c.path.to_string_lossy().into_owned()).collect();
                if n > 5 {
                    s.push(tr!("e mais {}", n - 5));
                }
                let mine = std::env::temp_dir();
                if self.cart.iter().any(|c| !c.path.starts_with(&mine) && c.path.iter().any(|x| x.eq_ignore_ascii_case("AppData"))) {
                    s.push(tr!("\nAlgum destes é de um programa: feche-o antes, e ele pode perder ajustes.").into());
                }
                let title = tr!("Mandar {} para a Lixeira? ({})", if n == 1 { tr!("1 item").into() } else { tr!("{} itens", n) }, files::size(sum));
                d.ask(title, s.join("\n"), vec![Reply { text: tr!("Mandar para a Lixeira"), tone: Tone::Accent, act: Some(Act::ThrowYes) }, Reply { text: tr!("Cancelar"), tone: Tone::Plain, act: None }])
            }
            Act::ThrowYes => self.throw(d),
            Act::Enter => match self.target {
                Some(At::Dir(k)) => self.enter(d, k),
                _ => Ok(()),
            },
            Act::Open | Act::Reveal => {
                let (Some(s), Some(t)) = (self.scan.clone(), self.target) else { return Ok(()) };
                let p = s.tree().path(t);
                if a == Act::Reveal {
                    if !cfg!(debug_assertions) {
                        ops::reveal(&p);
                    }
                    return Ok(());
                }
                if !cfg!(debug_assertions) && !files::open(&p) {
                    d.say(tr!("O Windows não abriu isto"));
                }
                Ok(())
            }
            Act::PutThis => {
                if let Some(t) = self.target {
                    self.toss_at(d, t);
                }
                Ok(())
            }
        }
    }
    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        let k = d.k;
        match e {
            Ev::Move(..) | Ev::Leave => self.point(d),
            Ev::Up(x, y) => {
                let at = (x as f32 / k, y as f32 / k);
                match self.block(d, at.0, at.1).map(|b| (b.top, b.at)) {
                    Some((At::Dir(i), _)) => self.enter(d, i),
                    Some((_, a)) => self.open_menu(d, a, at),
                    None => Ok(()),
                }
            }
            Ev::Menu(x, y) => {
                let at = (x as f32 / k, y as f32 / k);
                if let Some(a) = self.block(d, at.0, at.1).map(|b| b.at) {
                    return self.open_menu(d, a, at);
                }
                let r = self.body(d.size).map(|b| b.0).filter(|r| r.contains(at.0, at.1) && matches!(self.rows, Rows::Folder | Rows::Biggest));
                match r.and_then(|r| self.list.get(((at.1 - r.y + d.unrolled()) / ROW) as usize)) {
                    Some(a) => self.open_menu(d, *a, at),
                    None => Ok(()),
                }
            }
            Ev::Side(true) => self.act(d, Act::Up),
            Ev::Timer(TICK) => {
                // O fim chega por `Wake`; aqui é só o que já se sabe.
                if self.scan.as_ref().is_some_and(|s| !s.done()) && win::seen(d.hwnd) {
                    self.sub(d);
                    self.fill();
                    self.hover = None;
                    self.stage.halo.hide(Duration::ZERO)?;
                    self.show(d, None)?;
                }
                Ok(())
            }
            Ev::Wake => {
                while let Ok(f) = self.found.try_recv() {
                    match f {
                        Found::Drives(v) => self.drives = v,
                        Found::Bin(b) => self.bin = b,
                    }
                }
                if !self.over && self.scan.as_ref().is_some_and(|s| s.done()) {
                    self.over = true;
                    d.stop(TICK);
                    self.finish();
                    self.show(d, None)?;
                }
                self.sub(d);
                d.paint();
                Ok(())
            }
            Ev::Key(c) => match VIRTUAL_KEY(c) {
                VK_BACK | VK_ESCAPE if self.scan.is_some() => self.act(d, Act::Up),
                VK_LEFT if win::held(VK_MENU) && self.scan.is_some() => self.act(d, Act::Up),
                VK_F5 => self.act(d, Act::Again),
                VK_DELETE if !self.cart.is_empty() => self.act(d, Act::Throw),
                VK_DELETE => {
                    if let Some(a) = self.hover {
                        self.toss_at(d, a);
                    }
                    Ok(())
                }
                _ => Ok(()),
            },
            _ => Ok(()),
        }
    }
}

fn main() {
    shell::run::<Disk>();
}
