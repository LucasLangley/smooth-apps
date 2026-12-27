//! Um gerenciador de arquivos com o vidro e as molas do Smooth. O que mexe nos arquivos está em
//! `smooth_base::ops` e passa pelo mecanismo do próprio Windows; apagar é sempre mandar para a Lixeira.
#![windows_subsystem = "windows"]
mod app;
mod page;
mod target;

use smooth_base::tr;
use smooth_base::{art, field, files, halo, ops, theme, win};
use std::cell::RefCell;
use windows::core::*;
use windows::Win32::System::Ole::*;
use windows::Win32::System::WinRT::*;
use windows::Win32::UI::WindowsAndMessaging::*;

thread_local! {
    static APP: RefCell<Option<app::App>> = const { RefCell::new(None) };
}

/// Usa o programa, a não ser que já estejamos no meio de outra coisa nele.
pub fn with<R>(f: impl FnOnce(&mut app::App) -> R) -> Option<R> {
    APP.with(|a| a.try_borrow_mut().ok()?.as_mut().map(f))
}

/// Trata o que está na fila, a não ser que já estejamos no meio disso.
pub fn pump() {
    let close = APP.with(|a| {
        let Ok(mut a) = a.try_borrow_mut() else { return None };
        let app = a.as_mut()?;
        while let Some(e) = win::next() {
            if e == win::Ev::Closing {
                app.save();
                app.hush();
                app.rest();
                // Solta o que desenha antes da janela em que desenha.
                return a.take().map(|a| a.hwnd);
            }
            if let Err(e) = app.handle(e) {
                app.trouble(e);
            }
            // O que vem depois já acontece durante essa tarefa.
            if app.job.is_some() {
                break;
            }
        }
        None
    });
    // Arrastar e o menu do Windows têm um laço só deles, em que a janela continua viva.
    if let Some((h, j)) = with(|a| a.job.take().map(|j| (a.hwnd, j))).flatten() {
        app::perform(h, j);
        return pump();
    }
    if let Some(h) = close {
        unsafe {
            ops::keep();
            let _ = RevokeDragDrop(h);
            let _ = DestroyWindow(h);
        }
    }
}

fn run() -> Result<()> {
    unsafe {
        let o = DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA };
        let _queue = CreateDispatcherQueueController(o)?;
        OleInitialize(None)?;
        let arg = std::env::args_os().nth(1);
        // Outro programa quer que alguém escolha um arquivo.
        let app = if arg.as_deref() == Some(smooth_ask::FLAG.as_ref()) {
            let Some(r) = smooth_ask::Request::read(std::io::stdin().lines().map_while(std::result::Result::ok)) else { return Ok(()) };
            app::App::new(None, Some(r))?
        } else {
            app::App::new(arg.map(Into::into), None)?
        };
        APP.with(|a| *a.borrow_mut() = Some(app));
        if let Some(h) = with(|a| a.hwnd) {
            let _ = RegisterDragDrop(h, &target::Target::new(h));
        }
        pump();
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
            pump();
        }
        Ok(())
    }
}

fn main() {
    if let Err(e) = run() {
        let t = HSTRING::from(tr!("Não foi possível abrir a janela.\n\n{}", e));
        unsafe {
            MessageBoxW(None, &t, &HSTRING::from(tr!("Arquivos")), MB_ICONERROR);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};
    use windows::Win32::Foundation::*;
    use windows::Win32::Graphics::Gdi::ClientToScreen;
    use windows::Win32::System::SystemServices::*;

    /// Um teste com janela de cada vez.
    pub static SCREEN: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn until(what: &str, f: impl Fn() -> bool) {
        let t = Instant::now();
        while !f() {
            assert!(t.elapsed() < Duration::from_secs(10), "não aconteceu: {what}");
            let mut m = MSG::default();
            while unsafe { PeekMessageW(&mut m, None, 0, 0, PM_REMOVE) }.as_bool() {
                unsafe { DispatchMessageW(&m) };
                pump();
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    fn at(h: HWND, name: &str) -> POINTL {
        let (x, y) = with(|a| a.spot_of(name)).flatten().unwrap();
        let mut p = POINT { x, y };
        let _ = unsafe { ClientToScreen(h, &mut p) };
        POINTL { x: p.x, y: p.y }
    }
    /// O mesmo que o Windows chama quando alguém solta arquivos aqui.
    fn drop_on(h: HWND, v: &[PathBuf], name: &str, keys: MODIFIERKEYS_FLAGS) -> DROPEFFECT {
        let (t, d, p) = (target::Target::new(h), ops::package(v, None).unwrap(), at(h, name));
        let mut e = DROPEFFECT_COPY | DROPEFFECT_MOVE;
        unsafe {
            t.DragEnter(&d, keys, p, &mut e).unwrap();
            e = DROPEFFECT_COPY | DROPEFFECT_MOVE;
            t.DragOver(keys, p, &mut e).unwrap();
            let shown = e;
            e = DROPEFFECT_COPY | DROPEFFECT_MOVE;
            t.Drop(&d, keys, p, &mut e).unwrap();
            shown
        }
    }

    #[test]
    fn soltar_na_janela() {
        let _one = SCREEN.lock();
        let d = std::env::temp_dir().join(format!("smooth-files-solta-{}", std::process::id()));
        let (here, out) = (d.join("aqui"), d.join("fora"));
        std::fs::create_dir_all(here.join("destino")).unwrap();
        std::fs::create_dir_all(&out).unwrap();
        for p in [here.join("a.txt"), here.join("b.txt"), out.join("c.txt")] {
            std::fs::write(p, "x").unwrap();
        }
        unsafe {
            let o = DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA };
            let _queue = CreateDispatcherQueueController(o).unwrap();
            OleInitialize(None).unwrap();
            let app = app::App::new(Some(here.clone()), None).unwrap();
            let h = app.hwnd;
            APP.with(|a| *a.borrow_mut() = Some(app));
            let there = |p: &Path| ops::exists(p);
            until("ler a pasta", || with(|a| a.spot_of("b.txt")).flatten().is_some());

            // Sobre uma pasta, move para dentro dela, e a janela percebe.
            assert_eq!(drop_on(h, &[here.join("a.txt")], "destino", MK_LBUTTON), DROPEFFECT_MOVE);
            until("mover", || there(&here.join("destino/a.txt")) && !there(&here.join("a.txt")));
            until("sumir da vista", || with(|a| a.spot_of("a.txt")).flatten().is_none());
            // Com Ctrl, copia.
            assert_eq!(drop_on(h, &[here.join("b.txt")], "destino", MK_LBUTTON | MK_CONTROL), DROPEFFECT_COPY);
            until("copiar", || there(&here.join("destino/b.txt")) && there(&here.join("b.txt")));
            // Vindo de fora, sobre um arquivo: cai na pasta à vista e aparece.
            assert_eq!(drop_on(h, &[out.join("c.txt")], "b.txt", MK_LBUTTON), DROPEFFECT_MOVE);
            until("chegar de fora", || with(|a| a.spot_of("c.txt")).flatten().is_some() && !there(&out.join("c.txt")));
            // Uma pasta não cai nela mesma, nem um arquivo na pasta em que já está.
            assert_eq!(drop_on(h, &[here.join("destino")], "destino", MK_LBUTTON), DROPEFFECT_NONE);
            assert_eq!(drop_on(h, &[here.join("b.txt")], "c.txt", MK_LBUTTON), DROPEFFECT_NONE);
            assert!(there(&here.join("destino/a.txt")) && there(&here.join("b.txt")));

            // Lado a lado: o que cai no outro lado vai para a pasta de lá, e os dois percebem.
            let key = |k: u16| with(|a| a.handle(win::Ev::Key(k))).unwrap().unwrap();
            let paths = || with(|a| a.sides()).unwrap();
            with(|a| a.lado(here.join("destino"))).unwrap().unwrap();
            until("abrir ao lado", || paths() == (here.join("destino"), Some(here.clone())) && with(|a| a.spot_of("a.txt")).flatten().is_some());
            let far = with(|a| a.far_spot()).unwrap();
            let mut p = POINT { x: far.0, y: far.1 };
            let _ = ClientToScreen(h, &mut p);
            let (t, o) = (target::Target::new(h), ops::package(&[here.join("destino").join("a.txt")], None).unwrap());
            let mut e = DROPEFFECT_COPY | DROPEFFECT_MOVE;
            t.DragEnter(&o, MK_LBUTTON, POINTL { x: p.x, y: p.y }, &mut e).unwrap();
            e = DROPEFFECT_COPY | DROPEFFECT_MOVE;
            t.Drop(&o, MK_LBUTTON, POINTL { x: p.x, y: p.y }, &mut e).unwrap();
            until("cair do outro lado", || there(&here.join("a.txt")) && !there(&here.join("destino/a.txt")));
            until("sumir deste", || with(|a| a.spot_of("a.txt")).flatten().is_none());
            // Tab passa para o outro lado, que já mostra o que chegou.
            key(9);
            assert_eq!(paths(), (here.clone(), Some(here.join("destino"))));
            until("aparecer lá", || with(|a| a.spot_of("a.txt")).flatten().is_some());
            // F3 volta a um lado só, o ativo.
            key(0x72);
            assert_eq!(paths(), (here.clone(), None));

            APP.with(|a| a.borrow_mut().take());
            let _ = DestroyWindow(h);
        }
        std::fs::remove_dir_all(&d).unwrap();
    }
}
