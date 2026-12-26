//! A janela de abrir e salvar é o Smooth Files, em outro processo. Aqui está o pedido, a resposta e
//! quem espera por ela. A conversa é por linhas de texto na entrada e na saída do programa:
//!
//!   quem pede     → `chave=valor`…, `fim`
//!   Smooth Files  → `pronto` quando a janela aparece
//!   Smooth Files  → `arquivo=…`…, `tipo=…`, `escolhido`, ou só `cancelado`
//!   quem pede     → `sim` para terminar, ou `nao` para a janela continuar aberta
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::channel;
use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, IsWindowEnabled};
use windows::Win32::UI::WindowsAndMessaging::*;

/// O argumento com que o Smooth Files sabe que é uma janela de escolher.
pub const FLAG: &str = "--escolher";

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Kind {
    #[default]
    Open,
    Many,
    Save,
    Folder,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Request {
    pub kind: Kind,
    pub owner: isize,
    pub title: String,
    /// O nome do botão que termina.
    pub ok: String,
    pub name: String,
    /// Sem ponto. Vazio quando quem pede não quer que se acrescente nada.
    pub ext: String,
    /// Nome e padrões, como `("Texto", "*.txt;*.md")`.
    pub types: Vec<(String, String)>,
    /// Qual tipo vem escolhido, a partir de 0.
    pub at: usize,
    /// Onde começar, sempre.
    pub dir: Option<PathBuf>,
    /// Onde começar na primeira vez.
    pub hint: Option<PathBuf>,
    /// Quem pede, para lembrar a última pasta de cada um.
    pub key: String,
    /// Só vale o que já existe.
    pub exists: bool,
    /// Perguntar antes de trocar um arquivo.
    pub overwrite: bool,
    /// Quer o próprio atalho, e não o arquivo para onde ele aponta.
    pub links: bool,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Answer {
    pub paths: Vec<PathBuf>,
    pub at: usize,
}

fn wrap(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\n', "\\n").replace('\r', "\\r").replace('\t', "\\t")
}
fn open(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        out.push(match (c, c == '\\') {
            (_, true) => match it.next() {
                Some('n') => '\n',
                Some('r') => '\r',
                Some('t') => '\t',
                Some(c) => c,
                None => break,
            },
            (c, _) => c,
        });
    }
    out
}
impl Request {
    pub fn write(&self) -> String {
        let kind = match self.kind {
            Kind::Open => "abrir",
            Kind::Many => "varios",
            Kind::Save => "salvar",
            Kind::Folder => "pasta",
        };
        let mut s = format!("modo={kind}\ndono={}\ntipo={}\nexiste={}\ntrocar={}\natalho={}\n", self.owner, self.at, self.exists as u8, self.overwrite as u8, self.links as u8);
        let path = |p: &Option<PathBuf>| p.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
        for (k, v) in [("titulo", &self.title), ("botao", &self.ok), ("nome", &self.name), ("extensao", &self.ext), ("quem", &self.key), ("pasta", &path(&self.dir)), ("sugestao", &path(&self.hint))] {
            if !v.is_empty() {
                s += &format!("{k}={}\n", wrap(v));
            }
        }
        for (n, p) in &self.types {
            s += &format!("filtro={}\t{}\n", wrap(n), wrap(p));
        }
        s + "fim\n"
    }
    pub fn read(lines: impl Iterator<Item = String>) -> Option<Request> {
        let mut r = Request::default();
        for l in lines {
            if l == "fim" {
                return Some(r);
            }
            let (k, v) = l.split_once('=')?;
            match k {
                "modo" => {
                    r.kind = match v {
                        "varios" => Kind::Many,
                        "salvar" => Kind::Save,
                        "pasta" => Kind::Folder,
                        _ => Kind::Open,
                    }
                }
                "dono" => r.owner = v.parse().ok()?,
                "tipo" => r.at = v.parse().ok()?,
                "existe" => r.exists = v == "1",
                "trocar" => r.overwrite = v == "1",
                "atalho" => r.links = v == "1",
                "titulo" => r.title = open(v),
                "botao" => r.ok = open(v),
                "nome" => r.name = open(v),
                "extensao" => r.ext = open(v),
                "quem" => r.key = open(v),
                "pasta" => r.dir = Some(open(v).into()),
                "sugestao" => r.hint = Some(open(v).into()),
                "filtro" => {
                    let (a, b) = v.split_once('\t')?;
                    r.types.push((open(a), open(b)));
                }
                _ => {}
            }
        }
        None
    }
    /// Os padrões do tipo escolhido. Vazio quando qualquer nome serve.
    pub fn masks(&self, at: usize) -> Vec<String> {
        let v: Vec<String> = self.types.get(at).map(|t| t.1.split(';').map(|m| m.trim().to_lowercase()).filter(|m| !m.is_empty()).collect()).unwrap_or_default();
        if v.iter().any(|m| m == "*" || m == "*.*") {
            vec![]
        } else {
            v
        }
    }
    /// As extensões do tipo escolhido, sem ponto.
    pub fn exts(&self, at: usize) -> Vec<String> {
        self.masks(at).iter().filter_map(|m| m.strip_prefix("*.")).filter(|e| !e.contains(['*', '?'])).map(str::to_string).collect()
    }
    /// O nome com que o arquivo será salvo: ganha a extensão do tipo quando não tem uma conhecida.
    pub fn full(&self, name: &str, at: usize) -> String {
        if self.ext.is_empty() {
            return name.into();
        }
        let has = Path::new(name).extension().map(|e| e.to_string_lossy().to_lowercase());
        let own = self.exts(at);
        let known = |e: &String| own.contains(e) || *e == self.ext.to_lowercase() || (0..self.types.len()).any(|i| self.exts(i).contains(e));
        match has {
            Some(e) if known(&e) => name.into(),
            // "Todos os arquivos": vale o que a pessoa escreveu.
            Some(_) if own.is_empty() => name.into(),
            _ => {
                let ext = if own.is_empty() || own.contains(&self.ext.to_lowercase()) { &self.ext } else { &own[0] };
                format!("{}.{ext}", name.trim_end_matches('.'))
            }
        }
    }
}
/// `*` vale qualquer trecho e `?` qualquer letra. Os dois já em minúsculas.
pub fn fits(mask: &str, name: &str) -> bool {
    let (m, n): (Vec<char>, Vec<char>) = (mask.chars().collect(), name.chars().collect());
    let (mut i, mut j, mut star) = (0, 0, None);
    while j < n.len() {
        if i < m.len() && m[i] == '*' {
            star = Some((i, j));
            i += 1;
        } else if i < m.len() && (m[i] == '?' || m[i] == n[j]) {
            i += 1;
            j += 1;
        } else if let Some((s, t)) = star {
            i = s + 1;
            j = t + 1;
            star = Some((s, t + 1));
        } else {
            return false;
        }
    }
    m[i..].iter().all(|c| *c == '*')
}
/// Os nomes de um campo: um só, ou vários entre aspas.
pub fn names(s: &str) -> Vec<String> {
    let s = s.trim();
    if !s.contains('"') {
        return if s.is_empty() { vec![] } else { vec![s.into()] };
    }
    s.split('"').skip(1).step_by(2).filter(|p| !p.trim().is_empty()).map(|p| p.trim().to_string()).collect()
}

impl Answer {
    pub fn write(&self) -> String {
        let mut s: String = self.paths.iter().map(|p| format!("arquivo={}\n", wrap(&p.to_string_lossy()))).collect();
        s += &format!("tipo={}\nescolhido\n", self.at);
        s
    }
}

/// O Smooth Files na mesma pasta que `near`.
pub fn program(near: &Path) -> Option<PathBuf> {
    ["Smooth Files.exe", "smooth-files.exe"].iter().map(|n| near.with_file_name(n)).find(|p| p.is_file())
}

/// Não deu para mostrar a janela: quem pediu deve usar a do Windows.
#[derive(Debug)]
pub struct Failed;

/// Mostra a janela e espera, com a de quem pediu parada mas ainda desenhada. `check` diz se a
/// escolha serve; se não servir a janela continua aberta. `None` é desistir.
pub fn show(exe: &Path, req: &Request, mut check: impl FnMut(&Answer) -> bool) -> Result<Option<Answer>, Failed> {
    let mut child = Command::new(exe).arg(FLAG).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|_| Failed)?;
    let _ = unsafe { AllowSetForegroundWindow(child.id()) };
    let (mut to, from) = (child.stdin.take().ok_or(Failed)?, child.stdout.take().ok_or(Failed)?);
    let bell = unsafe { CreateEventW(None, false, false, None) }.map_err(|_| Failed)?;
    let ring = bell.0 as isize;
    let (tx, rx) = channel();
    let reader = std::thread::spawn(move || {
        let ring = || unsafe {
            let _ = SetEvent(HANDLE(ring as _));
        };
        for l in BufReader::new(from).lines().map_while(Result::ok) {
            if tx.send(l).is_err() {
                break;
            }
            ring();
        }
        drop(tx);
        ring();
    });
    let owner = unsafe { GetAncestor(HWND(req.owner as _), GA_ROOT) };
    // Uma janela já parada por outra coisa não é nossa para soltar.
    let held = !owner.is_invalid() && unsafe { IsWindowEnabled(owner).as_bool() };
    let hold = |on: bool| {
        if held {
            let _ = unsafe { EnableWindow(owner, !on) };
        }
    };
    let mut seen = false;
    let mut got = Answer::default();
    let r = if to.write_all(req.write().as_bytes()).is_err() {
        Err(Failed)
    } else {
        'wait: loop {
            unsafe {
                MsgWaitForMultipleObjectsEx(Some(&[bell]), INFINITE, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
                let mut m = MSG::default();
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    if m.message == WM_QUIT {
                        PostQuitMessage(m.wParam.0 as i32);
                        break 'wait Ok(None);
                    }
                    let _ = TranslateMessage(&m);
                    DispatchMessageW(&m);
                }
            }
            loop {
                match rx.try_recv() {
                    Ok(l) => match l.split_once('=').unwrap_or((&l, "")) {
                        ("pronto", _) => {
                            seen = true;
                            hold(true);
                        }
                        ("arquivo", p) => got.paths.push(open(p).into()),
                        ("tipo", n) => got.at = n.parse().unwrap_or(0),
                        ("cancelado", _) => {
                            // A janela de quem pediu volta antes, para receber o foco.
                            hold(false);
                            let _ = to.write_all(b"sim\n");
                            break 'wait Ok(None);
                        }
                        ("escolhido", _) => {
                            let a = std::mem::take(&mut got);
                            // `check` pode mostrar um aviso por cima da janela de quem pediu.
                            hold(false);
                            if check(&a) {
                                let _ = to.write_all(b"sim\n");
                                break 'wait Ok(Some(a));
                            }
                            hold(true);
                            let _ = to.write_all(b"nao\n");
                        }
                        _ => {}
                    },
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(_) => break 'wait if seen { Ok(None) } else { Err(Failed) },
                }
            }
        }
    };
    hold(false);
    // Sem quem ouça, o Smooth Files fecha sozinho; só então a linha dele acaba.
    drop(to);
    unsafe {
        if WaitForSingleObject(HANDLE(std::os::windows::io::AsRawHandle::as_raw_handle(&child)), 1500) != WAIT_OBJECT_0 {
            let _ = child.kill();
        }
    }
    let _ = child.wait();
    let _ = reader.join();
    let _ = unsafe { CloseHandle(bell) };
    if held && r.is_ok() {
        let _ = unsafe { SetForegroundWindow(owner) };
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    fn save() -> Request {
        Request { kind: Kind::Save, ext: "txt".into(), types: vec![("Texto".into(), "*.txt;*.md".into()), ("Imagem".into(), "*.png".into()), ("Tudo".into(), "*.*".into())], ..Default::default() }
    }
    #[test]
    fn pedido_vai_e_volta() {
        let r = Request { owner: 42, title: "Salvar\tcomo\\novo".into(), name: "ação.txt".into(), dir: Some("C:\\Fotos\\novas".into()), key: "x".into(), exists: true, at: 2, ..save() };
        let t = r.write();
        assert_eq!(Request::read(t.lines().map(str::to_string)), Some(r));
        // Cortado no meio, não vale.
        assert_eq!(Request::read(t.lines().take(4).map(str::to_string)), None);
    }
    #[test]
    fn filtros() {
        for (m, n, ok) in [("*.txt", "nota.txt", true), ("*.txt", "nota.txt.bak", false), ("a?c*", "abcde", true), ("*.tar.*", "x.tar.gz", true), ("*", "", true), ("?", "", false)] {
            assert_eq!(fits(m, n), ok, "{m} {n}");
        }
        assert!(save().masks(2).is_empty());
        assert_eq!(save().exts(0), ["txt", "md"]);
    }
    #[test]
    fn extensao_ao_salvar() {
        let r = save();
        assert_eq!(r.full("nota", 0), "nota.txt");
        assert_eq!(r.full("nota.md", 0), "nota.md");
        assert_eq!(r.full("versão 1.2", 0), "versão 1.2.txt");
        assert_eq!(r.full("foto", 1), "foto.png");
        assert_eq!(r.full("dados.csv", 2), "dados.csv");
        assert_eq!(r.full("dados", 2), "dados.txt");
        assert_eq!(Request { ext: String::new(), ..save() }.full("nota", 0), "nota");
    }
    #[test]
    fn varios_nomes() {
        assert_eq!(names(" foto 1.png "), ["foto 1.png"]);
        assert_eq!(names("\"a b.png\" \"c.png\""), ["a b.png", "c.png"]);
        assert!(names("  ").is_empty());
    }
}
