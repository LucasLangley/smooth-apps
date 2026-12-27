//! Emojis e símbolos com o vidro e as molas do Smooth. Abre por cima, escreve onde se estava
//! escrevendo e sai do caminho.
#![windows_subsystem = "windows"]
mod sheet;
mod write;

use smooth_base::lang;
use smooth_base::tr;
use smooth_base::field::{Did, Field};
use smooth_base::files::plain;
use smooth_base::menu::{Item, Row};
use sheet::Sheet;
use smooth_base::shell::{self, MINE, About, Desk, Program, Ui};
use smooth_base::win::{self, Ev};
use smooth_base::{ops, style};
use smooth_compose::{Align, Painter};
use smooth_shapes::color::Color;
use smooth_shapes::{rect, Rect};
use windows::core::Result;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

struct One {
    face: &'static str,
    name: &'static str,
    /// O nome sem acentos, para a busca.
    key: String,
}
/// O desenho, o nome e se é só um sinal de texto.
type Seen = (String, &'static str, bool);
struct Part {
    /// Setas, letras e contas: saem na letra do texto, sem cor.
    plain: bool,
    name: &'static str,
    icon: &'static str,
    all: Vec<One>,
}
fn load() -> Vec<Part> {
    let icons = ["😀", "👋", "🐻", "🍕", "🚗", "⚽", "💡", "❤️", "Ω"];
    let mut out: Vec<Part> = vec![];
    for l in include_str!("nomes.txt").lines() {
        // "#️⃣" também começa com "#", mas nunca numa linha só dela.
        if let Some(n) = l.strip_prefix('#').filter(|_| !l.contains(',')) {
            out.push(Part { plain: n == "Texto", name: n, icon: icons[out.len()], all: vec![] });
        } else if let Some(p) = out.last_mut() {
            let name = |face, name| if lang::english() { &*english(face).leak() } else { name };
            p.all = l.split(", ").filter_map(|x| x.split_once(' ')).map(|(face, n)| (face, name(face, n))).map(|(face, name)| One { face, name, key: plain(name) }).collect();
        }
    }
    out
}
/// O nome em inglês vem do próprio Windows: o de cada sinal do emoji, ou o do país da bandeira.
fn english(face: &str) -> String {
    use windows::Win32::Globalization::{u_charName, uloc_getDisplayCountry, UErrorCode, U_UNICODE_CHAR_NAME};
    let flag: String = face.chars().filter_map(|c| char::from_u32((c as u32).checked_sub(0x1f1e6)? + 65).filter(char::is_ascii_uppercase)).collect();
    if flag.len() == 2 {
        let place = format!("_{flag}\0");
        let (mut b, mut e) = ([0u16; 80], UErrorCode(0));
        let n = unsafe { uloc_getDisplayCountry(windows::core::PCSTR(place.as_ptr()), windows::core::s!("en"), &mut b[0], 80, &mut e) };
        return format!("flag {}", String::from_utf16_lossy(&b[..n.clamp(0, 80) as usize])).to_lowercase();
    }
    let one = |c: char| {
        let (mut b, mut e) = ([0u8; 120], UErrorCode(0));
        let n = unsafe { u_charName(c as i32, U_UNICODE_CHAR_NAME, windows::core::PSTR(b.as_mut_ptr()), 120, &mut e) };
        String::from_utf8_lossy(&b[..n.clamp(0, 120) as usize]).to_lowercase()
    };
    // Os sinais que só colam ou enfeitam não entram no nome.
    let v: Vec<String> = face.chars().filter(|c| !matches!(c, '\u{200d}' | '\u{fe0e}' | '\u{fe0f}' | '\u{20e3}')).map(one).filter(|s| !s.is_empty()).collect();
    v.join(" ").replace("heavy black heart", "red heart")
}
/// Os que têm a mão ou o corpo que muda de cor.
fn toned(s: &str) -> bool {
    use windows::Win32::Globalization::{u_hasBinaryProperty, UCHAR_EMOJI_MODIFIER_BASE};
    s.chars().next().is_some_and(|c| unsafe { u_hasBinaryProperty(c as i32, UCHAR_EMOJI_MODIFIER_BASE) } != 0)
}
const TONES: [&str; 6] = ["", "🏻", "🏼", "🏽", "🏾", "🏿"];
fn paint_skin(s: &str, tone: usize) -> String {
    if tone == 0 || !toned(s) {
        return s.into();
    }
    let mut c = s.chars();
    let first = c.next().unwrap();
    // O tom toma o lugar do sinal que pede a versão colorida.
    let rest: String = c.collect();
    format!("{first}{}{}", TONES[tone], rest.strip_prefix('\u{fe0f}').unwrap_or(&rest))
}

/// Um sinal sai como letra; um emoji, como a figura pronta (e nada, enquanto ela não chega).
fn one(p: &Painter, sheet: &Sheet, face: &str, sign: bool, r: Rect, size: f32, col: Color) {
    if sign {
        p.text(face, r, style(size, 400, col, Align::Center));
    } else if let Some(b) = sheet.get(face) {
        let side = b.w as f32 / p.scale * size / 22.0;
        let t = r.center(side, side);
        // No ponto exato da tela, para não borrar.
        let snap = |v: f32| (v * p.scale).round() / p.scale;
        p.image_fit(b, rect(snap(t.x), snap(t.y), side, side), 1.0);
    }
}

const SIZE: (f32, f32) = (404.0, 452.0);
const COLS: usize = 9;
const CELL: f32 = 42.0;
const TOP: f32 = 100.0;
const FOOT: f32 = 40.0;
const RECENT: usize = 45;
/// Conferir se o teclado veio mesmo para o painel.
const FRONT: usize = MINE;

#[derive(Clone, Copy, PartialEq)]
enum Act {
    Part(usize),
    One(usize),
    Search,
    Clear,
    Tone,
    SetTone(usize),
    Copy(usize),
    Forget,
}

struct Emoji {
    parts: Vec<Part>,
    /// 0 são os usados há pouco.
    part: usize,
    recent: Vec<String>,
    tone: usize,
    query: Field,
    query_x: f32,
    /// O que está à vista: o desenho e o nome.
    shown: Vec<Seen>,
    at: usize,
    /// Onde se estava escrevendo.
    to: HWND,
    sheet: Sheet,
    k: f32,
}

impl Emoji {
    fn name(&self, face: &str) -> &'static str {
        let bare: String = face.chars().filter(|c| !('\u{1f3fb}'..='\u{1f3ff}').contains(c)).collect();
        let thin = |s: &str| s.replace('\u{fe0f}', "");
        self.parts.iter().flat_map(|p| &p.all).find(|o| thin(o.face) == thin(&bare)).map_or("", |o| o.name)
    }
    fn fill(&mut self) {
        let q = plain(self.query.string().trim());
        self.shown = if !q.is_empty() {
            let words: Vec<&str> = q.split_whitespace().collect();
            // Primeiro os que têm a palavra inteira, depois os que só começam com ela.
            let mut v: Vec<(usize, &One, bool)> = self
                .parts
                .iter()
                .flat_map(|p| p.all.iter().map(|o| (o, p.plain)))
                .filter_map(|(o, sign)| {
                    let own: Vec<&str> = o.key.split_whitespace().collect();
                    let mut rank = 0;
                    for w in &words {
                        rank += match own.iter().position(|x| x == w) {
                            Some(i) => i.min(1),
                            None if own.iter().any(|x| x.starts_with(w)) => 2,
                            None if w.len() > 2 && o.key.contains(w) => 4,
                            None => return None,
                        };
                    }
                    Some((rank, o, sign))
                })
                .collect();
            v.sort_by_key(|x| x.0);
            v.into_iter().map(|(_, o, s)| (paint_skin(o.face, self.tone), o.name, s)).collect()
        } else if self.part == 0 {
            self.recent.iter().map(|r| (r.clone(), self.name(r), self.parts.iter().any(|p| p.plain && p.all.iter().any(|o| o.face == r)))).collect()
        } else {
            {
            let p = &self.parts[self.part - 1];
            p.all.iter().map(|o| (paint_skin(o.face, self.tone), o.name, p.plain)).collect()
        }
        };
        self.at = 0;
        self.sheet.want(self.shown.iter().filter(|x| !x.2).map(|x| x.0.as_str()));
    }
    /// As figuras deste tamanho de tela: primeiro o que está sempre à vista; o resto vai sendo
    /// feito com calma.
    fn open_sheet(&mut self, d: &Desk<Self>) {
        self.sheet = Sheet::new(d.hwnd, d.k, shell::folder(Self::ABOUT.folder).map(|f| f.join("figuras.bin")));
        self.sheet.want(self.parts.iter().filter(|p| !p.plain).flat_map(|p| p.all.iter().map(|o| o.face)));
        self.sheet.want(self.shown.iter().filter(|x| !x.2).map(|x| x.0.as_str()));
        let hand = paint_skin("✋", self.tone);
        self.sheet.want(self.parts.iter().filter(|p| !p.plain).map(|p| p.icon).chain([hand.as_str()]));
    }
    fn view(&self) -> Rect {
        rect(10.0, TOP, SIZE.0 - 18.0, SIZE.1 - TOP - FOOT)
    }
    fn go(&mut self, d: &mut Desk<Self>, part: usize) -> Result<()> {
        self.part = part;
        self.query = Field::default();
        self.fill();
        d.scroll_to(0.0, None)?;
        d.paint();
        Ok(())
    }
    fn search(&mut self, d: &mut Desk<Self>) -> Result<()> {
        self.fill();
        d.scroll_to(0.0, None)?;
        d.paint();
        Ok(())
    }
    fn step(&mut self, d: &mut Desk<Self>, by: isize) -> Result<()> {
        if self.shown.is_empty() {
            return Ok(());
        }
        self.at = (self.at as isize + by).clamp(0, self.shown.len() as isize - 1) as usize;
        let (y, v) = ((self.at / COLS) as f32 * CELL, self.view());
        let now = d.unrolled();
        let to = if y < now { y } else if y + CELL > now + v.h { y + CELL - v.h + 6.0 } else { now };
        let m = d.theme.motion.sink();
        d.scroll_to(to, m)?;
        d.paint();
        Ok(())
    }
    /// Escreve o emoji. Com Shift, o painel fica para mais um.
    fn put(&mut self, d: &mut Desk<Self>, i: usize) -> Result<()> {
        let Some((face, ..)) = self.shown.get(i).cloned() else { return Ok(()) };
        self.recent.retain(|r| *r != face);
        self.recent.insert(0, face.clone());
        self.recent.truncate(RECENT);
        self.at = i;
        d.store();
        let stay = win::held(VK_SHIFT);
        if !write::into(self.to, &face) {
            // Sem um lugar para escrever, fica copiado.
            let _ = ops::put_text(d.hwnd, &face);
            d.say(tr!("{} copiado", face));
            return Ok(());
        }
        if stay {
            win::show(d.hwnd);
            d.paint();
        } else {
            d.quit();
        }
        Ok(())
    }
}

impl Program for Emoji {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothEmoji", name: "Emojis", folder: "Smooth Emoji", icon: '\u{E76E}', size: SIZE, min: (200.0, 200.0) };

    fn new(d: &mut Desk<Self>) -> Result<Self> {
        let (to, at) = write::place(d.hwnd, SIZE);
        d.panel = true;
        win::panel(d.hwnd, at, SIZE);
        let recent: Vec<String> = d.saved("recentes").unwrap_or("").split(' ').filter(|s| !s.is_empty()).map(str::to_string).collect();
        let tone = d.saved("tom").and_then(|t| t.parse().ok()).filter(|t| *t < TONES.len()).unwrap_or(0);
        let mut parts = load();
        for p in parts.iter_mut().filter(|p| !p.plain) {
            p.all.retain(|o| d.gfx.shared.draws(o.face));
        }
        let sheet = Sheet::new(d.hwnd, d.k, None);
        let mut e = Emoji { parts, part: if recent.is_empty() { 1 } else { 0 }, recent, tone, query: Field::default(), query_x: 0.0, shown: vec![], at: 0, to, sheet, k: 0.0 };
        e.fill();
        d.timer(FRONT, 80);
        Ok(e)
    }
    fn placed(&mut self, d: &mut Desk<Self>, _: bool) -> Result<()> {
        if self.k != d.k {
            self.k = d.k;
            self.open_sheet(d);
        }
        Ok(())
    }
    fn closing(&mut self, d: &mut Desk<Self>) -> bool {
        win::hide(d.hwnd);
        self.sheet.save();
        true
    }
    fn keep(&self) -> Vec<(&'static str, String)> {
        vec![("recentes", self.recent.join(" ")), ("tom", self.tone.to_string())]
    }
    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (pal, (w, h)) = (ui.pal, ui.size);
        let f = rect(12.0, 12.0, w - 24.0 - 46.0, 36.0);
        self.query_x = ui.field(p, f, '\u{E721}', tr!("Procurar: coração, festa, seta…"), &self.query, true, Act::Search);
        if !self.query.is_empty() {
            ui.icon(p, rect(f.right() - 32.0, f.y + 5.0, 26.0, 26.0), '\u{E711}', false, "", Act::Clear);
        }
        let t = rect(w - 12.0 - 38.0, 12.0, 38.0, 36.0);
        one(p, &self.sheet, &paint_skin("✋", self.tone), false, t, 18.0, pal.text);
        ui.push_tip(t, Act::Tone, tr!("Tom de pele"));
        // As partes.
        let each = (w - 24.0) / (self.parts.len() + 1) as f32;
        for i in 0..=self.parts.len() {
            let r = rect(12.0 + i as f32 * each, 56.0, each, 34.0);
            let on = self.query.is_empty() && i == self.part;
            if on {
                p.fill(r.inset(1.0, 0.0), 10.0, pal.raised);
            }
            if i == 0 {
                p.icon('\u{E823}', r, 15.0, if on { pal.text } else { pal.dim });
            } else {
                one(p, &self.sheet, self.parts[i - 1].icon, self.parts[i - 1].plain, r, 16.0, pal.text);
            }
            ui.push_tip(r, Act::Part(i), if i == 0 { tr!("Usados há pouco") } else { lang::t(self.parts[i - 1].name) });
        }
        if self.shown.is_empty() {
            let t = if self.query.is_empty() { tr!("O que você usar aparece aqui").to_string() } else { tr!("Nada com “{}”", self.query.string()) };
            p.text(&t, self.view(), style(13.0, 400, pal.dim, Align::Center));
        }
        // O escolhido.
        let y = h - FOOT;
        p.fill(rect(12.0, y, w - 24.0, 1.0), 0.0, pal.line);
        if let Some((face, name, sign)) = self.shown.get(self.at) {
            one(p, &self.sheet, face, *sign, rect(12.0, y + 6.0, 30.0, 28.0), 18.0, pal.text);
            let mut c = name.chars();
            let name: String = c.next().into_iter().flat_map(char::to_uppercase).chain(c).collect();
            p.text(&name, rect(48.0, y + 6.0, w - 210.0, 28.0), style(12.5, 500, pal.text, Align::Left));
            p.text(ui.said.as_deref().unwrap_or(tr!("Shift: escrever vários")), rect(w - 160.0, y + 6.0, 146.0, 28.0), style(11.5, 400, pal.faint, Align::Right));
        }
    }
    fn body(&mut self, _: (f32, f32)) -> Option<(Rect, f32)> {
        Some((self.view(), self.shown.len().div_ceil(COLS) as f32 * CELL + 6.0))
    }
    fn draw_body(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        for (i, (face, name, sign)) in self.shown.iter().enumerate() {
            let r = rect((i % COLS) as f32 * CELL, (i / COLS) as f32 * CELL, CELL, CELL);
            if i == self.at {
                p.fill(r.inset(1.5, 1.5), 10.0, pal.raised);
                p.stroke(r.inset(1.5, 1.5), 10.0, 1.2, pal.accent.alpha(0.8));
            }
            one(p, &self.sheet, face, *sign, r, 22.0, pal.text);
            ui.push_tip(r.inset(1.5, 1.5), Act::One(i), name);
        }
    }
    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        match a {
            Act::Part(i) => self.go(d, i)?,
            Act::One(i) => self.put(d, i)?,
            Act::Search => {}
            Act::Clear => {
                self.query = Field::default();
                self.search(d)?;
            }
            Act::Tone => {
                let rows: Vec<Row<Act>> = [tr!("Amarelo"), tr!("Claro"), tr!("Meio claro"), tr!("Médio"), tr!("Meio escuro"), tr!("Escuro")]
                    .into_iter()
                    .enumerate()
                    .map(|(i, text)| Row::Item(Item { icon: if i == self.tone { '\u{E73E}' } else { ' ' }, text, keys: "", on: true, red: false, act: Act::SetTone(i) }))
                    .collect();
                d.menu((d.size.0 - 60.0, 50.0), &rows)?;
            }
            Act::SetTone(i) => {
                self.tone = i;
                self.sheet.want([paint_skin("✋", i).as_str()].into_iter());
                let at = self.at;
                self.fill();
                self.at = at.min(self.shown.len().saturating_sub(1));
                d.store();
                d.paint();
            }
            Act::Copy(i) => {
                if let Some((face, ..)) = self.shown.get(i) {
                    let _ = ops::put_text(d.hwnd, face);
                    d.quit();
                }
            }
            Act::Forget => {
                self.recent.clear();
                d.store();
                self.fill();
                d.paint();
            }
        }
        Ok(())
    }
    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        match e {
            // Clicou fora: o painel sai do caminho.
            Ev::Active(false) if !cfg!(debug_assertions) && !d.busy() => d.quit(),
            Ev::Timer(FRONT) => {
                d.stop(FRONT);
                write::front(d.hwnd);
            }
            Ev::Wake => {
                // As que ninguém está vendo entram caladas.
                let came = self.sheet.take();
                if came.iter().any(|c| self.shown.iter().any(|s| s.0 == *c) || self.parts.iter().any(|p| p.icon == c) || *c == paint_skin("✋", self.tone)) {
                    d.paint();
                }
            }
            Ev::Menu(x, y) => {
                let (x, y) = (x as f32 / d.k, y as f32 / d.k);
                let v = self.view();
                if v.contains(x, y) {
                    let i = ((y - v.y + d.unrolled()) / CELL) as usize * COLS + ((x - v.x) / CELL) as usize;
                    let mut rows = vec![];
                    if i < self.shown.len() {
                        self.at = i;
                        rows.push(Row::Item(Item { icon: '\u{E8C8}', text: tr!("Copiar"), keys: "Ctrl+C", on: true, red: false, act: Act::Copy(i) }));
                    }
                    if self.part == 0 && self.query.is_empty() && !self.recent.is_empty() {
                        rows.push(Row::Item(Item { icon: '\u{E74D}', text: tr!("Esquecer os usados"), keys: "", on: true, red: true, act: Act::Forget }));
                    }
                    if !rows.is_empty() {
                        d.paint();
                        d.menu((x, y), &rows)?;
                    }
                }
            }
            Ev::Char(c) if !c.is_control() => {
                self.query.insert(&c.to_string());
                self.search(d)?;
            }
            Ev::Key(k) => {
                let k = VIRTUAL_KEY(k);
                let (ctrl, shift) = (win::held(VK_CONTROL), win::held(VK_SHIFT));
                match k {
                    VK_ESCAPE if !self.query.is_empty() => {
                        self.query = Field::default();
                        self.search(d)?;
                    }
                    VK_ESCAPE => d.quit(),
                    VK_RETURN => self.put(d, self.at)?,
                    VK_TAB => {
                        let n = self.parts.len() + 1;
                        self.go(d, (self.part + if shift { n - 1 } else { 1 }) % n)?;
                    }
                    VK_LEFT => self.step(d, -1)?,
                    VK_RIGHT => self.step(d, 1)?,
                    VK_UP => self.step(d, -(COLS as isize))?,
                    VK_DOWN => self.step(d, COLS as isize)?,
                    VK_PRIOR => self.step(d, -(COLS as isize * 7))?,
                    VK_NEXT => self.step(d, COLS as isize * 7)?,
                    VK_C if ctrl => self.act(d, Act::Copy(self.at))?,
                    _ => {
                        if self.query.key(k, ctrl, shift) == Did::Changed {
                            self.search(d)?;
                        } else {
                            d.paint();
                        }
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
}

fn main() {
    shell::run::<Emoji>();
}

#[cfg(test)]
mod tests {
    use super::*;
    fn e() -> Emoji {
        Emoji { parts: load(), part: 1, recent: vec![], tone: 0, query: Field::default(), query_x: 0.0, shown: vec![], at: 0, to: HWND::default(), sheet: Sheet::new(HWND::default(), 1.0, None), k: 1.0 }
    }
    #[test]
    fn acha_em_portugues() {
        let mut m = e();
        assert_eq!(m.parts.len(), 9);
        assert!(m.parts.iter().map(|p| p.all.len()).sum::<usize>() > 1400);
        for (q, face) in [("coracao", "❤️"), ("Pão", "🍞"), ("cachorro", "🐶"), ("rir kkk", "🤣"), ("joinha", "👍"), ("cafe", "☕"), ("delta", "∆"), ("hashtag", "#️⃣")] {
            m.query = Field::new(q);
            m.fill();
            let v: Vec<&str> = m.shown.iter().take(6).map(|x| x.0.as_str()).collect();
            assert!(v.contains(&face), "{q}: {v:?}");
        }
        m.query = Field::new("xyzw");
        m.fill();
        assert!(m.shown.is_empty());
    }
    #[test]
    fn nomes_em_ingles() {
        assert_eq!(english("😂"), "face with tears of joy");
        assert_eq!(english("❤️"), "red heart");
        assert_eq!(english("🇧🇷"), "flag brazil");
        assert_eq!(english("🧑‍🚀"), "adult rocket");
    }
    #[test]
    fn tom_de_pele() {
        assert_eq!(paint_skin("👍", 3), "👍🏽");
        assert_eq!(paint_skin("☝️", 1), "☝🏻");
        assert_eq!(paint_skin("🧑‍🚀", 5), "🧑🏿‍🚀");
        assert_eq!(paint_skin("🍕", 5), "🍕");
        assert_eq!(e().name("☝🏻"), "um dedo atenção");
    }
}
