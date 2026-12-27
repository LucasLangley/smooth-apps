//! O arquivo da agenda. É um .vcf comum, que outro programa abre; o de antes de abrir fica ao lado,
//! e um que não se entende é posto à parte, nunca trocado por outro.
use crate::card::{self, Card};
use smooth_base::lock;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

/// Quantos dias um contato apagado fica na lixeira.
pub const STAY: i64 = 30;

#[derive(Debug, PartialEq)]
pub enum How {
    Good,
    /// Estava estragado e foi posto à parte; `true` se a cópia de antes serviu.
    Broken(bool),
    /// Está lá e não deu para ler, nem para pôr à parte: nada pode ser gravado.
    Shut,
}
pub fn file(dir: &Path) -> PathBuf {
    dir.join("contatos.vcf")
}
fn before(dir: &Path) -> PathBuf {
    dir.join("contatos.antes.vcf")
}
/// Quem não tem número ganha um, e dois não ficam com o mesmo.
fn settle(v: Vec<Card>, today: i64) -> Vec<Rc<Card>> {
    let mut seen = std::collections::HashSet::new();
    v.into_iter()
        .filter(|c| c.gone.is_none_or(|d| today - d < STAY))
        .map(|mut c| {
            if c.id.is_empty() || !seen.insert(c.id.clone()) {
                c.id = card::fresh_id();
                seen.insert(c.id.clone());
            }
            Rc::new(c)
        })
        .collect()
}
pub fn load(dir: &Path, today: i64) -> (Vec<Rc<Card>>, How) {
    let f = file(dir);
    let mut tries = 0;
    let b = loop {
        match std::fs::read(&f) {
            Ok(b) => break b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (vec![], How::Good),
            // Um antivírus ou uma cópia de segurança solta logo.
            Err(_) if tries < 15 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(_) => return (vec![], How::Shut),
        }
    };
    let whole = |b: &[u8]| std::str::from_utf8(b).is_ok().then(|| card::read(b)).filter(|r| r.1).map(|r| r.0);
    if let Some(v) = whole(&b) {
        if !v.is_empty() {
            let _ = std::fs::copy(&f, before(dir));
        }
        return (settle(v, today), How::Good);
    }
    let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
    if std::fs::rename(&f, dir.join(format!("contatos.ilegivel-{n}.vcf"))).is_err() {
        return (vec![], How::Shut);
    }
    // Sem a cópia, fica o que se conseguiu entender do estragado.
    let old = std::fs::read(before(dir)).ok().and_then(|b| whole(&b));
    let ok = old.is_some();
    (settle(old.unwrap_or_else(|| card::read(&b).0), today), How::Broken(ok))
}
pub fn save(dir: &Path, v: &[Rc<Card>]) -> bool {
    lock::swap(&file(dir), card::write(v, true).as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn temp(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("smooth-people-{n}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    fn names(d: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(d).unwrap().flatten().map(|f| f.file_name().to_string_lossy().chars().take(13).collect()).collect();
        v.sort();
        v
    }
    fn one(name: &str) -> Rc<Card> {
        Rc::new(Card { id: name.into(), full: name.into(), name: ["", name, "", "", ""].map(String::from), ..Default::default() })
    }
    #[test]
    fn vai_e_volta() {
        let d = temp("ida");
        assert_eq!(load(&d, 0), (vec![], How::Good));
        let v = vec![one("Ana"), one("Bia")];
        assert!(save(&d, &v));
        assert_eq!(load(&d, 0), (v.clone(), How::Good));
        assert_eq!(names(&d), ["contatos.ante", "contatos.vcf"]);
        // Trinta dias depois de apagado, some de vez.
        let gone = Rc::new(Card { gone: Some(20_000), ..(*one("Caio")).clone() });
        assert!(save(&d, &[one("Ana"), gone]));
        assert_eq!(load(&d, 20_029).0.len(), 2);
        assert_eq!(load(&d, 20_030).0.len(), 1);
        // Dois com o mesmo número, ou sem nenhum, ficam diferentes.
        std::fs::write(file(&d), "BEGIN:VCARD\nUID:x\nFN:A\nEND:VCARD\nBEGIN:VCARD\nUID:x\nFN:B\nEND:VCARD\nBEGIN:VCARD\nFN:C\nEND:VCARD\n").unwrap();
        let v = load(&d, 0).0;
        assert!(v.len() == 3 && v[0].id != v[1].id && !v[2].id.is_empty());
        std::fs::remove_dir_all(&d).unwrap();
    }
    #[test]
    fn o_que_nao_se_entende_fica() {
        let d = temp("ruim");
        std::fs::write(file(&d), b"isto n\xe3o \xe9 uma agenda").unwrap();
        assert_eq!(load(&d, 0), (vec![], How::Broken(false)));
        assert_eq!(names(&d), ["contatos.ileg"]);
        assert!(save(&d, &[one("Ana"), one("Bia")]));
        assert_eq!(load(&d, 0).1, How::Good);
        // Cortado no meio: volta a cópia de antes, e o cortado fica guardado.
        std::fs::write(file(&d), "BEGIN:VCARD\r\nFN:Ana\r\nEND:VCARD\r\nBEGIN:VCARD\r\nFN:B").unwrap();
        let (v, how) = load(&d, 0);
        assert_eq!((v.len(), how), (2, How::Broken(true)));
        assert_eq!(names(&d), ["contatos.ante", "contatos.ileg", "contatos.ileg"]);
        // Preso por outro programa: nem se lê, nem se grava por cima.
        assert!(save(&d, &v));
        use std::os::windows::fs::OpenOptionsExt;
        let held = std::fs::File::options().read(true).share_mode(0).open(file(&d)).unwrap();
        assert_eq!(load(&d, 0), (vec![], How::Shut));
        drop(held);
        assert_eq!(load(&d, 0).0.len(), 2);
        std::fs::remove_dir_all(&d).unwrap();
    }
}
