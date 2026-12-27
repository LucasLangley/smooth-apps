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
/// Sem o programa que explica o evento, ainda dá para mostrar o que veio nele.
fn data(xml: &str) -> String {
    let mut v = vec![];
    let mut s = xml;
    while let Some(i) = s.find("<Data") {
        s = &s[i..];
        let Some(j) = s.find('>') else { break };
        if s[..j].ends_with('/') {
            s = &s[j..];
            continue;
        }
        let Some(k) = s.find("</Data>") else { break };
        if k > j {
            v.push(s[j + 1..k].replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&"));
        }
        s = &s[k + 7..];
    }
    v.retain(|s| !s.trim().is_empty());
    v.join("\n")
}
unsafe fn xml(e: EVT_HANDLE) -> String {
    let (mut n, mut c) = (0, 0);
    let _ = EvtRender(None, e, EvtRenderEventXml.0 as u32, 0, None, &mut n, &mut c);
    let mut b = vec![0u16; n as usize / 2 + 1];
    let _ = EvtRender(None, e, EvtRenderEventXml.0 as u32, n, Some(b.as_mut_ptr() as _), &mut n, &mut c);
    cut(&b)
}
/// Os mais novos primeiro.
pub fn load(log: &str, bad: bool, most: usize) -> Result<Vec<Line>> {
    unsafe {
        let set = Handle(EvtQuery(None, &HSTRING::from(log), &HSTRING::from(query(bad)), (EvtQueryChannelPath.0 | EvtQueryReverseDirection.0) as u32)?);
        let ctx = Handle(EvtCreateRenderContext(None, EvtRenderContextSystem.0 as u32)?);
        let mut from: HashMap<String, Option<Handle>> = HashMap::new();
        let mut out = vec![];
        while out.len() < most {
            let mut v = [0isize; 64];
            let mut n = 0;
            if EvtNext(set.0, &mut v, 2000, 0, &mut n).is_err() || n == 0 {
                break;
            }
            for e in v[..n as usize].iter().map(|h| Handle(EVT_HANDLE(*h))) {
                let mut b = vec![0u64; 1024];
                let (mut used, mut count) = (0, 0);
                if EvtRender(Some(ctx.0), e.0, EvtRenderEventValues.0 as u32, 8192, Some(b.as_mut_ptr() as _), &mut used, &mut count).is_err() || (count as usize) < 16 {
                    continue;
                }
                let v = std::slice::from_raw_parts(b.as_ptr() as *const EVT_VARIANT, count as usize);
                let name = text(v[EvtSystemProviderName.0 as usize].Anonymous.StringVal.0);
                let (id, lv) = (v[EvtSystemEventID.0 as usize].Anonymous.UInt16Val, v[EvtSystemLevel.0 as usize].Anonymous.ByteVal);
                let (t, rec) = (v[EvtSystemTimeCreated.0 as usize].Anonymous.FileTimeVal, v[EvtSystemEventRecordId.0 as usize].Anonymous.UInt64Val);
                let m = from.entry(name.clone()).or_insert_with(|| EvtOpenPublisherMetadata(None, &HSTRING::from(&name), None, 0, 0).ok().map(Handle));
                let msg = say(m.as_ref().map(|h| h.0), e.0).unwrap_or_else(|| data(&xml(e.0)));
                let (kind, dot) = level(lv);
                let first = msg.lines().next().unwrap_or_default().to_string();
                let short = name.strip_prefix("Microsoft-Windows-").unwrap_or(&name).to_string();
                let mut l = Line::new(format!("{log}/{rec}"), vec![kind.into(), when(t), first, short, id.to_string()]).dot(dot).with(tr!("O que aconteceu"), msg).with(tr!("Quem avisou"), name).with(tr!("Código"), id.to_string());
                l.nums = vec![if lv == 0 { 9 } else { lv as u64 }, t, 0, 0, id as u64];
                out.push(l);
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dados_sem_explicacao() {
        assert_eq!(data("<Event><EventData><Data Name='a'>um &amp; dois</Data><Data/><Data>três</Data></EventData></Event>"), "um & dois\ntrês");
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
