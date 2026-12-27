//! Procurar vírus e baixar a lista nova. Quem faz é o verificador do Windows; ele não pede
//! permissão, e fechá-lo no meio para a procura.
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub enum Job {
    /// Onde os vírus costumam se esconder: minutos.
    Quick,
    /// O computador todo: horas.
    Full,
    One(PathBuf),
    /// A lista de vírus conhecidos.
    List,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum End {
    Good,
    /// Achou algo que ele não conseguiu resolver, ou não conseguiu olhar tudo.
    Left,
    Failed,
    Stopped,
}
impl Job {
    fn args(&self) -> Vec<String> {
        let v = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        match self {
            Job::Quick => v(&["-Scan", "-ScanType", "1"]),
            Job::Full => v(&["-Scan", "-ScanType", "2"]),
            Job::One(p) => v(&["-Scan", "-ScanType", "3", "-File", &p.to_string_lossy()]),
            Job::List => v(&["-SignatureUpdate"]),
        }
    }
    /// Zero: nada achado, ou o que achou já foi resolvido. Dois: sobrou algo, ou deu erro.
    fn end(&self, code: Option<i32>) -> End {
        match code {
            Some(0) => End::Good,
            Some(2) if *self != Job::List => End::Left,
            _ => End::Failed,
        }
    }
}
fn start(j: &Job) -> std::io::Result<Child> {
    let home = std::env::var_os("ProgramFiles").unwrap_or("C:\\Program Files".into());
    let exe = PathBuf::from(home).join("Windows Defender").join("MpCmdRun.exe");
    Command::new(exe).args(j.args()).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(0x0800_0000).spawn()
}
pub fn run(j: &Job, stop: Arc<AtomicBool>) -> End {
    let nap = || std::thread::sleep(std::time::Duration::from_millis(100));
    if cfg!(debug_assertions) {
        for _ in 0..40 {
            if stop.load(Relaxed) {
                return End::Stopped;
            }
            nap();
        }
        return End::Good;
    }
    let Ok(mut c) = start(j) else { return End::Failed };
    loop {
        if stop.load(Relaxed) {
            let _ = c.kill();
            let _ = c.wait();
            return End::Stopped;
        }
        match c.try_wait() {
            Ok(Some(s)) => return j.end(s.code()),
            Ok(None) => nap(),
            Err(_) => return End::Failed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pedidos_e_respostas() {
        assert_eq!(Job::One(r"C:\a b".into()).args(), ["-Scan", "-ScanType", "3", "-File", r"C:\a b"]);
        assert_eq!((Job::Quick.end(Some(0)), Job::Quick.end(Some(2)), Job::List.end(Some(2)), Job::Full.end(None)), (End::Good, End::Left, End::Failed, End::Failed));
    }
    /// Uma pasta com um texto inofensivo.
    #[test]
    #[ignore = "usa o verificador deste computador"]
    fn verifica_uma_pasta() {
        let p = std::env::temp_dir().join("smooth guard teste");
        std::fs::create_dir_all(&p).unwrap();
        std::fs::write(p.join("a.txt"), "nada demais").unwrap();
        let j = Job::One(p.clone());
        let end = j.end(start(&j).unwrap().wait().unwrap().code());
        std::fs::remove_dir_all(p).unwrap();
        assert_eq!(end, End::Good);
    }
}
