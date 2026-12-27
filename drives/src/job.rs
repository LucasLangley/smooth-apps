//! Otimizar e verificar: quem faz é a ferramenta do próprio Windows; aqui se lê quanto falta.
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Task {
    Tune,
    Check,
    Mend,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum End {
    Good,
    /// Achou defeitos que ainda estão lá.
    Bad,
    /// Consertou.
    Mended,
    Failed,
    Stopped,
}
/// Ainda não disse quanto falta.
pub const UNKNOWN: u32 = u32::MAX;

impl Task {
    fn command(self, letter: char, system: &str) -> (&'static str, Vec<String>) {
        let d = format!("{letter}:");
        let ntfs = system == "NTFS";
        match self {
            // O Windows escolhe o que serve a este disco: juntar pedaços ou avisar o que está vago.
            Task::Tune => ("defrag.exe", vec![d, "/O".into(), "/U".into()]),
            // Com o disco em uso; nos outros formatos só dá para olhar.
            Task::Check if ntfs => ("chkdsk.exe", vec![d, "/scan".into()]),
            Task::Check => ("chkdsk.exe", vec![d]),
            Task::Mend => ("chkdsk.exe", vec![d, if ntfs { "/spotfix" } else { "/f" }.into()]),
        }
    }
    fn end(self, code: i32, moved: bool) -> End {
        match (self, code) {
            (_, 0) => End::Good,
            (Task::Tune, _) => End::Failed,
            (_, 1) => End::Mended,
            // Sem ter andado nada, não chegou a olhar o disco.
            (Task::Check, 2 | 3) if moved => End::Bad,
            _ => End::Failed,
        }
    }
}
/// A última porcentagem que apareceu inteira. As ferramentas escrevem na língua do Windows, e uma em
/// letras de um byte e a outra em letras de dois; os algarismos são os mesmos em todas.
pub fn percent(s: &[u8]) -> Option<u32> {
    let s: Vec<u8> = s.iter().copied().filter(|c| *c != 0).collect();
    let mut end = s.len();
    while let Some(at) = s[..end].iter().rposition(|c| *c == b'%') {
        let mut i = at;
        while i > 0 && s[i - 1] == b' ' {
            i -= 1;
        }
        let from = s[..i].iter().rposition(|c| !c.is_ascii_digit()).map_or(0, |p| p + 1);
        if let Some(n) = std::str::from_utf8(&s[from..i]).ok().and_then(|t| t.parse::<u32>().ok()).filter(|n| *n <= 100) {
            return Some(n);
        }
        end = at;
    }
    None
}
/// Roda até o fim. Parar no meio não estraga nada: as duas ferramentas aguentam ser interrompidas.
pub fn run(t: Task, letter: char, system: &str, at: Arc<AtomicU32>, stop: Arc<AtomicBool>, bell: impl Fn() + Send + 'static) -> End {
    if cfg!(debug_assertions) {
        for i in 0..=20 {
            if stop.load(Relaxed) {
                return End::Stopped;
            }
            at.store(i * 5, Relaxed);
            bell();
            std::thread::sleep(std::time::Duration::from_millis(120));
        }
        return if letter == 'E' && t == Task::Check { End::Bad } else { End::Good };
    }
    let (exe, args) = t.command(letter, system);
    let exe = std::path::Path::new(&std::env::var_os("SystemRoot").unwrap_or("C:\\Windows".into())).join("System32").join(exe);
    // Sem janela, e sem ninguém para responder: o que ela perguntar fica sem resposta e ela desiste.
    let Ok(mut c) = Command::new(exe).args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).creation_flags(0x0800_0000).spawn() else { return End::Failed };
    let Some(mut out) = c.stdout.take() else { return End::Failed };
    let seen = at.clone();
    let reader = std::thread::spawn(move || {
        let (mut tail, mut b) = (Vec::new(), [0u8; 512]);
        while let Ok(n @ 1..) = out.read(&mut b) {
            tail.extend_from_slice(&b[..n]);
            let from = tail.len().saturating_sub(600);
            tail.drain(..from);
            if let Some(p) = percent(&tail) {
                if seen.swap(p, Relaxed) != p {
                    bell();
                }
            }
        }
    });
    let code = loop {
        if stop.load(Relaxed) {
            let _ = c.kill();
            let _ = c.wait();
            break None;
        }
        match c.try_wait() {
            Ok(Some(s)) => break s.code(),
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(100)),
            Err(_) => break Some(-1),
        }
    };
    let _ = reader.join();
    code.map_or(End::Stopped, |c| t.end(c, at.load(Relaxed) != UNKNOWN))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quanto_falta() {
        assert_eq!(percent(b"Progresso: 12 de 90 pronto; Etapa: 34%; Total:  5%; ETA: 0:00:12"), Some(5));
        assert_eq!(percent(b"a 7% b 1"), Some(7));
        assert_eq!(percent("\t41% concluído...".encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>().as_slice()), Some(41));
        assert_eq!(percent(b"12 % pronto"), Some(12));
        assert_eq!((percent(b"nada"), percent(b"%"), percent(b"9999%"), percent(b"30% e 999%")), (None, None, None, Some(30)));
    }
    #[test]
    fn o_que_cada_fim_quer_dizer() {
        assert_eq!([Task::Tune.end(0, true), Task::Tune.end(1, true), Task::Check.end(0, true), Task::Check.end(3, true), Task::Check.end(3, false), Task::Mend.end(1, true), Task::Mend.end(3, true)], [End::Good, End::Failed, End::Good, End::Bad, End::Failed, End::Mended, End::Failed]);
    }
    #[test]
    fn pedidos_certos() {
        assert_eq!(Task::Tune.command('C', "NTFS"), ("defrag.exe", vec!["C:".into(), "/O".into(), "/U".into()]));
        assert_eq!(Task::Check.command('D', "NTFS").1, ["D:", "/scan"]);
        assert_eq!(Task::Check.command('F', "exFAT").1, ["F:"]);
        assert_eq!(Task::Mend.command('F', "exFAT").1, ["F:", "/f"]);
    }
}
