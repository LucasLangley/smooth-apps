//! O rascunho: o que ainda não foi salvo fica guardado ao lado, e volta depois de uma queda.
use crate::form::{Enc, Form, Stamp};
use crate::model::Text;
use crate::{docx, form};
use smooth_base::lock::{self, Open, Pack};
use std::fs::File;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const VERSION: u32 = 1;
const DELETE_ON_CLOSE: u32 = 0x0400_0000;

/// O que se sabe do arquivo além do texto.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub path: Option<PathBuf>,
    pub form: Form,
    pub lost: u32,
    pub stamp: Stamp,
}
/// O lugar do rascunho desta janela. Enquanto ela vive, uma trava ao lado diz que tem dono.
pub struct Den {
    file: PathBuf,
    /// Sobe quando o rascunho deixa de valer: o que ainda estiver sendo escrito não aparece depois.
    turn: Arc<Mutex<u64>>,
    _hold: Option<File>,
}
impl Den {
    pub fn new(dir: &Path) -> Den {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis();
        let file = dir.join(format!("{}-{now}.rascunho", std::process::id()));
        let _ = std::fs::create_dir_all(dir);
        let hold = File::options().write(true).create(true).truncate(false).share_mode(0).custom_flags(DELETE_ON_CLOSE).open(file.with_extension("trava")).ok();
        Den { file, turn: Default::default(), _hold: hold }
    }
    pub fn drop_file(&self) {
        let mut n = self.turn.lock().unwrap_or_else(|e| e.into_inner());
        *n += 1;
        let _ = std::fs::remove_file(&self.file);
    }
    pub fn writer(&self) -> Writer {
        Writer { file: self.file.clone(), turn: self.turn.clone(), at: *self.turn.lock().unwrap_or_else(|e| e.into_inner()) }
    }
}
/// Escreve um rascunho de outra thread, se ele ainda valer quando ficar pronto.
pub struct Writer {
    file: PathBuf,
    turn: Arc<Mutex<u64>>,
    at: u64,
}
impl Writer {
    pub fn write(&self, t: &Text, n: &Note) -> bool {
        let Some(b) = pack(t, n) else { return false };
        let now = self.turn.lock().unwrap_or_else(|e| e.into_inner());
        *now == self.at && lock::swap(&self.file, &b)
    }
}
fn pack(t: &Text, n: &Note) -> Option<Vec<u8>> {
    let b = docx::write(t)?;
    let (kind, enc, lf) = match n.form {
        Form::Docx => (0, 0, 0),
        Form::Rtf => (1, 0, 0),
        Form::Txt(e, lf) => (2, e as u32, lf as u32),
        Form::Html => (3, 0, 0),
    };
    let time = |s: SystemTime| s.duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos().to_le_bytes();
    let mut k = Pack::default();
    k.num(VERSION).put(n.path.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default());
    k.num(kind).num(enc).num(lf).num(n.lost);
    match n.stamp {
        Some((t, len)) => k.put(time(t)).put(len.to_le_bytes()),
        None => k.put([]).put([]),
    };
    k.num(t.about.len() as u32);
    for a in &t.about {
        k.put(&a.0).put(&a.1);
    }
    k.put(b);
    Some(k.0)
}
pub fn read(p: &Path) -> Option<(Text, Note)> {
    if std::fs::metadata(p).ok()?.len() > form::MOST * 2 {
        return None;
    }
    let b = std::fs::read(p).ok()?;
    let mut o = Open(&b);
    if o.num()? != VERSION {
        return None;
    }
    let path = Some(o.str()?).filter(|s| !s.is_empty()).map(PathBuf::from);
    let (kind, enc, lf, lost) = (o.num()?, o.num()?, o.num()?, o.num()?);
    let enc = [Enc::Utf8, Enc::Bom, Enc::Le, Enc::Be, Enc::Ansi].into_iter().find(|e| *e as u32 == enc)?;
    let form = match kind {
        0 => Form::Docx,
        1 => Form::Rtf,
        2 => Form::Txt(enc, lf == 1),
        _ => Form::Html,
    };
    let (t, len) = (o.take()?, o.take()?);
    let stamp = match (t.try_into(), len.try_into()) {
        (Ok(t), Ok(len)) => {
            let n = u128::from_le_bytes(t);
            Some((UNIX_EPOCH + Duration::new((n / 1_000_000_000) as u64, (n % 1_000_000_000) as u32), u64::from_le_bytes(len)))
        }
        _ => None,
    };
    let mut about = vec![];
    for _ in 0..o.num()?.min(100) {
        about.push((o.str()?, o.take()?.to_vec()));
    }
    let (mut text, _) = docx::read(o.take()?).ok()?;
    text.about = about;
    Some((text, Note { path, form, lost, stamp }))
}
/// Rascunhos sem dono, do mais novo ao mais velho: a janela deles caiu.
pub fn orphans(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<(SystemTime, PathBuf)> = std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|e| {
        let p = e.path();
        if p.extension()? != "rascunho" {
            return None;
        }
        let hold = p.with_extension("trava");
        // Com dono, o Windows não deixa apagar a trava.
        (!hold.exists() || std::fs::remove_file(&hold).is_ok()).then_some((e.metadata().ok()?.modified().ok()?, p))
    }).collect();
    v.sort_by(|a, b| b.cmp(a));
    v.into_iter().map(|x| x.1).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn volta_depois_da_queda() {
        let d = std::env::temp_dir().join(format!("smooth-write-rascunho-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let den = Den::new(&d);
        let mut t = crate::sample::text();
        t.about = vec![("info".into(), b"{\\info{\\title x}}".to_vec())];
        let n = Note { path: Some("C:\\nao existe\\carta.rtf".into()), form: Form::Rtf, lost: 5, stamp: Some((UNIX_EPOCH + Duration::from_nanos(1_700_000_000_123_456_700), 42)) };
        let late = den.writer();
        assert!(late.write(&t, &n));
        den.drop_file();
        // O que já não vale não volta a aparecer.
        assert!(!late.write(&t, &n) && !den.file.exists());
        assert!(den.writer().write(&t, &n));
        let (u, m) = read(&den.file).unwrap();
        assert_eq!(m, n);
        assert!(u.about == t.about && u.paras.iter().zip(&t.paras).all(|(a, b)| a.text == b.text && a.fmt == b.fmt));
        // Com a janela viva, não é de ninguém mais; sem ela, aparece.
        assert!(orphans(&d).is_empty());
        let f = den.file.clone();
        drop(den);
        assert_eq!(orphans(&d), [f.clone()]);
        let b = std::fs::read(&f).unwrap();
        for n in [0, 3, 40, b.len() / 2] {
            std::fs::write(&f, &b[..n]).unwrap();
            assert!(read(&f).is_none());
        }
        std::fs::remove_dir_all(&d).unwrap();
    }
}
