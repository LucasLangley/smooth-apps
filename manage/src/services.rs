//! Serviços e drivers: o que o Windows deixa rodando por trás.
use crate::table::{Dot, Line};
use crate::util::text;
use smooth_base::tr;
use windows::core::*;
use windows::Win32::System::Services::*;

pub struct Handle(pub SC_HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseServiceHandle(self.0);
        }
    }
}
fn manager(more: u32) -> Result<Handle> {
    unsafe { OpenSCManagerW(None, None, SC_MANAGER_CONNECT | more).map(Handle) }
}
fn open(m: &Handle, name: &str, access: u32) -> Result<Handle> {
    unsafe { OpenServiceW(m.0, &HSTRING::from(name), access).map(Handle) }
}
/// Uma estrutura do Windows com o texto dela logo depois, no mesmo pedaço de memória.
fn blob(ask: impl Fn(Option<&mut [u8]>, &mut u32) -> Result<()>) -> Option<Vec<u64>> {
    let mut n = 0;
    let _ = ask(None, &mut n);
    if n == 0 {
        return None;
    }
    let mut b = vec![0u64; (n as usize).div_ceil(8)];
    let s = unsafe { std::slice::from_raw_parts_mut(b.as_mut_ptr() as *mut u8, n as usize) };
    ask(Some(s), &mut n).ok().map(|_| b)
}
struct Facts {
    start: SERVICE_START_TYPE,
    late: bool,
    path: String,
    user: String,
    needs: String,
    about: String,
}
unsafe fn facts(s: &Handle) -> Option<Facts> {
    let b = blob(|b, n| QueryServiceConfigW(s.0, b.as_ref().map(|b| b.as_ptr() as _), b.as_ref().map_or(0, |b| b.len() as u32), n))?;
    let c = &*(b.as_ptr() as *const QUERY_SERVICE_CONFIGW);
    let more = |what| blob(|b, n| QueryServiceConfig2W(s.0, what, b, n));
    let about = more(SERVICE_CONFIG_DESCRIPTION).map(|b| text((*(b.as_ptr() as *const SERVICE_DESCRIPTIONW)).lpDescription.0)).unwrap_or_default();
    let late = more(SERVICE_CONFIG_DELAYED_AUTO_START_INFO).is_some_and(|b| (*(b.as_ptr() as *const SERVICE_DELAYED_AUTO_START_INFO)).fDelayedAutostart.as_bool());
    let mut needs = vec![];
    let mut p = c.lpDependencies.0;
    while !p.is_null() && *p != 0 {
        let s = text(p);
        p = p.add(s.encode_utf16().count() + 1);
        // Com "+" na frente é um grupo de serviços.
        needs.push(s.trim_start_matches('+').to_string());
    }
    Some(Facts { start: c.dwStartType, late, path: text(c.lpBinaryPathName.0), user: text(c.lpServiceStartName.0), needs: needs.join(", "), about })
}
pub fn start_name(t: SERVICE_START_TYPE, late: bool) -> &'static str {
    match t {
        SERVICE_BOOT_START | SERVICE_SYSTEM_START => tr!("Com o sistema"),
        SERVICE_AUTO_START if late => tr!("Automático, mais tarde"),
        SERVICE_AUTO_START => tr!("Automático"),
        SERVICE_DISABLED => tr!("Desativado"),
        _ => tr!("Manual"),
    }
}
pub fn load(drivers: bool) -> Result<Vec<Line>> {
    unsafe {
        let m = manager(SC_MANAGER_ENUMERATE_SERVICE)?;
        let kind = if drivers { SERVICE_DRIVER } else { SERVICE_WIN32 };
        let (mut need, mut count, mut at) = (0, 0, 0);
        let _ = EnumServicesStatusExW(m.0, SC_ENUM_PROCESS_INFO, kind, SERVICE_STATE_ALL, None, &mut need, &mut count, Some(&mut at), None);
        let mut b = vec![0u64; need as usize / 8 + 512];
        let s = std::slice::from_raw_parts_mut(b.as_mut_ptr() as *mut u8, b.len() * 8);
        at = 0;
        EnumServicesStatusExW(m.0, SC_ENUM_PROCESS_INFO, kind, SERVICE_STATE_ALL, Some(s), &mut need, &mut count, Some(&mut at), None)?;
        let all = std::slice::from_raw_parts(b.as_ptr() as *const ENUM_SERVICE_STATUS_PROCESSW, count as usize);
        let mut out = vec![];
        for e in all {
            let (id, name, st) = (text(e.lpServiceName.0), text(e.lpDisplayName.0), e.ServiceStatusProcess);
            let f = open(&m, &id, SERVICE_QUERY_CONFIG).ok().and_then(|s| facts(&s));
            let on = st.dwCurrentState != SERVICE_STOPPED;
            let state = match st.dwCurrentState {
                SERVICE_RUNNING => tr!("Em execução"),
                SERVICE_STOPPED => tr!("Parado"),
                SERVICE_PAUSED => tr!("Pausado"),
                SERVICE_START_PENDING => tr!("Iniciando"),
                _ => tr!("Mudando"),
            };
            let start = f.as_ref().map(|f| start_name(f.start, f.late)).unwrap_or_default();
            // Parado sem ter dado erro nem ter sido parado por alguém é o normal de muitos automáticos.
            let bad = !on && st.dwWin32ExitCode != 0 && st.dwWin32ExitCode != 1077;
            let mut l = Line::new(id.clone(), vec![name, state.into(), start.into()]).dot(if on { Dot::Good } else if bad { Dot::Bad } else { Dot::Off });
            l.on = on;
            if let Some(f) = f {
                l = l.with(tr!("O que faz"), f.about).with(tr!("Conta"), f.user).with(tr!("Programa"), f.path).with(tr!("Depende de"), f.needs);
            }
            if st.dwProcessId != 0 {
                l = l.with(tr!("Processo"), st.dwProcessId.to_string());
            }
            if bad {
                l = l.with(tr!("Último erro"), Error::from(HRESULT::from_win32(st.dwWin32ExitCode)).message());
            }
            out.push(l.with(tr!("Nome interno"), id));
        }
        Ok(out)
    }
}
/// Os que estão rodando e pararam de funcionar sem este.
pub fn leaning(name: &str) -> Vec<String> {
    let run = || unsafe {
        let m = manager(0)?;
        let s = open(&m, name, SERVICE_ENUMERATE_DEPENDENTS)?;
        let (mut need, mut n) = (0, 0);
        let _ = EnumDependentServicesW(s.0, SERVICE_ACTIVE, None, 0, &mut need, &mut n);
        let mut b = vec![0u64; need as usize / 8 + 1];
        EnumDependentServicesW(s.0, SERVICE_ACTIVE, Some(b.as_mut_ptr() as _), need, &mut need, &mut n)?;
        let v = std::slice::from_raw_parts(b.as_ptr() as *const ENUM_SERVICE_STATUSW, n as usize);
        Ok::<_, Error>(v.iter().map(|e| (text(e.lpServiceName.0), text(e.lpDisplayName.0))).collect::<Vec<_>>())
    };
    run().unwrap_or_default().into_iter().map(|v| v.1).collect()
}
unsafe fn wait(s: &Handle, want: SERVICE_STATUS_CURRENT_STATE) -> Result<()> {
    for _ in 0..150 {
        let mut st = SERVICE_STATUS_PROCESS::default();
        let mut n = 0;
        QueryServiceStatusEx(s.0, SC_STATUS_PROCESS_INFO, Some(std::slice::from_raw_parts_mut(&mut st as *mut _ as *mut u8, size_of_val(&st))), &mut n)?;
        if st.dwCurrentState == want {
            return Ok(());
        }
        if want == SERVICE_RUNNING && st.dwCurrentState == SERVICE_STOPPED && st.dwWin32ExitCode != 0 {
            return Err(HRESULT::from_win32(st.dwWin32ExitCode).into());
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    Err(HRESULT::from_win32(1053).into())
}
pub fn start(name: &str) -> Result<()> {
    unsafe {
        let s = open(&manager(0)?, name, SERVICE_START | SERVICE_QUERY_STATUS)?;
        StartServiceW(s.0, None)?;
        wait(&s, SERVICE_RUNNING)
    }
}
/// Para o serviço e antes dele os que dependem dele. Devolve quem parou, na ordem.
pub fn stop(name: &str) -> Result<Vec<String>> {
    unsafe {
        let m = manager(0)?;
        let s = open(&m, name, SERVICE_STOP | SERVICE_QUERY_STATUS | SERVICE_ENUMERATE_DEPENDENTS)?;
        let (mut need, mut n) = (0, 0);
        let _ = EnumDependentServicesW(s.0, SERVICE_ACTIVE, None, 0, &mut need, &mut n);
        let mut b = vec![0u64; need as usize / 8 + 1];
        let mut done = vec![];
        if need > 0 {
            EnumDependentServicesW(s.0, SERVICE_ACTIVE, Some(b.as_mut_ptr() as _), need, &mut need, &mut n)?;
            // O Windows já os dá na ordem em que têm de parar.
            for e in std::slice::from_raw_parts(b.as_ptr() as *const ENUM_SERVICE_STATUSW, n as usize) {
                let id = text(e.lpServiceName.0);
                halt(&open(&m, &id, SERVICE_STOP | SERVICE_QUERY_STATUS)?)?;
                done.push(id);
            }
        }
        halt(&s)?;
        done.push(name.to_string());
        Ok(done)
    }
}
unsafe fn halt(s: &Handle) -> Result<()> {
    let mut st = SERVICE_STATUS::default();
    match ControlService(s.0, SERVICE_CONTROL_STOP, &mut st) {
        // Já estava parado.
        Err(e) if e.code() == HRESULT::from_win32(1062) => Ok(()),
        Err(e) => Err(e),
        Ok(()) => wait(s, SERVICE_STOPPED),
    }
}
pub fn restart(name: &str) -> Result<()> {
    for s in stop(name)?.iter().rev() {
        start(s)?;
    }
    Ok(())
}
pub fn set_start(name: &str, how: &str) -> Result<()> {
    let (t, late) = match how {
        "auto" => (SERVICE_AUTO_START, false),
        "depois" => (SERVICE_AUTO_START, true),
        "manual" => (SERVICE_DEMAND_START, false),
        "nunca" => (SERVICE_DISABLED, false),
        _ => return Err(windows::Win32::Foundation::E_INVALIDARG.into()),
    };
    unsafe {
        let s = open(&manager(0)?, name, SERVICE_CHANGE_CONFIG)?;
        ChangeServiceConfigW(s.0, ENUM_SERVICE_TYPE(SERVICE_NO_CHANGE), t, SERVICE_ERROR(SERVICE_NO_CHANGE), None, None, None, None, None, None, None)?;
        if t == SERVICE_AUTO_START {
            let i = SERVICE_DELAYED_AUTO_START_INFO { fDelayedAutostart: late.into() };
            ChangeServiceConfig2W(s.0, SERVICE_CONFIG_DELAYED_AUTO_START_INFO, Some(&i as *const _ as _))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    #[ignore = "lê os serviços deste computador e só diz quantos são"]
    fn le_os_servicos() {
        let (a, b) = (super::load(false).unwrap(), super::load(true).unwrap());
        println!("{} serviços, {} com descrição; {} drivers", a.len(), a.iter().filter(|l| l.more.len() > 2).count(), b.len());
        assert!(a.len() > 50 && b.len() > 50);
    }
}
