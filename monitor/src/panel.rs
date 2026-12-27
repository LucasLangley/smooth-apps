//! O painel que fica por cima de tudo, até de um jogo em janela: poucos números, sempre à vista.
//! É outra cópia do programa. As escolhas ficam num arquivo que a janela grande também escreve.
use crate::meter::{self, percent, rate, Dev, Kind};
use crate::past::{top_bytes, Past};
use crate::{fake, hue};
use smooth_base::theme::{self, Theme};
use smooth_base::{lang, shell, style, tr, win};
use smooth_compose::glass::fade;
use smooth_compose::{Align, Gfx, Layer};
use smooth_shapes::color::Color;
use smooth_shapes::{rect, Rect};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::System::WinRT::*;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_numerics::Vector2;

pub const CLASS: PCWSTR = w!("SmoothPanel");
/// A janela grande mudou o arquivo das escolhas.
pub const READ: u32 = WM_APP + 9;
const RING: u32 = WM_APP + 1;
const HIGH: f32 = 38.0;
const WIDE: f32 = 236.0;
const GAP: f32 = 8.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Item {
    Cpu,
    Gpu,
    Mem,
    Disk,
    Net,
    Time,
}
pub const ITEMS: [(Item, &str); 6] = [(Item::Cpu, "cpu"), (Item::Gpu, "gpu"), (Item::Mem, "mem"), (Item::Disk, "disco"), (Item::Net, "rede"), (Item::Time, "hora")];
impl Item {
    pub fn name(self) -> &'static str {
        match self {
            Item::Cpu => tr!("Processador"),
            Item::Gpu => tr!("Placa de vídeo"),
            Item::Mem => tr!("Memória"),
            Item::Disk => tr!("Disco"),
            Item::Net => tr!("Rede"),
            Item::Time => tr!("Hora"),
        }
    }
    fn short(self) -> &'static str {
        match self {
            Item::Cpu => "CPU",
            Item::Gpu => "GPU",
            Item::Mem => "RAM",
            Item::Disk => tr!("Disco"),
            Item::Net => tr!("Rede"),
            Item::Time => tr!("Hora"),
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Wish {
    pub items: Vec<Item>,
    /// Em pé, com gráficos; senão, numa tira.
    pub tall: bool,
    /// O clique vai para o que está embaixo.
    pub thru: bool,
    /// O canto de cima, em pixels da tela.
    pub at: Option<(i32, i32)>,
}
impl Default for Wish {
    fn default() -> Wish {
        Wish { items: vec![Item::Cpu, Item::Gpu, Item::Mem, Item::Net], tall: false, thru: false, at: None }
    }
}
impl Wish {
    fn parse(s: &str) -> Wish {
        let mut w = Wish::default();
        for (k, v) in s.lines().filter_map(|l| l.split_once('=')) {
            match k {
                "itens" => {
                    let v: Vec<&str> = v.split(' ').collect();
                    let l: Vec<Item> = ITEMS.iter().filter(|i| v.contains(&i.1)).map(|i| i.0).collect();
                    if !l.is_empty() {
                        w.items = l;
                    }
                }
                "alto" => w.tall = v == "1",
                "passa" => w.thru = v == "1",
                "lugar" => w.at = v.split_once(' ').and_then(|(x, y)| Some((x.parse().ok()?, y.parse().ok()?))),
                _ => {}
            }
        }
        w
    }
    fn text(&self) -> String {
        let l: Vec<&str> = ITEMS.iter().filter(|i| self.items.contains(&i.0)).map(|i| i.1).collect();
        format!("itens={}\nalto={}\npassa={}\n{}", l.join(" "), self.tall as u8, self.thru as u8, self.at.map_or(String::new(), |a| format!("lugar={} {}\n", a.0, a.1)))
    }
    fn file() -> Option<PathBuf> {
        Some(shell::folder("Smooth Monitor")?.join(if cfg!(debug_assertions) { "painel-teste.txt" } else { "painel.txt" }))
    }
    pub fn load() -> Wish {
        Self::file().and_then(|f| std::fs::read_to_string(f).ok()).map_or_else(Wish::default, |s| Wish::parse(&s))
    }
    pub fn save(&self) {
        if let Some(f) = Self::file() {
            let _ = std::fs::create_dir_all(f.parent().unwrap_or(&f));
            let _ = std::fs::write(f, self.text());
        }
    }
    /// Põe ou tira um item. O último não sai: o painel ficaria vazio.
    pub fn flip(&mut self, i: Item) {
        if !self.items.contains(&i) {
            self.items.push(i);
        } else if self.items.len() > 1 {
            self.items.retain(|x| *x != i);
        }
    }
}
/// O painel aberto, se houver.
pub fn open() -> Option<HWND> {
    unsafe { FindWindowW(CLASS, None).ok() }
}
pub fn close(h: HWND) {
    let _ = unsafe { PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)) };
}
/// As escolhas mudaram: avisa o painel aberto.
pub fn tell(h: HWND) {
    let _ = unsafe { PostMessageW(Some(h), READ, WPARAM(0), LPARAM(0)) };
}

#[derive(Clone, Copy, PartialEq)]
enum Ev {
    Move(i32, i32),
    Down(i32, i32),
    Up(i32, i32),
    Leave,
    Ring,
    Moved,
    Read,
    Look,
}
#[derive(Clone, Copy, PartialEq)]
enum Do {
    Tall,
    Thru,
    Close,
}
thread_local! {
    static QUEUE: RefCell<Vec<Ev>> = const { RefCell::new(vec![]) };
    /// Onde o ponteiro pegou a janela para arrastar.
    static GRIP: Cell<(i32, i32)> = const { Cell::new((0, 0)) };
}
/// Perto da borda, o painel encosta nela, com uma folga.
fn stick(r: RECT, a: RECT, k: f32) -> RECT {
    let (gap, near) = ((GAP * k) as i32, (18.0 * k) as i32);
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    let side = |v: i32, len: i32, lo: i32, hi: i32| {
        if (v - lo - gap).abs() < near { lo + gap } else if (hi - gap - v - len).abs() < near { hi - gap - len } else { v }
    };
    let (x, y) = (side(r.left, w, a.left, a.right), side(r.top, h, a.top, a.bottom));
    RECT { left: x, top: y, right: x + w, bottom: y + h }
}
fn area(m: HMONITOR) -> RECT {
    let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let _ = unsafe { GetMonitorInfoW(m, &mut i) };
    i.rcMonitor
}
extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let (x, y) = (l.0 as i16 as i32, (l.0 >> 16) as i16 as i32);
    let push = |e| QUEUE.with_borrow_mut(|q| q.push(e));
    unsafe {
        match m {
            WM_MOUSEMOVE => {
                let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
                // Nos testes o ponteiro é de mentira, e o Windows diria na hora que ele saiu.
                if !cfg!(debug_assertions) {
                    let _ = TrackMouseEvent(&mut t);
                }
                push(Ev::Move(x, y));
            }
            WM_MOUSELEAVE => push(Ev::Leave),
            WM_LBUTTONDOWN => push(Ev::Down(x, y)),
            WM_LBUTTONUP => push(Ev::Up(x, y)),
            RING | WM_TIMER => push(Ev::Ring),
            READ => push(Ev::Read),
            WM_SETTINGCHANGE | WM_DPICHANGED | WM_DISPLAYCHANGE => push(Ev::Look),
            WM_ENTERSIZEMOVE => {
                let (mut p, mut r) = (POINT::default(), RECT::default());
                let _ = GetCursorPos(&mut p);
                let _ = GetWindowRect(h, &mut r);
                GRIP.set((p.x - r.left, p.y - r.top));
            }
            WM_MOVING => {
                // Sai do ponteiro, e não do que o Windows propõe: assim, encostado, ele ainda desgruda.
                let r = &mut *(l.0 as *mut RECT);
                let mut p = POINT::default();
                let _ = GetCursorPos(&mut p);
                let g = GRIP.get();
                let free = RECT { left: p.x - g.0, top: p.y - g.1, right: p.x - g.0 + r.right - r.left, bottom: p.y - g.1 + r.bottom - r.top };
                *r = stick(free, area(MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST)), win::scale(h));
                return LRESULT(1);
            }
            WM_EXITSIZEMOVE => push(Ev::Moved),
            WM_CLOSE => PostQuitMessage(0),
            WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
            WM_SETCURSOR => {
                if let Ok(c) = LoadCursorW(None, IDC_ARROW) {
                    SetCursor(Some(c));
                }
                return LRESULT(1);
            }
            WM_ERASEBKGND => return LRESULT(1),
            _ => return DefWindowProcW(h, m, w, l),
        }
        LRESULT(0)
    }
}
/// O que um item mostra.
#[derive(Clone, Default, Debug, PartialEq)]
struct Show {
    value: String,
    more: String,
    /// 0 está bem, 1 está alto, 2 está quente demais.
    heat: u8,
}
struct Panel {
    hwnd: HWND,
    gfx: Rc<Gfx>,
    layer: Layer,
    look: Theme,
    k: f32,
    wish: Wish,
    devs: Vec<Dev>,
    past: [[Past; 2]; 5],
    over: bool,
    at: Option<Do>,
    hits: Vec<(Rect, Do)>,
    size: (f32, f32),
}
fn busiest<'a>(d: &'a [Dev], k: Kind) -> Option<&'a Dev> {
    d.iter().filter(|d| d.kind == k).max_by(|a, b| (a.now[0] + a.now[1]).total_cmp(&(b.now[0] + b.now[1])))
}
fn cell(i: Item, devs: &[Dev]) -> Show {
    let hot = |v: f32| (v >= 90.0) as u8;
    let one = |d: &Dev, more: String| Show { value: percent(d.now[0]), more, heat: hot(d.now[0]) };
    match i {
        Item::Cpu => busiest(devs, Kind::Cpu).map(|d| one(d, String::new())),
        Item::Gpu => busiest(devs, Kind::Gpu).map(|d| {
            let mut c = one(d, d.heat.map_or(String::new(), |t| format!("{t:.0} °C")));
            // Uma placa cheia é normal num jogo; quente demais, não.
            c.heat = d.heat.map_or(0, |t| if t >= 88.0 { 2 } else { (t >= 80.0) as u8 });
            c
        }),
        Item::Mem => busiest(devs, Kind::Mem).map(|d| one(d, d.short.split(' ').take(2).collect::<Vec<_>>().join(" "))),
        Item::Disk => busiest(devs, Kind::Disk).map(|d| Show { value: rate(d.now[0] + d.now[1]), ..Default::default() }),
        Item::Net => busiest(devs, Kind::Net).map(|d| Show { value: format!("↓ {}", rate(d.now[0])), more: format!("↑ {}", rate(d.now[1])), heat: 0 }),
        Item::Time => Some(Show { value: hour(), ..Default::default() }),
    }
    .unwrap_or(Show { value: "–".into(), ..Default::default() })
}
fn hour() -> String {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    let h = if lang::comma() == "," { t.wHour } else { (t.wHour + 11) % 12 + 1 };
    format!("{h}:{:02}", t.wMinute)
}
impl Panel {
    fn take(&mut self, devs: Vec<Dev>) {
        self.devs = devs;
        for (n, k) in [Kind::Cpu, Kind::Gpu, Kind::Mem, Kind::Disk, Kind::Net].into_iter().enumerate() {
            let v = busiest(&self.devs, k).map_or([f32::NAN; 2], |d| d.now);
            self.past[n][0].push(v[0]);
            self.past[n][1].push(v[1]);
        }
    }
    /// As larguras de cada valor e do que vem depois: as do maior que cabe lá, para nada dançar a cada segundo.
    fn room(&self, i: Item) -> (f32, f32) {
        let m = |s: &str, size: f32, w: u16| self.layer_text(s, size, w);
        let b = |v: f32| m(&format!("↓ {}", rate(v)), 13.0, 650);
        let flow = b(888.8e6).max(b(888.8e3));
        match i {
            Item::Cpu => (m("100%", 13.0, 650), 0.0),
            Item::Gpu => (m("100%", 13.0, 650), if self.devs.iter().any(|d| d.heat.is_some()) { m("88 °C", 12.0, 500) } else { 0.0 }),
            Item::Mem => (m("100%", 13.0, 650), m("88,8 GB", 12.0, 500)),
            Item::Disk => (flow, 0.0),
            Item::Net => (flow, flow),
            Item::Time => (m("88:88", 13.0, 650), 0.0),
        }
    }
    fn layer_text(&self, s: &str, size: f32, w: u16) -> f32 {
        self.gfx.shared.measure(s, size, w, None).0
    }
    fn paint(&mut self) -> Result<()> {
        let pal = self.look.pal;
        let items: Vec<(Item, Show)> = ITEMS.iter().filter(|i| self.wish.items.contains(&i.0)).map(|i| (i.0, cell(i.0, &self.devs))).collect();
        let tall = |i: Item| if i == Item::Time { 32.0 } else { 52.0 };
        // Cada item da tira: onde começa, o nome, o valor e o resto.
        let mut spots = vec![];
        let mut x = 16.0;
        for (i, _) in &items {
            let (n, (v, m)) = (self.layer_text(i.short(), 12.0, 500) + 7.0, self.room(*i));
            spots.push((x, n, v, m));
            x += n + v + if m > 0.0 { m + 8.0 } else { 0.0 } + 25.0;
        }
        let size = if self.wish.tall { (WIDE, items.iter().map(|i| tall(i.0)).sum::<f32>() + 12.0) } else { (x - 9.0, HIGH) };
        if size != self.size {
            self.size = size;
            self.fit();
        }
        let ink = |h: u8| match h {
            0 => pal.text,
            1 => pal.warn,
            _ => pal.bad,
        };
        let radius = if self.wish.tall { 16.0 } else { 13.0 };
        let mut hits = vec![];
        self.layer.paint(size.0, size.1, self.k, |p| {
            p.fill(p.area(), radius, pal.solid.alpha(0.86));
            p.stroke(p.area(), radius, 1.0, pal.line);
            let mut y = 6.0;
            for (n, (i, c)) in items.iter().enumerate() {
                if !self.wish.tall {
                    let (x, a, v, m) = spots[n];
                    if n > 0 {
                        p.fill(rect(x - 13.0, 11.0, 1.0, size.1 - 22.0), 0.0, pal.line);
                    }
                    p.text(i.short(), rect(x, 0.0, a, size.1), style(12.0, 500, pal.dim, Align::Left));
                    p.text(&c.value, rect(x + a, 0.0, v + 1.0, size.1), style(13.0, 650, if *i == Item::Gpu { pal.text } else { ink(c.heat) }, Align::Right));
                    p.text(&c.more, rect(x + a + v + 8.0, 0.0, m + 1.0, size.1), style(if *i == Item::Net { 13.0 } else { 12.0 }, if *i == Item::Net { 650 } else { 500 }, if *i == Item::Net { pal.text } else if c.heat > 0 && *i == Item::Gpu { ink(c.heat) } else { pal.dim }, Align::Left));
                    continue;
                }
                let r = rect(14.0, y, size.0 - 28.0, tall(*i));
                y += r.h;
                p.text(i.short(), rect(r.x, r.y + 5.0, 60.0, 20.0), style(12.0, 500, pal.dim, Align::Left));
                let v = p.measure(&c.value, 14.0, 650);
                p.text(&c.value, rect(r.right() - v - 2.0, r.y + 5.0, v + 3.0, 20.0), style(14.0, 650, if *i == Item::Gpu { pal.text } else { ink(c.heat) }, Align::Right));
                p.text(&c.more, rect(r.x + 40.0, r.y + 5.0, r.w - 50.0 - v, 20.0), style(12.0, 500, if c.heat > 0 && *i == Item::Gpu { ink(c.heat) } else { pal.dim }, Align::Right));
                if let Some(h) = self.past.get(*i as usize) {
                    let g = rect(r.x, r.y + 28.0, r.w, 18.0);
                    p.fill(rect(g.x, g.bottom(), g.w, 1.0), 0.0, pal.line);
                    let flow = matches!(i, Item::Disk | Item::Net);
                    let most = if flow { top_bytes(h.iter().flat_map(|h| h.last(60)).filter(|v| v.is_finite()).fold(0.0, f32::max)) } else { 100.0 };
                    let line = |k: usize, col: Color| {
                        let v: Vec<f32> = h[k].points(60, 60).iter().map(|v| v / most).collect();
                        let w = g.w * (v.len().saturating_sub(1) as f32 / 59.0).min(1.0);
                        p.chart(rect(g.right() - w, g.y, w, g.h), &v, 1.5, col, true);
                    };
                    line(0, hue(&pal, 0));
                    if flow {
                        line(1, hue(&pal, 1));
                    }
                }
            }
            // Os botões só aparecem com o ponteiro em cima.
            if self.over {
                let b = rect(size.0 - 100.0, 4.0, 95.0, 30.0);
                p.fill(b, 10.0, pal.solid);
                p.stroke(b, 10.0, 1.0, pal.line);
                for (n, (g, d)) in [(if self.wish.tall { '\u{E745}' } else { '\u{E746}' }, Do::Tall), ('\u{E7C9}', Do::Thru), ('\u{E711}', Do::Close)].into_iter().enumerate() {
                    let r = rect(b.x + 2.0 + n as f32 * 31.0, b.y + 2.0, 29.0, 26.0);
                    if self.at == Some(d) {
                        p.fill(r, 8.0, pal.track);
                    }
                    p.icon(g, r, 13.0, if self.at == Some(d) { pal.text } else { pal.dim });
                    hits.push((r, d));
                }
                // O que o botão faz: na tira, ao lado dele; em pé, embaixo.
                if let Some(d) = self.at {
                    let s = match d {
                        Do::Tall => if self.wish.tall { tr!("Numa tira") } else { tr!("Em pé, com gráficos") },
                        Do::Thru => tr!("O clique passa; volta no Monitor"),
                        Do::Close => tr!("Fechar o painel"),
                    };
                    let w = (p.measure(s, 12.0, 500) + 24.0).min(size.0 - 10.0);
                    let r = if self.wish.tall { rect(size.0 - 5.0 - w, 37.0, w, 28.0) } else { rect((b.x - w - 4.0).max(5.0), 4.0, w.min(b.x - 9.0), 30.0) };
                    p.fill(r, 10.0, pal.solid);
                    p.stroke(r, 10.0, 1.0, pal.line);
                    p.text(s, rect(r.x + 10.0, r.y, r.w - 18.0, r.h), style(12.0, 500, pal.text, Align::Center));
                }
            }
        })?;
        self.hits = hits;
        Ok(())
    }
    /// O tamanho novo, sem sair da tela. Quem estava encostado à direita ou embaixo continua encostado.
    fn fit(&mut self) {
        unsafe {
            let (w, h) = ((self.size.0 * self.k).ceil() as i32, (self.size.1 * self.k).ceil() as i32);
            let mut r = RECT::default();
            let _ = GetWindowRect(self.hwnd, &mut r);
            let a = area(MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST));
            let gap = (GAP * self.k) as i32;
            let (mut x, mut y) = (r.left, r.top);
            if r.right > r.left + 1 {
                if (a.right - r.right - gap).abs() <= 2 {
                    x = r.right - w;
                }
                if (a.bottom - r.bottom - gap).abs() <= 2 {
                    y = r.bottom - h;
                }
            }
            if !cfg!(debug_assertions) {
                x = x.clamp(a.left, (a.right - w).max(a.left));
                y = y.clamp(a.top, (a.bottom - h).max(a.top));
            }
            let _ = SetWindowPos(self.hwnd, Some(HWND_TOPMOST), x, y, w, h, SWP_NOACTIVATE);
        }
    }
    fn thru(&self) {
        unsafe {
            let ex = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE);
            let bit = WS_EX_TRANSPARENT.0 as isize;
            SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, if self.wish.thru { ex | bit } else { ex & !bit });
        }
    }
    fn hit(&self, x: i32, y: i32) -> Option<Do> {
        self.hits.iter().find(|q| q.0.contains(x as f32 / self.k, y as f32 / self.k)).map(|q| q.1)
    }
}
/// Fica na tela até mandarem fechar.
/// Aberto outra vez, fecha o que já está; `quiet`, na entrada do Windows, deixa como está.
pub fn run(quiet: bool) -> Result<()> {
    if let Some(h) = open().filter(|_| !cfg!(debug_assertions)) {
        if !quiet {
            close(h);
        }
        return Ok(());
    }
    unsafe {
        let o = DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA };
        let _queue = CreateDispatcherQueueController(o)?;
        let gfx: Rc<Gfx> = Gfx::new()?;
        let look = theme::read();
        gfx.shared.set_locale(lang::locale());
        gfx.shared.set_family(&look.font);
        let wish = Wish::load();
        let hi: HINSTANCE = GetModuleHandleW(None)?.into();
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: hi, lpszClassName: CLASS, ..Default::default() });
        // Sem lugar guardado, no alto e à direita da tela principal.
        let a = area(MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY));
        let at = wish.at.unwrap_or((a.right, a.top));
        let ex = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP | WS_EX_LAYERED;
        let hwnd = CreateWindowExW(ex, CLASS, &HSTRING::from(tr!("Painel de desempenho")), WS_POPUP, at.0, at.1, 1, 1, None, None, Some(hi), None)?;
        SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA)?;
        let target = gfx.compositor.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(hwnd, true)?;
        let root = gfx.compositor.CreateContainerVisual()?;
        root.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })?;
        target.SetRoot(&root)?;
        let layer = gfx.layer()?;
        root.Children()?.InsertAtTop(&layer.visual)?;
        let fresh = wish.at.is_none();
        let mut p = Panel { hwnd, gfx, layer, look, k: win::scale(hwnd), wish, devs: vec![], past: Default::default(), over: false, at: None, hits: vec![], size: (0.0, 0.0) };
        p.thru();
        let test = cfg!(debug_assertions);
        let (mut turn, mut feed) = (0, None);
        if test {
            for _ in 0..90 {
                p.take(fake::frame(turn, 0).devs);
                turn += 1;
            }
            SetTimer(Some(hwnd), 1, 1000, None);
        } else {
            let me = hwnd.0 as isize;
            feed = Some(meter::start(move || {
                let _ = PostMessageW(Some(HWND(me as _)), RING, WPARAM(0), LPARAM(0));
            }));
        }
        p.paint()?;
        if fresh && !test {
            let gap = (GAP * p.k) as i32;
            let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), a.right - (p.size.0 * p.k) as i32 - gap, a.top + gap, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE);
        }
        fade(&p.layer.visual, Some(0.0), 1.0, p.look.motion.popover(), Duration::ZERO)?;
        let _ = ShowWindow(hwnd, SW_SHOWNA);
        let mut msg = MSG::default();
        'all: while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
            for e in QUEUE.take() {
                match e {
                    Ev::Move(x, y) => {
                        let was = (p.over, p.at);
                        (p.over, p.at) = (true, p.hit(x, y));
                        if was == (p.over, p.at) {
                            continue;
                        }
                    }
                    Ev::Leave => (p.over, p.at) = (false, None),
                    Ev::Down(x, y) if p.hit(x, y).is_none() => {
                        let _ = ReleaseCapture();
                        SendMessageW(hwnd, WM_NCLBUTTONDOWN, Some(WPARAM(HTCAPTION as usize)), Some(LPARAM(0)));
                    }
                    Ev::Down(..) => continue,
                    Ev::Up(x, y) => match p.hit(x, y) {
                        Some(Do::Tall) => {
                            p.wish.tall = !p.wish.tall;
                            p.wish.save();
                        }
                        Some(Do::Thru) => {
                            p.wish.thru = true;
                            p.wish.save();
                            p.thru();
                            (p.over, p.at) = (false, None);
                        }
                        Some(Do::Close) => break 'all,
                        None => continue,
                    },
                    Ev::Ring => {
                        if let Some((_, rx)) = &feed {
                            for f in rx.try_iter().collect::<Vec<_>>() {
                                p.take(f.devs);
                            }
                            // Uma janela aberta depois, também por cima de tudo, pode ter coberto o painel.
                            let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                        } else {
                            p.take(fake::frame(turn, 0).devs);
                            turn += 1;
                        }
                    }
                    Ev::Moved => {
                        let mut r = RECT::default();
                        let _ = GetWindowRect(hwnd, &mut r);
                        p.wish.at = Some((r.left, r.top));
                        p.wish.save();
                    }
                    Ev::Read => {
                        let at = p.wish.at;
                        p.wish = Wish { at, ..Wish::load() };
                        p.thru();
                    }
                    Ev::Look => {
                        p.look = theme::read();
                        p.k = win::scale(hwnd);
                        p.fit();
                    }
                }
                p.paint()?;
            }
        }
        let _ = ShowWindow(hwnd, SW_HIDE);
        drop(feed);
        drop(target);
        let _ = DestroyWindow(hwnd);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn escolhas_vao_e_voltam() {
        let w = Wish { items: vec![Item::Gpu, Item::Time], tall: true, thru: true, at: Some((-1200, 8)) };
        assert_eq!(Wish::parse(&w.text()), w);
        assert_eq!((Wish::parse(""), Wish::parse("itens=nada\nlugar=x y").items), (Wish::default(), Wish::default().items));
        let mut w = Wish { items: vec![Item::Gpu], ..w };
        w.flip(Item::Gpu);
        w.flip(Item::Cpu);
        assert_eq!(w.items, [Item::Gpu, Item::Cpu]);
        w.flip(Item::Gpu);
        assert_eq!(w.items, [Item::Cpu]);
    }
    #[test]
    fn encosta_nas_bordas() {
        let a = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
        let r = |x: i32, y: i32| RECT { left: x, top: y, right: x + 300, bottom: y + 40 };
        let go = |x, y| {
            let s = stick(r(x, y), a, 1.0);
            (s.left, s.top)
        };
        assert_eq!((go(3, 20), go(1600, 1040), go(500, 500), go(-40, 500)), ((8, 8), (1612, 1032), (500, 500), (-40, 500)));
    }
    #[test]
    fn numeros_do_painel() {
        let mut d = fake::frame(5, 0).devs;
        for i in ITEMS {
            assert!(!cell(i.0, &d).value.is_empty());
        }
        let g = d.iter_mut().find(|d| d.kind == Kind::Gpu).unwrap();
        (g.now[0], g.heat) = (99.0, Some(70.0));
        assert_eq!(cell(Item::Gpu, &d), Show { value: "99%".into(), more: "70 °C".into(), heat: 0 });
        d.iter_mut().find(|d| d.kind == Kind::Gpu).unwrap().heat = Some(91.0);
        assert_eq!(cell(Item::Gpu, &d).heat, 2);
        assert_eq!(cell(Item::Net, &[]).value, "–");
    }
}
