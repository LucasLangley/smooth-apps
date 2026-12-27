//! O som de cada programa. Uma thread só dela conversa com o Windows; a janela recebe retratos prontos.
//! A versão de teste usa programas inventados e não mexe em volume nenhum.
use crate::apps;
use smooth_base::pic::Image;
use smooth_base::tr;
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::*;
use windows::Win32::Media::Audio::Endpoints::{IAudioEndpointVolume, IAudioMeterInformation};
use windows::Win32::Media::Audio::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::*;

pub const REAL: bool = !cfg!(debug_assertions);

/// De quem é o volume.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Who {
    Out,
    Mic,
    App(String),
}
#[derive(Clone, Debug, PartialEq)]
pub enum Order {
    Level(Who, f32),
    Mute(Who, bool),
    Use(bool, String),
}
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Side {
    /// O nome interno e o que aparece.
    pub all: Vec<(String, String)>,
    pub at: usize,
    pub level: f32,
    pub mute: bool,
    pub peak: f32,
}
#[derive(Clone, Default, Debug, PartialEq)]
pub struct App {
    pub key: String,
    pub name: String,
    pub level: f32,
    pub mute: bool,
    pub peak: f32,
}
#[derive(Clone, Default, Debug, PartialEq)]
pub struct State {
    pub out: Side,
    pub mic: Side,
    pub apps: Vec<App>,
}
/// A parte que a janela e a thread dividem.
#[derive(Default)]
pub struct Shared {
    pub state: Mutex<State>,
    pub icons: Mutex<HashMap<String, Image>>,
    /// A janela está à vista: vale medir o som muitas vezes por segundo.
    pub watched: AtomicBool,
}

/// De muitos pedidos seguidos do mesmo volume, só o último interessa.
pub fn squeeze(v: Vec<Order>) -> Vec<Order> {
    let mut out: Vec<Order> = vec![];
    for o in v {
        out.retain(|x| match (x, &o) {
            (Order::Level(a, _), Order::Level(b, _)) | (Order::Mute(a, _), Order::Mute(b, _)) => a != b,
            (Order::Use(a, _), Order::Use(b, _)) => a != b,
            _ => true,
        });
        out.push(o);
    }
    out
}
/// Quem faz som vem antes de quem está calado há tempo; fora isso, pelo nome.
pub fn sort(v: &mut [App]) {
    v.sort_by_cached_key(|a| (a.key == SYSTEM, smooth_base::files::plain(&a.name)));
}
pub const SYSTEM: &str = "*";
pub fn apply(s: &mut State, o: &Order) {
    match o {
        Order::Level(Who::Out, v) => s.out.level = *v,
        Order::Level(Who::Mic, v) => s.mic.level = *v,
        Order::Mute(Who::Out, v) => s.out.mute = *v,
        Order::Mute(Who::Mic, v) => s.mic.mute = *v,
        Order::Level(Who::App(k), v) => s.apps.iter_mut().filter(|a| a.key == *k).for_each(|a| a.level = *v),
        Order::Mute(Who::App(k), v) => s.apps.iter_mut().filter(|a| a.key == *k).for_each(|a| a.mute = *v),
        Order::Use(mic, id) => {
            let d = if *mic { &mut s.mic } else { &mut s.out };
            d.at = d.all.iter().position(|x| x.0 == *id).unwrap_or(d.at);
        }
    }
}

pub fn start(bell: impl Fn() + Send + 'static) -> (Arc<Shared>, Sender<Order>) {
    let s = Arc::new(Shared::default());
    s.watched.store(true, Ordering::Relaxed);
    let (tx, rx) = channel::<Order>();
    let me = s.clone();
    if !REAL {
        *s.state.lock().unwrap() = fake();
    }
    std::thread::spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let mut world = World::default();
        let mut listed: Option<Instant> = None;
        loop {
            let watched = me.watched.load(Ordering::Relaxed);
            let mut todo = match rx.recv_timeout(Duration::from_millis(if watched { 40 } else { 1500 })) {
                Ok(o) => vec![o],
                Err(RecvTimeoutError::Timeout) => vec![],
                Err(RecvTimeoutError::Disconnected) => return,
            };
            todo.extend(rx.try_iter());
            let todo = squeeze(todo);
            if !watched && todo.is_empty() {
                continue;
            }
            if !REAL {
                let mut s = me.state.lock().unwrap();
                todo.iter().for_each(|o| apply(&mut s, o));
                if !todo.is_empty() {
                    drop(s);
                    bell();
                }
                continue;
            }
            for o in &todo {
                world.order(o);
            }
            if todo.iter().any(|o| matches!(o, Order::Use(..))) || listed.is_none_or(|t| t.elapsed() > Duration::from_millis(1200)) {
                world.list(&me.icons);
                listed = Some(Instant::now());
            }
            let now = world.look();
            let mut s = me.state.lock().unwrap();
            if differs(&s, &now) {
                *s = now;
                drop(s);
                bell();
            }
        }
    });
    (s, tx)
}
/// Um tremor que não se enxerga não pede um desenho novo.
fn differs(a: &State, b: &State) -> bool {
    let far = |x: f32, y: f32| (x - y).abs() > 0.004 || (x == 0.0) != (y == 0.0);
    let flat = |s: &State| {
        let mut s = s.clone();
        (s.out.peak, s.mic.peak) = (0.0, 0.0);
        s.apps.iter_mut().for_each(|a| a.peak = 0.0);
        s
    };
    far(a.out.peak, b.out.peak) || far(a.mic.peak, b.mic.peak) || a.apps.len() != b.apps.len() || a.apps.iter().zip(&b.apps).any(|(x, y)| far(x.peak, y.peak)) || flat(a) != flat(b)
}

// O Windows de verdade.

/// Não está nos manuais, mas é por onde todo trocador de som passa desde o Windows 7.
#[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: IUnknown {
    fn a(&self) -> HRESULT;
    fn b(&self) -> HRESULT;
    fn c(&self) -> HRESULT;
    fn d(&self) -> HRESULT;
    fn e(&self) -> HRESULT;
    fn f(&self) -> HRESULT;
    fn g(&self) -> HRESULT;
    fn h(&self) -> HRESULT;
    fn i(&self) -> HRESULT;
    fn j(&self) -> HRESULT;
    fn set_default(&self, id: PCWSTR, role: ERole) -> HRESULT;
}
const POLICY: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

struct Voice {
    vol: ISimpleAudioVolume,
    meter: Option<IAudioMeterInformation>,
}
#[derive(Default)]
struct End {
    all: Vec<(String, String)>,
    at: usize,
    vol: Option<IAudioEndpointVolume>,
    meter: Option<IAudioMeterInformation>,
}
#[derive(Default)]
struct World {
    out: End,
    mic: End,
    apps: Vec<(App, Vec<Voice>)>,
    /// O nome de cada programa já perguntado.
    names: HashMap<String, String>,
}
fn take(p: PWSTR) -> String {
    unsafe {
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as _));
        s
    }
}
fn devices() -> Result<IMMDeviceEnumerator> {
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}
fn exe(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let (mut b, mut n) = ([0u16; 1024], 1024);
        let r = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n);
        let _ = CloseHandle(h);
        r.ok().map(|_| String::from_utf16_lossy(&b[..n as usize]))
    }
}
/// Como o próprio programa se chama, ou o nome do arquivo.
fn title(path: &str) -> String {
    let ask = || unsafe {
        let p = HSTRING::from(path);
        let n = GetFileVersionInfoSizeW(&p, None);
        let mut b = vec![0u8; n as usize];
        GetFileVersionInfoW(&p, None, n, b.as_mut_ptr() as _).ok()?;
        let (mut at, mut len) = (std::ptr::null_mut(), 0);
        let mut lang = (0x409u16, 0x4b0u16);
        if VerQueryValueW(b.as_ptr() as _, w!("\\VarFileInfo\\Translation"), &mut at, &mut len).as_bool() && len >= 4 {
            lang = *(at as *const (u16, u16));
        }
        let key = HSTRING::from(format!("\\StringFileInfo\\{:04x}{:04x}\\FileDescription", lang.0, lang.1));
        if !VerQueryValueW(b.as_ptr() as _, &key, &mut at, &mut len).as_bool() || len < 2 {
            return None;
        }
        let s = String::from_utf16_lossy(std::slice::from_raw_parts(at as *const u16, len as usize)).trim_end_matches('\0').trim().to_string();
        (!s.is_empty()).then_some(s)
    };
    ask().unwrap_or_else(|| Path::new(path).file_stem().unwrap_or_default().to_string_lossy().into_owned())
}
fn end(mic: bool) -> Result<End> {
    unsafe {
        let e = devices()?;
        let flow = if mic { eCapture } else { eRender };
        let mut s = End::default();
        let all = e.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE)?;
        for i in 0..all.GetCount()? {
            let d = all.Item(i)?;
            let name = d.OpenPropertyStore(STGM_READ).and_then(|p| p.GetValue(&PKEY_Device_FriendlyName)).map(|v| v.to_string()).unwrap_or_default();
            s.all.push((take(d.GetId()?), name));
        }
        if s.all.is_empty() {
            return Ok(s);
        }
        let d = e.GetDefaultAudioEndpoint(flow, eConsole)?;
        let now = take(d.GetId()?);
        s.at = s.all.iter().position(|x| x.0 == now).unwrap_or(0);
        s.vol = d.Activate(CLSCTX_ALL, None).ok();
        // Medir o microfone não abre o microfone: só mostra o som se algum programa já o usa.
        s.meter = d.Activate(CLSCTX_ALL, None).ok();
        Ok(s)
    }
}
impl World {
    fn list(&mut self, icons: &Mutex<HashMap<String, Image>>) {
        self.out = end(false).unwrap_or_default();
        self.mic = end(true).unwrap_or_default();
        self.apps.clear();
        let _ = self.voices(icons);
    }
    fn voices(&mut self, icons: &Mutex<HashMap<String, Image>>) -> Result<()> {
        unsafe {
            let e = devices()?;
            for (id, _) in &self.out.all {
                // Um programa pode estar mandando o som para outra caixa que não a principal.
                let Ok(d) = e.GetDevice(&HSTRING::from(id)) else { continue };
                let Ok(m) = d.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else { continue };
                let Ok(all) = m.GetSessionEnumerator() else { continue };
                for i in 0..all.GetCount().unwrap_or(0) {
                    let Ok(c) = all.GetSession(i).and_then(|c| c.cast::<IAudioSessionControl2>()) else { continue };
                    if c.GetState().unwrap_or(AudioSessionStateExpired) == AudioSessionStateExpired {
                        continue;
                    }
                    let Ok(vol) = c.cast::<ISimpleAudioVolume>() else { continue };
                    let system = c.IsSystemSoundsSession() == S_OK;
                    let (key, name) = if system {
                        (SYSTEM.to_string(), tr!("Sons do Windows").to_string())
                    } else {
                        let Some(p) = c.GetProcessId().ok().and_then(exe) else { continue };
                        let own = c.GetDisplayName().map(take).unwrap_or_default();
                        let name = self.names.entry(p.clone()).or_insert_with(|| title(&p)).clone();
                        let key = p.to_lowercase();
                        if let std::collections::hash_map::Entry::Vacant(v) = icons.lock().unwrap().entry(key.clone()) {
                            if let Some(i) = apps::icon(Path::new(&p), 64) {
                                v.insert(i);
                            }
                        }
                        (key, if own.is_empty() || own.starts_with('@') { name } else { own })
                    };
                    let v = Voice { meter: c.cast().ok(), vol };
                    match self.apps.iter_mut().find(|a| a.0.key == key) {
                        Some(a) => a.1.push(v),
                        None => self.apps.push((App { key, name, ..Default::default() }, vec![v])),
                    }
                }
            }
            Ok(())
        }
    }
    fn look(&self) -> State {
        let peak = |m: &Option<IAudioMeterInformation>| m.as_ref().and_then(|m| unsafe { m.GetPeakValue() }.ok()).unwrap_or(0.0);
        let side = |e: &End| Side {
            all: e.all.clone(),
            at: e.at,
            level: e.vol.as_ref().and_then(|v| unsafe { v.GetMasterVolumeLevelScalar() }.ok()).unwrap_or(0.0),
            mute: e.vol.as_ref().and_then(|v| unsafe { v.GetMute() }.ok()).is_some_and(|b| b.as_bool()),
            peak: peak(&e.meter),
        };
        let mut apps: Vec<App> = self
            .apps
            .iter()
            .map(|(a, v)| App {
                level: v.iter().filter_map(|v| unsafe { v.vol.GetMasterVolume() }.ok()).fold(0.0, f32::max),
                mute: v.iter().all(|v| unsafe { v.vol.GetMute() }.is_ok_and(|b| b.as_bool())),
                peak: v.iter().map(|v| peak(&v.meter)).fold(0.0, f32::max),
                ..a.clone()
            })
            .collect();
        sort(&mut apps);
        State { out: side(&self.out), mic: side(&self.mic), apps }
    }
    fn order(&self, o: &Order) {
        let none = std::ptr::null();
        let end = |w: &Who| if *w == Who::Mic { self.mic.vol.as_ref() } else { self.out.vol.as_ref() };
        let mine = |k: &str| self.apps.iter().filter(|a| a.0.key == k).flat_map(|a| a.1.iter()).map(|v| v.vol.clone()).collect::<Vec<_>>();
        unsafe {
            let _ = match o {
                Order::Level(Who::App(k), v) => mine(k).iter().try_for_each(|s| s.SetMasterVolume(v.clamp(0.0, 1.0), none)),
                Order::Mute(Who::App(k), v) => mine(k).iter().try_for_each(|s| s.SetMute(*v, none)),
                Order::Level(w, v) => end(w).map_or(Ok(()), |e| e.SetMasterVolumeLevelScalar(v.clamp(0.0, 1.0), none)),
                Order::Mute(w, v) => end(w).map_or(Ok(()), |e| e.SetMute(*v, none)),
                Order::Use(_, id) => CoCreateInstance::<_, IPolicyConfig>(&POLICY, None, CLSCTX_ALL).and_then(|p| {
                    let id = HSTRING::from(id);
                    [eConsole, eMultimedia, eCommunications].into_iter().try_for_each(|r| p.set_default(PCWSTR(id.as_ptr()), r).ok())
                }),
            };
        }
    }
}

fn fake() -> State {
    let app = |key: &str, name: &str, level, mute, peak| App { key: key.into(), name: name.into(), level, mute, peak };
    let all = |v: &[&str]| v.iter().enumerate().map(|(i, s)| (i.to_string(), s.to_string())).collect();
    let mut apps = vec![
        app("musica", tr!("Música"), 0.62, false, 0.48),
        app("navegador", tr!("Navegador"), 1.0, false, 0.21),
        app("jogo", tr!("Jogo de corrida"), 0.35, false, 0.7),
        app("conversa", tr!("Chamada de vídeo"), 0.8, true, 0.0),
        app(SYSTEM, tr!("Sons do Windows"), 0.4, false, 0.0),
    ];
    sort(&mut apps);
    State {
        out: Side { all: all(&[tr!("Caixas de som"), tr!("Fone sem fio")]), at: 0, level: 0.58, mute: false, peak: 0.55 },
        mic: Side { all: all(&[tr!("Microfone de mesa")]), at: 0, level: 0.9, mute: false, peak: 0.12 },
        apps,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn so_o_ultimo_pedido() {
        let a = |k: &str| Who::App(k.into());
        let v = squeeze(vec![Order::Level(a("x"), 0.1), Order::Level(a("y"), 0.2), Order::Mute(a("x"), true), Order::Level(a("x"), 0.5), Order::Use(false, "1".into()), Order::Use(true, "2".into()), Order::Use(false, "3".into())]);
        assert_eq!(v, [Order::Level(a("y"), 0.2), Order::Mute(a("x"), true), Order::Level(a("x"), 0.5), Order::Use(true, "2".into()), Order::Use(false, "3".into())]);
    }
    #[test]
    fn aplica_e_compara() {
        let mut s = fake();
        assert_eq!(s.apps.last().unwrap().key, SYSTEM);
        let was = s.clone();
        s.out.peak += 0.001;
        assert!(!differs(&was, &s));
        s.out.peak = 0.0;
        assert!(differs(&was, &s));
        let mut s = was.clone();
        apply(&mut s, &Order::Level(Who::App("jogo".into()), 0.9));
        assert!(differs(&was, &s));
        assert_eq!(s.apps.iter().filter(|a| a.level != 0.9).count(), 4);
        apply(&mut s, &Order::Use(false, "1".into()));
        apply(&mut s, &Order::Use(false, "nao existe".into()));
        assert_eq!(s.out.at, 1);
    }
    /// Lê o som deste computador sem mudar nada, e só conta.
    #[test]
    #[ignore]
    fn le_de_verdade() {
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).unwrap() };
        let mut w = World::default();
        w.list(&Mutex::default());
        let s = w.look();
        println!("saidas {} microfones {} programas {} volume ok {}", s.out.all.len(), s.mic.all.len(), s.apps.len(), (0.0..=1.0).contains(&s.out.level));
        assert!(s.apps.iter().all(|a| !a.name.is_empty() && (0.0..=1.0).contains(&a.level)));
    }
}
