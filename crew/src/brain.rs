//! O Claude Code e o Codex por trás de um agente. Cada resposta é um processo: abre, retoma a sessão,
//! responde e fecha. Parado, um agente não ocupa memória nenhuma.
use crate::chief;
use crate::json::J;
use crate::store::{Agent, Brain, Kind, Leave, Web};
use crate::{mind, web};
use smooth_base::tr;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::JobObjects::*;

const NO_WINDOW: u32 = 0x0800_0000;
/// Linha de comando tem limite no Windows.
const LONGEST: usize = 12_000;

pub struct Job {
    pub agent: Agent,
    pub system: String,
    pub session: String,
    pub prompt: String,
    /// Como abrir o navegador dele, se ele tiver um.
    pub web: Option<Vec<String>>,
    /// Como abrir a memória dele.
    pub mind: Vec<String>,
    /// As mãos do principal; vazio para os outros.
    pub chief: Vec<String>,
    /// A pasta dos anexos da conversa, se há algum: ele lê sem perguntar.
    pub files: Option<PathBuf>,
    /// As imagens que acabaram de chegar.
    pub looks: Vec<PathBuf>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Ask {
    key: J,
    raw: J,
    pub kind: Kind,
    /// O nome da ferramenta, para "permitir sempre".
    pub tool: String,
    pub detail: String,
    pub why: String,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Out {
    Session(String),
    /// O modelo que está respondendo, com a versão.
    Model(String),
    Text(String),
    /// Começou outra fala: a anterior não era a resposta.
    Fresh,
    Step(String, Kind, String),
    StepEnd(String, bool),
    /// Uma imagem pronta: o arquivo em que o programa a guardou, ou ela mesma em base64.
    Pic(PathBuf, String),
    Ask(Ask),
    /// Terminou de responder, ou por que não deu.
    End(Result<(), String>),
    /// O processo saiu: a sessão está livre.
    Gone,
}

/// Fecha junto tudo o que o agente abriu.
struct Cage(HANDLE);
unsafe impl Send for Cage {}
unsafe impl Sync for Cage {}
impl Cage {
    fn new(c: &Child) -> Option<Cage> {
        unsafe {
            let j = Cage(CreateJobObjectW(None, None).ok()?);
            let mut i = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            i.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(j.0, JobObjectExtendedLimitInformation, &i as *const _ as _, size_of_val(&i) as u32).ok()?;
            AssignProcessToJobObject(j.0, HANDLE(c.as_raw_handle())).ok()?;
            Some(j)
        }
    }
    fn kill(&self) {
        let _ = unsafe { TerminateJobObject(self.0, 1) };
    }
}
impl Drop for Cage {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

pub struct Line {
    brain: Brain,
    pipe: Arc<Mutex<Option<ChildStdin>>>,
    cage: Arc<Cage>,
}
fn send(pipe: &Mutex<Option<ChildStdin>>, j: J) -> bool {
    let Ok(mut p) = pipe.lock() else { return false };
    p.as_mut().is_some_and(|p| writeln!(p, "{}", j.write()).and_then(|_| p.flush()).is_ok())
}
impl Line {
    pub fn answer(&self, a: &Ask, yes: bool) -> bool {
        send(&self.pipe, reply(self.brain, a, yes))
    }
    /// Encerra o agente e tudo o que ele estava rodando.
    pub fn stop(&self) {
        self.cage.kill();
    }
}
fn form(s: &str) -> J {
    J::map([("action", s.into()), ("content", J::map([])), ("_meta", J::Null)])
}
fn reply(b: Brain, a: &Ask, yes: bool) -> J {
    match b {
        Brain::Claude => {
            let r = if yes { J::map([("behavior", "allow".into()), ("updatedInput", a.raw.clone())]) } else { J::map([("behavior", "deny".into()), ("message", "A pessoa não permitiu. Não tente de outro jeito: diga o que faria e espere.".into())]) };
            J::map([("type", "control_response".into()), ("response", J::map([("subtype", "success".into()), ("request_id", a.key.clone()), ("response", r)]))])
        }
        Brain::Codex if a.raw.str() == "formulario" => J::map([("id", a.key.clone()), ("result", form(if yes { "accept" } else { "decline" }))]),
        Brain::Codex => J::map([("id", a.key.clone()), ("result", J::map([("decision", if yes { "accept" } else { "decline" }.into())]))]),
    }
}

/// Onde está o programa, se está instalado. O `.exe` direto, sem um `cmd` e um `node` no meio.
pub fn exe(b: Brain) -> Option<PathBuf> {
    let var = |k| std::env::var_os(k).map(PathBuf::from);
    let name = if b == Brain::Claude { "claude.exe" } else { "codex.exe" };
    let mut v: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).filter(|d| d.is_absolute()).map(|d| d.join(name)).collect()).unwrap_or_default();
    match b {
        Brain::Claude => {
            v.extend(var("USERPROFILE").map(|d| d.join(".local/bin/claude.exe")));
            v.extend(var("APPDATA").map(|d| d.join("npm/node_modules/@anthropic-ai/claude-code/bin/claude.exe")));
        }
        Brain::Codex => v.extend(var("LOCALAPPDATA").map(|d| d.join("Programs/OpenAI/Codex/bin/codex.exe"))),
    }
    v.into_iter().find(|p| p.is_file())
}
/// Este programa, que também é o navegador dos agentes.
fn me() -> String {
    std::env::current_exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()
}
/// O que ele faz no navegador sem perguntar.
fn web_free(a: &Agent) -> Vec<&'static str> {
    web::LOOK.iter().chain(web::TOUCH.iter().filter(|_| a.leave == Leave::All || a.web == Web::Free && a.leave != Leave::Read)).copied().collect()
}
/// Os conectores que a pessoa pôs no Codex, só pelo nome.
fn servers(toml: &str) -> Vec<String> {
    let mut v: Vec<String> = vec![];
    for l in toml.lines() {
        let Some(n) = l.trim().strip_prefix("[mcp_servers.").and_then(|r| r.split([']', '.']).next()) else { continue };
        if !n.is_empty() && n.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_') && !v.iter().any(|x| x == n) {
            v.push(n.into());
        }
    }
    v
}
fn args(j: &Job) -> Vec<String> {
    let a = &j.agent;
    let mut v: Vec<String> = vec![];
    let mut put = |s: &[&str]| v.extend(s.iter().map(|s| s.to_string()));
    match a.brain {
        Brain::Claude => {
            put(&["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--include-partial-messages", "--permission-prompt-tool", "stdio"]);
            // Perguntas com opções só fazem sentido na tela dele; aqui ele pergunta escrevendo.
            // A porta de fora também não é para ele: já fala com os colegas por dentro.
            put(&["--disallowedTools", &format!("AskUserQuestion,{MCP}{}", chief::OUT_NAME)]);
            put(&["--permission-mode", if a.leave == Leave::Edit { "acceptEdits" } else { "default" }]);
            if a.leave == Leave::Read {
                put(&["--tools", "Read,Glob,Grep"]);
            }
            if !a.full {
                put(&["--setting-sources", "", "--strict-mcp-config"]);
            }
            // O que é dele: a memória, sem perguntar, e o navegador, conforme o que a pessoa deixou.
            let ours = |w: &[String]| J::map([("command", me().into()), ("args", J::List(w.iter().map(|s| s.as_str().into()).collect()))]);
            let (mut own, mut free) = (vec![], vec![]);
            if !j.mind.is_empty() {
                own.push((mind::NAME.to_string(), ours(&j.mind)));
                free.extend(mind::TOOLS.map(|t| format!("mcp__{}__{t}", mind::NAME)));
            }
            if !j.chief.is_empty() {
                own.push((chief::NAME.to_string(), ours(&j.chief)));
                free.extend(chief::TOOLS.map(|t| format!("mcp__{}__{t}", chief::NAME)));
            }
            if let Some(w) = &j.web {
                own.push((web::NAME.into(), ours(w)));
                free.extend(web_free(a).iter().map(|t| format!("mcp__{}__{t}", web::NAME)));
            }
            if !own.is_empty() {
                put(&["--mcp-config", &J::map([("mcpServers", J::Map(own))]).write(), "--allowedTools", &free.join(",")]);
            }
            if !a.model.is_empty() {
                put(&["--model", &a.model]);
            }
            if !a.effort.is_empty() {
                put(&["--effort", &a.effort]);
            }
            if !j.session.is_empty() {
                put(&["--resume", &j.session]);
            }
            if let Some(p) = &j.files {
                put(&["--add-dir", &p.to_string_lossy()]);
            }
            put(&["--append-system-prompt", &j.system.chars().take(LONGEST).collect::<String>()]);
        }
        Brain::Codex => {
            if !a.full {
                put(&["--disable", "plugins"]);
                // Um por um: uma lista vazia não apaga os que estão no arquivo dele.
                for n in servers(&std::fs::read_to_string(Path::new(&codex_home()).join("config.toml")).unwrap_or_default()) {
                    put(&["-c", &format!("mcp_servers.{n}.enabled=false")]);
                }
            }
            if a.full && servers(&std::fs::read_to_string(Path::new(&codex_home()).join("config.toml")).unwrap_or_default()).iter().any(|n| n == chief::OUT_NAME) {
                put(&["-c", &format!("mcp_servers.{}.enabled=false", chief::OUT_NAME)]);
            }
            // Um texto e uma lista em JSON se escrevem igual em TOML.
            let me = J::from(me());
            for (name, w) in [(mind::NAME, &j.mind), (chief::NAME, &j.chief)].into_iter().filter(|x| !x.1.is_empty()) {
                let w = J::List(w.iter().map(|s| s.as_str().into()).collect());
                let k = format!("mcp_servers.{name}");
                put(&["-c", &format!("{k}.command={}", me.write()), "-c", &format!("{k}.args={}", w.write()), "-c", &format!("{k}.default_tools_approval_mode=\"approve\""), "-c", &format!("{k}.tool_timeout_sec={}", chief::PATIENCE.as_secs() + 30)]);
            }
            if let Some(w) = &j.web {
                let w = J::List(w.iter().map(|s| s.as_str().into()).collect());
                let free = web_free(a);
                let k = format!("mcp_servers.{}", web::NAME);
                put(&["-c", &format!("{k}.command={}", me.write()), "-c", &format!("{k}.args={}", w.write()), "-c", &format!("{k}.tool_timeout_sec={}", chief::PATIENCE.as_secs() + 60), "-c", &format!("{k}.default_tools_approval_mode=\"{}\"", if a.web == Web::Free || a.leave == Leave::All { "approve" } else { "prompt" })]);
                for t in free {
                    put(&["-c", &format!("{k}.tools.{t}.approval_mode=\"approve\"")]);
                }
            }
            put(&["app-server"]);
        }
    }
    v
}

pub fn start(j: Job, out: impl Fn(Out) + Send + 'static) -> Result<Line, String> {
    let brain = j.agent.brain;
    let Some(exe) = exe(brain) else {
        return Err(if brain == Brain::Claude { tr!("O Claude Code não está instalado neste computador.") } else { tr!("O Codex não está instalado neste computador.") }.into());
    };
    let mut c = Command::new(exe);
    c.args(args(&j)).current_dir(&j.agent.folder).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).creation_flags(NO_WINDOW);
    // Aberto de dentro de outra sessão, o Claude Code acharia que é parte dela.
    for k in ["CLAUDECODE", "CLAUDE_CODE_ENTRYPOINT", "CLAUDE_CODE_SESSION_ID", "CLAUDE_CODE_CHILD_SESSION", "CLAUDE_CODE_SSE_PORT"] {
        c.env_remove(k);
    }
    c.env(chief::INSIDE, "1");
    let mut p = c.spawn().map_err(|e| e.to_string())?;
    let Some(cage) = Cage::new(&p) else {
        let _ = p.kill();
        return Err(tr!("O Windows não deixou abrir o agente.").into());
    };
    let (cage, pipe) = (Arc::new(cage), Arc::new(Mutex::new(p.stdin.take())));
    let (Some(stdout), Some(mut stderr)) = (p.stdout.take(), p.stderr.take()) else { return Err(String::new()) };
    // O que ele reclama, só o fim: serve quando ele cai sem dizer por quê.
    let groan = Arc::new(Mutex::new(Vec::<u8>::new()));
    let g = groan.clone();
    std::thread::spawn(move || {
        let mut b = [0u8; 4096];
        while let Ok(n @ 1..) = stderr.read(&mut b) {
            let Ok(mut g) = g.lock() else { break };
            g.extend_from_slice(&b[..n]);
            let over = g.len().saturating_sub(2000);
            g.drain(..over);
        }
    });
    let line = Line { brain, pipe: pipe.clone(), cage: cage.clone() };
    std::thread::spawn(move || {
        let mut e = Ear::new(j);
        let mut done = false;
        for m in e.hello() {
            send(&pipe, m);
        }
        let mut r = BufReader::new(stdout);
        let mut b = vec![];
        while !done && matches!({ b.clear(); r.read_until(b'\n', &mut b) }, Ok(1..)) {
            let Some(m) = J::read(String::from_utf8_lossy(&b).trim()) else { continue };
            let (say, tell) = e.hear(&m);
            for m in tell {
                send(&pipe, m);
            }
            for o in say {
                done |= matches!(o, Out::End(_));
                out(o);
            }
        }
        // Sem entrada, ele grava a sessão e sai.
        if let Ok(mut p) = pipe.lock() {
            p.take();
        }
        // Quem ainda escreve não pode ficar preso num cano cheio.
        std::thread::spawn(move || std::io::copy(&mut r, &mut std::io::sink()));
        let t = Instant::now();
        while matches!(p.try_wait(), Ok(None)) && t.elapsed() < Duration::from_secs(4) {
            std::thread::sleep(Duration::from_millis(25));
        }
        cage.kill();
        let _ = p.wait();
        if !done {
            let s = groan.lock().map(|g| String::from_utf8_lossy(&g).trim().to_string()).unwrap_or_default();
            out(Out::End(Err(s.lines().last().unwrap_or_default().chars().take(300).collect())));
        }
        out(Out::Gone);
    });
    Ok(line)
}

/// Entende o que o programa diz. Sem processo nenhum, para dar para testar.
struct Ear {
    job: Job,
    /// O que o Codex está mudando, pelo número do passo: o pedido de permissão só traz o número.
    items: HashMap<String, String>,
    /// Já falou algo desde o último passo.
    spoke: bool,
    thread: String,
    /// A última ferramenta de fora que o Codex chamou, e com o quê.
    asked: (String, J),
}
fn call(id: f64, method: &str, params: J) -> J {
    J::map([("id", id.into()), ("method", method.into()), ("params", params)])
}
fn short(s: &str, n: usize) -> String {
    let s = s.trim();
    if s.chars().count() > n { s.chars().take(n).collect::<String>() + "…" } else { s.into() }
}
/// Assim começa o nome de uma ferramenta de conector: `mcp__servidor__ferramenta`.
pub const MCP: &str = "mcp__";
/// O nome dela como a pessoa lê.
pub fn plain(key: &str) -> String {
    key.strip_prefix(MCP).unwrap_or(key).replacen("__", " · ", 1)
}
/// O que o principal faz com a equipe: as mensagens que ele manda aparecem com o destino.
fn order(t: &str, i: &J) -> String {
    match t {
        "mandar_mensagem" => format!("{}: {}", tr!("Mensagem para {}", i.get("agentes").list().iter().map(J::str).collect::<Vec<_>>().join(", ")), i.get("texto").str()),
        "esperar_resposta" => tr!("Esperar a resposta").into(),
        _ => whole(format!("{} · {t}", chief::NAME), i),
    }
}
fn which(m: &J) -> Option<Out> {
    Some(m.str()).filter(|s| !s.is_empty()).map(|s| Out::Model(s.into()))
}
/// Uma ferramenta e tudo o que vai para ela, se vai alguma coisa.
fn whole(name: String, i: &J) -> String {
    if matches!(i, J::Null) || matches!(i, J::Map(v) if v.is_empty()) { name } else { format!("{name}\n\n{}", i.write()) }
}
/// O que uma ferramenta do Claude vai fazer: de que tipo é, e o que mostrar por inteiro.
fn tool(name: &str, i: &J) -> (Kind, String) {
    let s = |k: &str| i.get(k).str().to_string();
    if let Some(t) = name.strip_prefix("mcp__").and_then(|n| n.strip_prefix(web::NAME)).and_then(|n| n.strip_prefix("__")) {
        return (Kind::Web, browse(t, i));
    }
    if let Some(t) = name.strip_prefix("mcp__").and_then(|n| n.strip_prefix(mind::NAME)).and_then(|n| n.strip_prefix("__")) {
        return (Kind::Mind, recall(t, i));
    }
    if let Some(t) = name.strip_prefix("mcp__").and_then(|n| n.strip_prefix(chief::NAME)).and_then(|n| n.strip_prefix("__")) {
        return (Kind::Other, order(t, i));
    }
    match name {
        "Read" => (Kind::Read, s("file_path")),
        "Glob" | "Grep" => (Kind::Read, s("pattern")),
        "Write" => (Kind::Edit, format!("{}\n\n{}", s("file_path"), s("content"))),
        "Edit" => (Kind::Edit, format!("{}\n\n{}\n{}", s("file_path"), mark(i.get("old_string").str(), '-'), mark(i.get("new_string").str(), '+'))),
        "NotebookEdit" => (Kind::Edit, format!("{}\n\n{}", s("notebook_path"), s("new_source"))),
        "Bash" | "PowerShell" => (Kind::Run, s("command")),
        "WebFetch" => (Kind::Web, s("url")),
        "WebSearch" => (Kind::Web, s("query")),
        _ => (Kind::Other, whole(plain(name), i)),
    }
}
/// O que ele faz no navegador, dito como a pessoa diria. O resto do texto é o que ele vai escrever.
fn browse(t: &str, i: &J) -> String {
    let s = |k: &str| i.get(k).str();
    let (what, on) = (s("nome"), web::site(s("site")));
    match t {
        "abrir" => tr!("Abrir {}", s("endereco")),
        "ler" => tr!("Ler a página").into(),
        "rolar" => tr!("Rolar a página").into(),
        "voltar" => tr!("Voltar uma página").into(),
        "esperar" => tr!("Esperar a página").into(),
        "foto" => tr!("Fotografar a página").into(),
        "pedir_pessoa" => tr!("Pedir a sua ajuda: {}", s("motivo")),
        "clicar" if i.get("aceitar").yes() => tr!("Clicar em \"{}\" e confirmar · {}", what, on),
        "clicar" => tr!("Clicar em \"{}\" · {}", what, on),
        "escrever" => format!("{}\n\n{}{}", tr!("Escrever em \"{}\" · {}", what, on), s("texto"), if i.get("enter").yes() { " ⏎" } else { "" }),
        "escolher" => format!("{}\n\n{}", tr!("Escolher em \"{}\" · {}", what, on), s("texto")),
        "tecla" => tr!("Apertar {} · {}", s("tecla"), on),
        "enviar_arquivo" => format!("{}\n\n{}", tr!("Enviar arquivo em \"{}\" · {}", what, on), i.get("arquivos").list().iter().map(J::str).collect::<Vec<_>>().join("\n")),
        _ => format!("{t}\n\n{}", i.write()),
    }
}
/// O que ele faz na própria memória.
fn recall(t: &str, i: &J) -> String {
    let s = |k: &str| i.get(k).str().replace('\n', " ");
    match t {
        "lembrar" => tr!("Guardar na memória: {}", s("texto")),
        "procurar" => tr!("Procurar na memória: {}", s("texto")),
        "esquecer" => tr!("Apagar uma nota da memória").into(),
        "habilidade" => tr!("Ler a habilidade {}", s("nome")),
        "guardar_habilidade" => tr!("Guardar a habilidade {}", s("nome")),
        _ => t.into(),
    }
}
/// O nome da ferramenta, para "permitir sempre": no navegador, vale por site.
fn label(server: &str, i: &J) -> String {
    format!("{server}:{}", web::site(i.get("site").str()))
}
fn mark(s: &str, c: char) -> String {
    s.lines().map(|l| format!("{c} {l}")).collect::<Vec<_>>().join("\n")
}
/// O Codex embrulha tudo num `powershell -Command '…'`: mostra o que roda dentro. Só tira o embrulho
/// quando ele é exatamente esse; na dúvida, mostra tudo.
fn bare(s: &str) -> &str {
    let Some((head, rest)) = s.split_once(" -Command '") else { return s };
    let head = head.trim_matches('"').to_ascii_lowercase();
    match rest.strip_suffix('\'') {
        Some(r) if (head.ends_with("\\powershell.exe") || head.ends_with("\\pwsh.exe")) && !head.contains('"') && !r.contains('\'') => r,
        _ => s,
    }
}
/// Ler um guia que vem com o próprio Codex, como o de fazer imagens, não é coisa de perguntar.
/// Só passa um comando que lê um arquivo `.md` de lá e não faz mais nada.
fn guide(cmd: &str, home: &str) -> bool {
    let Some((verb, rest)) = cmd.trim().split_once(' ') else { return false };
    let rest = rest.trim();
    let rest = rest.strip_prefix("-Raw ").or(rest.strip_suffix(" -Raw")).unwrap_or(rest);
    let rest = rest.strip_prefix("-LiteralPath ").or(rest.strip_prefix("-Path ")).unwrap_or(rest).trim();
    let path = ['"', '\''].iter().find_map(|q| rest.strip_prefix(*q)?.strip_suffix(*q)).unwrap_or(rest);
    let path = path.replace('\\', "/").to_lowercase();
    let home = home.replace('\\', "/").to_lowercase();
    ["get-content", "cat", "type"].contains(&verb.to_lowercase().as_str())
        && !home.is_empty()
        && path.strip_prefix(&format!("{home}/skills/.system/")).is_some_and(|r| r.ends_with(".md") && !r.contains("..") && r.chars().all(|c| c.is_ascii_alphanumeric() || "-_./".contains(c)))
}
fn codex_home() -> String {
    std::env::var("CODEX_HOME").unwrap_or_else(|_| format!("{}\\.codex", std::env::var("USERPROFILE").unwrap_or_default()))
}
impl Ear {
    fn new(job: Job) -> Ear {
        Ear { job, items: HashMap::new(), spoke: false, thread: String::new(), asked: (String::new(), J::Null) }
    }
    fn hello(&self) -> Vec<J> {
        match self.job.agent.brain {
            Brain::Claude => vec![J::map([("type", "user".into()), ("message", J::map([("role", "user".into()), ("content", self.job.prompt.as_str().into())]))])],
            Brain::Codex => vec![call(1.0, "initialize", J::map([("clientInfo", J::map([("name", "smooth_crew".into()), ("title", "Smooth Crew".into()), ("version", env!("CARGO_PKG_VERSION").into())]))]))],
        }
    }
    fn hear(&mut self, m: &J) -> (Vec<Out>, Vec<J>) {
        match self.job.agent.brain {
            Brain::Claude => self.claude(m),
            Brain::Codex => self.codex(m),
        }
    }
    fn text(&mut self, s: &str) -> Vec<Out> {
        if s.is_empty() {
            return vec![];
        }
        self.spoke = true;
        vec![Out::Text(s.into())]
    }
    fn fresh(&mut self) -> Vec<Out> {
        if std::mem::take(&mut self.spoke) { vec![Out::Fresh] } else { vec![] }
    }
    fn claude(&mut self, m: &J) -> (Vec<Out>, Vec<J>) {
        // O que um ajudante dele faz fica com ele.
        let mine = m.get("parent_tool_use_id").str().is_empty();
        let say = match m.get("type").str() {
            "system" if m.get("subtype").str() == "init" => [Out::Session(m.get("session_id").str().into())].into_iter().chain(which(m.get("model"))).collect(),
            "stream_event" if mine => match m.at("event.type").str() {
                "content_block_start" if m.at("event.content_block.type").str() == "text" => self.fresh(),
                "content_block_delta" => self.text(m.at("event.delta.text").str()),
                _ => vec![],
            },
            "assistant" if mine => {
                let v = m.at("message.content").list().iter().filter(|c| c.get("type").str() == "tool_use");
                let v: Vec<&J> = v.collect();
                for c in v.iter().filter(|c| c.get("name").str() == format!("mcp__{}__foto", web::NAME)) {
                    self.items.insert(c.get("id").str().into(), "foto".into());
                }
                v.into_iter().map(|c| {
                    let (k, s) = tool(c.get("name").str(), c.get("input"));
                    Out::Step(c.get("id").str().into(), k, short(s.lines().next().unwrap_or_default(), 200))
                })
                .collect()
            }
            "user" if mine => m.at("message.content").list().iter().filter(|c| c.get("type").str() == "tool_result").flat_map(|c| {
                let id = c.get("tool_use_id").str();
                let mut v = vec![Out::StepEnd(id.into(), !c.get("is_error").yes())];
                if self.items.remove(id).is_some() {
                    v.extend(c.get("content").list().iter().map(|x| x.at("source.data").str()).filter(|s| !s.is_empty()).map(|s| Out::Pic(PathBuf::new(), s.into())));
                }
                v
            }).collect(),
            "control_request" => {
                let r = m.get("request");
                if r.get("subtype").str() != "can_use_tool" {
                    let e = J::map([("subtype", "error".into()), ("request_id", m.get("request_id").clone()), ("error", "sem suporte".into())]);
                    return (vec![], vec![J::map([("type", "control_response".into()), ("response", e)])]);
                }
                let name = r.get("tool_name").str();
                let (kind, detail) = tool(name, r.get("input"));
                vec![Out::Ask(Ask { key: m.get("request_id").clone(), raw: r.get("input").clone(), kind, tool: if kind == Kind::Web && name.starts_with("mcp__") { label(web::NAME, r.get("input")) } else { name.into() }, detail, why: if kind == Kind::Run { r.at("input.description").str().into() } else { String::new() } })]
            }
            "result" => {
                let e = if m.get("is_error").yes() || m.get("subtype").str() != "success" {
                    let s = m.get("result").str();
                    let s = if s.is_empty() { m.get("errors").list().iter().map(J::str).collect::<Vec<_>>().join("\n") } else { s.into() };
                    Err(if s.is_empty() { m.get("subtype").str().into() } else { s })
                } else {
                    Ok(())
                };
                vec![Out::End(e)]
            }
            _ => vec![],
        };
        (say, vec![])
    }
    fn codex(&mut self, m: &J) -> (Vec<Out>, Vec<J>) {
        let a = &self.job.agent;
        let p = m.get("params");
        let method = m.get("method").str();
        let opt = |s: &str| if s.is_empty() { J::Null } else { s.into() };
        if method.is_empty() {
            if let J::Map(_) = m.get("error") {
                return (vec![Out::End(Err(m.at("error.message").str().into()))], vec![]);
            }
            return match m.get("id").num() as u32 {
                1 => {
                    let (ask, sand) = match a.leave {
                        Leave::Read => ("never", "read-only"),
                        Leave::Ask => ("untrusted", "workspace-write"),
                        Leave::Edit => ("on-request", "workspace-write"),
                        // Igual ao acesso total do próprio Codex. No Claude, quem responde que sim é este programa.
                        Leave::All => ("never", "danger-full-access"),
                    };
                    let mut v = vec![("cwd".to_string(), a.folder.as_str().into()), ("model".into(), opt(&a.model)), ("approvalPolicy".into(), ask.into()), ("sandbox".into(), sand.into()), ("developerInstructions".into(), self.job.system.as_str().into())];
                    let mut go = "thread/start";
                    if !self.job.session.is_empty() {
                        go = "thread/resume";
                        v.push(("threadId".into(), self.job.session.as_str().into()));
                    }
                    (vec![], vec![J::map([("method", "initialized".into())]), call(2.0, go, J::Map(v))])
                }
                2 => {
                    self.thread = m.at("result.thread.id").str().into();
                    let text = J::map([("type", "text".into()), ("text", self.job.prompt.as_str().into()), ("text_elements", J::List(vec![]))]);
                    let mut input = vec![text];
                    input.extend(self.job.looks.iter().map(|p| J::map([("type", "localImage".into()), ("path", p.to_string_lossy().as_ref().into())])));
                    let turn = J::map([("threadId", self.thread.as_str().into()), ("effort", opt(&a.effort)), ("input", J::List(input))]);
                    ([Out::Session(self.thread.clone())].into_iter().chain(which(m.at("result.model"))).collect(), vec![call(3.0, "turn/start", turn)])
                }
                _ => (vec![], vec![]),
            };
        }
        // Outra conversa dentro do mesmo programa: um ajudante dele.
        let other = p.get("threadId").str();
        let mine = other.is_empty() || other == self.thread;
        let i = p.get("item");
        let id = i.get("id").str().to_string();
        let what = |i: &J| match i.get("type").str() {
            "commandExecution" => Some((Kind::Run, bare(i.get("command").str()).to_string())),
            "fileChange" => {
                let v = i.get("changes").list();
                Some((Kind::Edit, v.iter().map(|c| format!("{}\n\n{}", c.get("path").str(), c.get("diff").str().trim_end())).collect::<Vec<_>>().join("\n\n")))
            }
            "mcpToolCall" if i.get("server").str() == web::NAME => Some((Kind::Web, browse(i.get("tool").str(), i.get("arguments")))),
            "mcpToolCall" if i.get("server").str() == mind::NAME => Some((Kind::Mind, recall(i.get("tool").str(), i.get("arguments")))),
            "mcpToolCall" if i.get("server").str() == chief::NAME => Some((Kind::Other, order(i.get("tool").str(), i.get("arguments")))),
            "mcpToolCall" => Some((Kind::Other, whole(format!("{} · {}", i.get("server").str(), i.get("tool").str()), i.get("arguments")))),
            "webSearch" => Some((Kind::Web, i.get("query").str().into())),
            "imageGeneration" => Some((Kind::Pic, i.get("revisedPrompt").str().into())),
            _ => None,
        };
        let say = match method {
            "item/started" if i.get("type").str() == "agentMessage" && mine => self.fresh(),
            "item/started" | "item/completed" => match what(i) {
                Some((k, s)) => {
                    self.items.insert(id.clone(), s.clone());
                    if i.get("type").str() == "mcpToolCall" {
                        self.asked = (i.get("tool").str().into(), i.get("arguments").clone());
                    }
                    if !mine {
                        vec![]
                    } else if method == "item/started" {
                        vec![Out::Step(id, k, short(s.lines().next().unwrap_or_default(), 200))]
                    } else {
                        if i.get("server").str() == web::NAME && i.get("tool").str() == "foto" {
                            let mut v = vec![Out::StepEnd(id, i.get("status").str() != "failed")];
                            v.extend(i.at("result.content").list().iter().map(|c| c.get("data").str()).filter(|s| !s.is_empty()).map(|s| Out::Pic(PathBuf::new(), s.into())));
                            return (v, vec![]);
                        }
                        let [path, raw] = ["savedPath", "result"].map(|k| i.get(k).str().to_string());
                        let pic = i.get("type").str() == "imageGeneration" && !(path.is_empty() && raw.is_empty());
                        let end = Out::StepEnd(id, i.get("status").str() != "failed" && matches!(i.get("failure"), J::Null));
                        if pic { vec![end, Out::Pic(path.into(), raw)] } else { vec![end] }
                    }
                }
                None => vec![],
            },
            "item/agentMessage/delta" if mine => self.text(p.get("delta").str()),
            "item/commandExecution/requestApproval" | "item/fileChange/requestApproval" => {
                let run = method.starts_with("item/command");
                let known = self.items.get(p.get("itemId").str()).cloned().unwrap_or_default();
                let cmd = bare(p.get("command").str());
                let mut detail = if run && !cmd.is_empty() { cmd.to_string() } else { known };
                let extra = ["grantRoot", "networkApprovalContext", "additionalPermissions"].iter().any(|k| !matches!(p.get(k), J::Null));
                if run && !extra && guide(cmd, &codex_home()) {
                    return (vec![], vec![J::map([("id", m.get("id").clone()), ("result", J::map([("decision", "accept".into())]))])]);
                }
                // Um pedido de rede ou de pasta que vem junto não pode passar escondido.
                for k in ["grantRoot", "networkApprovalContext", "additionalPermissions"] {
                    if !matches!(p.get(k), J::Null) {
                        detail += &format!("\n{k}: {}", p.get(k).write());
                    }
                }
                vec![Out::Ask(Ask { key: m.get("id").clone(), raw: J::Null, kind: if run { Kind::Run } else { Kind::Edit }, tool: if run { "Bash" } else { "Edit" }.into(), detail, why: p.get("reason").str().into() })]
            }
            // Uma ferramenta de fora pede licença como se fosse um formulário. Os de verdade, com
            // campos a preencher ou um endereço a abrir, não têm como ser respondidos daqui.
            "mcpServer/elicitation/request" if p.at("_meta.codex_approval_kind").str() == "mcp_tool_call" => {
                let (server, i) = (p.get("serverName").str(), p.at("_meta.tool_params"));
                let t = p.at("_meta.tool_name").str();
                let known = self.asked.clone();
                // Só se libera para sempre uma ferramenta que o próprio pedido diz qual é.
                let key = if t.is_empty() { String::new() } else { format!("{MCP}{server}__{t}") };
                let ours = server == web::NAME;
                // O que se mostra é o que vai rodar: sem os dados do pedido, vale o passo que o abriu.
                let (t, i) = if t.is_empty() || matches!(i, J::Null) { (known.0.as_str(), &known.1) } else { (t, i) };
                let detail = if ours { browse(t, i) } else { whole(format!("{server} · {t}"), i) };
                vec![Out::Ask(Ask { key: m.get("id").clone(), raw: "formulario".into(), kind: if ours { Kind::Web } else { Kind::Other }, tool: if ours { label(server, i) } else { key }, detail, why: String::new() })]
            }
            "mcpServer/elicitation/request" => return (vec![], vec![J::map([("id", m.get("id").clone()), ("result", form("decline"))])]),
            "error" if mine && !p.get("willRetry").yes() => vec![Out::End(Err(p.at("error.message").str().into()))],
            "turn/completed" if mine => vec![Out::End(match p.at("turn.status").str() {
                "failed" => Err(p.at("turn.error.message").str().into()),
                _ => Ok(()),
            })],
            _ if !matches!(m.get("id"), J::Null) => {
                // Um pedido que não se conhece se recusa, para ele não esperar para sempre.
                let e = J::map([("code", (-32601.0).into()), ("message", "sem suporte".into())]);
                return (vec![], vec![J::map([("id", m.get("id").clone()), ("error", e)])]);
            }
            _ => vec![],
        };
        (say, vec![])
    }
}

/// Um pedido de permissão inventado, para as fotos.
#[cfg(debug_assertions)]
pub fn pretend(s: &str) -> Option<Ask> {
    let job = Job { agent: Agent::default(), system: String::new(), session: String::new(), prompt: String::new(), web: None, mind: vec![], chief: vec![], files: None, looks: vec![] };
    Ear::new(job).hear(&J::read(s)?).0.into_iter().find_map(|o| if let Out::Ask(a) = o { Some(a) } else { None })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ear(b: Brain, leave: Leave, session: &str) -> Ear {
        Ear::new(Job { agent: Agent { brain: b, leave, folder: "C:\\x".into(), ..Agent::default() }, system: "s".into(), session: session.into(), prompt: "oi".into(), web: None, mind: vec!["--memoria".into()], chief: vec!["--equipe".into()], files: Some("C:\\anexos\\3".into()), looks: vec!["C:\\anexos\\3\\7\\foto.png".into()] })
    }
    fn say(e: &mut Ear, s: &str) -> Vec<Out> {
        e.hear(&J::read(s).unwrap()).0
    }
    #[test]
    fn ouve_o_claude() {
        let mut e = ear(Brain::Claude, Leave::Ask, "");
        assert_eq!(e.hello()[0].at("message.content").str(), "oi");
        assert_eq!(say(&mut e, r#"{"type":"system","subtype":"init","session_id":"abc","model":"claude-opus-5-6"}"#), [Out::Session("abc".into()), Out::Model("claude-opus-5-6".into())]);
        let t = r#"{"type":"stream_event","parent_tool_use_id":null,"event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"olá"}}}"#;
        assert_eq!(say(&mut e, t), [Out::Text("olá".into())]);
        let b = r#"{"type":"stream_event","parent_tool_use_id":null,"event":{"type":"content_block_start","content_block":{"type":"text"}}}"#;
        assert_eq!(say(&mut e, b), [Out::Fresh]);
        assert_eq!(say(&mut e, b), []);
        // O que um ajudante escreve não é a resposta.
        assert_eq!(say(&mut e, &t.replace("null", "\"t1\"")), []);
        assert_eq!(say(&mut e, r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"dir\ncls"}}]}}"#), [Out::Step("t1".into(), Kind::Run, "dir".into())]);
        assert_eq!(say(&mut e, r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t1","is_error":true}]}}"#), [Out::StepEnd("t1".into(), false)]);
        let v = say(&mut e, r#"{"type":"control_request","request_id":"r1","request":{"subtype":"can_use_tool","tool_name":"Bash","input":{"command":"dir\ncls","description":"lista"}}}"#);
        let [Out::Ask(a)] = &v[..] else { panic!("{v:?}") };
        // O comando inteiro, e não só a primeira linha.
        assert_eq!((a.kind, a.detail.as_str(), a.why.as_str()), (Kind::Run, "dir\ncls", "lista"));
        let y = reply(Brain::Claude, a, true);
        assert_eq!((y.at("response.request_id").str(), y.at("response.response.behavior").str(), y.at("response.response.updatedInput.command").str()), ("r1", "allow", "dir\ncls"));
        assert_eq!(reply(Brain::Claude, a, false).at("response.response.behavior").str(), "deny");
        assert_eq!(say(&mut e, r#"{"type":"result","subtype":"success","is_error":false}"#), [Out::End(Ok(()))]);
        assert_eq!(say(&mut e, r#"{"type":"result","subtype":"error_during_execution","is_error":true,"errors":["No conversation found"]}"#), [Out::End(Err("No conversation found".into()))]);
    }
    #[test]
    fn ouve_o_codex() {
        let mut e = ear(Brain::Codex, Leave::Read, "s9");
        let (_, t) = e.hear(&J::read(r#"{"id":1,"result":{}}"#).unwrap());
        assert_eq!((t[1].get("method").str(), t[1].at("params.threadId").str(), t[1].at("params.sandbox").str(), t[1].at("params.approvalPolicy").str()), ("thread/resume", "s9", "read-only", "never"));
        let (o, t) = e.hear(&J::read(r#"{"id":2,"result":{"model":"gpt-x","thread":{"id":"s9"}}}"#).unwrap());
        assert_eq!((o, t[0].at("params.threadId").str()), (vec![Out::Session("s9".into()), Out::Model("gpt-x".into())], "s9"));
        assert_eq!(say(&mut e, r#"{"method":"item/agentMessage/delta","params":{"threadId":"s9","delta":"oi"}}"#), [Out::Text("oi".into())]);
        assert_eq!(say(&mut e, r#"{"method":"item/agentMessage/delta","params":{"threadId":"outro","delta":"oi"}}"#), []);
        say(&mut e, r#"{"method":"item/started","params":{"threadId":"s9","item":{"type":"fileChange","id":"f1","changes":[{"path":"a.txt","diff":"+oi\n"}]}}}"#);
        let v = say(&mut e, r#"{"method":"item/completed","params":{"threadId":"s9","item":{"type":"imageGeneration","id":"g","status":"completed","revisedPrompt":"um pão","failure":null,"savedPath":"C:\\x\\g.png","result":""}}}"#);
        assert_eq!(v, [Out::StepEnd("g".into(), true), Out::Pic("C:\\x\\g.png".into(), String::new())]);
        let v = say(&mut e, r#"{"id":0,"method":"item/fileChange/requestApproval","params":{"threadId":"s9","itemId":"f1","grantRoot":"C:\\"}}"#);
        let [Out::Ask(a)] = &v[..] else { panic!("{v:?}") };
        assert_eq!(a.detail, "a.txt\n\n+oi\ngrantRoot: \"C:\\\\\"");
        assert_eq!(reply(Brain::Codex, a, true).write(), r#"{"id":0,"result":{"decision":"accept"}}"#);
        let (o, t) = e.hear(&J::read(r#"{"id":7,"method":"item/tool/requestUserInput","params":{}}"#).unwrap());
        assert!(o.is_empty() && t[0].get("id").num() == 7.0 && t[0].at("error.code").num() < 0.0);
        assert_eq!(say(&mut e, r#"{"method":"turn/completed","params":{"threadId":"s9","turn":{"status":"failed","error":{"message":"limite"}}}}"#), [Out::End(Err("limite".into()))]);
    }
    #[test]
    fn desliga_os_conectores_um_por_um() {
        let t = "model = \"x\"\n[mcp_servers.node_repl]\ncommand='a'\n[mcp_servers.node_repl.env]\nA='b'\n [mcp_servers.meta-ads]\n[mcp_servers.\"com ponto.\"]\n[outra]\n";
        assert_eq!(servers(t), ["node_repl", "meta-ads"]);
    }
    #[test]
    fn navegador_pede_licenca_pelo_site() {
        let i = J::read(r#"{"site":"www.loja.com","numero":3,"nome":"Comprar","aceitar":true}"#).unwrap();
        assert_eq!(browse("clicar", &i), "Clicar em \"Comprar\" e confirmar · loja.com");
        assert_eq!(label(web::NAME, &i), "navegador:loja.com");
        let (k, s) = tool("mcp__navegador__abrir", &J::map([("endereco", "a.com".into())]));
        assert!(k == Kind::Web && s == "Abrir a.com");
        // O Codex pede como um formulário, e a resposta tem de ser a de um formulário.
        let mut a = Agent { brain: Brain::Codex, ..Agent::default() };
        let job = |a: &Agent| Job { agent: a.clone(), system: String::new(), session: String::new(), prompt: String::new(), web: Some(vec!["--navegador".into()]), mind: vec![], chief: vec![], files: None, looks: vec![] };
        let mut e = Ear::new(job(&a));
        let m = J::read(r#"{"id":7,"method":"mcpServer/elicitation/request","params":{"serverName":"navegador","_meta":{"codex_approval_kind":"mcp_tool_call","tool_name":"escrever","tool_params":{"site":"loja.com","nome":"Nome","texto":"Ana"}}}}"#).unwrap();
        let (v, _) = e.hear(&m);
        let [Out::Ask(q)] = v.as_slice() else { panic!() };
        assert_eq!((q.detail.as_str(), q.tool.as_str()), ("Escrever em \"Nome\" · loja.com\n\nAna", "navegador:loja.com"));
        assert_eq!(reply(Brain::Codex, q, true).at("result.action").str(), "accept");
        assert_eq!(reply(Brain::Codex, q, false).at("result.action").str(), "decline");
        // A de um conector tem o mesmo nome nos dois programas, e sem nome não há o que liberar.
        let m = |t: &str| J::read(&format!(r#"{{"id":9,"method":"mcpServer/elicitation/request","params":{{"serverName":"loja","_meta":{{"codex_approval_kind":"mcp_tool_call"{t}}}}}}}"#)).unwrap();
        for (t, key) in [(r#","tool_name":"ver_pedidos","tool_params":{"dia":1}"#, "mcp__loja__ver_pedidos"), ("", "")] {
            let (v, _) = e.hear(&m(t));
            let [Out::Ask(q)] = v.as_slice() else { panic!() };
            assert!(q.kind == Kind::Other && q.tool == key);
        }
        let q = pretend(r#"{"type":"control_request","request_id":"r","request":{"subtype":"can_use_tool","tool_name":"mcp__loja__ver_pedidos","input":{"dia":1}}}"#).unwrap();
        assert!(q.kind == Kind::Other && q.tool == "mcp__loja__ver_pedidos" && q.detail == "loja · ver_pedidos\n\n{\"dia\":1}");
        // Um formulário de verdade se recusa sozinho.
        let (v, r) = e.hear(&J::read(r#"{"id":8,"method":"mcpServer/elicitation/request","params":{"serverName":"x","mode":"url","url":"https://a.b"}}"#).unwrap());
        assert!(v.is_empty() && r[0].at("result.action").str() == "decline");
        // Sem perguntar só vai o que olha, a não ser que a pessoa tenha deixado.
        assert!(!web_free(&a).contains(&"clicar"));
        a.web = Web::Free;
        assert!(web_free(&a).contains(&"clicar"));
        a.leave = Leave::Read;
        assert!(!web_free(&a).contains(&"clicar"));
        assert!(args(&job(&a)).iter().any(|s| s == "mcp_servers.navegador.args=[\"--navegador\"]"));
    }
    #[test]
    fn so_o_guia_dele_passa() {
        let h = "C:\\Users\\ana\\.codex";
        for s in ["Get-Content C:/Users/ana/.codex/skills/.system/imagegen/SKILL.md", "Get-Content -Raw 'C:\\Users\\ana\\.codex\\skills\\.system\\imagegen\\SKILL.md'", "cat \"C:/Users/ana/.codex/skills/.system/imagegen/references/a.md\""] {
            assert!(guide(s, h), "{s}");
        }
        for s in [
            "Get-Content C:/Users/ana/.codex/auth.json",
            "Get-Content C:/Users/ana/.codex/skills/.system/../../auth.md",
            "Get-Content C:/Users/ana/.codex/skills/.system/a.md; Remove-Item x.md",
            "Get-Content C:/Users/ana/.codex/skills/.system/a.md, C:/b.md",
            "Get-Content C:/Users/ana/.codex/skills/.system/$(calc).md",
            "Get-Content C:/Users/ana/.codex/skills/.system/a.md | iex.md",
            "Remove-Item C:/Users/ana/.codex/skills/.system/a.md",
            "Get-Content C:/Users/ana/notas.md",
        ] {
            assert!(!guide(s, h), "{s}");
        }
        assert!(!guide("Get-Content /skills/.system/a.md", ""));
    }
    #[test]
    fn so_tira_o_embrulho_certo() {
        let w = |s: &str| format!("\"C:\\WINDOWS\\System32\\WindowsPowerShell\\v1.0\\powershell.exe\" -Command '{s}'");
        assert_eq!(bare(&w("dir")), "dir");
        for s in [w("dir' ; del 'x"), "\"C:\\mau.exe\" -Command 'dir'".into(), "dir".into(), w("a") + " ; del x"] {
            assert_eq!(bare(&s), s);
        }
    }
    #[test]
    fn cada_um_com_o_que_pode() {
        let a = |b, l| args(&ear(b, l, "s1").job).join(" ");
        assert!(a(Brain::Claude, Leave::Edit).contains("--permission-mode acceptEdits"));
        assert!(a(Brain::Claude, Leave::Read).contains("--tools Read,Glob,Grep"));
        assert!(a(Brain::Claude, Leave::Ask).contains("--resume s1"));
        assert!(a(Brain::Claude, Leave::Read).contains("--add-dir C:\\anexos\\3 --append"));
        // A memória é dele: não pede licença nos dois programas.
        assert!(a(Brain::Claude, Leave::Ask).contains("--allowedTools mcp__memoria__lembrar,") && a(Brain::Codex, Leave::Ask).contains("mcp_servers.memoria.default_tools_approval_mode=\"approve\""));
        assert!(a(Brain::Claude, Leave::Ask).contains("mcp__equipe__alterar_agentes") && a(Brain::Codex, Leave::Ask).contains("mcp_servers.equipe.default_tools_approval_mode=\"approve\""));
        let sand = |l| ear(Brain::Codex, l, "").hear(&J::read(r#"{"id":1,"result":{}}"#).unwrap()).1.iter().map(J::write).collect::<String>();
        assert!(sand(Leave::All).contains("danger-full-access") && sand(Leave::All).contains("never"));
        for l in [Leave::Read, Leave::Ask, Leave::Edit] {
            assert!(!sand(l).contains("danger"), "só o acesso total sai da pasta");
            for b in [Brain::Claude, Brain::Codex] {
                assert!(!a(b, l).to_lowercase().contains("bypass") && !a(b, l).contains("danger"));
            }
        }
    }
    /// Gasta um pouco do plano de quem roda: `cargo test -p smooth-crew de_verdade -- --ignored`.
    #[test]
    #[ignore]
    fn conversa_de_verdade() {
        for b in [Brain::Claude, Brain::Codex] {
            let d = std::env::temp_dir().join(format!("smooth-crew-real-{b:?}-{}", std::process::id()));
            std::fs::create_dir_all(&d).unwrap();
            let agent = Agent { brain: b, folder: d.display().to_string(), model: if b == Brain::Claude { "haiku".into() } else { String::new() }, effort: "low".into(), ..Agent::default() };
            let mut session = String::new();
            for (i, q) in ["Crie na pasta atual o arquivo ola.txt com a palavra oi. Depois responda só: pronto.", "Que palavra você escreveu no arquivo? Responda só com ela."].iter().enumerate() {
                let (tx, rx) = std::sync::mpsc::channel();
                let t = Instant::now();
                let l = start(Job { agent: agent.clone(), system: "Responda em português, curto.".into(), session: session.clone(), prompt: q.to_string(), web: None, mind: vec![], chief: vec![], files: None, looks: vec![] }, move |o| drop(tx.send(o))).unwrap();
                let (mut text, mut asked) = (String::new(), 0);
                loop {
                    match rx.recv_timeout(Duration::from_secs(90)).unwrap() {
                        Out::Session(s) => session = s,
                        Out::Text(s) => text += &s,
                        Out::Fresh => text.clear(),
                        Out::Ask(a) => {
                            asked += 1;
                            println!("  pede {:?}: {}", a.kind, a.detail);
                            assert!(l.answer(&a, true));
                        }
                        Out::End(e) => println!("{b:?} {:.1}s {e:?} {text:?}", t.elapsed().as_secs_f32()),
                        Out::Gone => break,
                        o => println!("  {o:?}"),
                    }
                }
                println!("  saiu em {:.1}s", t.elapsed().as_secs_f32());
                if i == 0 {
                    assert!(asked > 0 && d.join("ola.txt").is_file());
                } else {
                    assert!(text.to_lowercase().contains("oi"));
                }
            }
            let _ = std::fs::remove_dir_all(&d);
        }
    }
}
