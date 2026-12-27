//! O diário do Windows: o que falhou, avisou ou aconteceu.
use crate::table::{Dot, Line};
use crate::util::{cut, text};
use smooth_base::files::when;
use smooth_base::tr;
use std::collections::HashMap;
use windows::core::*;
use windows::Win32::System::EventLog::*;

pub const LOGS: [&str; 4] = ["System", "Application", "Setup", "Security"];

struct Handle(EVT_HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = EvtClose(self.0);
        }
    }
}
/// O que perguntar ao Windows: `bad` traz só erros e avisos.
fn query(bad: bool) -> &'static str {
    if bad { "*[System[(Level=1 or Level=2 or Level=3)]]" } else { "*" }
}
pub fn level(n: u8) -> (&'static str, Dot) {
    match n {
        1 => (tr!("Crítico"), Dot::Bad),
        2 => (tr!("Erro"), Dot::Bad),
        3 => (tr!("Aviso"), Dot::Warn),
        _ => (tr!("Informação"), Dot::None),
    }
}
unsafe fn say(from: Option<EVT_HANDLE>, e: EVT_HANDLE) -> Option<String> {
    let mut n = 0;
    let _ = EvtFormatMessage(from, Some(e), 0, None, EvtFormatMessageEvent.0 as u32, None, &mut n);
    if n == 0 {
        return None;
    }
    let mut b = vec![0u16; n as usize];
    EvtFormatMessage(from, Some(e), 0, None, EvtFormatMessageEvent.0 as u32, Some(&mut b), &mut n).ok()?;
    Some(cut(&b).trim().to_string()).filter(|s| !s.is_empty())
}
/// O que veio no evento, na ordem: o nome de cada valor, quando tem, e o valor.
pub fn pairs(xml: &str) -> Vec<(String, String)> {
    let plain = |s: &str| s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&");
    let mut v = vec![];
    let mut s = xml;
    while let Some(i) = s.find("<Data") {
        s = &s[i + 5..];
        let Some(j) = s.find('>') else { break };
        let head = &s[..j];
        // "<DataAlgo>" é outra coisa.
        if !head.is_empty() && !head.starts_with([' ', '/']) {
            continue;
        }
        let name = head.split_once("Name=").and_then(|x| x.1.get(1..)).and_then(|x| x.split(['\'', '"']).next()).map(plain).unwrap_or_default();
        if head.ends_with('/') {
            v.push((name, String::new()));
            continue;
        }
        let Some(k) = s.find("</Data>") else { break };
        v.push((name, plain(&s[j + 1..k])));
        s = &s[k + 7..];
    }
    v
}
/// Sem o programa que explica o evento, ainda dá para mostrar o que veio nele.
fn data(xml: &str) -> String {
    pairs(xml).into_iter().map(|p| p.1).filter(|s| !s.trim().is_empty()).collect::<Vec<_>>().join("\n")
}
unsafe fn xml(e: EVT_HANDLE) -> String {
    let (mut n, mut c) = (0, 0);
    let _ = EvtRender(None, e, EvtRenderEventXml.0 as u32, 0, None, &mut n, &mut c);
    let mut b = vec![0u16; n as usize / 2 + 1];
    let _ = EvtRender(None, e, EvtRenderEventXml.0 as u32, n, Some(b.as_mut_ptr() as _), &mut n, &mut c);
    cut(&b)
}
/// Um registro do diário.
pub struct Entry {
    h: Handle,
    pub from: String,
    pub id: u16,
    pub level: u8,
    pub time: u64,
    pub number: u64,
}
impl Entry {
    pub fn xml(&self) -> String {
        unsafe { xml(self.h.0) }
    }
}
unsafe fn read(ctx: &Handle, h: Handle) -> Option<Entry> {
    let mut b = vec![0u64; 1024];
    let (mut used, mut count) = (0, 0);
    EvtRender(Some(ctx.0), h.0, EvtRenderEventValues.0 as u32, 8192, Some(b.as_mut_ptr() as _), &mut used, &mut count).ok()?;
    if (count as usize) < 16 {
        return None;
    }
    let v = std::slice::from_raw_parts(b.as_ptr() as *const EVT_VARIANT, count as usize);
    let at = |i: EVT_SYSTEM_PROPERTY_ID| v[i.0 as usize].Anonymous;
    Some(Entry { h, from: text(at(EvtSystemProviderName).StringVal.0), id: at(EvtSystemEventID).UInt16Val, level: at(EvtSystemLevel).ByteVal, time: at(EvtSystemTimeCreated).FileTimeVal, number: at(EvtSystemEventRecordId).UInt64Val })
}
unsafe fn each(log: &str, query: &str, order: u32, most: usize, mut f: impl FnMut(Entry)) -> Result<()> {
    let set = Handle(EvtQuery(None, &HSTRING::from(log), &HSTRING::from(query), EvtQueryChannelPath.0 | order)?);
    let ctx = Handle(EvtCreateRenderContext(None, EvtRenderContextSystem.0 as u32)?);
    let mut left = most;
    while left > 0 {
        let mut v = [0isize; 64];
        let mut n = 0;
        let ask = left.min(64);
        if EvtNext(set.0, &mut v[..ask], 2000, 0, &mut n).is_err() || n == 0 {
            break;
        }
        left -= n as usize;
        v[..n as usize].iter().map(|h| Handle(EVT_HANDLE(*h))).filter_map(|h| read(&ctx, h)).for_each(&mut f);
    }
    Ok(())
}
/// Passa pelos registros que `query` escolhe, dos mais novos para os mais velhos.
pub fn walk(log: &str, query: &str, most: usize, f: impl FnMut(Entry)) -> Result<()> {
    unsafe { each(log, query, EvtQueryReverseDirection.0, most, f) }
}
/// Quando foi o registro mais velho que ainda está guardado.
pub fn oldest(log: &str) -> Option<u64> {
    let mut t = None;
    unsafe { each(log, "*", EvtQueryForwardDirection.0, 1, |e| t = Some(e.time)) }.ok()?;
    t
}
/// Os mais novos primeiro.
pub fn load(log: &str, bad: bool, most: usize) -> Result<Vec<Line>> {
    let mut from: HashMap<String, Option<Handle>> = HashMap::new();
    let mut out = vec![];
    walk(log, query(bad), most, |e| {
        let m = from.entry(e.from.clone()).or_insert_with(|| unsafe { EvtOpenPublisherMetadata(None, &HSTRING::from(&e.from), None, 0, 0) }.ok().map(Handle));
        let msg = unsafe { say(m.as_ref().map(|h| h.0), e.h.0) }.unwrap_or_else(|| data(&e.xml()));
        let (kind, dot) = level(e.level);
        let first = msg.lines().next().unwrap_or_default().to_string();
        let short = e.from.strip_prefix("Microsoft-Windows-").unwrap_or(&e.from).to_string();
        let mut l = Line::new(format!("{log}/{}", e.number), vec![kind.into(), when(e.time), first, short, e.id.to_string()]).dot(dot).with(tr!("O que aconteceu"), msg).with(tr!("Quem avisou"), e.from).with(tr!("Código"), e.id.to_string());
        l.nums = vec![if e.level == 0 { 9 } else { e.level as u64 }, e.time, 0, 0, e.id as u64];
        out.push(l);
    })?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dados_sem_explicacao() {
        assert_eq!(data("<Event><EventData><Data Name='a'>um &amp; dois</Data><Data/><Data>três</Data></EventData></Event>"), "um & dois\ntrês");
        assert_eq!(pairs("<EventData><Data Name='a'>1</Data><Data/><DataX>9</DataX><Data Name=\"b\"/></EventData>"), [("a", "1"), ("", ""), ("b", "")].map(|(a, b)| (a.to_string(), b.to_string())));
        assert_eq!(data("<Event/>"), "");
        assert_eq!(data("<Data>sem fim"), "");
    }
    #[test]
    #[ignore = "lê o diário deste computador e só diz quantos vieram"]
    fn le_o_diario() {
        for l in LOGS {
            let t = std::time::Instant::now();
            println!("{l}: {:?} em {:?}", load(l, true, 300).map(|v| (v.len(), v.iter().filter(|l| l.cells[2].is_empty()).count())), t.elapsed());
        }
    }
}
