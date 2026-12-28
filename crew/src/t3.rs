//! O vínculo com o T3 Code: lê as conversas dele, sem mudar nada lá, e abre uma pasta nele.
//! A conversa continua a mesma porque o número da sessão do Claude Code ou do Codex é o mesmo.
use crate::json::J;
use crate::store::Brain;
use crate::when;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

#[link(name = "winsqlite3", kind = "raw-dylib")]
extern "system" {
    fn sqlite3_open_v2(file: *const c_char, db: *mut *mut c_void, flags: c_int, vfs: *const c_char) -> c_int;
    fn sqlite3_close(db: *mut c_void) -> c_int;
    fn sqlite3_busy_timeout(db: *mut c_void, ms: c_int) -> c_int;
    fn sqlite3_prepare_v2(db: *mut c_void, sql: *const c_char, n: c_int, st: *mut *mut c_void, tail: *mut *const c_char) -> c_int;
    fn sqlite3_bind_text(st: *mut c_void, i: c_int, s: *const c_char, n: c_int, free: isize) -> c_int;
    fn sqlite3_step(st: *mut c_void) -> c_int;
    fn sqlite3_column_text(st: *mut c_void, i: c_int) -> *const c_char;
    fn sqlite3_finalize(st: *mut c_void) -> c_int;
}
const READ_ONLY: c_int = 1;
const ROW: c_int = 100;
const DONE: c_int = 101;
/// O texto é copiado na hora.
const COPY: isize = -1;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Talk {
    pub id: String,
    pub title: String,
    pub project: String,
    pub folder: String,
    pub brain: Brain,
    pub model: String,
    pub session: String,
    pub at: i64,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Said {
    pub me: bool,
    pub text: String,
    /// Como o T3 Code escreve a data, para comparar com a da última que já veio.
    pub when: String,
}
pub fn home() -> PathBuf {
    std::env::var_os("T3CODE_HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default()).join(".t3"))
}
fn file(home: &Path) -> PathBuf {
    home.join("userdata").join("statev2.sqlite")
}
pub fn here() -> bool {
    file(&home()).is_file()
}
/// Cada linha do que se pediu, tudo como texto. `None` quando o arquivo é de outra versão.
fn ask(home: &Path, sql: &str, arg: &[&str], cols: usize) -> Option<Vec<Vec<String>>> {
    let p = CString::new(file(home).to_str()?).ok()?;
    let sql = CString::new(sql).ok()?;
    unsafe {
        let (mut db, mut st) = (std::ptr::null_mut(), std::ptr::null_mut());
        let mut out = None;
        if sqlite3_open_v2(p.as_ptr(), &mut db, READ_ONLY, std::ptr::null()) == 0 {
            sqlite3_busy_timeout(db, 400);
            if sqlite3_prepare_v2(db, sql.as_ptr(), -1, &mut st, std::ptr::null_mut()) == 0 {
                for (i, a) in arg.iter().enumerate() {
                    sqlite3_bind_text(st, i as c_int + 1, a.as_ptr() as _, a.len() as c_int, COPY);
                }
                let mut v = vec![];
                loop {
                    match sqlite3_step(st) {
                        ROW => v.push((0..cols).map(|i| {
                            let s = sqlite3_column_text(st, i as c_int);
                            if s.is_null() { String::new() } else { CStr::from_ptr(s).to_string_lossy().into_owned() }
                        }).collect()),
                        DONE => break out = Some(v),
                        _ => break,
                    }
                }
            }
            sqlite3_finalize(st);
        }
        sqlite3_close(db);
        out
    }
}
/// As conversas que não foram apagadas nem arquivadas, da mais nova à mais velha.
pub fn talks(home: &Path) -> Option<Vec<Talk>> {
    let v = ask(home, "SELECT t.thread_id, t.title, p.title, p.workspace_root, t.updated_at, t.payload_json, r.provider_name, r.resume_cursor_json, json_extract(r.runtime_payload_json, '$.cwd'), n.payload_json, \
        (SELECT max(m.created_at) FROM orchestration_v2_projection_messages m WHERE m.thread_id = t.thread_id) \
        FROM orchestration_v2_projection_threads t \
        LEFT JOIN projection_projects p ON p.project_id = t.project_id \
        LEFT JOIN provider_session_runtime r ON r.thread_id = t.thread_id \
        LEFT JOIN orchestration_v2_projection_provider_threads n ON n.provider_thread_id = t.active_provider_thread_id \
        WHERE t.deleted_at IS NULL AND t.archived_at IS NULL LIMIT 1000", &[], 11)?;
    let mut v: Vec<Talk> = v.into_iter().filter_map(|c| {
        let [cursor, native, info] = [&c[7], &c[9], &c[5]].map(|s| J::read(s).unwrap_or(J::Null));
        let brain = match (c[6].as_str(), native.get("driver").str()) {
            ("claudeAgent", _) | ("", "claudeAgent") => Brain::Claude,
            ("codex", _) | ("", "codex") => Brain::Codex,
            _ => return None,
        };
        let s = cursor.get(if brain == Brain::Claude { "resume" } else { "threadId" }).str();
        let session = if s.is_empty() { native.at("nativeThreadRef.nativeId").str() } else { s }.to_string();
        let folder = [info.get("worktreePath").str(), &c[8], &c[3]].into_iter().find(|s| !s.is_empty())?.to_string();
        // Sem mensagem nenhuma não há o que trazer.
        (!session.is_empty() && !c[10].is_empty()).then(|| Talk { id: c[0].clone(), title: c[1].clone(), project: c[2].clone(), folder, brain, model: info.at("modelSelection.model").str().into(), session, at: when::iso(&c[10]) })
    }).collect();
    v.sort_by_key(|t| std::cmp::Reverse(t.at));
    Some(v)
}
/// As mensagens de uma conversa depois de uma data, da mais velha à mais nova.
pub fn said(home: &Path, id: &str, after: &str) -> Vec<Said> {
    let v = ask(home, "SELECT role, created_at, json_extract(payload_json, '$.text') FROM orchestration_v2_projection_messages \
        WHERE thread_id = ?1 AND created_at > ?2 AND streaming = 0 AND role IN ('user', 'assistant') ORDER BY created_at DESC, rowid DESC LIMIT 300", &[id, after], 3).unwrap_or_default();
    let mut v: Vec<Said> = v.into_iter().map(|c| Said { me: c[0] == "user", when: c[1].clone(), text: c[2].trim().into() }).filter(|s| !s.text.is_empty()).collect();
    v.reverse();
    v
}
/// Abre a pasta no T3 Code, que abre primeiro se estiver fechado. Demora: fora da janela.
pub fn open(folder: &Path) -> bool {
    let Ok(s) = std::fs::read_to_string(home().join("bin").join("t3.cmd")) else { return false };
    let Some((exe, script)) = launcher(&s) else { return false };
    let go = || {
        Command::new(&exe).arg(&script).arg("app").arg(folder).env("ELECTRON_RUN_AS_NODE", "1").env("T3CODE_HOME", home()).env("T3CODE_DESKTOP_CLI_LAUNCHER", "1").creation_flags(0x0800_0000).output().is_ok_and(|o| o.status.success())
    };
    if go() {
        return true;
    }
    if Command::new(&exe).spawn().is_err() {
        return false;
    }
    (0..8).any(|_| {
        std::thread::sleep(std::time::Duration::from_millis(2500));
        go()
    })
}
/// O programa e o arquivo que o comando `t3` do T3 Code chama: `"…exe" "…bin.mjs" %*`.
fn launcher(cmd: &str) -> Option<(PathBuf, PathBuf)> {
    let l = cmd.lines().find(|l| l.starts_with('"') && l.trim_end().ends_with("%*"))?;
    let mut v = l.split('"').skip(1).step_by(2);
    let (exe, script) = (v.next()?, v.next()?);
    (exe.ends_with(".exe") && script.ends_with(".mjs")).then(|| (exe.into(), script.into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn o_comando_dele() {
        let s = "@echo off\r\nif exist \"C:\\x\\T3 Code.exe\" goto run\r\n:run\r\n\"C:\\x\\T3 Code.exe\" \"C:\\x\\r\\bin.mjs\" %*\r\nexit /b 0\r\n";
        assert_eq!(launcher(s), Some(("C:\\x\\T3 Code.exe".into(), "C:\\x\\r\\bin.mjs".into())));
        assert_eq!(launcher("@echo off"), None);
        assert_eq!(talks(Path::new("Z:\\nao\\existe")), None);
    }
    /// Lê o T3 Code deste computador e só conta: nada do que se conversou aparece.
    #[test]
    #[ignore]
    fn t3_de_verdade() {
        let t = std::time::Instant::now();
        let v = talks(&home()).expect("não abriu");
        println!("{} conversas em {:?}: {} do Claude", v.len(), t.elapsed(), v.iter().filter(|t| t.brain == Brain::Claude).count());
        println!("pastas que existem: {}", v.iter().filter(|t| Path::new(&t.folder).is_dir()).count());
        let t = std::time::Instant::now();
        println!("{} mensagens em {:?}", v.iter().map(|t| said(&home(), &t.id, "").len()).sum::<usize>(), t.elapsed());
    }
}
