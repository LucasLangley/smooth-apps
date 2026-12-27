//! O menu completo do Windows para um arquivo, com o que os outros programas põem nele, lido item
//! por item para ser desenhado do nosso jeito. Quem faz o que foi escolhido é o próprio Windows.
use std::path::PathBuf;
use std::rc::Rc;
use crate::stand::Swap;
use smooth_compose::Bitmap;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, MEASUREITEMSTRUCT, ODA_DRAWENTIRE, ODT_MENU};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Default)]
pub struct Entry {
    pub text: String,
    pub keys: String,
    pub image: Option<Rc<Bitmap>>,
    pub on: bool,
    /// O que o clique duplo faria.
    pub bold: bool,
    pub check: bool,
    /// Um traço, em vez de um item.
    pub line: bool,
    id: u32,
    sub: Option<(isize, u32)>,
    /// Um programa nosso no lugar do que o Windows abriria.
    to: Option<&'static str>,
}
impl Entry {
    pub fn deep(&self) -> bool {
        self.sub.is_some()
    }
}

pub struct Shell {
    c: IContextMenu,
    menu: HMENU,
    h: HWND,
    files: Vec<PathBuf>,
}
impl Drop for Shell {
    fn drop(&mut self) {
        let _ = unsafe { DestroyMenu(self.menu) };
    }
}

/// "&Abrir\tCtrl+O" vira "Abrir" e "Ctrl+O".
fn split(s: &str) -> (String, String) {
    let (a, b) = s.split_once('\t').unwrap_or((s, ""));
    let mut out = String::new();
    let mut it = a.chars().peekable();
    while let Some(c) = it.next() {
        if c == '&' {
            if it.peek() == Some(&'&') {
                out.push('&');
                it.next();
            }
        } else {
            out.push(c);
        }
    }
    (out.trim().to_string(), b.trim().to_string())
}
/// Dois itens que abrem o mesmo programa nosso, com o mesmo nome, viram um.
fn once(v: Vec<Entry>) -> Vec<Entry> {
    let mut out: Vec<Entry> = vec![];
    for e in v {
        match out.iter_mut().find(|o| !e.line && !e.deep() && o.text == e.text && (o.to.is_some() || e.to.is_some())) {
            Some(o) => o.image = o.image.take().or(e.image),
            None => out.push(e),
        }
    }
    out
}
/// Tira traços no começo, no fim e repetidos.
fn tidy(v: Vec<Entry>) -> Vec<Entry> {
    let mut out: Vec<Entry> = vec![];
    for e in v {
        if !e.line || out.last().is_some_and(|l| !l.line) {
            out.push(e);
        }
    }
    if out.last().is_some_and(|l| l.line) {
        out.pop();
    }
    out
}
/// Põe os pontos no formato de quem desenha: cor já multiplicada pela opacidade.
fn blend(mut px: Vec<u8>) -> Vec<u8> {
    let clear = px.chunks_exact(4).all(|p| p[3] == 0);
    let raw = px.chunks_exact(4).any(|p| p[0].max(p[1]).max(p[2]) > p[3]);
    for p in px.chunks_exact_mut(4) {
        if clear {
            p[3] = 255;
        } else if raw {
            let a = p[3] as u32;
            for c in &mut p[..3] {
                *c = (*c as u32 * a / 255) as u8;
            }
        }
    }
    px
}
fn header(w: i32, h: i32) -> BITMAPINFO {
    BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() }
}
fn picture(b: HBITMAP) -> Option<Rc<Bitmap>> {
    unsafe {
        let mut i = BITMAP::default();
        if GetObjectW(b.into(), size_of::<BITMAP>() as i32, Some(&mut i as *mut _ as _)) == 0 {
            return None;
        }
        let (w, h) = (i.bmWidth, i.bmHeight.abs());
        if !(1..=256).contains(&w) || !(1..=256).contains(&h) {
            return None;
        }
        let mut px = vec![0u8; (w * h * 4) as usize];
        let dc = GetDC(None);
        let n = GetDIBits(dc, b, 0, h as u32, Some(px.as_mut_ptr() as _), &mut header(w, h), DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        (n == h).then(|| Bitmap::new(w as u32, h as u32, blend(px)))
    }
}

impl Shell {
    /// `more`: também o que o Windows só mostra com Shift apertado.
    pub fn open(h: HWND, v: &[PathBuf], more: bool) -> Result<Shell> {
        unsafe {
            Shell::with(h, crate::ops::array(v)?.BindToHandler(None, &BHID_SFUIObject)?, more, v)
        }
    }
    /// O menu do fundo da área de trabalho, com o que os outros programas põem nele.
    pub fn desk(h: HWND) -> Result<Shell> {
        unsafe { Shell::with(h, SHGetDesktopFolder()?.CreateViewObject(h)?, false, &[]) }
    }
    fn with(h: HWND, c: IContextMenu, more: bool, files: &[PathBuf]) -> Result<Shell> {
        unsafe {
            let s = Shell { c, menu: CreatePopupMenu()?, h, files: files.to_vec() };
            s.c.QueryContextMenu(s.menu, 0, 1, 0x7fff, if more { CMF_EXTENDEDVERBS } else { CMF_NORMAL }).ok()?;
            Ok(s)
        }
    }
    fn tell(&self, m: u32, w: usize, l: isize) {
        unsafe {
            if let Ok(c) = self.c.cast::<IContextMenu3>() {
                let _ = c.HandleMenuMsg2(m, WPARAM(w), LPARAM(l), None);
            } else if let Ok(c) = self.c.cast::<IContextMenu2>() {
                let _ = c.HandleMenuMsg(m, WPARAM(w), LPARAM(l));
            }
        }
    }
    /// O menu de fora, ou o que há dentro de um item.
    pub fn read(&self, from: Option<&Entry>) -> Vec<Entry> {
        let (menu, at) = match from.map(|e| e.sub) {
            Some(Some((m, at))) => (HMENU(m as _), at),
            Some(None) => return vec![],
            None => (self.menu, 0),
        };
        unsafe {
            // Muitos submenus só são montados na hora de abrir.
            self.tell(WM_INITMENUPOPUP, menu.0 as usize, at as isize);
            let n = GetMenuItemCount(Some(menu)).max(0) as u32;
            tidy(once((0..n).filter_map(|i| self.item(menu, i)).collect()))
        }
    }
    unsafe fn item(&self, menu: HMENU, at: u32) -> Option<Entry> {
        let mut buf = [0u16; 512];
        let mut i = MENUITEMINFOW {
            cbSize: size_of::<MENUITEMINFOW>() as u32,
            fMask: MIIM_FTYPE | MIIM_STATE | MIIM_ID | MIIM_SUBMENU | MIIM_STRING | MIIM_BITMAP | MIIM_DATA,
            dwTypeData: PWSTR(buf.as_mut_ptr()),
            cch: buf.len() as u32 - 1,
            ..Default::default()
        };
        GetMenuItemInfoW(menu, at, true, &mut i).ok()?;
        if i.fType.contains(MFT_SEPARATOR) {
            return Some(Entry { line: true, ..Default::default() });
        }
        let end = |b: &[u16]| String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())]);
        let mut text = end(&buf);
        if text.is_empty() {
            // Quem desenha o próprio item costuma ao menos ter uma descrição.
            let mut b = [0u16; 256];
            let _ = self.c.GetCommandString(i.wID.wrapping_sub(1) as usize, GCS_HELPTEXTW, None, PSTR(b.as_mut_ptr() as _), 255);
            text = end(&b);
        }
        let (mut text, keys) = split(&text);
        if text.is_empty() {
            return None;
        }
        let mut to = None;
        if i.hSubMenu.is_invalid() && !self.files.is_empty() {
            match crate::stand::swap(&self.verb(i.wID), &self.files) {
                Swap::Keep => {}
                Swap::Drop => return None,
                Swap::To(n, says) => {
                    to = Some(n);
                    if says {
                        text = crate::stand::says(n);
                    }
                }
            }
        }
        let image = match i.hbmpItem.0 as isize {
            // O desenho seria o do programa que não vai abrir.
            _ if to.is_some() => None,
            0 | 1..=11 => None,
            -1 => self.drawn(menu, &i),
            _ => picture(i.hbmpItem),
        };
        let has = |s: MENU_ITEM_STATE| i.fState.0 & s.0 != 0;
        Some(Entry { text, keys, image, on: !has(MFS_DISABLED), bold: has(MFS_DEFAULT), check: has(MFS_CHECKED), line: false, id: i.wID, sub: (!i.hSubMenu.is_invalid()).then_some((i.hSubMenu.0 as isize, at)), to })
    }
    /// O ícone que o dono do item desenha na hora. Desenhado sobre preto e sobre branco, a
    /// diferença diz o quanto cada ponto é transparente.
    unsafe fn drawn(&self, menu: HMENU, i: &MENUITEMINFOW) -> Option<Rc<Bitmap>> {
        let mut m = MEASUREITEMSTRUCT { CtlType: ODT_MENU, itemID: i.wID, itemData: i.dwItemData, ..Default::default() };
        self.tell(WM_MEASUREITEM, 0, &mut m as *mut _ as isize);
        let (w, h) = (m.itemWidth as i32, m.itemHeight as i32);
        if !(1..=64).contains(&w) || !(1..=64).contains(&h) {
            return None;
        }
        let mut both = vec![];
        for back in [0u8, 255] {
            let dc = CreateCompatibleDC(None);
            let mut bits = std::ptr::null_mut();
            let dib = CreateDIBSection(None, &header(w, h), DIB_RGB_COLORS, &mut bits, None, 0);
            let mut px = vec![];
            if let Ok(b) = dib {
                let old = SelectObject(dc, b.into());
                let n = (w * h * 4) as usize;
                std::ptr::write_bytes(bits as *mut u8, back, n);
                let d = DRAWITEMSTRUCT { CtlType: ODT_MENU, itemID: i.wID, itemAction: ODA_DRAWENTIRE, hwndItem: HWND(menu.0), hDC: dc, rcItem: RECT { left: 0, top: 0, right: w, bottom: h }, itemData: i.dwItemData, ..Default::default() };
                self.tell(WM_DRAWITEM, 0, &d as *const _ as isize);
                let _ = GdiFlush();
                px = std::slice::from_raw_parts(bits as *const u8, n).to_vec();
                SelectObject(dc, old);
                let _ = DeleteObject(b.into());
            }
            let _ = DeleteDC(dc);
            both.push(px);
        }
        let (black, white) = (&both[0], &both[1]);
        if black.is_empty() || white.is_empty() {
            return None;
        }
        let mut out = black.clone();
        for (o, w) in out.chunks_exact_mut(4).zip(white.chunks_exact(4)) {
            o[3] = 255 - w[1].saturating_sub(o[1]);
        }
        out.chunks_exact(4).any(|p| p[3] > 0).then(|| Bitmap::new(w as u32, h as u32, out))
    }
    /// O nome interno de um item, que não muda com a língua.
    unsafe fn verb(&self, id: u32) -> String {
        let mut b = [0u16; 256];
        let _ = self.c.GetCommandString(id.wrapping_sub(1) as usize, GCS_VERBW, None, PSTR(b.as_mut_ptr() as _), 255);
        String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(0)])
    }
    pub fn run(&self, e: &Entry) -> Result<()> {
        if e.to.is_some_and(|n| crate::stand::run(n, &self.files)) {
            return Ok(());
        }
        let Some(id) = e.id.checked_sub(1) else { return Ok(()) };
        unsafe {
            let i = CMINVOKECOMMANDINFO { cbSize: size_of::<CMINVOKECOMMANDINFO>() as u32, hwnd: self.h, lpVerb: PCSTR(id as usize as _), nShow: SW_SHOWNORMAL.0, ..Default::default() };
            self.c.InvokeCommand(&i)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn textos_do_menu() {
        assert_eq!(split("&Abrir\tCtrl+O"), ("Abrir".into(), "Ctrl+O".into()));
        assert_eq!(split("Salvar && &fechar"), ("Salvar & fechar".into(), "".into()));
        let l = || Entry { line: true, ..Default::default() };
        let t = || Entry { text: "a".into(), ..Default::default() };
        let v: Vec<bool> = tidy(vec![l(), t(), l(), l(), t(), l()]).iter().map(|e| e.line).collect();
        assert_eq!(v, [false, true, false]);
    }
    #[test]
    fn itens_iguais_viram_um() {
        let e = |t: &str, to| Entry { text: t.into(), to, ..Default::default() };
        let v = once(vec![e("Abrir", Some("Notes")), e("Editar", Some("Notes")), e("Editar", None), e("Enviar", None), e("Enviar", None)]);
        assert_eq!(v.iter().map(|e| e.text.as_str()).collect::<Vec<_>>(), ["Abrir", "Editar", "Enviar", "Enviar"]);
    }
    #[test]
    fn le_o_menu_do_windows() {
        let _ = unsafe { windows::Win32::System::Ole::OleInitialize(None) };
        let d = std::env::temp_dir().join(format!("smooth-menu-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("nota.txt");
        std::fs::write(&f, "oi").unwrap();
        let s = Shell::open(HWND::default(), std::slice::from_ref(&f), false).unwrap();
        let v = s.read(None);
        assert!(v.iter().filter(|e| !e.line).count() > 4);
        assert!(v.iter().any(|e| e.on && e.bold), "nenhum item padrão");
        // Algum submenu, como "Enviar para", que só é montado ao abrir.
        assert!(v.iter().filter(|e| e.deep()).any(|e| s.read(Some(e)).len() > 1));
        drop(s);
        let _ = std::fs::remove_dir_all(&d);
    }
}
