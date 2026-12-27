//! Um visualizador de imagens com o vidro e as molas do Smooth. Só lê: girar vale para a tela, e
//! nenhum arquivo é alterado.
#![windows_subsystem = "windows"]
mod app;
mod read;
mod view;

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
            if app.choosing {
                break;
            }
        }
        None
    });
    // A janela de escolher tem um laço só dela, em que a nossa continua viva.
    if let Some(h) = with(|a| std::mem::take(&mut a.choosing).then_some(a.hwnd)).flatten() {
        let p = app::choose(h);
        with(|a| {
            if let Some(p) = p {
                if a.open(&p).is_err() {
                    a.trouble();
                }
            }
        });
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
        let app = app::App::new(std::env::args_os().nth(1).map(Into::into))?;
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
            MessageBoxW(None, &t, &HSTRING::from(tr!("Fotos")), MB_ICONERROR);
        }
    }
}
