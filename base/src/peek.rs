//! A prévia com a barra de espaço. Quem mostra é o Smooth Look, um programa à parte que fica à
//! espera; aqui se pede e se diz o que está escolhido. As teclas continuam com quem pediu.
use crate::win;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::UI::WindowsAndMessaging::FindWindowW;

/// A cópia de teste não fala com a instalada.
pub const CLASS: &str = if cfg!(debug_assertions) { "SmoothLookTeste" } else { "SmoothLook" };

#[derive(Default)]
pub struct Peek {
    last: Option<PathBuf>,
    /// Quando o programa foi aberto: a janela ainda demora um pouco.
    born: Option<Instant>,
}
/// Quem pede e o que mostrar; sem caminho, some.
fn note(me: HWND, p: Option<&Path>) -> OsString {
    let mut s = OsString::from(format!("{}\n", me.0 as isize));
    s.push(p.unwrap_or(Path::new("")));
    s
}
/// O contrário de `note`.
pub fn read(s: &Path) -> Option<(HWND, Option<PathBuf>)> {
    let s = s.to_str()?;
    let (h, p) = s.split_once('\n')?;
    Some((HWND(h.parse::<isize>().ok()? as _), (!p.is_empty()).then(|| p.into())))
}
fn window() -> Option<HWND> {
    unsafe { FindWindowW(&HSTRING::from(CLASS), None) }.ok()
}
impl Peek {
    pub fn on(&self) -> bool {
        self.last.is_some() && (window().is_some_and(win::seen) || self.born.is_some_and(|t| t.elapsed() < Duration::from_secs(4)))
    }
    pub fn hide(&mut self, me: HWND) {
        self.last = None;
        if let Some(h) = window() {
            win::tell(h, &note(me, None));
        }
    }
    pub fn toggle(&mut self, me: HWND, p: Option<&Path>) {
        match p {
            Some(p) if !self.on() => self.show(me, p),
            _ => self.hide(me),
        }
    }
    fn show(&mut self, me: HWND, p: &Path) {
        self.last = Some(p.into());
        let s = note(me, Some(p));
        if window().is_some_and(|h| win::tell(h, &s)) {
            self.born = Some(Instant::now());
            return;
        }
        let Ok(e) = std::env::current_exe() else { return };
        if let Some(x) = ["Smooth Look.exe", "smooth-look.exe"].iter().map(|n| e.with_file_name(n)).find(|x| x.is_file()) {
            if std::process::Command::new(x).arg("--de").arg(s).spawn().is_ok() {
                self.born = Some(Instant::now());
            }
        }
    }
    /// Outra coisa foi escolhida: se a prévia está à vista, acompanha.
    pub fn follow(&mut self, me: HWND, p: Option<&Path>) {
        if self.last.is_none() || self.last.as_deref() == p {
            return;
        }
        match p {
            _ if !self.on() => self.last = None,
            // Nada escolhido por um instante, entre uma pasta e outra: fica o que estava.
            None => {}
            Some(p) => self.show(me, p),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pedido_vai_e_volta() {
        let h = HWND(1234 as _);
        assert_eq!(read(Path::new(&note(h, Some(Path::new("C:\\Olá mundo.txt"))))), Some((h, Some("C:\\Olá mundo.txt".into()))));
        assert_eq!(read(Path::new(&note(h, None))), Some((h, None)));
        assert_eq!(read(Path::new("C:\\a.txt")), None);
    }
}
