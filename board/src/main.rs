//! Quadro branco sem fim: caneta, formas, notas e textos, guardados sozinhos.
#![windows_subsystem = "windows"]
mod sheet;

use sheet::{around, tint, Kind, Shape, Sheet, Words, AUTO, LEAST, MOST};
use smooth_base::field::{Did, Field};
use smooth_base::ink::{Stroke, Tool};
use smooth_base::pic::{self, Image};
use smooth_base::shell::{self, About, Desk, Program, Reply, Tone, Ui, BAR, MINE, PAD};
use smooth_base::win::{self, Ev};
use smooth_base::{lock, ops, pick, style, tr};
use smooth_compose::painter::Para;
use smooth_compose::{Align, Painter};
use smooth_shapes::color::{rgb, Color, Palette};
use smooth_shapes::{rect, Rect};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Instant;
use windows::core::Result;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

type At = (f32, f32);
#[derive(Clone, Copy, PartialEq, Debug)]
enum Kit {
    Pick,
    Hand,
    Pen,
    Marker,
    Eraser,
    Line,
    Arrow,
    Box,
    Oval,
    Text,
    Note,
}
#[derive(Clone, Copy, PartialEq)]
enum Act {
    Sheet,
    Kit(Kit),
    Col(usize),
    Size(usize),
    Fill,
    Undo,
    Redo,
    Zoom(f32),
    Fit,
    Whole,
    Save,
    Copy,
    Panel,
    Blank,
    New,
    Go(usize),
    Name,
    Field,
    Drop(usize),
    Dropped(usize),
    Shut,
}
enum Pull {
    Idle,
    Pan(At),
    Ink(Stroke),
    Rub(At),
    Box(At, At),
    Move(At, Vec<Rc<Shape>>),
    Grow(At, f32, Vec<Rc<Shape>>),
    Mark,
    Put(bool),
}
const SAVE: usize = MINE;
const COLS: [u32; 9] = [AUTO, 0xe5484d, 0xf2802e, 0xeec23a, 0x3fa66b, 0x39a0b5, 0x4f86ea, 0x9368ea, 0xd6609b];
/// Espessura da caneta e tamanho do texto, do menor ao maior.
const SIZES: [(f32, f32); 3] = [(2.5, 16.0), (5.0, 24.0), (11.0, 42.0)];
const EXT: &str = "quadro";

struct Board {
    sheet: Sheet,
    dir: PathBuf,
    name: String,
    names: Vec<String>,
    kit: Kit,
    col: usize,
    size: usize,
    fill: bool,
    sel: Vec<usize>,
    pull: Option<Pull>,
    /// O texto que se escreve agora, e em qual peça.
    edit: Option<(usize, Field)>,
    /// O último toque, para saber quando foram dois.
    tap: Option<(Instant, At)>,
    panel: bool,
    naming: Option<Field>,
    left: f32,
    held: Vec<Shape>,
    turn: u32,
    dirty: bool,
    demo: bool,
    leave: bool,
}
fn kits() -> [(Kit, &'static str); 11] {
    [
        (Kit::Pick, tr!("Escolher (V)")),
        (Kit::Hand, tr!("Mover o quadro (H ou espaço)")),
        (Kit::Pen, tr!("Caneta (P)")),
        (Kit::Marker, tr!("Marca-texto (M)")),
        (Kit::Eraser, tr!("Borracha (E)")),
        (Kit::Line, tr!("Linha (L)")),
        (Kit::Arrow, tr!("Seta (A)")),
        (Kit::Box, tr!("Retângulo (R)")),
        (Kit::Oval, tr!("Círculo (O)")),
        (Kit::Text, tr!("Texto (T)")),
        (Kit::Note, tr!("Nota (N)")),
    ]
}
fn face(p: &Painter, k: Kit, r: Rect, c: Color) {
    let l = |v: &[At]| p.line(&v.iter().map(|q| (r.cx() + q.0, r.cy() + q.1)).collect::<Vec<_>>(), 1.5, c);
    match k {
        Kit::Pick => p.icon('\u{E8B0}', r, 15.0, c),
        Kit::Hand => p.icon('\u{E7C2}', r, 15.0, c),
        Kit::Pen => p.icon('\u{E76D}', r, 15.0, c),
        Kit::Marker => p.icon('\u{E7E6}', r, 15.0, c),
        Kit::Eraser => p.icon('\u{E75C}', r, 15.0, c),
        Kit::Text => p.icon('\u{E8D2}', r, 15.0, c),
        Kit::Note => p.icon('\u{E70B}', r, 15.0, c),
        Kit::Line => l(&[(-6.0, 6.0), (6.0, -6.0)]),
        Kit::Arrow => {
            l(&[(-6.0, 6.0), (6.0, -6.0)]);
            l(&[(-2.0, -6.0), (6.0, -6.0), (6.0, 2.0)]);
        }
        Kit::Box => p.stroke(r.center(15.0, 14.0), 3.0, 1.5, c),
        Kit::Oval => p.oval(r.center(15.0, 15.0), 1.5, c),
    }
}
fn area(size: At) -> Rect {
    rect(PAD, BAR, size.0 - 2.0 * PAD, size.1 - BAR - PAD)
}
/// O texto conta por letra; o desenho, por unidade UTF-16.
fn units(s: &str, chars: usize) -> usize {
    s.chars().take(chars).map(char::len_utf16).sum()
}
fn chars(s: &str, units: usize) -> usize {
    let mut n = 0;
    s.chars().take_while(|c| { n += c.len_utf16(); n <= units }).count()
}
/// Começo e fim da linha em que o cursor está.
fn row(t: &[char], at: usize) -> (usize, usize) {
    let a = t[..at].iter().rposition(|c| *c == '\n').map_or(0, |i| i + 1);
    (a, t[at..].iter().position(|c| *c == '\n').map_or(t.len(), |i| at + i))
}
impl Board {
    fn o(&self, size: At) -> At {
        let (r, s) = (area(size), &self.sheet);
        (r.x - s.pan.0 * s.zoom, r.y - s.pan.1 * s.zoom)
    }
    fn to(&self, size: At, at: At) -> At {
        let (o, z) = (self.o(size), self.sheet.zoom);
        ((at.0 - o.0) / z, (at.1 - o.1) / z)
    }
    /// Amplia sem tirar do lugar o ponto `at` da tela.
    fn zoom(&mut self, size: At, at: At, z: f32) {
        let w = self.to(size, at);
        self.sheet.zoom = z.clamp(LEAST, MOST);
        let r = area(size);
        self.sheet.pan = (w.0 - (at.0 - r.x) / self.sheet.zoom, w.1 - (at.1 - r.y) / self.sheet.zoom);
    }
    fn fit(&mut self, size: At) {
        let r = area(size).inset(70.0, 70.0);
        match around(self.sheet.all.iter().map(|s| &**s)) {
            Some(b) => {
                let z = (r.w / b.w.max(1.0)).min(r.h / b.h.max(1.0)).clamp(LEAST, 1.5);
                self.sheet.zoom = z;
                let a = area(size);
                self.sheet.pan = (b.cx() - a.w / 2.0 / z, b.cy() - a.h / 2.0 / z);
            }
            None => (self.sheet.zoom, self.sheet.pan) = (1.0, (0.0, 0.0)),
        }
    }
    fn path(&self, name: &str) -> PathBuf {
        self.dir.join(format!("{name}.{EXT}"))
    }
    fn scan(&mut self) {
        let mut v: Vec<(std::time::SystemTime, String)> = std::fs::read_dir(&self.dir).into_iter().flatten().flatten().filter(|e| e.path().extension().is_some_and(|x| x == EXT)).filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path().file_stem()?.to_string_lossy().into_owned()))).collect();
        v.sort_by(|a, b| b.0.cmp(&a.0));
        self.names = v.into_iter().map(|x| x.1).filter(|n| *n != self.name).collect();
        self.names.insert(0, self.name.clone());
        if self.demo {
            self.names = vec![self.name.clone(), tr!("Reforma da casa").into(), tr!("Viagem").into()];
        }
    }
    fn save(&mut self) -> bool {
        let p = self.path(&self.name);
        if self.demo || self.sheet.all.is_empty() && !p.exists() {
            return true;
        }
        let ok = lock::swap(&p, self.sheet.write().as_bytes());
        self.dirty &= !ok;
        ok
    }
    fn open(&mut self, d: &Desk<Self>, name: &str) -> bool {
        let Some(mut s) = std::fs::read(self.path(name)).ok().and_then(|b| Sheet::read(&String::from_utf8_lossy(&b))) else { return false };
        for x in &mut s.all {
            if let Kind::Words(w) = &mut Rc::make_mut(x).kind {
                w.fit(&d.gfx.shared);
            }
        }
        self.name = name.into();
        self.put(s);
        true
    }
    fn put(&mut self, s: Sheet) {
        self.sheet = s;
        self.sel.clear();
        (self.edit, self.pull, self.dirty) = (None, None, false);
    }
    fn fresh(&mut self) {
        // Um quadro que ainda não foi para o disco também ocupa o nome.
        self.name = ops::free(&self.dir, tr!("Quadro"), &format!(".{EXT}")).file_stem().map_or("Quadro".into(), |s| s.to_string_lossy().into_owned());
        self.put(Sheet::new());
    }
    fn changed(&mut self, d: &Desk<Self>) {
        self.dirty = true;
        d.timer(SAVE, 700);
    }
    fn words(&mut self, i: usize) -> Option<&mut Words> {
        match &mut Rc::make_mut(self.sheet.all.get_mut(i)?).kind {
            Kind::Words(w) => Some(w),
            _ => None,
        }
    }
    fn write(&mut self, d: &Desk<Self>, i: usize, all: bool) {
        self.done(d);
        self.sheet.mark();
        let Some(w) = self.words(i) else { return };
        let mut f = Field::new(&w.text);
        if all {
            f.mark_all();
        }
        self.sel.clear();
        self.edit = Some((i, f));
    }
    /// Passa para a peça o que está no campo.
    fn typed(&mut self, d: &Desk<Self>) {
        let Some((i, t)) = self.edit.as_ref().map(|e| (e.0, e.1.string())) else { return };
        if let Some(w) = self.words(i) {
            w.text = t;
            w.fit(&d.gfx.shared);
        }
        self.changed(d);
    }
    /// Termina de escrever; texto vazio some.
    fn done(&mut self, d: &Desk<Self>) {
        let Some((i, _)) = self.edit.take() else { return };
        if self.words(i).is_some_and(|w| !w.note && w.text.trim().is_empty()) {
            self.sheet.all.remove(i);
        } else {
            self.sel = vec![i];
        }
        self.sheet.unmark();
        self.changed(d);
    }
    fn para(&mut self, d: &Desk<Self>, z: f32) -> Option<(Para, At)> {
        let i = self.edit.as_ref()?.0;
        let w = self.words(i)?;
        Some((w.para(&d.gfx.shared, z)?, w.start()))
    }
    fn picked(&self) -> Option<Rect> {
        around(self.sel.iter().filter_map(|i| self.sheet.all.get(*i)).map(|s| &**s))
    }
    fn grip(&self, size: At) -> Option<At> {
        let (b, o, z) = (self.picked()?, self.o(size), self.sheet.zoom);
        Some((o.0 + b.right() * z + 6.0, o.1 + b.bottom() * z + 6.0))
    }
    fn tool(&self) -> Option<Tool> {
        Some(match self.kit {
            Kit::Pen => Tool::Pen,
            Kit::Marker => Tool::Marker,
            Kit::Line => Tool::Line,
            Kit::Arrow => Tool::Arrow,
            Kit::Box => Tool::Box,
            Kit::Oval => Tool::Oval,
            _ => return None,
        })
    }
    fn begin(&mut self, d: &mut Desk<Self>, at: At) -> Pull {
        let (p, z) = (self.to(d.size, at), self.sheet.zoom);
        let twice = self.tap.take().is_some_and(|(t, a)| t.elapsed().as_millis() < 420 && (a.0 - at.0).hypot(a.1 - at.1) < 6.0);
        self.tap = (!twice).then(|| (Instant::now(), at));
        if self.panel {
            (self.panel, self.naming) = (false, None);
            return Pull::Idle;
        }
        if let Some((i, _)) = self.edit {
            if self.sheet.all[i].hit(p, 4.0 / z) {
                self.caret(d, p, win::held(VK_SHIFT));
                return Pull::Mark;
            }
            self.done(d);
        }
        if win::held(VK_SPACE) || self.kit == Kit::Hand {
            return Pull::Pan(at);
        }
        if let Some(t) = self.tool() {
            self.sel.clear();
            let w = SIZES[self.size].0 * if t == Tool::Marker { 5.0 } else { 1.0 } / z;
            return Pull::Ink(Stroke::new(t, Color::WHITE, w, self.fill, p));
        }
        match self.kit {
            Kit::Eraser => {
                self.sel.clear();
                self.sheet.mark();
                Pull::Rub(p)
            }
            Kit::Text | Kit::Note => Pull::Put(self.kit == Kit::Note),
            _ => {
                if let (Some(g), Some(b)) = (self.grip(d.size), self.picked()) {
                    if (g.0 - at.0).hypot(g.1 - at.1) < 11.0 {
                        self.sheet.mark();
                        return Pull::Grow((b.x, b.y), (p.0 - b.x).hypot(p.1 - b.y).max(0.01), self.sel.iter().map(|i| self.sheet.all[*i].clone()).collect());
                    }
                }
                let shift = win::held(VK_SHIFT);
                let Some(i) = self.sheet.at(p, 5.0 / z) else {
                    if !shift {
                        self.sel.clear();
                    }
                    return Pull::Box(p, p);
                };
                if twice && matches!(self.sheet.all[i].kind, Kind::Words(_)) {
                    self.write(d, i, false);
                    self.caret(d, p, false);
                    return Pull::Mark;
                }
                match self.sel.iter().position(|s| *s == i) {
                    Some(n) if shift => {
                        self.sel.remove(n);
                        return Pull::Idle;
                    }
                    Some(_) => {}
                    None if shift => self.sel.push(i),
                    None => self.sel = vec![i],
                }
                self.sheet.mark();
                Pull::Move(p, self.sel.iter().map(|i| self.sheet.all[*i].clone()).collect())
            }
        }
    }
    /// Põe o cursor do texto no ponto do quadro.
    fn caret(&mut self, d: &Desk<Self>, p: At, keep: bool) {
        let Some((t, s)) = self.para(d, 1.0) else { return };
        let u = t.at(p.0 - s.0, p.1 - s.1);
        if let Some((_, f)) = &mut self.edit {
            let i = chars(&f.string(), u);
            if keep { f.caret = i } else { f.mark(i, i) }
        }
    }
    fn drop_sel(&mut self, d: &Desk<Self>) {
        if self.sel.is_empty() {
            return;
        }
        self.sheet.mark();
        self.sel.sort_unstable();
        for i in self.sel.drain(..).rev() {
            self.sheet.all.remove(i);
        }
        self.changed(d);
    }
    /// Muda cada peça escolhida, num passo só do desfazer.
    fn each(&mut self, d: &Desk<Self>, f: impl Fn(&mut Shape)) {
        if self.sel.is_empty() {
            return;
        }
        self.sheet.mark();
        for i in &self.sel {
            f(Rc::make_mut(&mut self.sheet.all[*i]));
        }
        self.sheet.unmark();
        self.changed(d);
    }
    fn add(&mut self, d: &Desk<Self>, v: Vec<Shape>) {
        if v.is_empty() {
            return;
        }
        self.sheet.mark();
        let n = self.sheet.all.len();
        self.sheet.all.extend(v.into_iter().map(Rc::new));
        self.sel = (n..self.sheet.all.len()).collect();
        self.kit = Kit::Pick;
        self.changed(d);
    }
    fn image(&self, d: &Desk<Self>) -> Option<Image> {
        let all: Vec<&Rc<Shape>> = if self.sel.is_empty() { self.sheet.all.iter().collect() } else { self.sel.iter().map(|i| &self.sheet.all[*i]).collect() };
        let b = around(all.iter().map(|s| &***s))?.inset(-28.0, -28.0);
        // O dobro do tamanho, para o texto sair nítido, sem passar do que cabe numa imagem.
        let k = 2f32.min(pic::MOST as f32 / 2.0 / b.w.max(b.h));
        let (w, h) = ((b.w * k).ceil().max(1.0) as u32, (b.h * k).ceil().max(1.0) as u32);
        let pal = &d.theme.pal;
        let px = d.gfx.offscreen(w, h, 1.0, |p| {
            p.fill(rect(-1.0, -1.0, w as f32 + 2.0, h as f32 + 2.0), 0.0, pal.solid.alpha(1.0));
            all.iter().for_each(|s| s.draw(p, pal, (-b.x * k, -b.y * k), k));
        });
        px.ok().map(|px| Image { w, h, px })
    }
    fn rename(&mut self, d: &mut Desk<Self>) {
        let Some(f) = self.naming.take() else { return };
        let new: String = f.string().trim().trim_end_matches('.').chars().filter(|c| ops::allowed(*c)).take(80).collect();
        if new.is_empty() || new == self.name {
            return;
        }
        let (from, to) = (self.path(&self.name), self.path(&new));
        let same = new.to_lowercase() == self.name.to_lowercase();
        if to.exists() && !same {
            d.say(tr!("Já existe um quadro com esse nome."));
            return;
        }
        if from.exists() && !self.demo && std::fs::rename(&from, &to).is_err() {
            d.say(tr!("Não deu para mudar o nome."));
            return;
        }
        self.name = new;
        self.scan();
    }
    fn key(&mut self, d: &mut Desk<Self>, k: VIRTUAL_KEY, ctrl: bool, shift: bool) -> Result<()> {
        match k {
            VK_ESCAPE => {
                self.sel.clear();
                (self.panel, self.kit) = (false, Kit::Pick);
            }
            VK_DELETE | VK_BACK => self.drop_sel(d),
            VK_A if ctrl => (self.sel, self.kit) = ((0..self.sheet.all.len()).collect(), Kit::Pick),
            VK_Z if ctrl => return self.act(d, if shift { Act::Redo } else { Act::Undo }),
            VK_Y if ctrl => return self.act(d, Act::Redo),
            VK_S if ctrl => return self.act(d, Act::Save),
            VK_C if ctrl && shift => return self.act(d, Act::Copy),
            VK_N if ctrl => return self.act(d, Act::New),
            VK_0 if ctrl => return self.act(d, Act::Whole),
            VK_1 if ctrl => return self.act(d, Act::Fit),
            VK_OEM_PLUS | VK_ADD if ctrl => return self.act(d, Act::Zoom(1.25)),
            VK_OEM_MINUS | VK_SUBTRACT if ctrl => return self.act(d, Act::Zoom(0.8)),
            VK_C | VK_X if ctrl => {
                if !self.sel.is_empty() {
                    self.sel.sort_unstable();
                    self.held = self.sel.iter().map(|i| (*self.sheet.all[*i]).clone()).collect();
                    self.turn = ops::turn();
                    if k == VK_X {
                        self.drop_sel(d);
                    }
                }
            }
            VK_D if ctrl => {
                self.sel.sort_unstable();
                let mut v: Vec<Shape> = self.sel.iter().map(|i| (*self.sheet.all[*i]).clone()).collect();
                v.iter_mut().for_each(|s| s.shift(20.0 / self.sheet.zoom, 20.0 / self.sheet.zoom));
                self.add(d, v);
            }
            VK_V if ctrl => {
                let r = area(d.size);
                let mid = self.to(d.size, d.mouse_in(r));
                let text = ops::text().filter(|t| !t.trim().is_empty());
                // O que foi copiado por último: uma peça daqui, ou um texto de fora.
                let v = if !self.held.is_empty() && (ops::turn() == self.turn || text.is_none()) {
                    let mut v = self.held.clone();
                    if let Some(b) = around(v.iter()) {
                        v.iter_mut().for_each(|s| s.shift(mid.0 - b.cx(), mid.1 - b.cy()));
                    }
                    v
                } else {
                    text.map(|t| {
                        let t: String = t.replace("\r\n", "\n").chars().filter(|c| !c.is_control() || *c == '\n').take(20_000).collect();
                        let mut w = Words { text: t, ..Words::new(mid, SIZES[self.size].1 / self.sheet.zoom, false) };
                        w.fit(&d.gfx.shared);
                        Shape { col: COLS[self.col], kind: Kind::Words(w) }
                    }).into_iter().collect()
                };
                self.add(d, v);
            }
            VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN => {
                let n = if shift { 20.0 } else { 2.0 } / self.sheet.zoom;
                let (x, y) = match k { VK_LEFT => (-n, 0.0), VK_RIGHT => (n, 0.0), VK_UP => (0.0, -n), _ => (0.0, n) };
                if self.sel.is_empty() {
                    self.sheet.pan = (self.sheet.pan.0 + x * 20.0, self.sheet.pan.1 + y * 20.0);
                } else {
                    self.each(d, |s| s.shift(x, y));
                }
            }
            VK_RETURN | VK_F2 => {
                if let [i] = self.sel[..] {
                    if matches!(self.sheet.all[i].kind, Kind::Words(_)) {
                        self.write(d, i, false);
                    }
                }
            }
            _ if !ctrl => {
                let to = match k {
                    VK_V => Kit::Pick,
                    VK_H => Kit::Hand,
                    VK_P | VK_B => Kit::Pen,
                    VK_M => Kit::Marker,
                    VK_E => Kit::Eraser,
                    VK_L => Kit::Line,
                    VK_A => Kit::Arrow,
                    VK_R => Kit::Box,
                    VK_O => Kit::Oval,
                    VK_T => Kit::Text,
                    VK_N => Kit::Note,
                    VK_1 | VK_2 | VK_3 => return self.act(d, Act::Size((k.0 - VK_1.0) as usize)),
                    VK_F => return self.act(d, Act::Fill),
                    _ => return Ok(()),
                };
                return self.act(d, Act::Kit(to));
            }
            _ => return Ok(()),
        }
        d.paint();
        Ok(())
    }
    fn text_key(&mut self, d: &mut Desk<Self>, k: VIRTUAL_KEY, ctrl: bool, shift: bool) -> Result<()> {
        if k == VK_ESCAPE {
            self.done(d);
            self.kit = Kit::Pick;
            d.paint();
            return Ok(());
        }
        if ctrl && matches!(k, VK_Z | VK_Y | VK_S | VK_0 | VK_1 | VK_OEM_PLUS | VK_OEM_MINUS | VK_ADD | VK_SUBTRACT | VK_N) {
            self.done(d);
            return self.key(d, k, ctrl, shift);
        }
        let near = if matches!(k, VK_UP | VK_DOWN) { self.para(d, 1.0) } else { None };
        let row_h = self.edit.as_ref().and_then(|e| if let Kind::Words(w) = &self.sheet.all[e.0].kind { Some(w.size * 1.35) } else { None }).unwrap_or(20.0);
        let Some((_, f)) = &mut self.edit else { return Ok(()) };
        let mut wrote = false;
        let go = |f: &mut Field, to: usize| if shift { f.caret = to } else { f.mark(to, to) };
        match k {
            VK_RETURN => {
                f.insert("\n");
                wrote = true;
            }
            VK_UP | VK_DOWN => {
                if let Some((t, _)) = near {
                    let s = f.string();
                    let c = t.spot(units(&s, f.caret));
                    let y = c.1 + row_h * if k == VK_UP { -0.5 } else { 1.5 };
                    let to = if y < 0.0 { 0 } else if y > t.height { s.chars().count() } else { chars(&s, t.at(c.0, y)) };
                    go(f, to);
                }
            }
            VK_HOME | VK_END => {
                let t: Vec<char> = f.string().chars().collect();
                let (a, b) = if ctrl { (0, t.len()) } else { row(&t, f.caret) };
                go(f, if k == VK_HOME { a } else { b });
            }
            VK_V if ctrl => {
                let t: String = ops::text().unwrap_or_default().replace("\r\n", "\n").chars().filter(|c| !c.is_control() || *c == '\n').take(20_000).collect();
                f.insert(&t);
                wrote = true;
            }
            VK_C | VK_X if ctrl => {
                let t = f.marked();
                if !t.is_empty() {
                    let _ = ops::put_text(d.hwnd, &t.replace('\n', "\r\n"));
                    if k == VK_X {
                        f.insert("");
                        wrote = true;
                    }
                }
            }
            _ => wrote = f.key(k, ctrl, shift) == Did::Changed,
        }
        if wrote {
            self.typed(d);
        }
        d.paint();
        Ok(())
    }
}
trait Middle {
    fn mouse_in(&self, r: Rect) -> At;
}
impl Middle for Desk<Board> {
    /// Onde está o ponteiro, ou o meio se ele não está sobre o quadro.
    fn mouse_in(&self, r: Rect) -> At {
        self.mouse.filter(|m| r.contains(m.0, m.1)).unwrap_or((r.cx(), r.cy()))
    }
}
/// Uma ilha que flutua sobre o quadro.
fn island(p: &Painter, pal: &Palette, r: Rect) {
    p.fill(r.inset(-1.0, -1.0), 15.0, Color::BLACK.alpha(0.12));
    p.fill(r, 14.0, pal.solid.alpha(1.0));
    p.fill(r, 14.0, pal.card);
    p.stroke(r, 14.0, 1.0, pal.line);
}
fn demo(d: &Desk<Board>) -> Sheet {
    let mut s = Sheet::new();
    s.pan = (-60.0, -20.0);
    let mut words = |x, y, size, note, col, t: &str| {
        let mut w = Words { text: t.into(), ..Words::new((x, y), size, note) };
        w.fit(&d.gfx.shared);
        s.all.push(Rc::new(Shape { col, kind: Kind::Words(w) }));
    };
    words(40.0, 40.0, 42.0, false, AUTO, tr!("Festa de sábado"));
    words(40.0, 150.0, 16.0, true, COLS[3], tr!("Comprar:\ngelo, pão,\ncopos e velas"));
    words(330.0, 190.0, 16.0, true, COLS[6], tr!("Chamar todo mundo até quinta"));
    words(640.0, 150.0, 16.0, true, COLS[4], tr!("Música: cada um escolhe três"));
    words(330.0, 470.0, 24.0, false, COLS[1], tr!("Bolo às 20h!"));
    let mut ink = |t, col, w, fill, p: Vec<At>| s.all.push(Rc::new(Shape { col, kind: Kind::Ink(Stroke { tool: t, color: Color::WHITE, width: w, fill, points: p }) }));
    ink(Tool::Arrow, AUTO, 4.0, false, vec![(252.0, 250.0), (318.0, 280.0)]);
    ink(Tool::Arrow, AUTO, 4.0, false, vec![(544.0, 280.0), (628.0, 250.0)]);
    ink(Tool::Oval, COLS[1], 5.0, false, vec![(300.0, 445.0), (510.0, 525.0)]);
    ink(Tool::Marker, COLS[3], 22.0, false, vec![(44.0, 92.0), (150.0, 97.0), (260.0, 90.0), (350.0, 95.0)]);
    ink(Tool::Pen, COLS[8], 5.0, false, (0..60).map(|i| (600.0 + i as f32 * 4.0, 470.0 + (i as f32 * 0.35).sin() * 26.0)).collect());
    s
}

impl Program for Board {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothBoard", name: "Quadro branco", folder: if cfg!(debug_assertions) { "Smooth Board Teste" } else { "Smooth Board" }, icon: '\u{E771}', size: (1060.0, 740.0), min: (800.0, 600.0) };
    fn new(d: &mut Desk<Self>) -> Result<Self> {
        let dir = shell::folder(Self::ABOUT.folder).unwrap_or_default().join("Quadros");
        let n = |k: &str, most: usize| d.saved(k).and_then(|s| s.parse().ok()).filter(|n| *n < most);
        let mut b = Board {
            sheet: Sheet::new(),
            dir,
            name: String::new(),
            names: vec![],
            kit: Kit::Pen,
            col: n("cor", COLS.len()).unwrap_or(0),
            size: n("tamanho", SIZES.len()).unwrap_or(1),
            fill: d.saved("cheio") == Some("1"),
            sel: vec![],
            pull: None,
            edit: None,
            tap: None,
            panel: false,
            naming: None,
            left: 0.0,
            held: vec![],
            turn: 0,
            dirty: false,
            demo: cfg!(debug_assertions) && std::env::args().any(|a| a == "--exemplo"),
            leave: false,
        };
        let last = d.saved("quadro").unwrap_or_default().to_string();
        b.scan();
        if b.demo {
            (b.sheet, b.name) = (demo(d), tr!("Festa de sábado").into());
        } else if last.is_empty() || !b.open(d, &last) {
            // Sem o último, abre o mais recente que der para ler; o que não dá fica como está.
            let v: Vec<String> = b.names.iter().filter(|n| !n.is_empty()).cloned().collect();
            if !v.iter().any(|n| b.open(d, n)) {
                b.fresh();
            }
        }
        Ok(b)
    }
    fn keep(&self) -> Vec<(&'static str, String)> {
        vec![("quadro", self.name.clone()), ("cor", self.col.to_string()), ("tamanho", self.size.to_string()), ("cheio", (self.fill as u8).to_string())]
    }
    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (size, pal, z) = (ui.size, ui.pal, self.sheet.zoom);
        let (r, o) = (area(size), self.o(size));
        // O quadro.
        p.fill(r, 14.0, pal.well);
        p.clip(r);
        let mut gap = 48.0 * z;
        while gap < 34.0 {
            gap *= 2.0;
        }
        while gap > 68.0 {
            gap /= 2.0;
        }
        let first = |o: f32, from: f32| o + ((from - o) / gap).ceil() * gap;
        let mut y = first(o.1, r.y);
        while y < r.bottom() {
            let mut x = first(o.0, r.x);
            while x < r.right() {
                p.fill(rect(x - 1.0, y - 1.0, 2.0, 2.0), 1.0, pal.faint.alpha(pal.faint.a * 0.45));
                x += gap;
            }
            y += gap;
        }
        let on = |b: Rect| rect(o.0 + b.x * z, o.1 + b.y * z, b.w * z, b.h * z);
        let editing = self.edit.as_ref().map(|e| e.0);
        for (i, s) in self.sheet.all.iter().enumerate() {
            let b = on(s.bounds());
            if b.right() < r.x || b.bottom() < r.y || b.x > r.right() || b.y > r.bottom() {
                continue;
            }
            if editing == Some(i) {
                let (Kind::Words(w), Some((_, f))) = (&s.kind, &self.edit) else { continue };
                p.stroke(b.inset(-5.0, -5.0), 9.0, 1.4, pal.accent.alpha(0.8));
                if w.note {
                    // O papel primeiro, para a marca ficar entre ele e as letras.
                    Shape { col: s.col, kind: Kind::Words(Words { text: String::new(), ..w.clone() }) }.draw(p, &pal, o, z);
                }
                if let Some(t) = w.para(p.shared(), z) {
                    let (s0, text) = (w.start(), f.string());
                    let (x, y) = (o.0 + s0.0 * z, o.1 + s0.1 * z);
                    let (a, b) = f.span();
                    if a != b {
                        for m in t.boxes(units(&text, a), units(&text, b)) {
                            p.fill(rect(x + m.x, y + m.y, m.w.max(3.0), m.h), 3.0, pal.accent.alpha(0.35));
                        }
                    }
                    p.para(&t, x, y, if w.note { rgb(0x1c1c1f) } else { tint(s.col, &pal) });
                    let c = t.spot(units(&text, f.caret));
                    ui.caret = Some(rect(x + c.0, y + c.1 + w.size * z * 0.1, 1.6, w.size * z * 1.15));
                }
                continue;
            }
            s.draw(p, &pal, o, z);
        }
        match &self.pull {
            Some(Pull::Ink(s)) => Shape { col: COLS[self.col], kind: Kind::Ink(s.clone()) }.draw(p, &pal, o, z),
            Some(Pull::Box(a, b)) => {
                let m = on(rect(a.0.min(b.0), a.1.min(b.1), (a.0 - b.0).abs(), (a.1 - b.1).abs()));
                p.fill(m, 4.0, pal.accent.alpha(0.12));
                p.stroke(m, 4.0, 1.0, pal.accent.alpha(0.7));
            }
            _ => {}
        }
        if let Some(b) = self.picked() {
            if self.sel.len() > 1 {
                for i in &self.sel {
                    p.stroke(on(self.sheet.all[*i].bounds()), 5.0, 1.0, pal.accent.alpha(0.45));
                }
            }
            p.stroke(on(b).inset(-6.0, -6.0), 8.0, 1.5, pal.accent);
            if let Some(g) = self.grip(size) {
                p.circle(g.0, g.1, 6.5, pal.accent);
                p.circle(g.0, g.1, 3.5, pal.on_accent);
            }
        }
        if self.sheet.all.is_empty() && self.pull.is_none() {
            p.text(tr!("Desenhe, escreva, cole. Tudo fica guardado."), rect(r.x, r.cy() - 40.0, r.w, 24.0), style(14.0, 500, pal.faint, Align::Center));
            p.text(tr!("A roda do mouse anda pelo quadro; com Ctrl, aproxima."), rect(r.x, r.cy() - 14.0, r.w, 20.0), style(12.5, 450, pal.faint, Align::Center));
        }
        p.unclip();
        p.stroke(r, 14.0, 1.0, pal.line);
        ui.drag(r, Act::Sheet);
        // Ferramentas.
        let all = kits();
        let t = rect(r.x + 14.0f32.max((r.w - 36.0 * 11.0 - 12.0) / 2.0 - 30.0), r.bottom() - 58.0, 36.0 * 11.0 + 12.0, 46.0);
        island(p, &pal, t);
        ui.still(t, Act::Blank);
        for (i, (k, tip)) in all.iter().enumerate() {
            let b = rect(t.x + 6.0 + i as f32 * 36.0, t.y + 6.0, 34.0, 34.0);
            if self.kit == *k {
                p.fill(b, 10.0, pal.accent.alpha(0.22));
            }
            face(p, *k, b, if self.kit == *k { pal.accent } else { pal.text });
            ui.push_tip(b, Act::Kit(*k), tip);
        }
        // Ampliação.
        let q = rect(r.right() - 178.0, t.y, 164.0, 46.0);
        island(p, &pal, q);
        ui.still(q, Act::Blank);
        ui.icon(p, rect(q.x + 6.0, q.y + 6.0, 34.0, 34.0), '\u{E949}', false, tr!("Afastar"), Act::Zoom(0.8));
        let m = rect(q.x + 41.0, q.y + 8.0, 48.0, 30.0);
        p.text(&format!("{:.0}%", z * 100.0), m, style(12.0, 600, pal.dim, Align::Center));
        ui.push_tip(m, Act::Whole, tr!("Tamanho real (Ctrl+0)"));
        ui.icon(p, rect(q.x + 90.0, q.y + 6.0, 34.0, 34.0), '\u{E948}', false, tr!("Aproximar"), Act::Zoom(1.25));
        ui.icon(p, rect(q.x + 124.0, q.y + 6.0, 34.0, 34.0), '\u{E9A6}', false, tr!("Ver tudo (Ctrl+1)"), Act::Fit);
        // Cores e tamanhos, em pé.
        let shape = matches!(self.kit, Kit::Box | Kit::Oval);
        let c = rect(r.x + 12.0, r.y + 12.0, 42.0, 9.0 * 28.0 + 3.0 * 32.0 + 22.0 + if shape { 36.0 } else { 0.0 });
        island(p, &pal, c);
        ui.still(c, Act::Blank);
        for (i, col) in COLS.iter().enumerate() {
            let (x, y) = (c.cx(), c.y + 21.0 + i as f32 * 28.0);
            p.circle(x, y, 8.5, tint(*col, &pal));
            if i == self.col {
                p.oval(rect(x - 12.0, y - 12.0, 24.0, 24.0), 1.8, pal.accent);
            }
            ui.round(rect(x - 14.0, y - 14.0, 28.0, 28.0), 14.0, Act::Col(i));
        }
        let mut y = c.y + 14.0 + 9.0 * 28.0;
        p.fill(rect(c.x + 10.0, y - 2.0, c.w - 20.0, 1.0), 0.0, pal.line);
        for i in 0..3 {
            let b = rect(c.x + 5.0, y + 1.0, 32.0, 30.0);
            if i == self.size {
                p.fill(b, 9.0, pal.accent.alpha(0.22));
            }
            p.circle(b.cx(), b.cy(), [2.0, 4.0, 7.0][i], if i == self.size { pal.accent } else { pal.text });
            ui.push_tip(b, Act::Size(i), [tr!("Fino (1)"), tr!("Médio (2)"), tr!("Grosso (3)")][i]);
            y += 32.0;
        }
        if shape {
            let b = rect(c.x + 4.0, y + 1.0, 34.0, 32.0);
            if self.fill {
                p.fill(b, 9.0, pal.accent.alpha(0.22));
                p.fill(b.center(15.0, 14.0), 3.0, pal.accent);
            } else {
                p.stroke(b.center(15.0, 14.0), 3.0, 1.5, pal.text);
            }
            ui.push_tip(b, Act::Fill, tr!("Forma cheia (F)"));
        }
        // No alto: qual quadro, desfazer e guardar imagem.
        let bar = ui.bar;
        let mut x = bar.right() - 38.0;
        let any = !self.sheet.all.is_empty();
        for (g, tip, a, ok) in [('\u{E792}', tr!("Salvar como imagem (Ctrl+S)"), Act::Save, any), ('\u{E8C8}', tr!("Copiar como imagem (Ctrl+Shift+C)"), Act::Copy, any), ('\u{E7A6}', tr!("Refazer (Ctrl+Y)"), Act::Redo, self.sheet.can(false)), ('\u{E7A7}', tr!("Desfazer (Ctrl+Z)"), Act::Undo, self.sheet.can(true))] {
            let b = rect(x, bar.cy() - 17.0, 34.0, 34.0);
            if ok {
                ui.icon(p, b, g, false, tip, a);
            } else {
                p.icon(g, b, 14.0, pal.faint.alpha(pal.faint.a * 0.6));
            }
            x -= 36.0;
        }
        let w = (p.measure(&self.name, 13.0, 600) + 44.0).min(x - bar.x - 10.0).max(80.0);
        let b = rect(bar.x + 6.0, bar.cy() - 16.0, w, 32.0);
        p.fill(b, 10.0, pal.track);
        p.text(&self.name, rect(b.x + 12.0, b.y, b.w - 38.0, b.h), style(13.0, 600, pal.text, Align::Left));
        p.icon('\u{E70D}', rect(b.right() - 27.0, b.y, 20.0, b.h), 9.0, pal.dim);
        ui.push_tip(b, Act::Panel, if self.panel { "" } else { tr!("Seus quadros") });
        if self.panel {
            let rows = self.names.len().min(((r.h - 90.0) / 40.0) as usize);
            let f = rect(b.x.min(size.0 - 320.0), BAR + 4.0, 310.0, rows as f32 * 40.0 + 60.0);
            island(p, &pal, f);
            ui.still(f, Act::Blank);
            for i in 0..rows {
                let l = rect(f.x + 8.0, f.y + 8.0 + i as f32 * 40.0, f.w - 16.0, 36.0);
                if let (0, Some(n)) = (i, &self.naming) {
                    self.left = ui.field(p, l, '\0', tr!("Nome do quadro"), n, true, Act::Field);
                    continue;
                }
                if i == 0 {
                    p.fill(l, 10.0, pal.accent.alpha(0.16));
                }
                ui.round(l, 10.0, Act::Go(i));
                p.text(&self.names[i], rect(l.x + 12.0, l.y, l.w - 88.0, l.h), style(13.0, if i == 0 { 600 } else { 500 }, pal.text, Align::Left));
                if i == 0 {
                    ui.icon(p, rect(l.right() - 70.0, l.y + 1.0, 34.0, 34.0), '\u{E8AC}', false, tr!("Mudar o nome"), Act::Name);
                }
                ui.icon(p, rect(l.right() - 36.0, l.y + 1.0, 34.0, 34.0), '\u{E74D}', false, tr!("Apagar"), Act::Drop(i));
            }
            ui.button(p, rect(f.x + 8.0, f.bottom() - 46.0, f.w - 16.0, 38.0), tr!("Novo quadro"), Tone::Plain, Act::New);
        }
    }
    fn drag(&mut self, d: &mut Desk<Self>, a: Act, at: At, end: bool) -> Result<()> {
        if a == Act::Field {
            if let Some(f) = &mut self.naming {
                let i = d.gfx.shared.char_at(&f.string(), 13.0, 400, at.0 - self.left);
                f.mark(i, i);
            }
            return Ok(());
        }
        if a != Act::Sheet {
            return Ok(());
        }
        if self.pull.is_none() {
            if end {
                return Ok(());
            }
            let p = self.begin(d, at);
            self.pull = Some(p);
            d.paint();
            return Ok(());
        }
        let (p, z, shift) = (self.to(d.size, at), self.sheet.zoom, win::held(VK_SHIFT));
        let mut pull = self.pull.take().unwrap_or(Pull::Idle);
        match &mut pull {
            Pull::Idle => {}
            Pull::Pan(last) => {
                self.sheet.pan = (self.sheet.pan.0 - (at.0 - last.0) / z, self.sheet.pan.1 - (at.1 - last.1) / z);
                *last = at;
            }
            Pull::Ink(s) => {
                // Só guarda ponto que se nota na tela, por mais perto ou longe que se esteja.
                let far = s.points.last().is_some_and(|l| (l.0 - p.0).hypot(l.1 - p.1) * z >= 1.2);
                if far || !matches!(s.tool, Tool::Pen | Tool::Marker) {
                    if matches!(s.tool, Tool::Pen | Tool::Marker) { s.points.push(p) } else { s.to(p, shift) }
                }
                if end && !s.empty() {
                    self.sheet.mark();
                    self.sheet.all.push(Rc::new(Shape { col: COLS[self.col], kind: Kind::Ink(s.clone()) }));
                    self.changed(d);
                }
            }
            Pull::Rub(last) => {
                let n = ((p.0 - last.0).hypot(p.1 - last.1) * z / 4.0).ceil().clamp(1.0, 400.0);
                for i in 0..=n as usize {
                    let t = i as f32 / n;
                    let q = (last.0 + (p.0 - last.0) * t, last.1 + (p.1 - last.1) * t);
                    self.sheet.all.retain(|s| !s.hit(q, 7.0 / z));
                }
                *last = p;
                if end {
                    self.sheet.unmark();
                    self.changed(d);
                }
            }
            Pull::Box(from, to) => {
                *to = p;
                if end {
                    let b = rect(from.0.min(p.0), from.1.min(p.1), (from.0 - p.0).abs(), (from.1 - p.1).abs());
                    for (i, s) in self.sheet.all.iter().enumerate() {
                        let c = s.bounds();
                        if c.x >= b.x && c.y >= b.y && c.right() <= b.right() && c.bottom() <= b.bottom() && !self.sel.contains(&i) {
                            self.sel.push(i);
                        }
                    }
                }
            }
            Pull::Move(from, base) => {
                let (mut dx, mut dy) = (p.0 - from.0, p.1 - from.1);
                if dx.hypot(dy) * z < 3.0 {
                    (dx, dy) = (0.0, 0.0);
                } else if shift {
                    if dx.abs() > dy.abs() { dy = 0.0 } else { dx = 0.0 }
                }
                for (i, b) in self.sel.iter().zip(base.iter()) {
                    let mut s = (**b).clone();
                    s.shift(dx, dy);
                    self.sheet.all[*i] = Rc::new(s);
                }
                if end {
                    self.sheet.unmark();
                    self.changed(d);
                }
            }
            Pull::Grow(o, was, base) => {
                let f = ((p.0 - o.0).hypot(p.1 - o.1) / *was).clamp(0.05, 50.0);
                for (i, b) in self.sel.iter().zip(base.iter()) {
                    let mut s = (**b).clone();
                    s.scale(*o, f);
                    if let (true, Kind::Words(w)) = (end, &mut s.kind) {
                        w.fit(&d.gfx.shared);
                    }
                    self.sheet.all[*i] = Rc::new(s);
                }
                if end {
                    self.sheet.unmark();
                    self.changed(d);
                }
            }
            Pull::Mark => self.caret(d, p, true),
            Pull::Put(note) => {
                if end {
                    let hit = self.sheet.at(p, 3.0 / z).filter(|i| matches!(&self.sheet.all[*i].kind, Kind::Words(w) if w.note == *note));
                    let i = match hit {
                        Some(i) => i,
                        None => {
                            let size = SIZES[if *note { 0 } else { self.size }].1 / z;
                            let mut w = Words::new((0.0, 0.0), size, *note);
                            w.at = if *note { (p.0 - w.w / 2.0, p.1 - w.h / 2.0) } else { (p.0, p.1 - w.h / 2.0) };
                            self.sheet.all.push(Rc::new(Shape { col: COLS[self.col], kind: Kind::Words(w) }));
                            self.sheet.all.len() - 1
                        }
                    };
                    self.write(d, i, false);
                    if hit.is_none() {
                        // Desfazer tira a peça inteira, não só o que se escreveu nela.
                        self.sheet.forget_last();
                    }
                    self.kit = Kit::Pick;
                }
            }
        }
        if !end {
            self.pull = Some(pull);
        }
        d.paint();
        Ok(())
    }
    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        // Trocar de cor ou tamanho no meio do texto vale para ele.
        if !matches!(a, Act::Col(_) | Act::Size(_) | Act::Blank | Act::Zoom(_) | Act::Whole | Act::Fit) {
            self.done(d);
        }
        let mid = { let r = area(d.size); (r.cx(), r.cy()) };
        match a {
            Act::Sheet | Act::Blank | Act::Field => return Ok(()),
            Act::Kit(k) => {
                if k != Kit::Pick {
                    self.sel.clear();
                }
                self.kit = k;
            }
            Act::Col(i) => {
                self.col = i;
                if let Some((n, _)) = self.edit {
                    Rc::make_mut(&mut self.sheet.all[n]).col = COLS[i];
                    self.changed(d);
                }
                self.each(d, |s| s.col = COLS[i]);
            }
            Act::Size(i) => {
                self.size = i;
                let z = self.sheet.zoom;
                let set = |w: &mut Words| {
                    w.size = SIZES[i].1 / z;
                    w.fit(&d.gfx.shared);
                };
                if let Some(w) = self.edit.as_ref().map(|e| e.0).and_then(|n| self.words(n)) {
                    set(w);
                    self.changed(d);
                }
                self.each(d, |s| match &mut s.kind {
                    Kind::Ink(k) => k.width = SIZES[i].0 * if k.tool == Tool::Marker { 5.0 } else { 1.0 } / z,
                    Kind::Words(w) => set(w),
                });
            }
            Act::Fill => {
                self.fill ^= true;
                let f = self.fill;
                self.each(d, |s| if let Kind::Ink(k) = &mut s.kind { k.fill = f });
            }
            Act::Undo | Act::Redo => {
                self.sel.clear();
                if self.pull.is_none() && self.sheet.step(a == Act::Undo) {
                    self.changed(d);
                }
            }
            Act::Zoom(f) => self.zoom(d.size, mid, self.sheet.zoom * f),
            Act::Whole => self.zoom(d.size, mid, 1.0),
            Act::Fit => self.fit(d.size),
            Act::Save => {
                if let Some(i) = self.image(d) {
                    let name = self.name.clone();
                    d.modal(move |h| pick::save(h, &[("Imagem PNG", "*.png"), ("Foto JPEG", "*.jpg")], "png", &name).map(|p| i.save(&p)), |_, d, r| {
                        match r {
                            Some(Ok(())) => d.say(tr!("Imagem salva.")),
                            Some(Err(e)) => d.say(e),
                            None => {}
                        }
                        Ok(())
                    });
                }
            }
            Act::Copy => {
                if let Some(i) = self.image(d) {
                    if cfg!(debug_assertions) || i.copy(d.hwnd).is_ok() {
                        d.say(tr!("Imagem copiada."));
                    }
                }
            }
            Act::Panel => {
                self.panel ^= true;
                self.naming = None;
                if self.panel {
                    self.scan();
                }
            }
            Act::New | Act::Go(_) => {
                let name = if let Act::Go(i) = a { self.names.get(i).cloned() } else { None };
                (self.panel, self.naming) = (false, None);
                if name.as_ref() != Some(&self.name) && !self.demo {
                    if !self.save() {
                        d.say(tr!("Não deu para guardar o quadro. Ele continua aberto."));
                    } else if let Some(n) = name {
                        if !self.open(d, &n) {
                            d.say(tr!("Não deu para ler esse quadro."));
                        }
                    } else {
                        self.fresh();
                    }
                }
            }
            Act::Name => self.naming = Some({ let mut f = Field::new(&self.name); f.mark_all(); f }),
            Act::Drop(i) => {
                if let Some(n) = self.names.get(i) {
                    d.ask(tr!("Apagar {}?", n), tr!("O quadro vai para a Lixeira."), vec![Reply { text: tr!("Apagar"), tone: Tone::Red, act: Some(Act::Dropped(i)) }, Reply { text: tr!("Cancelar"), tone: Tone::Plain, act: None }])?;
                }
            }
            Act::Dropped(i) => {
                let Some(n) = self.names.get(i).cloned().filter(|_| !self.demo) else { return Ok(()) };
                let p = self.path(&n);
                d.stop(SAVE);
                if p.exists() && !matches!(ops::run(&ops::Op::Recycle(vec![p]), d.hwnd.0 as isize, true), Ok(true)) {
                    d.say(tr!("Não deu para apagar."));
                } else if n == self.name {
                    let v: Vec<String> = self.names.iter().filter(|x| **x != n).cloned().collect();
                    if !v.iter().any(|x| self.open(d, x)) {
                        self.fresh();
                    }
                }
                self.scan();
            }
            Act::Shut => {
                self.leave = true;
                d.quit();
            }
        }
        d.paint();
        Ok(())
    }
    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        let (ctrl, shift) = (win::held(VK_CONTROL), win::held(VK_SHIFT));
        match e {
            Ev::Timer(SAVE) => {
                if self.pull.is_some() {
                    return Ok(());
                }
                d.stop(SAVE);
                if self.dirty && !self.save() {
                    d.say(tr!("Não deu para guardar o quadro. Ele continua aberto."));
                }
            }
            Ev::Wheel(n, x, y) => {
                let (n, at) = (n as f32 / 120.0, (x as f32 / d.k, y as f32 / d.k));
                if ctrl {
                    self.zoom(d.size, at, self.sheet.zoom * 1.15f32.powf(n));
                } else {
                    let s = n * 90.0 / self.sheet.zoom;
                    if shift { self.sheet.pan.0 -= s } else { self.sheet.pan.1 -= s }
                }
                d.paint();
            }
            Ev::Char(c) if !c.is_control() && !(ctrl && !win::held(VK_MENU)) => {
                if let Some(f) = &mut self.naming {
                    f.insert(&c.to_string());
                } else if let Some((_, f)) = &mut self.edit {
                    f.insert(&c.to_string());
                    self.typed(d);
                } else {
                    return Ok(());
                }
                d.paint();
            }
            Ev::Key(k) => {
                let k = VIRTUAL_KEY(k);
                if let Some(f) = &mut self.naming {
                    match k {
                        VK_ESCAPE => self.naming = None,
                        VK_RETURN => self.rename(d),
                        VK_V if ctrl => f.insert(&ops::text().unwrap_or_default().chars().filter(|c| !c.is_control()).take(80).collect::<String>()),
                        _ => {
                            f.key(k, ctrl, shift);
                        }
                    }
                    d.paint();
                    return Ok(());
                }
                // No meio de um gesto, as teclas esperam.
                if self.pull.is_some() {
                    return Ok(());
                }
                return if self.edit.is_some() { self.text_key(d, k, ctrl, shift) } else { self.key(d, k, ctrl, shift) };
            }
            _ => {}
        }
        Ok(())
    }
    fn closing(&mut self, d: &mut Desk<Self>) -> bool {
        self.done(d);
        if self.leave || self.save() {
            return true;
        }
        let _ = d.ask(tr!("Não deu para guardar o quadro"), tr!("Se fechar agora, as últimas mudanças se perdem."), vec![Reply { text: tr!("Voltar"), tone: Tone::Accent, act: None }, Reply { text: tr!("Fechar mesmo assim"), tone: Tone::Red, act: Some(Act::Shut) }]);
        false
    }
}
fn main() {
    if win::hand_over(Board::ABOUT.class, None) {
        return;
    }
    shell::run::<Board>();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn letras_e_unidades() {
        let s = "a😀b\nç";
        assert_eq!((units(s, 2), chars(s, 3), units(s, 5), chars(s, 6)), (3, 2, 6, 5));
        let t: Vec<char> = s.chars().collect();
        assert_eq!((row(&t, 1), row(&t, 3), row(&t, 4), row(&t, 5)), ((0, 3), (0, 3), (4, 5), (4, 5)));
    }
}
