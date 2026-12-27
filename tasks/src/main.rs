//! Um gerenciador de tarefas com o vidro e as molas do Smooth. Roda ao lado do que vem no Windows.
#![windows_subsystem = "windows"]
mod app;
mod end;
mod group;
mod read;

use smooth_base::tr;
use smooth_base::{ops, win};
use std::cell::RefCell;
use windows::core::*;
use windows::Win32::System::Ole::*;
use windows::Win32::System::WinRT::*;
use windows::Win32::UI::WindowsAndMessaging::*;

thread_local! {
    static APP: RefCell<Option<app::App>> = const { RefCell::new(None) };
}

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
                return a.take().map(|a| a.hwnd);
            }
            if app.handle(e).is_err() {
                app.trouble();
            }
            if app.about.is_some() {
                break;
            }
        }
        None
    });
    // Mostrar as propriedades pode ter um laço só dela, em que a nossa continua viva.
    if let Some((h, p)) = with(|a| a.about.take().map(|p| (a.hwnd, p))).flatten() {
        let _ = ops::properties(h, &[p]);
        return pump();
    }
    if let Some(h) = close {
        ops::keep();
        unsafe {
            let _ = DestroyWindow(h);
        }
    }
}

fn run() -> Result<()> {
    unsafe {
        let o = DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_STA };
        let _queue = CreateDispatcherQueueController(o)?;
        OleInitialize(None)?;
        let app = app::App::new()?;
        APP.with(|a| *a.borrow_mut() = Some(app));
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
            MessageBoxW(None, &t, &HSTRING::from(tr!("Tarefas")), MB_ICONERROR);
        }
    }
}
