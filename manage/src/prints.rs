//! Impressoras e o que está na fila de cada uma.
use crate::table::{Dot, Line};
use crate::util::{cut, text};
use smooth_base::tr;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Printing::*;

struct Printer(PRINTER_HANDLE);
impl Drop for Printer {
    fn drop(&mut self) {
        unsafe {
            let _ = ClosePrinter(self.0);
        }
    }
}
fn open(name: &str, access: Option<PRINTER_ACCESS_RIGHTS>) -> Result<Printer> {
    unsafe {
        let mut h = PRINTER_HANDLE::default();
        let d = access.map(|a| PRINTER_DEFAULTSW { DesiredAccess: a, ..Default::default() });
        OpenPrinterW(&HSTRING::from(name), &mut h, d.as_ref().map(|d| d as *const _))?;
        Ok(Printer(h))
    }
}
fn usual() -> String {
    unsafe {
        let mut b = [0u16; 512];
        let mut n = b.len() as u32;
        if GetDefaultPrinterW(Some(PWSTR(b.as_mut_ptr())), &mut n).as_bool() { cut(&b) } else { String::new() }
    }
}
fn state(s: u32) -> (&'static str, Dot) {
    for (bit, what) in [(PRINTER_STATUS_PAUSED, tr!("Pausada")), (PRINTER_STATUS_PAPER_JAM, tr!("Papel preso")), (PRINTER_STATUS_PAPER_OUT, tr!("Sem papel")), (PRINTER_STATUS_NO_TONER, tr!("Sem tinta")), (PRINTER_STATUS_DOOR_OPEN, tr!("Tampa aberta")), (PRINTER_STATUS_OFFLINE, tr!("Desligada ou longe")), (PRINTER_STATUS_ERROR, tr!("Com problema"))] {
        if s & bit != 0 {
            return (what, Dot::Warn);
        }
    }
    if s & (PRINTER_STATUS_PRINTING | PRINTER_STATUS_PROCESSING) != 0 { (tr!("Imprimindo"), Dot::Good) } else { (tr!("Pronta"), Dot::Good) }
}
pub fn load() -> Result<Vec<Line>> {
    unsafe {
        let (mut need, mut n) = (0, 0);
        let flags = PRINTER_ENUM_LOCAL | PRINTER_ENUM_CONNECTIONS;
        let _ = EnumPrintersW(flags, None, 2, None, &mut need, &mut n);
        let mut b = vec![0u64; need as usize / 8 + 1];
        if need > 0 {
            EnumPrintersW(flags, None, 2, Some(std::slice::from_raw_parts_mut(b.as_mut_ptr() as _, need as usize)), &mut need, &mut n)?;
        }
        let first = usual();
        let mut out = vec![];
        for p in std::slice::from_raw_parts(b.as_ptr() as *const PRINTER_INFO_2W, n as usize) {
            let name = text(p.pPrinterName.0);
            // Desligada pela pessoa no menu da fila, sem estado de erro.
            let (st, dot) = if p.Attributes & PRINTER_ATTRIBUTE_WORK_OFFLINE != 0 { state(PRINTER_STATUS_OFFLINE) } else { state(p.Status) };
            let mut l = Line::new(format!("imp:{name}"), vec![name.clone(), st.into(), tr!("{} na fila", p.cJobs), if name == first { tr!("A de sempre") } else { "" }.into()]).group(name.clone()).dot(dot);
            l.on = name == first;
            out.push(l.with(tr!("Driver"), text(p.pDriverName.0)).with(tr!("Porta"), text(p.pPortName.0)).with(tr!("Onde fica"), text(p.pLocation.0)).with(tr!("Anotação"), text(p.pComment.0)));
            out.extend(queue(&name).unwrap_or_default());
        }
        Ok(out)
    }
}
unsafe fn queue(name: &str) -> Result<Vec<Line>> {
    let h = open(name, None)?;
    let (mut need, mut n) = (0, 0);
    let _ = EnumJobsW(h.0, 0, 200, 1, None, &mut need, &mut n);
    if need == 0 {
        return Ok(vec![]);
    }
    let mut b = vec![0u64; need as usize / 8 + 1];
    EnumJobsW(h.0, 0, 200, 1, Some(std::slice::from_raw_parts_mut(b.as_mut_ptr() as _, need as usize)), &mut need, &mut n)?;
    Ok(std::slice::from_raw_parts(b.as_ptr() as *const JOB_INFO_1W, n as usize)
        .iter()
        .map(|j| {
            let st = if j.Status & JOB_STATUS_PAUSED != 0 { tr!("Pausado") } else if j.Status & JOB_STATUS_ERROR != 0 { tr!("Com problema") } else if j.Status & JOB_STATUS_PRINTING != 0 { tr!("Imprimindo") } else { tr!("Esperando") };
            Line::new(format!("doc:{}|{name}", j.JobId), vec![text(j.pDocument.0), st.into(), if j.TotalPages == 1 { tr!("1 página").into() } else { tr!("{} páginas", j.TotalPages) }, String::new()]).group(name).dot(if j.Status & JOB_STATUS_ERROR != 0 { Dot::Warn } else { Dot::None }).with(tr!("De quem"), text(j.pUserName.0))
        })
        .collect())
}
pub fn favor(name: &str) -> Result<()> {
    unsafe { SetDefaultPrinterW(&HSTRING::from(name)).ok() }
}
/// Cancela um documento da fila.
pub fn cancel(id: &str) -> Result<()> {
    let (n, name) = id.split_once('|').ok_or(Error::from(E_INVALIDARG))?;
    let n = n.parse().map_err(|_| Error::from(E_INVALIDARG))?;
    unsafe { SetJobW(open(name, None)?.0, n, 0, None, JOB_CONTROL_DELETE).ok() }
}
pub fn control(name: &str, what: &str) -> Result<()> {
    let c = match what {
        "limpar" => PRINTER_CONTROL_PURGE,
        "pausar" => PRINTER_CONTROL_PAUSE,
        "seguir" => PRINTER_CONTROL_RESUME,
        _ => return Err(E_INVALIDARG.into()),
    };
    unsafe { SetPrinterW(open(name, Some(PRINTER_ACCESS_ADMINISTER))?.0, 0, None, c) }
}

#[cfg(test)]
mod tests {
    #[test]
    #[ignore = "lê as impressoras deste computador e só diz quantas são"]
    fn le_as_impressoras() {
        println!("{} linhas", super::load().unwrap().len());
    }
}
