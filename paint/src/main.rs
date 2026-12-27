#![windows_subsystem = "windows"]
//! Smooth Paint: desenhar, escrever, recortar e retocar imagens.
mod board;

use smooth_base::tr;
use board::Board;
use smooth_base::field::Field;
use smooth_base::ink::{Stroke, Tool};
use smooth_base::menu::{Item, Row};
use smooth_base::pic::{Format, Image, MOST};
use smooth_base::shell::{self, About, Desk, Program, Reply, Tone, Ui, BAR, PAD};
use smooth_base::win::{self, Ev};
use smooth_base::{ops, pick, style};
use smooth_compose::glass::go;
use smooth_compose::{Align, Bitmap, Layer, Painter};
use smooth_shapes::color::{rgb, Color};
use smooth_shapes::{rect, Rect};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;
use windows::core::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::UI::Composition::*;
use windows_numerics::Vector3;

const LEFT: f32 = 54.0;
const FOOT: f32 = 68.0;
const COLORS: [u32; 14] = [0x111318, 0x6b7280, 0xffffff, 0xdc2626, 0xf97316, 0xfacc15, 0x22c55e, 0x14b8a6, 0x38bdf8, 0x2563eb, 0x7c3aed, 0xec4899, 0x92400e, 0xfcd9b6];
const TYPES: [(&str, &str); 3] = [("Imagem PNG", "*.png"), ("Foto JPEG", "*.jpg"), ("Bitmap", "*.bmp")];
const OPEN: [(&str, &str); 1] = [("Imagens", "*.png;*.jpg;*.jpeg;*.bmp;*.gif;*.webp;*.tif;*.tiff;*.ico")];

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kit {
    Select,
    Pen,
    Marker,
    Eraser,
    Fill,
    Pick,
    Text,
    Line,
    Arrow,
    Box,
    Oval,
}
const KITS: [(Kit, &str); 11] = [
    (Kit::Select, "Escolher uma área (S)"),
    (Kit::Pen, "Pincel (B)"),
    (Kit::Marker, "Marca-texto (M)"),
    (Kit::Eraser, "Borracha (E)"),
    (Kit::Fill, "Balde de tinta (G)"),
    (Kit::Pick, "Pegar uma cor (I)"),
    (Kit::Text, "Texto (T)"),
    (Kit::Line, "Linha (L)"),
    (Kit::Arrow, "Seta (A)"),
    (Kit::Box, "Retângulo (R)"),
    (Kit::Oval, "Círculo (O)"),
];
#[derive(Clone, Copy, PartialEq, Debug)]
enum Act {
    Kit(Kit),
    Page,
    Color(usize),
    Mix,
    Shade,
    Hue,
    Hex,
    Size,
    Solid,
    Zoom(i32),
    Fit,
    New,
    Open,
    Save,
    SaveAs,
    Undo,
    Redo,
    More,
    Turn(bool),
    Flip(bool),
    Resize,
    Wide,
    Tall,
    Lock,
    Apply,
    Sheet,
    Shut,
    Crop,
    Copy,
    Cut,
    Paste,
    Erase,
    All,
    /// Depois de perguntar pelo que não foi salvo.
    Lose,
    SaveThen,
    Nothing,
}
#[derive(Clone, PartialEq)]
enum After {
    New,
    Open(Option<PathBuf>),
    Quit,
}
enum Panel {
    Color,
    Size { w: Field, h: Field, tall: bool, lock: bool },
}
/// Um pedaço escolhido; com imagem, está solto por cima da folha.
struct Float {
    r: Rect,
    held: Option<(Image, Rc<Bitmap>)>,
    /// Saiu da folha, e não de fora.
    hole: bool,
}
enum Pull {
    Pan((f32, f32)),
    Draw(Stroke),
    Mark((f32, f32)),
    Move((f32, f32)),
    /// O canto parado, enquanto o outro vai com o ponteiro.
    Corner((f32, f32)),
    Words((f32, f32)),
}
struct Words {
    at: (f32, f32),
    text: String,
}
struct Stage {
    hold: ContainerVisual,
    clip: RectangleClip,
    pic: Layer,
    top: Layer,
    tip: Layer,
}
struct Paint {
    board: Board,
    path: Option<PathBuf>,
    kit: Kit,
    color: Color,
    /// Tom, saturação e brilho do painel, para o tom não se perder no cinza.
    hsv: (f32, f32, f32),
    size: f32,
    solid: bool,
    z: f32,
    pan: (f32, f32),
    fitted: bool,
    pull: Option<Pull>,
    float: Option<Float>,
    words: Option<Words>,
    panel: Option<Panel>,
    hex: Field,
    focus: bool,
    after: Option<After>,
    leaving: bool,
    /// A escala do monitor: 100% é um ponto da folha em um ponto da tela.
    k: f32,
    stage: Stage,
}

fn stage(d: &Desk<Paint>) -> Result<Stage> {
    let c = &d.gfx.compositor;
    let s = Stage { hold: c.CreateContainerVisual()?, clip: c.CreateRectangleClip()?, pic: d.gfx.layer()?, top: d.gfx.layer()?, tip: d.gfx.layer()? };
    s.hold.SetClip(&s.clip)?;
    for v in [&s.pic.visual, &s.top.visual, &s.tip.visual] {
        s.hold.Children()?.InsertAtTop(v)?;
    }
    d.back.Children()?.InsertAtTop(&s.hold)?;
    Ok(s)
}
fn view(size: (f32, f32)) -> Rect {
    rect(PAD + LEFT + 8.0, BAR, size.0 - PAD * 2.0 - LEFT - 8.0, (size.1 - BAR - FOOT).max(20.0))
}
fn hsv(c: Color) -> (f32, f32, f32) {
    let (a, b) = (c.r.max(c.g).max(c.b), c.r.min(c.g).min(c.b));
    let d = a - b;
    let h = if d == 0.0 { 0.0 } else if a == c.r { ((c.g - c.b) / d).rem_euclid(6.0) } else if a == c.g { (c.b - c.r) / d + 2.0 } else { (c.r - c.g) / d + 4.0 };
    (h / 6.0, if a == 0.0 { 0.0 } else { d / a }, a)
}
fn from_hsv((h, s, v): (f32, f32, f32)) -> Color {
    let f = |n: f32| {
        let k = (n + h * 6.0).rem_euclid(6.0);
        v - v * s * k.min(4.0 - k).clamp(0.0, 1.0)
    };
    // Só cores que cabem em oito bits, para o balde reconhecer a que já pintou.
    let q = |v: f32| (v * 255.0).round() / 255.0;
    Color { r: q(f(5.0)), g: q(f(3.0)), b: q(f(1.0)), a: 1.0 }
}
fn bgra(c: Color) -> [u8; 4] {
    let q = |v: f32| (v * 255.0).round() as u8;
    [q(c.b), q(c.g), q(c.r), 255]
}
fn blank() -> Image {
    Image::new(1280, 720, [255; 4])
}

impl Paint {
    fn origin(&self, size: (f32, f32)) -> (f32, f32) {
        let (v, (w, h)) = (view(size), self.board.size());
        (v.cx() + self.pan.0 - w * self.z / 2.0, v.cy() + self.pan.1 - h * self.z / 2.0)
    }
    /// Do lugar na janela para o ponto na folha.
    fn on(&self, d: &Desk<Self>, at: (f32, f32)) -> (f32, f32) {
        let o = self.origin(d.size);
        ((at.0 - o.0) / self.z, (at.1 - o.1) / self.z)
    }
    fn fit(&mut self, d: &Desk<Self>) {
        let (v, (w, h)) = (view(d.size), self.board.size());
        self.z = ((v.w - 24.0) / w).min((v.h - 24.0) / h).min(1.0 / d.k).max(0.01);
        (self.pan, self.fitted) = ((0.0, 0.0), true);
    }
    fn hold(&mut self, d: &Desk<Self>) {
        let (v, (w, h)) = (view(d.size), self.board.size());
        let most = |v: f32, n: f32| (n * self.z / 2.0 + v / 2.0 - 60.0).max(0.0);
        let (a, b) = (most(v.w, w), most(v.h, h));
        self.pan = (self.pan.0.clamp(-a, a), self.pan.1.clamp(-b, b));
    }
    fn zoom(&mut self, d: &mut Desk<Self>, to: f32, at: (f32, f32)) -> Result<()> {
        let to = to.clamp(0.02 / d.k, 32.0 / d.k);
        let v = view(d.size);
        // O ponto sob o ponteiro não sai do lugar.
        let f = to / self.z;
        let c = (at.0 - v.cx(), at.1 - v.cy());
        self.pan = (c.0 - (c.0 - self.pan.0) * f, c.1 - (c.1 - self.pan.1) * f);
        (self.z, self.fitted) = (to, false);
        self.hold(d);
        d.paint();
        self.place(d, true)?;
        self.tip(d)
    }
    /// Põe a folha no lugar; com `glide`, ela desliza até lá.
    fn place(&self, d: &Desk<Self>, glide: bool) -> Result<()> {
        let (o, s) = (self.origin(d.size), &self.stage);
        let v = view(d.size).scale(d.k);
        s.clip.SetLeft(v.x)?;
        s.clip.SetTop(v.y)?;
        s.clip.SetRight(v.right())?;
        s.clip.SetBottom(v.bottom())?;
        let q = windows_numerics::Vector2 { X: 14.0 * d.k, Y: 14.0 * d.k };
        s.clip.SetTopLeftRadius(q)?;
        s.clip.SetTopRightRadius(q)?;
        s.clip.SetBottomLeftRadius(q)?;
        s.clip.SetBottomRightRadius(q)?;
        // Com algo solto por cima, tudo tem de andar junto.
        let on = d.theme.motion.follow().filter(|_| glide && self.float.is_none() && self.words.is_none());
        let p = &s.pic.visual;
        let z = self.z * d.k;
        s.pic.crisp(z >= 2.0)?;
        go(p, h!("Offset.X"), None, (o.0 * d.k).round(), on, Duration::ZERO)?;
        go(p, h!("Offset.Y"), None, (o.1 * d.k).round(), on, Duration::ZERO)?;
        go(p, h!("Scale.X"), None, z, on, Duration::ZERO)?;
        go(p, h!("Scale.Y"), None, z, on, Duration::ZERO)?;
        self.over(d)
    }
    /// A folha mudou.
    fn show(&self, d: &Desk<Self>) -> Result<()> {
        let b = self.board.img.bitmap();
        let (w, h) = self.board.size();
        let back = self.board.clear;
        self.stage.pic.paint(w, h, 1.0, |p| {
            if back {
                p.fill(p.area(), 0.0, rgb(0xffffff));
                let n = 12.0;
                for y in 0..(h / n).ceil() as i32 {
                    for x in (y % 2..(w / n).ceil() as i32).step_by(2) {
                        p.fill(rect(x as f32 * n, y as f32 * n, n, n), 0.0, rgb(0xd9dce3));
                    }
                }
            }
            p.image_fit(&b, p.area(), 1.0)
        })?;
        self.stage.pic.stretch()?;
        self.over(d)
    }
    fn draw_words(&self, p: &Painter, w: &Words, at: (f32, f32), z: f32) {
        let big = self.letters();
        for (i, l) in w.text.split('\n').enumerate() {
            let r = rect(at.0 + w.at.0 * z, at.1 + (w.at.1 + i as f32 * big * 1.3) * z, 20_000.0, big * 1.3 * z);
            p.text(l, r, style(big * z, 500, self.color, Align::Left));
        }
    }
    fn letters(&self) -> f32 {
        10.0 + self.size * 2.2
    }
    /// O que está sendo feito, por cima da folha.
    fn over(&self, d: &Desk<Self>) -> Result<()> {
        let v = view(d.size);
        let o = self.origin(d.size);
        let (o, z) = ((o.0 - v.x, o.1 - v.y), self.z);
        let (accent, k) = (d.theme.pal.accent, d.k);
        let top = &self.stage.top;
        let some = self.float.is_some() || self.words.is_some() || matches!(self.pull, Some(Pull::Draw(_)));
        top.visual.SetIsVisible(some)?;
        if !some {
            return Ok(());
        }
        top.visual.SetOffset(Vector3 { X: (v.x * k).round(), Y: (v.y * k).round(), Z: 0.0 })?;
        let sheet = rect(o.0, o.1, self.board.size().0 * z, self.board.size().1 * z);
        top.paint(v.w, v.h, k, |p| {
            p.clip(sheet);
            if let Some(Pull::Draw(s)) = &self.pull {
                s.draw(p, o, z);
            }
            if let Some(w) = &self.words {
                self.draw_words(p, w, o, z);
            }
            let f = self.float.as_ref().map(|f| (f, rect(o.0 + f.r.x * z, o.1 + f.r.y * z, f.r.w * z, f.r.h * z)));
            if let Some((Float { held: Some((_, b)), .. }, r)) = &f {
                p.image(b, *r, 0.0, 1.0);
            }
            p.unclip();
            let frame = |r: Rect| {
                p.stroke(r.inset(-1.0, -1.0), 2.0, 2.4, Color::WHITE.alpha(0.8));
                p.stroke(r.inset(-0.5, -0.5), 1.5, 1.4, accent);
            };
            if let Some((_, r)) = f {
                frame(r);
                if !matches!(self.pull, Some(Pull::Mark(_))) {
                    for (x, y) in corners(r) {
                        p.circle(x, y, 5.0, Color::WHITE);
                        p.circle(x, y, 3.6, accent);
                    }
                }
            }
            if let Some(w) = &self.words {
                let r = self.words_at(d, w);
                frame(rect(o.0 + r.x * z, o.1 + r.y * z, r.w * z, r.h * z));
                let last = w.text.rsplit('\n').next().unwrap_or("");
                let big = self.letters();
                let x = o.0 + (w.at.0 + d.gfx.shared.measure(last, big, 500, None).0) * z;
                let y = o.1 + (w.at.1 + w.text.matches('\n').count() as f32 * big * 1.3) * z;
                p.fill(rect(x + 1.0, y + big * 0.12 * z, 2.0, big * 1.06 * z), 1.0, accent);
            }
        })
    }
    fn words_at(&self, d: &Desk<Self>, w: &Words) -> Rect {
        let big = self.letters();
        let wide = w.text.split('\n').map(|l| d.gfx.shared.measure(l, big, 500, None).0).fold(big * 0.6, f32::max);
        rect(w.at.0 - 6.0, w.at.1 - 2.0, wide + 14.0, (w.text.matches('\n').count() + 1) as f32 * big * 1.3 + 4.0)
    }
    /// O círculo que mostra a grossura do pincel.
    fn tip(&self, d: &Desk<Self>) -> Result<()> {
        let v = &self.stage.tip.visual;
        let wide = self.stroke_width() * self.z;
        let on = matches!(self.kit, Kit::Pen | Kit::Marker | Kit::Eraser) && wide > 5.0 && self.panel.is_none() && !d.busy();
        let Some(m) = d.mouse.filter(|m| on && view(d.size).contains(m.0, m.1)) else { return v.SetIsVisible(false) };
        let n = wide + 4.0;
        self.stage.tip.paint(n, n, d.k, |p| {
            p.oval(rect(2.0, 2.0, wide, wide), 2.2, Color::WHITE.alpha(0.75));
            p.oval(rect(2.0, 2.0, wide, wide), 1.0, Color::BLACK.alpha(0.8));
        })?;
        v.SetOffset(Vector3 { X: ((m.0 - n / 2.0) * d.k).round(), Y: ((m.1 - n / 2.0) * d.k).round(), Z: 0.0 })?;
        v.SetIsVisible(true)
    }
    fn stroke_width(&self) -> f32 {
        match self.kit {
            Kit::Marker | Kit::Eraser => self.size * 2.6 + 4.0,
            _ => self.size,
        }
    }
    fn tint(&mut self, c: Color) {
        self.color = c;
        self.hsv = hsv(c);
        self.hex = Field::new(c.hex().trim_start_matches('#').to_uppercase().as_str());
    }

    // ---- escolher, escrever, terminar ------------------------------------------------------

    /// Fixa na folha o que estava solto.
    fn settle(&mut self, d: &mut Desk<Self>) -> Result<()> {
        let mut any = false;
        if let Some(w) = self.words.take() {
            if !w.text.trim().is_empty() {
                let r = self.words_at(d, &w).inset(-4.0, -4.0);
                let mut b = std::mem::replace(&mut self.board, Board::new(Image::new(1, 1, [0; 4])));
                b.stamp(&d.gfx, r, false, |p, at| self.draw_words(p, &w, at, 1.0));
                self.board = b;
            }
            any = true;
        }
        if let Some(f) = self.float.take() {
            if let Some((i, _)) = f.held {
                let (w, h) = (f.r.w.round().max(1.0) as u32, f.r.h.round().max(1.0) as u32);
                let i = if (w, h) == (i.w, i.h) { i } else { i.resize(w, h).unwrap_or(i) };
                self.board.drop(&i, f.r.x.round() as i32, f.r.y.round() as i32, f.hole);
            }
            any = true;
        }
        if any {
            self.show(d)?;
            d.paint();
        }
        Ok(())
    }
    /// Solta da folha o pedaço escolhido.
    fn lift(&mut self, d: &Desk<Self>) -> Result<()> {
        let Some(f) = &mut self.float else { return Ok(()) };
        if f.held.is_none() {
            if let Some(i) = self.board.lift(f.r) {
                let b = i.bitmap();
                (f.held, f.hole) = (Some((i, b)), true);
                return self.show(d);
            }
        }
        Ok(())
    }
    fn taken(&self) -> Option<Image> {
        let f = self.float.as_ref()?;
        match &f.held {
            Some((i, _)) => Some(i.clone()),
            None => self.board.img.crop(f.r.x as i32, f.r.y as i32, f.r.w as i32, f.r.h as i32),
        }
    }
    fn paste(&mut self, d: &mut Desk<Self>, i: Image) -> Result<()> {
        self.settle(d)?;
        let (w, h) = (i.w as f32, i.h as f32);
        let (sw, sh) = self.board.size();
        if (w > sw || h > sh) && !self.board.can().0 && self.path.is_none() {
            // Folha ainda em branco: ela toma o tamanho do que chegou.
            self.board.swap(i);
            self.fit(d);
            self.show(d)?;
            self.place(d, false)?;
        } else {
            let v = view(d.size);
            let c = self.on(d, (v.x + 12.0, v.y + 12.0));
            let b = i.bitmap();
            self.float = Some(Float { r: rect(c.0.max(0.0).floor(), c.1.max(0.0).floor(), w, h), held: Some((i, b)), hole: false });
            self.kit = Kit::Select;
            self.over(d)?;
        }
        self.label(d);
        Ok(())
    }
    fn label(&self, d: &mut Desk<Self>) {
        d.title = self.path.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or(tr!("Sem nome").into());
        if self.dirty() {
            d.title.push_str("  •");
        }
        d.sub = format!("{} × {}", self.board.img.w, self.board.img.h);
        d.paint();
    }
    fn dirty(&self) -> bool {
        self.board.dirty() || self.words.as_ref().is_some_and(|w| !w.text.is_empty()) || self.float.as_ref().is_some_and(|f| f.held.is_some())
    }
    fn begin(&mut self, d: &mut Desk<Self>, i: Image, path: Option<PathBuf>) -> Result<()> {
        (self.float, self.words, self.pull, self.panel) = (None, None, None, None);
        self.board = Board::new(i);
        self.path = path;
        self.fit(d);
        self.show(d)?;
        self.place(d, false)?;
        self.label(d);
        Ok(())
    }
    /// Segue com o que foi pedido, perguntando antes se algo se perderia.
    fn leave(&mut self, d: &mut Desk<Self>, to: After) -> Result<()> {
        self.after = Some(to);
        if !self.dirty() {
            return self.act(d, Act::Lose);
        }
        let name = self.path.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or(tr!("Sem nome").into());
        d.ask(tr!("Salvar o que você fez?"), tr!("\"{}\" tem mudanças que ainda não foram salvas.", name), vec![Reply { text: tr!("Salvar"), tone: Tone::Accent, act: Some(Act::SaveThen) }, Reply { text: tr!("Não salvar"), tone: Tone::Plain, act: Some(Act::Lose) }, Reply { text: tr!("Cancelar"), tone: Tone::Plain, act: None }])
    }
    fn write(&mut self, d: &mut Desk<Self>, p: PathBuf) -> bool {
        match self.board.img.save(&p) {
            Ok(()) => {
                self.board.mark();
                self.path = Some(p);
                d.say(tr!("Salvo"));
                self.label(d);
                true
            }
            Err(e) => {
                d.say(e);
                false
            }
        }
    }
    fn save(&mut self, d: &mut Desk<Self>, ask: bool, then: bool) -> Result<()> {
        self.settle(d)?;
        // Só grava por cima nos formatos que sabe escrever.
        let own = self.path.clone().filter(|p| !ask && (Format::of(p) != Format::Png || p.extension().is_some_and(|e| e.eq_ignore_ascii_case("png"))));
        if let Some(p) = own {
            if self.write(d, p) && then {
                return self.act(d, Act::Lose);
            }
            return Ok(());
        }
        let name = self.path.as_ref().and_then(|p| p.file_stem()).map(|n| n.to_string_lossy().into_owned()).unwrap_or(tr!("Sem nome").into());
        d.modal(move |h| pick::save(h, &TYPES, "png", &format!("{name}.png")), move |app, d, p| {
            if p.is_some_and(|p| app.write(d, p)) && then { app.act(d, Act::Lose) } else { Ok(()) }
        });
        Ok(())
    }
    /// Onde fica o painel aberto.
    fn panel_at(&self, size: (f32, f32)) -> Rect {
        match self.panel {
            Some(Panel::Size { .. }) => rect(size.0 / 2.0 - 160.0, BAR + 30.0, 320.0, 236.0),
            _ => rect(PAD + LEFT + 14.0, size.1 - FOOT - 262.0, 256.0, 254.0),
        }
    }
    fn whole(&mut self, d: &mut Desk<Self>, i: Image) -> Result<()> {
        self.board.swap(i);
        self.fit(d);
        self.show(d)?;
        self.place(d, false)?;
        self.label(d);
        Ok(())
    }
}
fn corners(r: Rect) -> [(f32, f32); 4] {
    [(r.x, r.y), (r.right(), r.y), (r.right(), r.bottom()), (r.x, r.bottom())]
}

impl Program for Paint {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothPaint", name: "Paint", folder: "Smooth Paint", icon: '\u{E790}', size: (1080.0, 720.0), min: (820.0, 570.0) };

    fn new(d: &mut Desk<Self>) -> Result<Self> {
        let stage = stage(d)?;
        let mut s = Paint {
            board: Board::new(blank()),
            path: None,
            kit: Kit::Pen,
            color: rgb(COLORS[0]),
            hsv: (0.0, 0.0, 0.0),
            size: d.saved("espessura").and_then(|v| v.parse().ok()).unwrap_or(6.0f32).clamp(1.0, 60.0),
            solid: d.saved("cheio") == Some("1"),
            z: 1.0,
            pan: (0.0, 0.0),
            fitted: true,
            pull: None,
            float: None,
            words: None,
            panel: None,
            hex: Field::default(),
            focus: false,
            after: None,
            leaving: false,
            k: d.k,
            stage,
        };
        s.tint(d.saved("cor").and_then(Color::parse).unwrap_or(rgb(COLORS[0])));
        d.free = 36.0 * 6.0;
        win::accept(d.hwnd);
        let mut img = blank();
        let mut path = None;
        if let Some(p) = std::env::args_os().nth(1).map(PathBuf::from) {
            match Image::load(&p) {
                Ok(i) => (img, path) = (i, Some(p)),
                Err(e) => d.say(e),
            }
        }
        s.begin(d, img, path)?;
        Ok(s)
    }
    fn keep(&self) -> Vec<(&'static str, String)> {
        vec![("cor", self.color.hex()), ("espessura", format!("{:.0}", self.size)), ("cheio", (self.solid as u8).to_string())]
    }
    fn closing(&mut self, d: &mut Desk<Self>) -> bool {
        if self.leaving || !self.dirty() {
            return true;
        }
        let _ = self.leave(d, After::Quit);
        let _ = self.tip(d);
        false
    }
    fn placed(&mut self, d: &mut Desk<Self>, fresh: bool) -> Result<()> {
        self.k = d.k;
        if fresh {
            self.stage = stage(d)?;
            self.show(d)?;
        }
        if self.fitted {
            self.fit(d);
        }
        self.hold(d);
        self.place(d, false)
    }

    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        let (w, h) = ui.size;
        let (undo, redo) = self.board.can();
        let mut x = ui.bar.right() - 34.0;
        for (g, tip, a, on) in [
            ('\u{E712}', tr!("Girar, espelhar e tamanho"), Act::More, true),
            ('\u{E74E}', tr!("Salvar (Ctrl+S)"), Act::Save, true),
            ('\u{E8E5}', tr!("Abrir (Ctrl+O)"), Act::Open, true),
            ('\u{E7C3}', tr!("Folha nova (Ctrl+N)"), Act::New, true),
            ('\u{E7A6}', tr!("Refazer (Ctrl+Y)"), Act::Redo, redo),
            ('\u{E7A7}', tr!("Desfazer (Ctrl+Z)"), Act::Undo, undo || self.dirty()),
        ] {
            let r = rect(x, 11.0, 34.0, 34.0);
            if on { ui.icon(p, r, g, false, tip, a) } else { p.icon(g, r, 14.0, pal.faint) }
            x -= 36.0;
        }
        let v = view(ui.size);
        p.stroke(v, 14.0, 1.0, pal.line);
        ui.drag(v, Act::Page);

        // As ferramentas.
        let c = rect(PAD, BAR, LEFT, KITS.len() as f32 * 38.0 + 10.0);
        p.fill(c, 16.0, pal.card);
        p.stroke(c, 16.0, 1.0, pal.line);
        for (i, (k, tip)) in KITS.iter().enumerate() {
            let r = rect(c.x + 9.0, c.y + 6.0 + i as f32 * 38.0, 36.0, 36.0);
            let on = self.kit == *k;
            if on {
                p.fill(r, 10.0, pal.accent.alpha(0.22));
            }
            draw_kit(p, *k, r, if on { pal.accent } else { pal.text });
            ui.push_tip(r, Act::Kit(*k), smooth_base::lang::t(tip));
        }

        // Cores, grossura e zoom.
        let c = rect(PAD, h - FOOT + 10.0, w - PAD * 2.0, 48.0);
        p.fill(c, 16.0, pal.card);
        p.stroke(c, 16.0, 1.0, pal.line);
        let mid = c.cy();
        let mut x = c.x + 10.0;
        let r = rect(x, mid - 15.0, 30.0, 30.0);
        p.circle(r.cx(), r.cy(), 13.0, self.color);
        p.oval(r.center(26.0, 26.0), 1.2, pal.dim);
        ui.push_tip(r, Act::Mix, tr!("Outra cor"));
        x += 40.0;
        p.fill(rect(x - 4.0, mid - 11.0, 1.0, 22.0), 0.0, pal.line);
        x += 4.0;
        for (i, q) in COLORS.iter().enumerate() {
            let r = rect(x, mid - 13.0, 26.0, 26.0);
            if rgb(*q) == self.color {
                p.oval(r.center(23.0, 23.0), 1.8, pal.accent);
            }
            p.circle(r.cx(), r.cy(), 8.0, rgb(*q));
            p.oval(r.center(16.0, 16.0), 1.0, pal.line);
            ui.round(r, 13.0, Act::Color(i));
            x += 26.0;
        }
        x += 10.0;
        p.fill(rect(x, mid - 11.0, 1.0, 22.0), 0.0, pal.line);
        x += 18.0;
        ui.slider(p, rect(x, mid - 12.0, 110.0, 24.0), self.slide(), Act::Size);
        p.text(&format!("{:.0}", if self.kit == Kit::Text { self.letters() } else { self.stroke_width() }), rect(x + 118.0, mid - 12.0, 34.0, 24.0), style(12.0, 550, pal.dim, Align::Left));
        x += 152.0;
        if matches!(self.kit, Kit::Box | Kit::Oval) {
            let r = rect(x, mid - 16.0, 64.0, 32.0);
            p.fill(r, 10.0, if self.solid { pal.accent.alpha(0.22) } else { pal.track });
            p.text(tr!("Cheio"), r, style(12.0, 600, if self.solid { pal.accent } else { pal.text }, Align::Center));
            ui.hit(r, Act::Solid);
        }
        let x = c.right() - 148.0;
        ui.icon(p, rect(x, mid - 17.0, 34.0, 34.0), '\u{E949}', false, tr!("Diminuir (Ctrl+−)"), Act::Zoom(-1));
        let r = rect(x + 36.0, mid - 15.0, 66.0, 30.0);
        p.text(&format!("{:.0}%", self.z * self.k * 100.0), r, style(12.5, 600, pal.text, Align::Center));
        ui.push_tip(r, Act::Fit, tr!("Caber na janela (Ctrl+0)"));
        ui.icon(p, rect(x + 104.0, mid - 17.0, 34.0, 34.0), '\u{E948}', false, tr!("Aumentar (Ctrl+=)"), Act::Zoom(1));

        if self.float.is_some() && self.pull.is_none() && self.panel.is_none() {
            let all = [(tr!("Recortar"), 86.0, Act::Crop), (tr!("Copiar"), 72.0, Act::Copy), (tr!("Apagar"), 74.0, Act::Erase)];
            let b = rect(v.cx() - 128.0, v.y + 10.0, 256.0, 44.0);
            p.fill(b, 15.0, pal.solid.alpha(0.95));
            p.stroke(b, 15.0, 1.0, pal.line);
            let mut x = b.x + 6.0;
            for (s, w, a) in all {
                ui.button(p, rect(x, b.y + 6.0, w, 32.0), s, if a == Act::Crop { Tone::Accent } else { Tone::Plain }, a);
                x += w + 6.0;
            }
        }
        let at = self.panel_at(ui.size);
        match &self.panel {
            None => {}
            Some(q) => {
                p.fill(at, 18.0, pal.solid.alpha(0.98));
                p.stroke(at, 18.0, 1.0, pal.line);
                ui.still(at, Act::Nothing);
                match q {
                    Panel::Color => {
                        let s = rect(at.x + 14.0, at.y + 14.0, 228.0, 148.0);
                        p.fill_gradient(s, 10.0, &[(0.0, Color::WHITE), (1.0, from_hsv((self.hsv.0, 1.0, 1.0)))], true);
                        p.fill_gradient(s, 10.0, &[(0.0, Color::BLACK.alpha(0.0)), (1.0, Color::BLACK)], false);
                        let (x, y) = (s.x + self.hsv.1 * s.w, s.y + (1.0 - self.hsv.2) * s.h);
                        p.circle(x, y, 8.0, Color::WHITE);
                        p.circle(x, y, 6.0, self.color);
                        ui.drag(s, Act::Shade);
                        let b = rect(s.x, s.bottom() + 12.0, s.w, 16.0);
                        let v: Vec<_> = (0..=6).map(|i| (i as f32 / 6.0, from_hsv((i as f32 / 6.0, 1.0, 1.0)))).collect();
                        p.fill_gradient(b, 8.0, &v, true);
                        p.circle(b.x + self.hsv.0 * b.w, b.cy(), 9.0, Color::WHITE);
                        p.circle(b.x + self.hsv.0 * b.w, b.cy(), 6.5, from_hsv((self.hsv.0, 1.0, 1.0)));
                        ui.drag(b.inset(-4.0, -5.0), Act::Hue);
                        let r = rect(s.x, b.bottom() + 12.0, 130.0, 38.0);
                        p.text("#", rect(r.x, r.y, 14.0, r.h), style(14.0, 600, pal.dim, Align::Left));
                        ui.field(p, rect(r.x + 16.0, r.y, 100.0, r.h), '\0', "3B82F6", &self.hex, self.focus, Act::Hex);
                        ui.button(p, rect(at.right() - 100.0, r.y, 86.0, 38.0), tr!("Pronto"), Tone::Accent, Act::Shut);
                    }
                    Panel::Size { w, h, tall, lock } => {
                        p.text(tr!("Tamanho da imagem"), rect(at.x + 20.0, at.y + 14.0, 260.0, 26.0), style(15.0, 650, pal.text, Align::Left));
                        ui.icon(p, rect(at.right() - 44.0, at.y + 10.0, 34.0, 34.0), '\u{E711}', false, tr!("Fechar (Esc)"), Act::Shut);
                        let y = at.y + 52.0;
                        for (i, (s, f, a)) in [(tr!("Largura"), w, Act::Wide), (tr!("Altura"), h, Act::Tall)].into_iter().enumerate() {
                            let x = at.x + 20.0 + i as f32 * 144.0;
                            p.text(s, rect(x, y, 120.0, 18.0), style(12.0, 500, pal.dim, Align::Left));
                            ui.field(p, rect(x, y + 20.0, 136.0, 38.0), '\0', "", f, *tall == (i == 1), a);
                        }
                        p.text(tr!("Manter a proporção"), rect(at.x + 20.0, y + 72.0, 200.0, 24.0), style(13.0, 500, pal.text, Align::Left));
                        ui.switch(p, at.right() - 64.0, y + 72.0, *lock, Act::Lock);
                        ui.button(p, rect(at.x + 20.0, at.bottom() - 56.0, 136.0, 40.0), tr!("Só a folha"), Tone::Plain, Act::Sheet);
                        ui.button(p, rect(at.x + 164.0, at.bottom() - 56.0, 136.0, 40.0), tr!("Redimensionar"), Tone::Accent, Act::Apply);
                    }
                }
            }
        }
    }

    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        let r = self.carry_out(d, a);
        // Um menu ou painel que abriu esconde o círculo do pincel.
        self.tip(d)?;
        r
    }
    fn drag(&mut self, d: &mut Desk<Self>, a: Act, at: (f32, f32), end: bool) -> Result<()> {
        let c = rect(PAD, d.size.1 - FOOT + 10.0, d.size.0, 48.0);
        let s = self.panel_at(d.size);
        match a {
            Act::Size => {
                let v = ((at.0 - c.x - 54.0 - 14.0 * 26.0 - 28.0) / 110.0).clamp(0.0, 1.0);
                self.size = (1.0 + v * v * 59.0).round();
                return self.over(d);
            }
            Act::Shade => {
                self.hsv.1 = ((at.0 - s.x - 14.0) / 228.0).clamp(0.0, 1.0);
                self.hsv.2 = 1.0 - ((at.1 - s.y - 14.0) / 148.0).clamp(0.0, 1.0);
                self.shade(d)?;
                return Ok(());
            }
            Act::Hue => {
                self.hsv.0 = ((at.0 - s.x - 14.0) / 228.0).clamp(0.0, 1.0);
                self.shade(d)?;
                return Ok(());
            }
            Act::Hex => {
                self.focus = true;
                self.hex.mark_all();
                return Ok(());
            }
            Act::Wide | Act::Tall => {
                if let Some(Panel::Size { w, h, tall, .. }) = &mut self.panel {
                    *tall = a == Act::Tall;
                    if *tall { h } else { w }.mark_all();
                }
                return Ok(());
            }
            Act::Page => {}
            _ => return Ok(()),
        }
        self.page(d, at, end)
    }
    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        match e {
            Ev::Move(..) | Ev::Leave => self.tip(d),
            Ev::Middle(..) => self.act(d, Act::Fit),
            Ev::Wheel(n, x, y) => {
                let at = (x as f32 / d.k, y as f32 / d.k);
                if !view(d.size).contains(at.0, at.1) {
                    return Ok(());
                }
                if win::held(VK_CONTROL) {
                    return self.zoom(d, self.z * 1.2f32.powf(n as f32 / 120.0), at);
                }
                let by = n as f32 / 120.0 * 70.0;
                if win::held(VK_SHIFT) { self.pan.0 += by } else { self.pan.1 += by }
                self.fitted = false;
                self.hold(d);
                self.place(d, true)
            }
            Ev::Drop => match win::dropped().into_iter().next() {
                Some(p) => self.leave(d, After::Open(Some(p))),
                None => Ok(()),
            },
            Ev::Char(c) => {
                if win::held(VK_CONTROL) && !win::held(VK_MENU) {
                    return Ok(());
                }
                match &mut self.panel {
                    Some(Panel::Color) if self.focus && c.is_ascii_hexdigit() => {
                        if self.hex.marked().is_empty() && self.hex.string().len() >= 6 {
                            return Ok(());
                        }
                        self.hex.insert(&c.to_ascii_uppercase().to_string());
                        return self.hexed(d);
                    }
                    Some(Panel::Size { w, h, tall, .. }) if c.is_ascii_digit() => {
                        let f = if *tall { h } else { w };
                        if f.string().len() < 5 || !f.marked().is_empty() {
                            f.insert(&c.to_string());
                        }
                        self.sized();
                        d.paint();
                        return Ok(());
                    }
                    Some(_) => return Ok(()),
                    None => {}
                }
                if let Some(w) = &mut self.words {
                    if !c.is_control() {
                        w.text.push(c);
                        self.label(d);
                        return self.over(d);
                    }
                }
                Ok(())
            }
            Ev::Key(c) => self.key(d, VIRTUAL_KEY(c)),
            _ => Ok(()),
        }
    }
}

impl Paint {
    fn carry_out(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        if matches!(self.panel, Some(Panel::Color)) && !matches!(a, Act::Mix | Act::Shut | Act::Nothing | Act::Hex | Act::Shade | Act::Hue) {
            self.panel = None;
        }
        match a {
            Act::Kit(k) => {
                self.settle(d)?;
                self.kit = k;
                self.tip(d)?;
            }
            Act::Page | Act::Shade | Act::Hue | Act::Size | Act::Nothing | Act::Hex | Act::Wide | Act::Tall => {}
            Act::Color(i) => {
                self.tint(rgb(COLORS[i]));
                self.over(d)?;
            }
            Act::Mix => {
                self.panel = if matches!(self.panel, Some(Panel::Color)) { None } else { Some(Panel::Color) };
                self.focus = false;
            }
            Act::Shut => self.panel = None,
            Act::Solid => self.solid ^= true,
            Act::Zoom(by) => {
                let v = view(d.size);
                let f = if by > 0 { 1.25 } else { 0.8 };
                self.zoom(d, self.z * f, (v.cx(), v.cy()))?;
            }
            Act::Fit => {
                self.fit(d);
                self.place(d, true)?;
            }
            Act::New => return self.leave(d, After::New),
            Act::Open => return self.leave(d, After::Open(None)),
            Act::Save => return self.save(d, false, false),
            Act::SaveAs => return self.save(d, true, false),
            Act::SaveThen => return self.save(d, false, true),
            Act::Lose => match self.after.take() {
                Some(After::New) => return self.begin(d, blank(), None),
                Some(After::Open(Some(p))) => match Image::load(&p) {
                    Ok(i) => return self.begin(d, i, Some(p)),
                    Err(e) => d.say(e),
                },
                Some(After::Open(None)) => d.modal(|h| pick::open(h, &OPEN), |app, d, v| match v.into_iter().next() {
                    Some(p) => {
                        app.after = Some(After::Open(Some(p)));
                        app.act(d, Act::Lose)
                    }
                    None => Ok(()),
                }),
                _ => {
                    self.leaving = true;
                    d.quit();
                }
            },
            Act::Undo | Act::Redo => {
                if a == Act::Undo && self.words.take().is_some() {
                    return self.over(d);
                }
                // Um pedaço solto some, e o lugar de onde saiu volta.
                let loose = self.float.take().is_some_and(|f| f.held.is_some() && !f.hole);
                let was = self.board.size();
                if !loose {
                    self.board.back(a == Act::Redo);
                }
                if self.board.size() != was {
                    self.fit(d);
                }
                self.show(d)?;
                self.place(d, false)?;
                self.label(d);
            }
            Act::More => {
                let i = |icon, text, keys, act| Row::Item(Item { icon, text, keys, on: true, red: false, act });
                let v = [
                    i('\u{E7AD}', tr!("Girar para a direita"), "Ctrl+R", Act::Turn(true)),
                    i('\u{E7A7}', tr!("Girar para a esquerda"), "", Act::Turn(false)),
                    i('\u{E8AB}', tr!("Espelhar de lado"), "", Act::Flip(true)),
                    i('\u{E8CB}', tr!("Virar de cabeça para baixo"), "", Act::Flip(false)),
                    i('\u{E740}', tr!("Mudar o tamanho"), "Ctrl+E", Act::Resize),
                    i('\u{E8B3}', tr!("Escolher tudo"), "Ctrl+A", Act::All),
                    i('\u{E77F}', tr!("Colar"), "Ctrl+V", Act::Paste),
                    i('\u{E792}', tr!("Salvar como"), "Ctrl+Shift+S", Act::SaveAs),
                ];
                return d.menu((d.size.0 - 380.0, BAR - 4.0), &v);
            }
            Act::Turn(r) => {
                self.settle(d)?;
                let i = self.board.img.turn(r);
                return self.whole(d, i);
            }
            Act::Flip(r) => {
                self.settle(d)?;
                let i = self.board.img.flip(r);
                return self.whole(d, i);
            }
            Act::Resize => {
                self.settle(d)?;
                let f = |n: u32| {
                    let mut f = Field::new(&n.to_string());
                    f.mark_all();
                    f
                };
                self.panel = Some(Panel::Size { w: f(self.board.img.w), h: f(self.board.img.h), tall: false, lock: true });
            }
            Act::Lock => {
                if let Some(Panel::Size { lock, .. }) = &mut self.panel {
                    *lock ^= true;
                }
            }
            Act::Apply | Act::Sheet => {
                let Some(Panel::Size { w, h, .. }) = &self.panel else { return Ok(()) };
                let n = |f: &Field| f.string().parse::<u32>().ok().filter(|n| (1..=MOST).contains(n));
                let (Some(w), Some(h)) = (n(w), n(h)) else {
                    d.say(tr!("Use números de 1 a {}", MOST));
                    return Ok(());
                };
                if w as u64 * h as u64 > 120_000_000 {
                    d.say(tr!("Essa imagem ficaria grande demais para a memória"));
                    return Ok(());
                }
                self.panel = None;
                if a == Act::Sheet {
                    self.board.sheet(w, h);
                } else if let Ok(i) = self.board.img.resize(w, h) {
                    self.board.swap(i);
                }
                self.fit(d);
                self.show(d)?;
                self.place(d, false)?;
                self.label(d);
            }
            Act::All => {
                self.settle(d)?;
                self.kit = Kit::Select;
                let (w, h) = self.board.size();
                self.float = Some(Float { r: rect(0.0, 0.0, w, h), held: None, hole: false });
                self.over(d)?;
            }
            Act::Crop => {
                let r = self.float.as_ref().map(|f| f.r);
                self.settle(d)?;
                if let Some(i) = r.and_then(|r| self.board.img.crop(r.x.round() as i32, r.y.round() as i32, r.w.round() as i32, r.h.round() as i32)) {
                    return self.whole(d, i);
                }
            }
            Act::Copy | Act::Cut => {
                let i = self.taken().unwrap_or_else(|| self.board.img.clone());
                d.say(if i.copy(d.hwnd).is_ok() { tr!("Copiado") } else { tr!("Outro programa está usando a área de transferência") });
                if a == Act::Cut && self.float.is_some() {
                    return self.act(d, Act::Erase);
                }
            }
            Act::Paste => match Image::paste() {
                Some(i) => return self.paste(d, i),
                None => d.say(tr!("Não há imagem copiada")),
            },
            Act::Erase => {
                self.lift(d)?;
                self.float = None;
                self.over(d)?;
                self.label(d);
            }
        }
        d.paint();
        Ok(())
    }
    fn slide(&self) -> f32 {
        ((self.size - 1.0) / 59.0).max(0.0).sqrt()
    }
    fn shade(&mut self, d: &mut Desk<Self>) -> Result<()> {
        self.color = from_hsv(self.hsv);
        self.hex = Field::new(self.color.hex().trim_start_matches('#').to_uppercase().as_str());
        self.focus = false;
        d.paint();
        self.over(d)
    }
    fn hexed(&mut self, d: &mut Desk<Self>) -> Result<()> {
        let s = self.hex.string();
        if s.len() == 6 {
            if let Some(c) = Color::parse(&format!("#{s}")) {
                self.color = c;
                self.hsv = hsv(c);
            }
        }
        d.paint();
        self.over(d)
    }
    /// Com a proporção presa, um número puxa o outro.
    fn sized(&mut self) {
        let (iw, ih) = self.board.size();
        if let Some(Panel::Size { w, h, tall, lock: true }) = &mut self.panel {
            let (from, to, f) = if *tall { (h, w, iw / ih) } else { (w, h, ih / iw) };
            if let Ok(n) = from.string().parse::<f32>() {
                *to = Field::new(&format!("{:.0}", (n * f).max(1.0)));
            }
        }
    }
    fn page(&mut self, d: &mut Desk<Self>, at: (f32, f32), end: bool) -> Result<()> {
        let q = self.on(d, at);
        if self.pull.is_none() {
            if end {
                return Ok(());
            }
            if self.panel.take().is_some() {
                return Ok(());
            }
            if win::held(VK_SPACE) {
                self.pull = Some(Pull::Pan(at));
                return Ok(());
            }
            // Em cima do que está solto, mexe nele; fora, fixa.
            if let Some(f) = &self.float {
                let near = |c: (f32, f32)| (c.0 - q.0).hypot(c.1 - q.1) * self.z < 11.0;
                if let Some(i) = corners(f.r).into_iter().position(near) {
                    let still = corners(f.r)[(i + 2) % 4];
                    self.lift(d)?;
                    self.pull = Some(Pull::Corner(still));
                    return Ok(());
                }
                if f.r.contains(q.0, q.1) {
                    let by = (q.0 - f.r.x, q.1 - f.r.y);
                    self.lift(d)?;
                    self.pull = Some(Pull::Move(by));
                    return Ok(());
                }
            }
            if let Some(w) = &self.words {
                if self.words_at(d, w).contains(q.0, q.1) {
                    self.pull = Some(Pull::Words((q.0 - w.at.0, q.1 - w.at.1)));
                    return Ok(());
                }
            }
            let busy = self.words.is_some();
            self.settle(d)?;
            let tool = match self.kit {
                Kit::Select => {
                    self.pull = Some(Pull::Mark(q));
                    return Ok(());
                }
                Kit::Text => {
                    // O primeiro clique fora só termina o texto que estava aberto.
                    if !busy {
                        let big = self.letters();
                        self.words = Some(Words { at: (q.0, q.1 - big * 0.65), text: String::new() });
                        self.over(d)?;
                    }
                    self.label(d);
                    return Ok(());
                }
                Kit::Fill => {
                    self.board.pour(q.0, q.1, bgra(self.color));
                    self.show(d)?;
                    self.label(d);
                    return Ok(());
                }
                Kit::Pick => {
                    let (w, h) = self.board.size();
                    if q.0 >= 0.0 && q.1 >= 0.0 && q.0 < w && q.1 < h {
                        let i = ((q.1 as u32 * self.board.img.w + q.0 as u32) * 4) as usize;
                        let c = &self.board.img.px[i..i + 4];
                        self.tint(rgb((c[2] as u32) << 16 | (c[1] as u32) << 8 | c[0] as u32));
                    }
                    return Ok(());
                }
                Kit::Pen | Kit::Eraser => Tool::Pen,
                Kit::Marker => Tool::Marker,
                Kit::Line => Tool::Line,
                Kit::Arrow => Tool::Arrow,
                Kit::Box => Tool::Box,
                Kit::Oval => Tool::Oval,
            };
            let col = if self.kit != Kit::Eraser { self.color } else if self.board.clear { rgb(0xb9bec9) } else { Color::WHITE };
            self.pull = Some(Pull::Draw(Stroke::new(tool, col, self.stroke_width(), self.solid, q)));
            self.tip(d)?;
            return self.over(d);
        }
        self.tip(d)?;
        let shift = win::held(VK_SHIFT);
        let (sw, sh) = self.board.size();
        match self.pull.as_mut().unwrap() {
            Pull::Pan(from) => {
                self.pan = (self.pan.0 + at.0 - from.0, self.pan.1 + at.1 - from.1);
                *from = at;
                self.fitted = false;
                self.hold(d);
                self.place(d, false)?;
            }
            Pull::Draw(s) => {
                s.to(q, shift);
                if end {
                    let Some(Pull::Draw(s)) = self.pull.take() else { return Ok(()) };
                    if !s.empty() {
                        self.board.stamp(&d.gfx, s.bounds(), self.kit == Kit::Eraser, |p, at| s.draw(p, at, 1.0));
                        self.show(d)?;
                        self.label(d);
                    }
                }
                self.over(d)?;
            }
            Pull::Mark(from) => {
                let c = |v: f32, m: f32| v.clamp(0.0, m).round();
                let (a, b) = ((c(from.0, sw), c(from.1, sh)), (c(q.0, sw), c(q.1, sh)));
                let r = rect(a.0.min(b.0), a.1.min(b.1), (a.0 - b.0).abs(), (a.1 - b.1).abs());
                self.float = (r.w >= 2.0 && r.h >= 2.0).then_some(Float { r, held: None, hole: false });
                if end {
                    self.pull = None;
                }
                self.over(d)?;
            }
            Pull::Move(by) => {
                let by = *by;
                if let Some(f) = &mut self.float {
                    f.r = rect((q.0 - by.0).round(), (q.1 - by.1).round(), f.r.w, f.r.h);
                }
                self.over(d)?;
            }
            Pull::Corner(still) => {
                let s = *still;
                if let Some(f) = &mut self.float {
                    let (mut w, mut h) = ((q.0 - s.0).abs().max(1.0), (q.1 - s.1).abs().max(1.0));
                    // Mantém a proporção, a não ser com Shift.
                    if let (Some((i, _)), false) = (&f.held, shift) {
                        let r = i.w as f32 / i.h as f32;
                        if w / h > r { h = w / r } else { w = h * r }
                    }
                    f.r = rect(if q.0 < s.0 { s.0 - w } else { s.0 }, if q.1 < s.1 { s.1 - h } else { s.1 }, w, h);
                }
                self.over(d)?;
            }
            Pull::Words(by) => {
                let by = *by;
                if let Some(w) = &mut self.words {
                    w.at = (q.0 - by.0, q.1 - by.1);
                }
                self.over(d)?;
            }
        }
        if end {
            self.pull = None;
            self.over(d)?;
            self.label(d);
        }
        Ok(())
    }
    fn key(&mut self, d: &mut Desk<Self>, k: VIRTUAL_KEY) -> Result<()> {
        let (ctrl, shift) = (win::held(VK_CONTROL) && !win::held(VK_MENU), win::held(VK_SHIFT));
        d.paint();
        match &mut self.panel {
            Some(Panel::Color) if self.focus => {
                match k {
                    VK_RETURN | VK_ESCAPE => self.panel = None,
                    VK_V if ctrl => {
                        if let Some(s) = ops::text() {
                            let s: String = s.chars().filter(|c| c.is_ascii_hexdigit()).take(6).collect();
                            self.hex = Field::new(&s.to_uppercase());
                        }
                    }
                    _ => {
                        self.hex.key(k, ctrl, shift);
                    }
                }
                return self.hexed(d);
            }
            Some(Panel::Size { w, h, tall, .. }) => {
                match k {
                    VK_ESCAPE => self.panel = None,
                    VK_RETURN => return self.act(d, Act::Apply),
                    VK_TAB => {
                        *tall ^= true;
                        if *tall { h } else { w }.mark_all();
                    }
                    _ => {
                        if *tall { h } else { w }.key(k, ctrl, shift);
                        self.sized();
                    }
                }
                return Ok(());
            }
            _ => {}
        }
        if let Some(w) = &mut self.words {
            match k {
                VK_ESCAPE => return self.settle(d).map(|_| self.label(d)),
                VK_BACK => drop(w.text.pop()),
                VK_RETURN => w.text.push('\n'),
                VK_V if ctrl => {
                    if let Some(s) = ops::text() {
                        w.text.push_str(&s.replace('\r', ""));
                    }
                }
                _ if !ctrl => return Ok(()),
                VK_S | VK_Z => {}
                _ => return Ok(()),
            }
            if !ctrl || k == VK_V {
                return self.over(d);
            }
        }
        if ctrl {
            let a = match k {
                VK_Z if shift => Act::Redo,
                VK_Z => Act::Undo,
                VK_Y => Act::Redo,
                VK_S => if shift { Act::SaveAs } else { Act::Save },
                VK_O => Act::Open,
                VK_N => Act::New,
                VK_C => Act::Copy,
                VK_X => Act::Cut,
                VK_V => Act::Paste,
                VK_A => Act::All,
                VK_R => Act::Turn(true),
                VK_E => Act::Resize,
                VK_0 | VK_NUMPAD0 => Act::Fit,
                VK_OEM_PLUS | VK_ADD => Act::Zoom(1),
                VK_OEM_MINUS | VK_SUBTRACT => Act::Zoom(-1),
                _ => return Ok(()),
            };
            return self.act(d, a);
        }
        let by = if shift { 10.0 } else { 1.0 };
        let step = match k {
            VK_LEFT => (-by, 0.0),
            VK_RIGHT => (by, 0.0),
            VK_UP => (0.0, -by),
            VK_DOWN => (0.0, by),
            _ => (0.0, 0.0),
        };
        if step != (0.0, 0.0) && self.float.is_some() {
            self.lift(d)?;
            if let Some(f) = &mut self.float {
                f.r = f.r.offset(step.0, step.1);
            }
            return self.over(d);
        }
        let kit = match k {
            VK_ESCAPE | VK_RETURN if self.panel.is_some() => {
                self.panel = None;
                return Ok(());
            }
            VK_ESCAPE | VK_RETURN => return self.settle(d).map(|_| self.label(d)),
            VK_DELETE | VK_BACK if self.float.is_some() => return self.act(d, Act::Erase),
            VK_OEM_4 | VK_OEM_6 => {
                self.size = (self.size + if k == VK_OEM_6 { 2.0 } else { -2.0 }).clamp(1.0, 60.0);
                return self.tip(d);
            }
            VK_S => Kit::Select,
            VK_B => Kit::Pen,
            VK_M => Kit::Marker,
            VK_E => Kit::Eraser,
            VK_G => Kit::Fill,
            VK_I => Kit::Pick,
            VK_T => Kit::Text,
            VK_L => Kit::Line,
            VK_A => Kit::Arrow,
            VK_R => Kit::Box,
            VK_O => Kit::Oval,
            _ => return Ok(()),
        };
        self.act(d, Act::Kit(kit))
    }
}
fn draw_kit(p: &Painter, k: Kit, r: Rect, c: Color) {
    let (x, y) = (r.x + 1.0, r.y + 1.0);
    let l = |v: &[(f32, f32)]| p.line(&v.iter().map(|q| (x + q.0, y + q.1)).collect::<Vec<_>>(), 1.5, c);
    match k {
        Kit::Select => {
            for (a, b) in [((10.0, 10.0), (1.0, 1.0)), ((24.0, 10.0), (-1.0, 1.0)), ((24.0, 24.0), (-1.0, -1.0)), ((10.0, 24.0), (1.0, -1.0))] {
                l(&[(a.0 + 4.0 * b.0, a.1), a, (a.0, a.1 + 4.0 * b.1)]);
            }
        }
        Kit::Pen => p.icon('\u{E76D}', r, 15.0, c),
        Kit::Marker => p.icon('\u{E7E6}', r, 15.0, c),
        Kit::Eraser => p.icon('\u{E75C}', r, 15.0, c),
        Kit::Fill => {
            l(&[(10.0, 18.0), (17.0, 11.0), (24.0, 18.0), (17.0, 25.0), (10.0, 18.0), (24.0, 18.0)]);
            l(&[(17.0, 11.0), (14.0, 8.0)]);
            p.circle(x + 26.5, y + 23.5, 1.9, c);
        }
        Kit::Pick => p.icon('\u{EF3C}', r, 15.0, c),
        Kit::Text => p.icon('\u{E8D2}', r, 15.0, c),
        Kit::Line => l(&[(11.0, 23.0), (23.0, 11.0)]),
        Kit::Arrow => {
            l(&[(11.0, 23.0), (23.0, 11.0)]);
            l(&[(15.0, 11.0), (23.0, 11.0), (23.0, 19.0)]);
        }
        Kit::Box => p.stroke(r.center(15.0, 14.0), 3.0, 1.5, c),
        Kit::Oval => p.oval(r.center(15.0, 15.0), 1.5, c),
    }
}

fn main() {
    shell::run::<Paint>();
}
