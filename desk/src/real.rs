//! A área de trabalho do Windows: onde os ícones estavam, escondê-los enquanto a nossa está na
//! frente, e devolvê-los sempre, até se este programa morrer.
use crate::grid::STEP;
use smooth_base::win;
use std::cell::Cell as Slot;
use std::path::PathBuf;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::*;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Shell::Common::STRRET;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const BIN: &str = "::{645FF040-5081-101B-9F08-00AA002F954E}";
pub const COMPUTER: &str = "::{20D04FE0-3AEA-1069-A2D8-08002B30309D}";
/// O que o Windows põe na área de trabalho sem ser arquivo, e se aparece quando ninguém mexeu.
const VIRTUAL: [(&str, &str, bool); 5] = [
    (COMPUTER, "Este Computador", false),
    ("::{59031a47-3f72-44a7-89c5-5595fe6b30ee}", "Minha pasta", false),
    ("::{F02C1A0D-BE21-4350-88B0-7367FC96EF3C}", "Rede", false),
    ("::{5399E694-6CE5-4D6C-8FCE-1D8870FDCBA0}", "Painel de Controle", false),
    (BIN, "Lixeira", true),
];
/// Os que a pessoa deixou ligados nas configurações do Windows.
pub fn virtuals() -> Vec<(&'static str, &'static str)> {
    let hidden = |id: &str| unsafe {
        let (mut v, mut n) = (0u32, 4u32);
        let key = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\HideDesktopIcons\\NewStartPanel");
        (RegGetValueW(HKEY_CURRENT_USER, key, &HSTRING::from(&id[2..]), RRF_RT_REG_DWORD, None, Some(&mut v as *mut _ as _), Some(&mut n)) == ERROR_SUCCESS).then_some(v != 0)
    };
    VIRTUAL.iter().filter(|v| if cfg!(debug_assertions) { v.2 } else { !hidden(v.0).unwrap_or(!v.2) }).map(|v| (v.0, smooth_base::lang::t(v.1))).collect()
}
/// Quantos itens há na Lixeira.
pub fn thrown() -> i64 {
    let mut i = SHQUERYRBINFO { cbSize: size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
    unsafe { SHQueryRecycleBinW(None, &mut i) }.map_or(0, |_| i.i64NumItems)
}
pub fn empty_bin(h: HWND) -> bool {
    // Nos testes a Lixeira de verdade não é tocada.
    !cfg!(debug_assertions) && unsafe { SHEmptyRecycleBinW(Some(h), None, SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI) }.is_ok()
}

/// A lista de ícones do Windows. Ela mora na janela do Explorador ou numa das que ele cria ao lado.
fn list() -> Option<HWND> {
    unsafe {
        let inside = |h: HWND| {
            let v = FindWindowExW(Some(h), None, w!("SHELLDLL_DefView"), None).ok()?;
            FindWindowExW(Some(v), None, w!("SysListView32"), None).ok()
        };
        if let Some(l) = FindWindowW(w!("Progman"), None).ok().and_then(inside) {
            return Some(l);
        }
        let mut at = None;
        while let Ok(h) = FindWindowExW(None, at, w!("WorkerW"), None) {
            if let Some(l) = inside(h) {
                return Some(l);
            }
            at = Some(h);
        }
        None
    }
}
/// Mostra ou esconde os ícones do Windows. Nos testes não faz nada.
pub fn icons(on: bool) {
    if cfg!(debug_assertions) {
        return;
    }
    let Some(l) = list() else { return };
    unsafe {
        if (GetWindowLongPtrW(l, GWL_STYLE) as u32 & WS_VISIBLE.0 != 0) == on {
            return;
        }
        let _ = ShowWindowAsync(l, if on { SW_SHOWNA } else { SW_HIDE });
    }
}
/// Um segundo processo, minúsculo, só espera este acabar para devolver os ícones. Assim eles
/// voltam mesmo que este trave ou seja encerrado à força.
pub fn guard() {
    if cfg!(debug_assertions) {
        return;
    }
    if let Ok(me) = std::env::current_exe() {
        let _ = std::process::Command::new(me).args([GUARD, &std::process::id().to_string()]).spawn();
    }
}
pub const GUARD: &str = "--guarda";
pub fn wait_and_give_back(pid: u32) {
    unsafe {
        if let Ok(p) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            WaitForSingleObject(p, INFINITE);
            let _ = CloseHandle(p);
        }
    }
    give_back();
}
/// Devolve os ícones, a não ser que a pessoa já os deixasse escondidos no Windows.
pub fn give_back() {
    let hidden = unsafe {
        let (mut v, mut n) = (0u32, 4u32);
        let key = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced");
        RegGetValueW(HKEY_CURRENT_USER, key, w!("HideIcons"), RRF_RT_REG_DWORD, None, Some(&mut v as *mut _ as _), Some(&mut n)) == ERROR_SUCCESS && v == 1
    };
    if !hidden {
        icons(true);
    }
}

/// Em que tela, coluna e linha cada ícone está na área de trabalho do Windows. Só lê.
pub fn spots(screens: &[(RECT, f32)]) -> Result<Vec<(PathBuf, (i32, i32))>> {
    unsafe {
        let w: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL)?;
        let mut h = 0;
        let d = w.FindWindowSW(&VARIANT::from(0i32), &VARIANT::default(), SWC_DESKTOP, &mut h, SWFO_NEEDDISPATCH)?;
        let b: IShellBrowser = d.cast::<IServiceProvider>()?.QueryService(&SID_STopLevelBrowser)?;
        let v: IFolderView = b.QueryActiveShellView()?.cast()?;
        let f: IShellFolder = v.GetFolder()?;
        let mut step = POINT::default();
        v.GetSpacing(&mut step)?;
        // A janela do Windows também cobre todas as telas.
        let (x0, y0) = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN));
        let cell = |p: POINT| {
            let (x, y) = (p.x + x0, p.y + y0);
            let s = screens.iter().position(|(r, _)| x >= r.left && x < r.right && y >= r.top && y < r.bottom).unwrap_or(0);
            let r = screens.get(s).map_or(RECT::default(), |s| s.0);
            (s as i32 * STEP + (x - r.left).div_euclid(step.x.max(1)), (y - r.top).div_euclid(step.y.max(1)))
        };
        let mut out = vec![];
        for i in 0..v.ItemCount(SVGIO_ALLVIEW)? {
            let id = v.Item(i)?;
            let mut r = STRRET::default();
            let mut s = PWSTR::null();
            if let (Ok(p), Ok(())) = (v.GetItemPosition(id), f.GetDisplayNameOf(id, SHGDN_FORPARSING, &mut r)) {
                if StrRetToStrW(&mut r, Some(id), &mut s).is_ok() {
                    out.push((PathBuf::from(s.to_hstring().to_os_string()), cell(p)));
                    CoTaskMemFree(Some(s.0 as _));
                }
            }
            CoTaskMemFree(Some(id as _));
        }
        Ok(out)
    }
}

thread_local! {
    static OURS: Slot<HWND> = const { Slot::new(HWND(std::ptr::null_mut())) };
}
/// Confere se quem está na frente é a área de trabalho do Windows, e acompanha.
pub fn follow() {
    let h = OURS.get();
    if h.is_invalid() {
        return;
    }
    unsafe {
        let f = GetForegroundWindow();
        if f == h {
            return;
        }
        let mut b = [0u16; 32];
        let n = GetClassNameW(f, &mut b) as usize;
        let desk = matches!(String::from_utf16_lossy(&b[..n]).as_str(), "Progman" | "WorkerW");
        win::raise(h, desk.then_some(f));
    }
}
pub const LIFT: usize = 190;
unsafe extern "system" fn front(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
    follow();
    // O Windows às vezes só troca a ordem das janelas depois de avisar.
    unsafe { SetTimer(Some(OURS.get()), LIFT, 90, None) };
}
/// Passa a acompanhar "Mostrar a área de trabalho".
pub fn watch(h: HWND) {
    if cfg!(debug_assertions) {
        return;
    }
    OURS.set(h);
    unsafe {
        let _ = SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(front), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS);
    }
}
/// Alt+F4 na área de trabalho pergunta se é para desligar, como no Windows.
pub fn shut() {
    if cfg!(debug_assertions) {
        return;
    }
    unsafe {
        if let Ok(s) = CoCreateInstance::<_, IShellDispatch>(&Shell, None, CLSCTX_ALL) {
            let _ = s.ShutdownWindows();
        }
    }
}
/// Se o ponteiro já está sobre a janela de outro programa.
pub fn away(h: HWND) -> bool {
    if cfg!(debug_assertions) {
        return false;
    }
    unsafe {
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        let o = WindowFromPoint(p);
        !o.is_invalid() && GetAncestor(o, GA_ROOT) != h
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Lê a área de trabalho de verdade; só conta, sem mostrar nomes.
    #[test]
    #[ignore]
    fn le_os_lugares() {
        let _ = unsafe { windows::Win32::System::Ole::OleInitialize(None) };
        let v = spots(&win::screens()).unwrap();
        let far = v.iter().filter(|s| s.1 .0 < 0 || s.1 .1 < 0 || s.1 .0 % STEP > 60 || s.1 .1 > 40).count();
        let unique: std::collections::HashSet<_> = v.iter().map(|s| s.1).collect();
        println!("{} ícones, {} lugares diferentes, {far} fora; lista achada: {}", v.len(), unique.len(), list().is_some());
        assert_eq!(far, 0);
    }
}
