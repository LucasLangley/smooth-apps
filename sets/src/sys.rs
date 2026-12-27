//! O que o Windows tem ajustado, e como mudar. As versões de teste leem de verdade, mas só fingem mudar.
use smooth_base::tr;
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Devices::Bluetooth::{BluetoothConnectionStatus, BluetoothDevice, BluetoothLEDevice};
use windows::Devices::Enumeration::DeviceInformation;
use windows::Devices::Radios::{Radio, RadioKind, RadioState};
use windows::Win32::Devices::Display::*;
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::*;
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Networking::WinSock::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Power::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::SystemInformation::*;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const REAL: bool = !cfg!(debug_assertions);

// O registro.

pub fn num(root: HKEY, key: &str, name: &str) -> Option<u32> {
    let (mut v, mut n) = (0u32, 4u32);
    unsafe { RegGetValueW(root, &HSTRING::from(key), &HSTRING::from(name), RRF_RT_REG_DWORD, None, Some(&mut v as *mut _ as _), Some(&mut n)) }.is_ok().then_some(v)
}
pub fn string(root: HKEY, key: &str, name: &str) -> Option<String> {
    let mut b = vec![0u16; 2048];
    let mut n = b.len() as u32 * 2;
    unsafe { RegGetValueW(root, &HSTRING::from(key), &HSTRING::from(name), RRF_RT_REG_SZ, None, Some(b.as_mut_ptr() as _), Some(&mut n)) }.is_ok().then(|| {
        let end = b.iter().position(|c| *c == 0).unwrap_or(0);
        String::from_utf16_lossy(&b[..end]).trim().to_string()
    })
}
pub fn write(root: HKEY, key: &str, name: &str, kind: REG_VALUE_TYPE, b: &[u8]) -> Result<()> {
    if !REAL {
        return Ok(());
    }
    unsafe { RegSetKeyValueW(root, &HSTRING::from(key), &HSTRING::from(name), kind.0, Some(b.as_ptr() as _), b.len() as u32) }.ok()
}
struct Key(HKEY);
impl Drop for Key {
    fn drop(&mut self) {
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}
fn open(root: HKEY, key: &str) -> Option<Key> {
    let mut k = HKEY::default();
    unsafe { RegOpenKeyExW(root, &HSTRING::from(key), None, KEY_READ, &mut k) }.is_ok().then_some(Key(k))
}
pub fn subkeys(root: HKEY, key: &str) -> Vec<String> {
    let Some(k) = open(root, key) else { return vec![] };
    let mut v = vec![];
    for i in 0.. {
        let mut b = [0u16; 300];
        let mut n = 300;
        if unsafe { RegEnumKeyExW(k.0, i, Some(PWSTR(b.as_mut_ptr())), &mut n, None, None, None, None) }.is_err() {
            break;
        }
        v.push(String::from_utf16_lossy(&b[..n as usize]));
    }
    v
}
pub fn values(root: HKEY, key: &str) -> Vec<(String, Vec<u8>)> {
    let Some(k) = open(root, key) else { return vec![] };
    let mut v = vec![];
    for i in 0.. {
        let (mut b, mut d) = (vec![0u16; 1024], vec![0u8; 8192]);
        let (mut n, mut m) = (1024, 8192);
        let r = unsafe { RegEnumValueW(k.0, i, Some(PWSTR(b.as_mut_ptr())), &mut n, None, None, Some(d.as_mut_ptr()), Some(&mut m)) };
        if r == ERROR_MORE_DATA {
            continue;
        }
        if r.is_err() {
            break;
        }
        d.truncate(m as usize);
        v.push((String::from_utf16_lossy(&b[..n as usize]), d));
    }
    v
}
pub fn from_wide(b: &[u16]) -> String {
    String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())])
}

/// Avisa os programas abertos que algo mudou.
pub fn announce(what: &'static str) {
    if !REAL {
        return;
    }
    // Um programa travado não pode travar este junto.
    std::thread::spawn(move || unsafe {
        let s = HSTRING::from(what);
        SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), LPARAM(s.as_ptr() as _), SMTO_ABORTIFHUNG, 200, None);
    });
}

// Os liga e desliga.

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Flag {
    AppsDark,
    SystemDark,
    Glass,
    Animations,
    Swap,
    Precise,
    Toasts,
    ClipHistory,
    GameMode,
    Extensions,
    Hidden,
    AdId,
    Suggestions,
    LaunchTracking,
    StorageSense,
    AutoPlay,
    Spelling,
    Correct,
    Predict,
    /// Encostar uma janela na borda arruma as outras.
    Snap,
    SnapAssist,
    SnapMenu,
    SnapBar,
    Shake,
    AutoAccent,
    Titles,
    ScrollBars,
    /// Os atalhos dos menus aparecem sublinhados.
    Cues,
    /// Ctrl mostra onde está o ponteiro.
    Sonar,
    /// O ponteiro some enquanto se escreve.
    Vanish,
    /// A roda rola a janela embaixo do ponteiro, e não a da frente.
    Under,
    /// As bordas das letras: suaves, e com as cores de cada ponto da tela.
    Smooth,
    Clear,
    /// As poucas cores fortes do Windows para quem enxerga pouco.
    HighContrast,
    /// Um ícone do Windows na área de trabalho, pela posição em `ICONS`.
    Icon(usize),
}
/// O que o Windows põe na área de trabalho sem ser arquivo: o nome, o código e se já vem à vista.
pub const ICONS: [(&str, &str, bool); 5] = [
    ("Lixeira", "{645FF040-5081-101B-9F08-00AA002F954E}", true),
    ("Este Computador", "{20D04FE0-3AEA-1069-A2D8-08002B30309D}", false),
    ("Minha pasta", "{59031a47-3f72-44a7-89c5-5595fe6b30ee}", false),
    ("Rede", "{F02C1A0D-BE21-4350-88B0-7367FC96EF3C}", false),
    ("Painel de Controle", "{5399E694-6CE5-4D6C-8FCE-1D8870FDCBA0}", false),
];
struct Place {
    key: &'static str,
    name: &'static str,
    on: u32,
    off: u32,
    /// Quando o Windows nunca guardou nada.
    usual: bool,
    news: &'static str,
}
const THEMES: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
const EXPLORER: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";
const TYPING: &str = r"Software\Microsoft\TabletTip\1.7";
const CONTENT: &str = r"Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager";
fn place(f: Flag) -> Option<Place> {
    let p = |key, name, on, off, usual, news| Some(Place { key, name, on, off, usual, news });
    match f {
        Flag::AppsDark => p(THEMES, "AppsUseLightTheme", 0, 1, false, "ImmersiveColorSet"),
        Flag::SystemDark => p(THEMES, "SystemUsesLightTheme", 0, 1, false, "ImmersiveColorSet"),
        Flag::Glass => p(THEMES, "EnableTransparency", 1, 0, true, "ImmersiveColorSet"),
        Flag::Toasts => p(r"Software\Microsoft\Windows\CurrentVersion\PushNotifications", "ToastEnabled", 1, 0, true, ""),
        Flag::ClipHistory => p(r"Software\Microsoft\Clipboard", "EnableClipboardHistory", 1, 0, false, ""),
        Flag::GameMode => p(r"Software\Microsoft\GameBar", "AutoGameModeEnabled", 1, 0, true, ""),
        Flag::Extensions => p(EXPLORER, "HideFileExt", 0, 1, false, "ShellState"),
        Flag::Hidden => p(EXPLORER, "Hidden", 1, 2, false, "ShellState"),
        Flag::AdId => p(r"Software\Microsoft\Windows\CurrentVersion\AdvertisingInfo", "Enabled", 1, 0, true, ""),
        Flag::Suggestions => p(CONTENT, "SubscribedContent-338388Enabled", 1, 0, true, ""),
        Flag::LaunchTracking => p(EXPLORER, "Start_TrackProgs", 1, 0, true, ""),
        Flag::StorageSense => p(r"Software\Microsoft\Windows\CurrentVersion\StorageSense\Parameters\StoragePolicy", "01", 1, 0, false, ""),
        // Estes dizem o contrário do nome: 1 é desligado.
        Flag::AutoPlay => p(r"Software\Microsoft\Windows\CurrentVersion\Explorer\AutoplayHandlers", "DisableAutoplay", 0, 1, true, ""),
        Flag::Shake => p(EXPLORER, "DisallowShaking", 0, 1, false, "ShellState"),
        Flag::ScrollBars => p(r"Control Panel\Accessibility", "DynamicScrollbars", 0, 1, false, "ImmersiveColorSet"),
        Flag::Spelling => p(TYPING, "EnableSpellchecking", 1, 0, true, ""),
        Flag::Correct => p(TYPING, "EnableAutocorrection", 1, 0, true, ""),
        Flag::Predict => p(r"Software\Microsoft\Input\Settings", "EnableHwkbTextPrediction", 1, 0, false, ""),
        Flag::SnapAssist => p(EXPLORER, "SnapAssist", 1, 0, true, "ShellState"),
        Flag::SnapMenu => p(EXPLORER, "EnableSnapAssistFlyout", 1, 0, true, "ShellState"),
        Flag::SnapBar => p(EXPLORER, "EnableSnapBar", 1, 0, true, "ShellState"),
        Flag::AutoAccent => p(r"Control Panel\Desktop", "AutoColorization", 1, 0, false, ""),
        Flag::Titles => p(r"Software\Microsoft\Windows\DWM", "ColorPrevalence", 1, 0, false, "ImmersiveColorSet"),
        // Aqui se guarda quem está escondido.
        Flag::Icon(i) => p(r"Software\Microsoft\Windows\CurrentVersion\Explorer\HideDesktopIcons\NewStartPanel", ICONS[i].1, 0, 1, ICONS[i].2, "ShellState"),
        Flag::Animations | Flag::Swap | Flag::Precise | Flag::Snap | Flag::Cues | Flag::Sonar | Flag::Vanish | Flag::Under | Flag::Smooth | Flag::Clear | Flag::HighContrast => None,
    }
}
pub fn ask<T: Default>(a: SYSTEM_PARAMETERS_INFO_ACTION) -> T {
    let mut v = T::default();
    unsafe {
        let _ = SystemParametersInfoW(a, 0, Some(&mut v as *mut T as _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
    }
    v
}
pub fn tell(a: SYSTEM_PARAMETERS_INFO_ACTION, n: u32, p: Option<*mut core::ffi::c_void>) -> Result<()> {
    if !REAL {
        return Ok(());
    }
    unsafe { SystemParametersInfoW(a, n, p, SPIF_UPDATEINIFILE | SPIF_SENDCHANGE) }
}
/// `cbSize` zerado: o Windows não respondeu.
fn contrast() -> HIGHCONTRASTW {
    let mut c = HIGHCONTRASTW { cbSize: size_of::<HIGHCONTRASTW>() as u32, ..Default::default() };
    if unsafe { SystemParametersInfoW(SPI_GETHIGHCONTRAST, c.cbSize, Some(&mut c as *mut _ as _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) }.is_err() {
        c.cbSize = 0;
    }
    c
}
pub fn is(f: Flag) -> bool {
    if let Some(p) = place(f) {
        return num(HKEY_CURRENT_USER, p.key, p.name).map_or(p.usual, |v| v == p.on);
    }
    match f {
        Flag::Animations => ask::<BOOL>(SPI_GETCLIENTAREAANIMATION).as_bool(),
        Flag::Swap => unsafe { GetSystemMetrics(SM_SWAPBUTTON) != 0 },
        Flag::Snap => ask::<BOOL>(SPI_GETWINARRANGING).as_bool(),
        Flag::Cues => ask::<BOOL>(SPI_GETKEYBOARDCUES).as_bool(),
        Flag::Sonar => ask::<BOOL>(SPI_GETMOUSESONAR).as_bool(),
        Flag::Vanish => ask::<BOOL>(SPI_GETMOUSEVANISH).as_bool(),
        Flag::Under => ask::<u32>(SPI_GETMOUSEWHEELROUTING) != 0,
        Flag::HighContrast => contrast().dwFlags.contains(HCF_HIGHCONTRASTON),
        Flag::Smooth => ask::<BOOL>(SPI_GETFONTSMOOTHING).as_bool(),
        Flag::Clear => ask::<u32>(SPI_GETFONTSMOOTHINGTYPE) == FE_FONTSMOOTHINGCLEARTYPE,
        _ => ask::<[i32; 3]>(SPI_GETMOUSE)[2] != 0,
    }
}
pub fn turn(f: Flag, on: bool) -> Result<()> {
    if f == Flag::AutoAccent {
        return super::more::auto_accent(on);
    }
    if let Some(p) = place(f) {
        write(HKEY_CURRENT_USER, p.key, p.name, REG_DWORD, &(if on { p.on } else { p.off }).to_le_bytes())?;
        if !p.news.is_empty() {
            announce(p.news);
        }
        if REAL && matches!(f, Flag::Icon(_)) {
            // O Explorador só refaz a área de trabalho com este aviso.
            unsafe { windows::Win32::UI::Shell::SHChangeNotify(windows::Win32::UI::Shell::SHCNE_ASSOCCHANGED, windows::Win32::UI::Shell::SHCNF_IDLIST, None, None) };
        }
        return Ok(());
    }
    match f {
        Flag::Animations => tell(SPI_SETCLIENTAREAANIMATION, 0, Some(usize::from(on) as _)),
        Flag::Swap => tell(SPI_SETMOUSEBUTTONSWAP, on.into(), None),
        Flag::Snap => tell(SPI_SETWINARRANGING, on.into(), None),
        Flag::Cues => tell(SPI_SETKEYBOARDCUES, 0, Some(usize::from(on) as _)),
        Flag::HighContrast => {
            // O tema é o último que a pessoa usou: volta como veio.
            let mut c = contrast();
            if c.cbSize == 0 {
                return Err(E_FAIL.into());
            }
            c.dwFlags = if on { HIGHCONTRASTW_FLAGS(c.dwFlags.0 | HCF_HIGHCONTRASTON.0) } else { HIGHCONTRASTW_FLAGS(c.dwFlags.0 & !HCF_HIGHCONTRASTON.0) };
            tell(SPI_SETHIGHCONTRAST, c.cbSize, Some(&mut c as *mut _ as _))
        }
        Flag::Smooth => tell(SPI_SETFONTSMOOTHING, on.into(), None),
        Flag::Clear => tell(SPI_SETFONTSMOOTHINGTYPE, 0, Some(if on { FE_FONTSMOOTHINGCLEARTYPE } else { FE_FONTSMOOTHINGSTANDARD } as usize as _)),
        Flag::Sonar => tell(SPI_SETMOUSESONAR, 0, Some(usize::from(on) as _)),
        Flag::Vanish => tell(SPI_SETMOUSEVANISH, 0, Some(usize::from(on) as _)),
        // 0 é a janela da frente, 2 é a que está embaixo do ponteiro.
        Flag::Under => tell(SPI_SETMOUSEWHEELROUTING, 0, Some(if on { 2usize } else { 0 } as _)),
        _ => {
            let mut v = if on { [6, 10, 1] } else { [0, 0, 0] };
            tell(SPI_SETMOUSE, 0, Some(v.as_mut_ptr() as _))
        }
    }
}

// Os que deslizam.

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Dial {
    Pointer,
    Wheel,
    Double,
    Delay,
    Repeat,
    Volume,
    Mic,
    Light(usize),
    /// O tamanho do ponteiro e a grossura do cursor de texto.
    Size,
    Caret,
    /// Quanto as letras pesam.
    Contrast,
}
/// O menor e o maior valor de cada um.
pub fn range(d: Dial) -> (f32, f32) {
    match d {
        Dial::Pointer | Dial::Wheel => (1.0, 20.0),
        Dial::Double => (200.0, 900.0),
        Dial::Delay => (0.0, 3.0),
        Dial::Repeat => (0.0, 31.0),
        Dial::Size => (1.0, 15.0),
        Dial::Caret => (1.0, 20.0),
        Dial::Contrast => (1000.0, 2200.0),
        _ => (0.0, 100.0),
    }
}
pub fn dial(d: Dial) -> f32 {
    match d {
        Dial::Pointer => ask::<i32>(SPI_GETMOUSESPEED) as f32,
        Dial::Wheel => ask::<u32>(SPI_GETWHEELSCROLLLINES).min(20) as f32,
        Dial::Double => unsafe { GetDoubleClickTime() as f32 },
        Dial::Delay => ask::<i32>(SPI_GETKEYBOARDDELAY) as f32,
        Dial::Repeat => ask::<u32>(SPI_GETKEYBOARDSPEED) as f32,
        Dial::Size => super::more::pointer(),
        Dial::Caret => ask::<u32>(SPI_GETCARETWIDTH).clamp(1, 20) as f32,
        Dial::Contrast => ask::<u32>(SPI_GETFONTSMOOTHINGCONTRAST).clamp(1000, 2200) as f32,
        _ => 0.0,
    }
}
pub fn slide(d: Dial, v: f32) -> Result<()> {
    let n = v.round() as u32;
    match d {
        Dial::Pointer => tell(SPI_SETMOUSESPEED, 0, Some(n as usize as _)),
        Dial::Wheel => tell(SPI_SETWHEELSCROLLLINES, n, None),
        Dial::Double => tell(SPI_SETDOUBLECLICKTIME, n, None),
        Dial::Delay => tell(SPI_SETKEYBOARDDELAY, n, None),
        Dial::Repeat => tell(SPI_SETKEYBOARDSPEED, n, None),
        Dial::Size => super::more::set_pointer(n),
        Dial::Caret => tell(SPI_SETCARETWIDTH, 0, Some(n as usize as _)),
        Dial::Contrast => tell(SPI_SETFONTSMOOTHINGCONTRAST, 0, Some(n as usize as _)),
        _ => Ok(()),
    }
}

/// Por quantos segundos um aviso fica na tela.
pub fn stay() -> u32 {
    ask::<u32>(SPI_GETMESSAGEDURATION)
}
pub fn set_stay(s: u32) -> Result<()> {
    tell(SPI_SETMESSAGEDURATION, 0, Some(s as usize as _))
}

// O som.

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

#[derive(Default, Clone)]
pub struct Side {
    /// O nome interno e o que aparece.
    pub all: Vec<(String, String)>,
    pub at: usize,
    pub level: f32,
    pub mute: bool,
}
fn devices() -> Result<IMMDeviceEnumerator> {
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}
fn flow(mic: bool) -> EDataFlow {
    if mic { eCapture } else { eRender }
}
fn volume(mic: bool) -> Result<IAudioEndpointVolume> {
    unsafe { devices()?.GetDefaultAudioEndpoint(flow(mic), eConsole)?.Activate(CLSCTX_ALL, None) }
}
pub fn side(mic: bool) -> Side {
    let go = || -> Result<Side> {
        unsafe {
            let e = devices()?;
            let id = |d: &IMMDevice| -> Result<String> {
                let p = d.GetId()?;
                let s = p.to_string()?;
                CoTaskMemFree(Some(p.0 as _));
                Ok(s)
            };
            let mut s = Side::default();
            let all = e.EnumAudioEndpoints(flow(mic), DEVICE_STATE_ACTIVE)?;
            for i in 0..all.GetCount()? {
                let d = all.Item(i)?;
                s.all.push((id(&d)?, d.OpenPropertyStore(STGM_READ)?.GetValue(&PKEY_Device_FriendlyName)?.to_string()));
            }
            if s.all.is_empty() {
                return Ok(s);
            }
            let now = id(&e.GetDefaultAudioEndpoint(flow(mic), eConsole)?)?;
            s.at = s.all.iter().position(|d| d.0 == now).unwrap_or(0);
            let v = volume(mic)?;
            s.level = (v.GetMasterVolumeLevelScalar()? * 100.0).round();
            s.mute = v.GetMute()?.as_bool();
            Ok(s)
        }
    };
    go().unwrap_or_default()
}
pub fn set_device(id: &str) -> Result<()> {
    if !REAL {
        return Ok(());
    }
    unsafe {
        let p: IPolicyConfig = CoCreateInstance(&POLICY, None, CLSCTX_ALL)?;
        let id = HSTRING::from(id);
        [eConsole, eMultimedia, eCommunications].into_iter().try_for_each(|r| p.set_default(PCWSTR(id.as_ptr()), r).ok())
    }
}
pub fn set_level(mic: bool, v: f32) -> Result<()> {
    if !REAL {
        return Ok(());
    }
    unsafe { volume(mic)?.SetMasterVolumeLevelScalar((v / 100.0).clamp(0.0, 1.0), std::ptr::null()) }
}
pub fn set_mute(mic: bool, on: bool) -> Result<()> {
    if !REAL {
        return Ok(());
    }
    unsafe { volume(mic)?.SetMute(on, std::ptr::null()) }
}

// As telas.

#[derive(Clone, Default, Debug)]
pub struct Monitor {
    /// Como o Windows chama: `\\.\DISPLAY1`.
    pub dev: String,
    pub name: String,
    pub r: (i32, i32, i32, i32),
    pub hz: u32,
    pub main: bool,
    /// Os quartos de volta que a imagem dá: 0 é deitada, 1 é de pé.
    pub turn: u32,
    /// Cada tamanho com as frequências que aceita, do maior para o menor.
    pub modes: Vec<((u32, u32), Vec<u32>)>,
    pub handle: isize,
}
pub fn mode(dev: &HSTRING, n: ENUM_DISPLAY_SETTINGS_MODE) -> Option<DEVMODEW> {
    let mut m = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
    unsafe { EnumDisplaySettingsW(dev, n, &mut m) }.as_bool().then_some(m)
}
/// Por onde a imagem sai: cada placa com a tela ligada nela.
pub fn paths() -> Vec<DISPLAYCONFIG_PATH_INFO> {
    unsafe {
        let (mut n, mut m) = (0, 0);
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut n, &mut m).is_err() {
            return vec![];
        }
        let (mut p, mut q) = (vec![DISPLAYCONFIG_PATH_INFO::default(); n as usize], vec![DISPLAYCONFIG_MODE_INFO::default(); m as usize]);
        if QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut n, p.as_mut_ptr(), &mut m, q.as_mut_ptr(), None).is_err() {
            return vec![];
        }
        p.truncate(n as usize);
        p
    }
}
/// Como o Windows chama a tela deste caminho: `\\.\DISPLAY1`.
pub fn device(p: &DISPLAYCONFIG_PATH_INFO) -> String {
    let mut s = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
    s.header = DISPLAYCONFIG_DEVICE_INFO_HEADER { r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, size: size_of_val(&s) as u32, adapterId: p.sourceInfo.adapterId, id: p.sourceInfo.id };
    unsafe { DisplayConfigGetDeviceInfo(&mut s.header) };
    from_wide(&s.viewGdiDeviceName)
}
/// O nome que o fabricante gravou em cada monitor.
fn names() -> Vec<(String, String)> {
    paths()
        .iter()
        .map(|p| {
            let mut t = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
            t.header = DISPLAYCONFIG_DEVICE_INFO_HEADER { r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME, size: size_of_val(&t) as u32, adapterId: p.targetInfo.adapterId, id: p.targetInfo.id };
            unsafe { DisplayConfigGetDeviceInfo(&mut t.header) };
            (device(p), from_wide(&t.monitorFriendlyDeviceName))
        })
        .collect()
}
pub fn monitors() -> Vec<Monitor> {
    let names = names();
    let mut v = vec![];
    for i in 0.. {
        let mut d = DISPLAY_DEVICEW { cb: size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
        if !unsafe { EnumDisplayDevicesW(None, i, &mut d, 0) }.as_bool() {
            break;
        }
        if !d.StateFlags.contains(DISPLAY_DEVICE_ATTACHED_TO_DESKTOP) {
            continue;
        }
        let dev = from_wide(&d.DeviceName);
        let h = HSTRING::from(&dev);
        let Some(now) = mode(&h, ENUM_CURRENT_SETTINGS) else { continue };
        let at = unsafe { now.Anonymous1.Anonymous2.dmPosition };
        let mut modes: Vec<((u32, u32), Vec<u32>)> = vec![];
        // O modo de agora entra sempre: com a tela desligada, o Windows deixa de listá-lo.
        for m in std::iter::once(now).chain((0..).map_while(|n| mode(&h, ENUM_DISPLAY_SETTINGS_MODE(n)))) {
            if m.dmBitsPerPel != now.dmBitsPerPel || m.dmPelsWidth.min(m.dmPelsHeight) < 600 {
                continue;
            }
            let s = (m.dmPelsWidth, m.dmPelsHeight);
            match modes.iter_mut().find(|x| x.0 == s) {
                Some(x) => x.1.push(m.dmDisplayFrequency),
                None => modes.push((s, vec![m.dmDisplayFrequency])),
            }
        }
        modes.sort_by_key(|m| std::cmp::Reverse((m.0 .0 as u64 * m.0 .1 as u64, m.0 .0)));
        for m in &mut modes {
            m.1.sort_by_key(|h| std::cmp::Reverse(*h));
            m.1.dedup();
        }
        let handle = unsafe { MonitorFromPoint(POINT { x: at.x + 1, y: at.y + 1 }, MONITOR_DEFAULTTONEAREST) };
        let name = names.iter().find(|n| n.0 == dev).map(|n| n.1.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| tr!("Tela {}", v.len() + 1));
        v.push(Monitor { dev, name, r: (at.x, at.y, now.dmPelsWidth as i32, now.dmPelsHeight as i32), hz: now.dmDisplayFrequency, main: d.StateFlags.contains(DISPLAY_DEVICE_PRIMARY_DEVICE), turn: unsafe { now.Anonymous1.Anonymous2.dmDisplayOrientation.0 }, modes, handle: handle.0 as isize });
    }
    v
}
/// Muda o tamanho, a frequência e o lado. Sem `keep`, a mudança vale até alguém confirmar.
pub fn set_mode(dev: &str, size: (u32, u32), hz: u32, turn: u32, keep: bool) -> bool {
    if !REAL {
        return true;
    }
    let mut m = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, dmPelsWidth: size.0, dmPelsHeight: size.1, dmDisplayFrequency: hz, dmFields: DM_PELSWIDTH | DM_PELSHEIGHT | DM_DISPLAYFREQUENCY | DM_DISPLAYORIENTATION, ..Default::default() };
    m.Anonymous1.Anonymous2.dmDisplayOrientation = DEVMODE_DISPLAY_ORIENTATION(turn);
    unsafe { ChangeDisplaySettingsExW(&HSTRING::from(dev), Some(&m), None, if keep { CDS_UPDATEREGISTRY } else { CDS_TYPE(0) }, None) == DISP_CHANGE_SUCCESSFUL }
}
/// Volta ao que estava guardado.
pub fn undo_mode(dev: &str) {
    if REAL {
        unsafe {
            ChangeDisplaySettingsExW(&HSTRING::from(dev), None, None, CDS_TYPE(0), None);
        }
    }
}
/// Conversa com o próprio monitor, que é lento: só fora da janela.
fn with_monitor<T>(h: isize, f: impl FnOnce(HANDLE) -> Option<T>) -> Option<T> {
    unsafe {
        let h = HMONITOR(h as _);
        let mut n = 0;
        GetNumberOfPhysicalMonitorsFromHMONITOR(h, &mut n).ok()?;
        let mut v = vec![PHYSICAL_MONITOR::default(); n as usize];
        GetPhysicalMonitorsFromHMONITOR(h, &mut v).ok()?;
        let r = v.first().map(|m| m.hPhysicalMonitor).and_then(f);
        let _ = DestroyPhysicalMonitors(&v);
        r
    }
}
/// O brilho de 0 a 100, se o monitor deixa ajustar pelo cabo.
pub fn light(h: isize) -> Option<f32> {
    with_monitor(h, |m| {
        let (mut a, mut b, mut c) = (0, 0, 0);
        let ok = unsafe { GetMonitorBrightness(m, &mut a, &mut b, &mut c) } != 0;
        (ok && c > a).then(|| ((b.max(a) - a) as f32 / (c - a) as f32 * 100.0).round())
    })
}
pub fn set_light(h: isize, v: f32) {
    if REAL {
        with_monitor(h, |m| unsafe {
            let (mut a, mut b, mut c) = (0, 0, 0);
            (GetMonitorBrightness(m, &mut a, &mut b, &mut c) != 0).then(|| SetMonitorBrightness(m, a + ((c - a) as f32 * v / 100.0).round() as u32))
        });
    }
}

// Energia.

const VIDEO: GUID = GUID::from_u128(0x7516b95f_f776_4464_8c53_06167f40cc99);
const VIDEO_IDLE: GUID = GUID::from_u128(0x3c0bc021_c8a8_4e07_a973_6b14cbcb2b7e);
const SLEEP: GUID = GUID::from_u128(0x238c9fa8_0aad_41ed_83f4_97be242c8f20);
const SLEEP_IDLE: GUID = GUID::from_u128(0x29f6c1db_86da_48c5_9fdb_f2b67b1f44da);

pub fn scheme() -> Option<GUID> {
    unsafe {
        let mut p = std::ptr::null_mut();
        PowerGetActiveScheme(None, &mut p).ok().ok()?;
        let g = *p;
        let _ = LocalFree(Some(HLOCAL(p as _)));
        Some(g)
    }
}
/// Em quantos minutos parado a tela apaga, ou o computador dorme; 0 é nunca. `battery`: fora da tomada.
pub fn idle(sleep: bool, battery: bool) -> Option<u32> {
    let g = scheme()?;
    let (s, i) = if sleep { (SLEEP, SLEEP_IDLE) } else { (VIDEO, VIDEO_IDLE) };
    let mut v = 0;
    let ok = unsafe {
        if battery { PowerReadDCValueIndex(None, Some(&g), Some(&s), Some(&i), &mut v) == 0 } else { PowerReadACValueIndex(None, Some(&g), Some(&s), Some(&i), &mut v).is_ok() }
    };
    ok.then_some(v / 60)
}
pub fn set_idle(sleep: bool, battery: bool, min: u32) -> Result<()> {
    if !REAL {
        return Ok(());
    }
    let g = scheme().ok_or_else(Error::empty)?;
    let (s, i) = if sleep { (SLEEP, SLEEP_IDLE) } else { (VIDEO, VIDEO_IDLE) };
    unsafe {
        if battery {
            WIN32_ERROR(PowerWriteDCValueIndex(None, &g, Some(&s), Some(&i), min * 60)).ok()?;
        } else {
            PowerWriteACValueIndex(None, &g, Some(&s), Some(&i), min * 60).ok()?;
        }
        PowerSetActiveScheme(None, Some(&g)).ok()
    }
}
/// Os planos de energia, e qual está valendo.
pub fn plans() -> (Vec<(GUID, String)>, usize) {
    let now = scheme();
    let mut v = vec![];
    for i in 0.. {
        let (mut g, mut n) = (GUID::zeroed(), 16u32);
        if unsafe { PowerEnumerate(None, None, None, ACCESS_SCHEME, i, Some(&mut g as *mut _ as _), &mut n) }.is_err() {
            break;
        }
        let (mut b, mut n) = (vec![0u16; 256], 512u32);
        if unsafe { PowerReadFriendlyName(None, Some(&g), None, None, Some(b.as_mut_ptr() as _), &mut n) }.is_ok() {
            v.push((g, from_wide(&b)));
        }
    }
    let at = v.iter().position(|p| Some(p.0) == now).unwrap_or(0);
    (v, at)
}
pub fn set_plan(g: &GUID) -> Result<()> {
    if !REAL {
        return Ok(());
    }
    unsafe { PowerSetActiveScheme(None, Some(g)) }.ok()
}
/// A carga, num computador com bateria.
pub fn battery() -> Option<(u8, bool)> {
    let mut s = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut s) }.ok()?;
    (s.BatteryFlag & 128 == 0 && s.BatteryLifePercent <= 100).then_some((s.BatteryLifePercent, s.ACLineStatus == 1))
}

// Rede e aparelhos sem fio.

#[derive(Clone, Debug, PartialEq)]
pub struct Net {
    pub name: String,
    pub what: String,
    pub wifi: bool,
    pub ip: String,
    pub gate: String,
    pub dns: String,
    pub mbps: u64,
    pub mac: String,
    /// Como o Windows acha esta placa: o código dela e o número.
    pub id: String,
    pub index: u32,
    pub mask: String,
    /// O roteador escolhe o endereço.
    pub auto: bool,
    /// O DNS escolhido à mão; vazio quando é o do roteador.
    pub own: String,
}
fn address(s: &SOCKET_ADDRESS) -> Option<String> {
    unsafe {
        let p = s.lpSockaddr.as_ref()?;
        if p.sa_family != AF_INET {
            return None;
        }
        let b = (*(s.lpSockaddr as *const SOCKADDR_IN)).sin_addr.S_un.S_un_b;
        Some(format!("{}.{}.{}.{}", b.s_b1, b.s_b2, b.s_b3, b.s_b4))
    }
}
pub fn nets() -> Vec<Net> {
    unsafe {
        let mut n = 32768u32;
        let mut b = vec![0u64; n as usize / 8];
        let mut r = 0;
        for _ in 0..3 {
            r = GetAdaptersAddresses(AF_UNSPEC.0 as u32, GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST, None, Some(b.as_mut_ptr() as _), &mut n);
            if r != ERROR_BUFFER_OVERFLOW.0 {
                break;
            }
            b.resize(n as usize / 8 + 1, 0);
        }
        let mut v = vec![];
        let mut p = b.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
        while let Some(a) = (r == 0).then(|| p.as_ref()).flatten() {
            p = a.Next;
            // Só o que está ligado e leva a algum lugar.
            if a.OperStatus != IfOperStatusUp || a.IfType == IF_TYPE_SOFTWARE_LOOPBACK || a.FirstGatewayAddress.is_null() {
                continue;
            }
            let ip = std::iter::successors(a.FirstUnicastAddress.as_ref(), |u| u.Next.as_ref()).find_map(|u| address(&u.Address));
            let gate = std::iter::successors(a.FirstGatewayAddress.as_ref(), |u| u.Next.as_ref()).find_map(|u| address(&u.Address));
            let dns: Vec<String> = std::iter::successors(a.FirstDnsServerAddress.as_ref(), |u| u.Next.as_ref()).filter_map(|u| address(&u.Address)).collect();
            let mac: Vec<String> = a.PhysicalAddress[..(a.PhysicalAddressLength as usize).min(8)].iter().map(|b| format!("{b:02X}")).collect();
            let id = a.AdapterName.to_string().unwrap_or_default();
            let bits = std::iter::successors(a.FirstUnicastAddress.as_ref(), |u| u.Next.as_ref()).find(|u| address(&u.Address).is_some()).map_or(0, |u| u.OnLinkPrefixLength);
            v.push(Net {
                own: string(HKEY_LOCAL_MACHINE, &format!(r"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\Interfaces\{id}"), "NameServer").unwrap_or_default(),
                id,
                index: a.Anonymous1.Anonymous.IfIndex,
                mask: super::more::mask(bits),
                auto: a.Anonymous2.Flags & IP_ADAPTER_DHCP_ENABLED != 0,
                name: a.FriendlyName.to_string().unwrap_or_default(),
                what: a.Description.to_string().unwrap_or_default(),
                wifi: a.IfType == IF_TYPE_IEEE80211,
                ip: ip.unwrap_or_default(),
                gate: gate.unwrap_or_default(),
                dns: dns.join(", "),
                mbps: if a.ReceiveLinkSpeed == u64::MAX { 0 } else { a.ReceiveLinkSpeed / 1_000_000 },
                mac: mac.join("-"),
            });
        }
        v
    }
}
/// Wi-Fi e Bluetooth: se existem, e se estão ligados.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Radios {
    pub wifi: Option<bool>,
    pub blue: Option<bool>,
}
fn radio(blue: bool) -> Result<Option<Radio>> {
    let kind = if blue { RadioKind::Bluetooth } else { RadioKind::WiFi };
    Ok(Radio::GetRadiosAsync()?.join()?.into_iter().find(|r| r.Kind() == Ok(kind)))
}
pub fn radios() -> Radios {
    let on = |b| radio(b).ok().flatten().and_then(|r| r.State().ok()).map(|s| s == RadioState::On);
    Radios { wifi: on(false), blue: on(true) }
}
pub fn set_radio(blue: bool, on: bool) -> Result<()> {
    if !REAL {
        return Ok(());
    }
    Radio::RequestAccessAsync()?.join()?;
    match radio(blue)? {
        Some(r) => r.SetStateAsync(if on { RadioState::On } else { RadioState::Off })?.join().map(|_| ()),
        None => Ok(()),
    }
}
/// Os aparelhos Bluetooth já pareados, e se estão conectados.
pub fn paired() -> Vec<(String, bool)> {
    let go = || -> Result<Vec<(String, bool)>> {
        let mut v: Vec<(String, bool)> = vec![];
        let mut add = |name: String, on: bool| match v.iter_mut().find(|x| x.0 == name) {
            Some(x) => x.1 |= on,
            None if !name.is_empty() => v.push((name, on)),
            None => {}
        };
        for i in DeviceInformation::FindAllAsyncAqsFilter(&BluetoothDevice::GetDeviceSelectorFromPairingState(true)?)?.join()? {
            let on = BluetoothDevice::FromIdAsync(&i.Id()?).and_then(|a| a.join()).and_then(|d| d.ConnectionStatus());
            add(i.Name()?.to_string(), on == Ok(BluetoothConnectionStatus::Connected));
        }
        for i in DeviceInformation::FindAllAsyncAqsFilter(&BluetoothLEDevice::GetDeviceSelectorFromPairingState(true)?)?.join()? {
            let on = BluetoothLEDevice::FromIdAsync(&i.Id()?).and_then(|a| a.join()).and_then(|d| d.ConnectionStatus());
            add(i.Name()?.to_string(), on == Ok(BluetoothConnectionStatus::Connected));
        }
        v.sort_by_key(|x| (!x.1, x.0.to_lowercase()));
        Ok(v)
    };
    go().unwrap_or_default()
}

// Programas.

/// Os comuns e os da Microsoft Store, juntos.
pub fn every() -> Vec<App> {
    let mut v = apps();
    for a in super::who::store() {
        // Alguns se registram dos dois jeitos; o comum traz o desinstalador certo.
        if !v.iter().any(|b| b.name == a.name) {
            v.push(a);
        }
    }
    v.sort_by_key(|a| a.name.to_lowercase());
    v
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct App {
    pub name: String,
    pub maker: String,
    pub version: String,
    /// Em bytes; zero quando o programa não diz.
    pub size: u64,
    pub icon: Option<PathBuf>,
    pub remove: String,
}
const UNINSTALL: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
pub fn apps() -> Vec<App> {
    let mut v: Vec<App> = vec![];
    for (root, key) in [(HKEY_LOCAL_MACHINE, UNINSTALL), (HKEY_LOCAL_MACHINE, r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall"), (HKEY_CURRENT_USER, UNINSTALL)] {
        for k in subkeys(root, key) {
            let k = format!("{key}\\{k}");
            let s = |n: &str| string(root, &k, n).filter(|s| !s.is_empty());
            // O que faz parte de outro programa, ou do Windows, não sai sozinho.
            let (Some(name), Some(remove)) = (s("DisplayName"), s("UninstallString")) else { continue };
            if num(root, &k, "SystemComponent") == Some(1) || s("ParentKeyName").is_some() {
                continue;
            }
            let icon = s("DisplayIcon").map(|i| {
                let i = i.trim_matches('"');
                PathBuf::from(i.rsplit_once(',').filter(|x| x.1.trim().parse::<i32>().is_ok()).map_or(i, |x| x.0).trim_matches('"'))
            });
            let a = App { name, remove, maker: s("Publisher").unwrap_or_default(), version: s("DisplayVersion").unwrap_or_default(), size: num(root, &k, "EstimatedSize").unwrap_or(0) as u64 * 1024, icon: icon.filter(|p| p.exists()) };
            if !v.iter().any(|b| b.name == a.name && b.version == a.version) {
                v.push(a);
            }
        }
    }
    v.sort_by_key(|a| a.name.to_lowercase());
    v
}
/// Separa o programa do resto numa linha de comando.
pub fn split(line: &str) -> (String, String) {
    let l = line.trim();
    if let Some((exe, rest)) = l.strip_prefix('"').and_then(|r| r.split_once('"')) {
        return (exe.into(), rest.trim().into());
    }
    // Sem aspas e com espaços no caminho: vai até o ".exe".
    let end = l.to_ascii_lowercase().match_indices(".exe").map(|(i, _)| i + 4).find(|i| l[*i..].is_empty() || l[*i..].starts_with(' '));
    match end.or_else(|| l.find(' ')) {
        Some(i) => (l[..i].into(), l[i..].trim().into()),
        None => (l.into(), String::new()),
    }
}
/// Abre o desinstalador do próprio programa. Quando precisa de administrador, é o Windows que pergunta.
pub fn remove(h: HWND, a: &App) -> bool {
    if !REAL {
        return true;
    }
    let (exe, args) = split(&a.remove);
    // Muitos guardam aqui o comando de consertar, que oferece os dois; este vai direto.
    let args = if exe.to_ascii_lowercase().contains("msiexec") { args.replacen("/I{", "/X{", 1) } else { args };
    unsafe { ShellExecuteW(Some(h), None, &HSTRING::from(exe), &HSTRING::from(args), None, SW_SHOWNORMAL).0 as usize > 32 }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Startup {
    pub name: String,
    pub line: String,
    pub on: bool,
    /// Vale para todos os usuários: só um administrador muda.
    pub admin: bool,
    pub key: &'static str,
    pub value: String,
}
/// Os da Microsoft Store ficam noutro lugar, só desta conta: família e tarefa.
pub const STORE: &str = "Store";
const TASKS: &str = r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\SystemAppData";
/// Demora: chamar de outra thread.
pub fn store_starts() -> Vec<Startup> {
    let mut v = vec![];
    for f in subkeys(HKEY_CURRENT_USER, TASKS) {
        for t in subkeys(HKEY_CURRENT_USER, &format!(r"{TASKS}\{f}")) {
            // 2 é ligado; 0, nunca ligou; 1, a pessoa desligou; daí para cima, quem manda é a empresa.
            let Some(n @ 0..=2) = num(HKEY_CURRENT_USER, &format!(r"{TASKS}\{f}\{t}"), "State") else { continue };
            if let Some((name, icon)) = crate::who::family(&f) {
                v.push(Startup { name, line: format!("\"{}\"", icon.display()), on: n == 2, admin: false, key: STORE, value: format!(r"{f}\{t}") });
            }
        }
    }
    v
}
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\";
pub fn startups() -> Vec<Startup> {
    let mut v = vec![];
    let text = |b: &[u8]| from_wide(&b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>());
    for (root, key, list) in [(HKEY_CURRENT_USER, RUN, "Run"), (HKEY_LOCAL_MACHINE, RUN, "Run"), (HKEY_LOCAL_MACHINE, r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run", "Run32")] {
        let marks = values(root, &format!("{APPROVED}{list}"));
        for (value, b) in values(root, key) {
            if value.is_empty() {
                continue;
            }
            // O primeiro byte ímpar quer dizer desligado.
            let on = marks.iter().find(|m| m.0 == value).is_none_or(|m| m.1.first().is_none_or(|b| b & 1 == 0));
            v.push(Startup { name: value.clone(), line: text(&b), on, admin: root == HKEY_LOCAL_MACHINE, key: list, value });
        }
    }
    // A pasta Inicializar: a da pessoa e a de todos.
    for (root, home) in [(HKEY_CURRENT_USER, "APPDATA"), (HKEY_LOCAL_MACHINE, "ProgramData")] {
        let marks = values(root, &format!("{APPROVED}StartupFolder"));
        let Some(dir) = std::env::var_os(home).map(|d| Path::new(&d).join(r"Microsoft\Windows\Start Menu\Programs\Startup")) else { continue };
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let value = e.file_name().to_string_lossy().into_owned();
            if value.eq_ignore_ascii_case("desktop.ini") {
                continue;
            }
            let on = marks.iter().find(|m| m.0 == value).is_none_or(|m| m.1.first().is_none_or(|b| b & 1 == 0));
            let name = Path::new(&value).file_stem().unwrap_or_default().to_string_lossy().into_owned();
            v.push(Startup { name, line: e.path().to_string_lossy().into_owned(), on, admin: root == HKEY_LOCAL_MACHINE, key: "StartupFolder", value });
        }
    }
    v.sort_by_key(|s| s.name.to_lowercase());
    v
}
/// Para as versões de teste.
pub fn sample() -> Vec<Startup> {
    let a = |name: &str, line: &str, on, admin| Startup { name: name.into(), line: line.into(), on, admin, key: "Run", value: String::new() };
    vec![a(tr!("Bloco de notas"), r"C:\Windows\notepad.exe", true, false), a(tr!("Nuvem"), r"C:\Programas\Nuvem\nuvem.exe /fundo", false, false), a(tr!("Painel de som"), r"C:\Programas\Som\som.exe", true, true)]
}
pub fn set_startup(s: &Startup, on: bool) -> Result<()> {
    if s.key == STORE {
        let key = format!(r"{TASKS}\{}", s.value);
        if on {
            write(HKEY_CURRENT_USER, &key, "UserEnabledStartupOnce", REG_DWORD, &1u32.to_le_bytes())?;
        }
        return write(HKEY_CURRENT_USER, &key, "State", REG_DWORD, &if on { 2u32 } else { 1 }.to_le_bytes());
    }
    let mut b = [0u8; 12];
    b[0] = if on { 2 } else { 3 };
    if !on {
        let t = unsafe { GetSystemTimeAsFileTime() };
        b[4..8].copy_from_slice(&t.dwLowDateTime.to_le_bytes());
        b[8..].copy_from_slice(&t.dwHighDateTime.to_le_bytes());
    }
    write(if s.admin { HKEY_LOCAL_MACHINE } else { HKEY_CURRENT_USER }, &format!("{APPROVED}{}", s.key), &s.value, REG_BINARY, &b)
}

// O computador.

#[derive(Clone, Default, Debug)]
pub struct Machine {
    pub name: String,
    pub cpu: String,
    pub gpu: Vec<String>,
    pub ram: u64,
    pub windows: String,
    pub build: String,
    pub board: String,
    pub up: u64,
}
pub fn machine() -> Machine {
    const NT: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
    const BIOS: &str = r"HARDWARE\DESCRIPTION\System\BIOS";
    let lm = |k: &str, n: &str| string(HKEY_LOCAL_MACHINE, k, n).unwrap_or_default();
    let build = lm(NT, "CurrentBuild");
    // O Windows 11 ainda se chama de 10 aqui.
    let product = if build.parse().unwrap_or(0) >= 22000 { lm(NT, "ProductName").replace("Windows 10", "Windows 11") } else { lm(NT, "ProductName") };
    let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    let mut installed = 0;
    unsafe {
        let _ = GlobalMemoryStatusEx(&mut m);
        let _ = GetPhysicallyInstalledSystemMemory(&mut installed);
    }
    let mut gpu = vec![];
    for i in 0.. {
        let mut d = DISPLAY_DEVICEW { cb: size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
        if !unsafe { EnumDisplayDevicesW(None, i, &mut d, 0) }.as_bool() {
            break;
        }
        let n = from_wide(&d.DeviceString);
        if d.StateFlags.contains(DISPLAY_DEVICE_ATTACHED_TO_DESKTOP) && !gpu.contains(&n) {
            gpu.push(n);
        }
    }
    Machine {
        name: std::env::var("COMPUTERNAME").unwrap_or_default(),
        cpu: lm(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0", "ProcessorNameString"),
        gpu,
        ram: if installed > 0 { installed * 1024 } else { m.ullTotalPhys },
        windows: format!("{product} {}", lm(NT, "DisplayVersion")).trim().into(),
        build: format!("{build}.{}", num(HKEY_LOCAL_MACHINE, NT, "UBR").unwrap_or(0)),
        board: format!("{} {}", lm(BIOS, "BaseBoardManufacturer"), lm(BIOS, "BaseBoardProduct")).trim().into(),
        up: unsafe { GetTickCount64() } / 1000,
    }
}
pub fn wallpaper() -> Option<PathBuf> {
    let mut b = [0u16; 1024];
    unsafe { SystemParametersInfoW(SPI_GETDESKWALLPAPER, 1024, Some(b.as_mut_ptr() as _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) }.ok()?;
    Some(PathBuf::from(from_wide(&b))).filter(|p| p.exists())
}
pub fn set_wallpaper(p: &Path) -> Result<()> {
    let mut w: Vec<u16> = p.to_string_lossy().encode_utf16().chain([0]).collect();
    tell(SPI_SETDESKWALLPAPER, 0, Some(w.as_mut_ptr() as _))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn linhas_de_desinstalar() {
        let s = |a: &str, b: &str| (a.to_string(), b.to_string());
        assert_eq!(split(r#""C:\A B\un.exe" /S --x"#), s(r"C:\A B\un.exe", "/S --x"));
        assert_eq!(split(r"C:\Program Files\X\un.exe /S"), s(r"C:\Program Files\X\un.exe", "/S"));
        assert_eq!(split("MsiExec.exe /I{12}"), s("MsiExec.exe", "/I{12}"));
        assert_eq!(split("rundll32 a,b"), s("rundll32", "a,b"));
        assert_eq!(split("so"), s("so", ""));
    }
    /// Só lê; não mostra o que achou.
    #[test]
    fn le_este_computador() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let m = monitors();
        assert!(m.iter().filter(|m| m.main).count() == 1);
        for m in &m {
            let now = (m.r.2 as u32, m.r.3 as u32);
            assert!(m.modes.iter().any(|x| x.0 == now && x.1.contains(&m.hz)), "{} modos", m.modes.len());
        }
        let p = machine();
        assert!(!p.cpu.is_empty() && p.ram > 1 << 30 && p.windows.starts_with("Windows") && !p.gpu.is_empty());
        assert!(!plans().0.is_empty() && idle(false, false).is_some());
        assert!((1.0..=20.0).contains(&dial(Dial::Pointer)) && dial(Dial::Double) > 0.0);
        let s = side(false);
        assert!(s.all.is_empty() || s.at < s.all.len());
        assert!(apps().len() > 3 && apps().iter().all(|a| !a.name.is_empty() && !a.remove.is_empty()));
        startups();
        store_starts();
        radios();
        assert!(nets().iter().all(|n| !n.name.is_empty()));
    }
    /// Grava de verdade, mas sempre o valor que já estava: nada muda. Só faz sentido com `--release`.
    #[test]
    #[ignore]
    fn grava_o_mesmo_valor() {
        assert!(REAL, "use --release");
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        for d in [Dial::Pointer, Dial::Wheel, Dial::Double, Dial::Delay, Dial::Repeat, Dial::Contrast] {
            let v = dial(d);
            slide(d, v).unwrap();
            assert_eq!(v, dial(d), "{d:?}");
        }
        for f in [Flag::Animations, Flag::Swap, Flag::Snap, Flag::Cues, Flag::Sonar, Flag::Vanish, Flag::Under, Flag::Smooth, Flag::Clear] {
            let v = is(f);
            turn(f, v).unwrap();
            assert_eq!(v, is(f), "{f:?}");
        }
        // Este só se lê: gravar pisca a tela inteira.
        assert!(contrast().cbSize != 0);
        let (v, c) = (stay(), dial(Dial::Caret));
        set_stay(v).unwrap();
        slide(Dial::Caret, c).unwrap();
        assert_eq!((stay(), dial(Dial::Caret)), (v, c));
        let v = idle(false, false).unwrap();
        set_idle(false, false, v).unwrap();
        assert_eq!(idle(false, false), Some(v));
        let s = side(false);
        if let Some(d) = s.all.get(s.at) {
            set_mute(false, s.mute).unwrap();
            // Trocar de aparelho vale para os três papéis: só se já forem todos o mesmo.
            let same = unsafe {
                let e = devices().unwrap();
                [eConsole, eMultimedia, eCommunications].into_iter().all(|r| e.GetDefaultAudioEndpoint(eRender, r).is_ok_and(|x| x.GetId().is_ok_and(|p| p.to_string().is_ok_and(|p| p == d.0))))
            };
            println!("aparelho {}", if same { "gravado" } else { "pulado" });
            if same {
                set_device(&d.0).unwrap();
            }
            let t = side(false);
            assert_eq!((s.at, s.mute, s.level), (t.at, t.mute, t.level));
        }
    }
}
