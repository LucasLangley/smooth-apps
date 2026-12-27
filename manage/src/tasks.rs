//! Tarefas que o Windows começa sozinho, numa hora ou quando algo acontece.
use crate::table::{Dot, Line};
use crate::util::from_days;
use smooth_base::files::when;
use smooth_base::tr;
use windows::core::*;
use windows::Win32::Foundation::VARIANT_BOOL;
use windows::Win32::System::Com::*;
use windows::Win32::System::TaskScheduler::*;
use windows::Win32::System::Variant::VARIANT;

fn service() -> Result<ITaskService> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let s: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_ALL)?;
        s.Connect(&VARIANT::default(), &VARIANT::default(), &VARIANT::default(), &VARIANT::default())?;
        Ok(s)
    }
}
fn got(f: impl FnOnce(*mut BSTR) -> Result<()>) -> String {
    let mut b = BSTR::default();
    let _ = f(&mut b);
    b.to_string()
}
fn trigger(t: TASK_TRIGGER_TYPE2, start: &str) -> String {
    // "2026-05-12T14:30:00": só a hora interessa.
    let at = start.split('T').nth(1).and_then(|h| h.get(..5)).unwrap_or_default();
    match t {
        TASK_TRIGGER_TIME => {
            let d: Vec<&str> = start.split('T').next().unwrap_or_default().split('-').collect();
            if let [y, m, d] = d[..] { tr!("Uma vez, {}", tr!("{}/{}/{} {}", d, m, y, at)) } else { tr!("Uma vez").into() }
        }
        TASK_TRIGGER_DAILY => tr!("Todo dia, {}", at),
        TASK_TRIGGER_WEEKLY => tr!("Toda semana, {}", at),
        TASK_TRIGGER_MONTHLY | TASK_TRIGGER_MONTHLYDOW => tr!("Todo mês, {}", at),
        TASK_TRIGGER_IDLE => tr!("Quando ninguém está usando").into(),
        TASK_TRIGGER_BOOT => tr!("Ao ligar o computador").into(),
        TASK_TRIGGER_LOGON => tr!("Ao entrar na conta").into(),
        TASK_TRIGGER_SESSION_STATE_CHANGE => tr!("Ao trancar ou destrancar").into(),
        _ => tr!("Quando algo acontece").into(),
    }
}
/// O que o último resultado quer dizer.
fn result(n: i32) -> String {
    match n as u32 {
        0 => tr!("Deu certo").into(),
        0x41300 | 0x41303 => tr!("Ainda não rodou").into(),
        0x41301 => tr!("Rodando agora").into(),
        0x41306 => tr!("Foi interrompida").into(),
        1 => tr!("Terminou com o código {}", 1),
        n if n & 0x8000_0000 != 0 => Error::from(HRESULT(n as i32)).message(),
        n => tr!("Terminou com o código {}", n),
    }
}
unsafe fn line(t: &IRegisteredTask) -> Result<Line> {
    let path = t.Path()?.to_string();
    let cut = path.rfind('\\').unwrap_or(0);
    let on = t.Enabled()?.as_bool();
    let running = t.State()? == TASK_STATE_RUNNING;
    let (last, next) = (from_days(t.LastRunTime().unwrap_or(0.0), true), from_days(t.NextRunTime().unwrap_or(0.0), true));
    let code = t.LastTaskResult().unwrap_or(0);
    let state = if !on { tr!("Desativada") } else if running { tr!("Rodando") } else { tr!("Pronta") };
    let mut l = Line::new(path.clone(), vec![t.Name()?.to_string(), state.into(), when(last), when(next)]);
    l.nums = vec![0, 0, last, next];
    l.on = on;
    // O código de erro de uma tarefa que nunca rodou não quer dizer nada.
    let bad = last > 0 && (code as u32) & 0x8000_0000 != 0;
    l.dot = if !on { Dot::Off } else if bad { Dot::Warn } else { Dot::Good };
    l.group = if cut == 0 { tr!("Dos programas").into() } else { path[1..cut].replace('\\', " › ") };
    if running {
        l.more.push(("", "rodando".into()));
    }
    if let Ok(d) = t.Definition() {
        let mut wake = VARIANT_BOOL::default();
        if d.Settings().and_then(|s| s.WakeToRun(&mut wake)).is_ok() && wake.as_bool() {
            l.more.push(("", "acorda".into()));
        }
        if let Ok(i) = d.RegistrationInfo() {
            l = l.with(tr!("O que faz"), got(|b| i.Description(b)));
        }
        let mut v = vec![];
        if let Ok(all) = d.Triggers() {
            let mut n = 0;
            let _ = all.Count(&mut n);
            for i in 1..=n {
                let Ok(g) = all.get_Item(i) else { continue };
                let mut kind = TASK_TRIGGER_TYPE2(0);
                let _ = g.Type(&mut kind);
                v.push(trigger(kind, &got(|b| g.StartBoundary(b))));
            }
        }
        v.dedup();
        l = l.with(tr!("Quando"), v.join("\n"));
        let mut v = vec![];
        if let Ok(all) = d.Actions() {
            let mut n = 0;
            let _ = all.Count(&mut n);
            for i in 1..=n {
                if let Ok(a) = all.get_Item(i).and_then(|a| a.cast::<IExecAction>()) {
                    v.push(format!("{} {}", got(|b| a.Path(b)), got(|b| a.Arguments(b))).trim().to_string());
                }
            }
        }
        l = l.with(tr!("Programa"), v.join("\n"));
        if let Ok(i) = d.RegistrationInfo() {
            l = l.with(tr!("Quem criou"), got(|b| i.Author(b)));
        }
    }
    if last > 0 {
        l = l.with(tr!("Da última vez"), result(code));
    }
    Ok(l.with(tr!("Lugar"), path))
}
unsafe fn walk(f: &ITaskFolder, out: &mut Vec<Line>) {
    if let Ok(v) = f.GetTasks(TASK_ENUM_HIDDEN.0) {
        for i in 1..=v.Count().unwrap_or(0) {
            if let Ok(l) = v.get_Item(&VARIANT::from(i)).and_then(|t| line(&t)) {
                out.push(l);
            }
        }
    }
    if let Ok(v) = f.GetFolders(0) {
        for i in 1..=v.Count().unwrap_or(0) {
            if let Ok(f) = v.get_Item(&VARIANT::from(i)) {
                walk(&f, out);
            }
        }
    }
}
pub fn load() -> Result<Vec<Line>> {
    unsafe {
        let mut v = vec![];
        walk(&service()?.GetFolder(&"\\".into())?, &mut v);
        // As do Windows, que são muitas, por último.
        v.sort_by_key(|l| (l.id.starts_with("\\Microsoft\\"), l.id.matches('\\').count() > 1, smooth_base::files::plain(&l.id)));
        Ok(v)
    }
}
pub fn act(path: &str, what: &str) -> Result<()> {
    unsafe {
        let t = service()?.GetFolder(&"\\".into())?.GetTask(&path.into())?;
        match what {
            "rodar" => t.Run(&VARIANT::default()).map(|_| ()),
            "parar" => t.Stop(0),
            "ligar" => t.SetEnabled(VARIANT_BOOL::from(true)),
            "desligar" => t.SetEnabled(VARIANT_BOOL::from(false)),
            _ => Err(windows::Win32::Foundation::E_INVALIDARG.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quando_roda() {
        assert_eq!(trigger(TASK_TRIGGER_DAILY, "2026-05-12T14:30:00"), tr!("Todo dia, {}", "14:30"));
        assert_eq!(trigger(TASK_TRIGGER_TIME, "2026-05-12T14:30:00"), tr!("Uma vez, {}", tr!("{}/{}/{} {}", "12", "05", "2026", "14:30")));
        assert_eq!(trigger(TASK_TRIGGER_TIME, ""), tr!("Uma vez"));
        assert_eq!((result(0), result(3)), (tr!("Deu certo").to_string(), tr!("Terminou com o código {}", 3)));
    }
    #[test]
    #[ignore = "lê as tarefas deste computador e só diz quantas são"]
    fn le_as_tarefas() {
        let t = std::time::Instant::now();
        let v = load().unwrap();
        println!("{} tarefas em {:?}, {} com quando", v.len(), t.elapsed(), v.iter().filter(|l| l.more.len() > 2).count());
        assert!(v.len() > 20);
    }
}
