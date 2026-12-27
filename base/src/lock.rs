//! Arquivos cifrados com a chave desta pessoa no Windows (DPAPI): em outro computador, ou noutro
//! usuário, não abrem. E um jeito simples de guardar pedaços um atrás do outro.
use std::path::Path;
use windows::Win32::Foundation::{LocalFree, HLOCAL};
use windows::Win32::Security::Cryptography::*;

fn blob(b: &[u8]) -> CRYPT_INTEGER_BLOB {
    CRYPT_INTEGER_BLOB { cbData: b.len() as u32, pbData: b.as_ptr() as *mut u8 }
}
fn turn(b: &[u8], salt: &str, shut: bool) -> Option<Vec<u8>> {
    let mut o = CRYPT_INTEGER_BLOB::default();
    let salt = blob(salt.as_bytes());
    unsafe {
        if shut { CryptProtectData(&blob(b), None, Some(&salt), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut o) } else { CryptUnprotectData(&blob(b), None, Some(&salt), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut o) }.ok()?;
        let s = std::slice::from_raw_parts_mut(o.pbData, o.cbData as usize);
        let v = s.to_vec();
        s.fill(0);
        LocalFree(Some(HLOCAL(o.pbData as _)));
        Some(v)
    }
}
/// Grava primeiro ao lado: uma queda de luz no meio não leva o que já havia. O nome do lado é
/// sempre um que não existe, para não passar por cima de outro arquivo da pessoa.
pub fn swap(p: &Path, b: &[u8]) -> bool {
    use std::io::Write;
    let Some(name) = p.file_name() else { return false };
    if !p.parent().is_some_and(|d| std::fs::create_dir_all(d).is_ok()) {
        return false;
    }
    for n in 0..100 {
        let new = p.with_file_name(format!("~{}-{n}.novo", name.to_string_lossy()));
        let mut f = match std::fs::File::options().write(true).create_new(true).open(&new) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => return false,
        };
        let ok = f.write_all(b).and_then(|_| f.sync_all()).is_ok();
        drop(f);
        if ok && std::fs::rename(&new, p).is_ok() {
            return true;
        }
        let _ = std::fs::remove_file(&new);
        return false;
    }
    false
}
/// `salt` é o nome do programa: um não abre os arquivos do outro por engano.
pub fn save(p: &Path, salt: &str, b: &[u8]) -> bool {
    turn(b, salt, true).is_some_and(|b| swap(p, &b))
}
pub fn load(p: &Path, salt: &str) -> Option<Vec<u8>> {
    turn(&std::fs::read(p).ok()?, salt, false)
}
/// Pedaços com o tamanho na frente.
#[derive(Default)]
pub struct Pack(pub Vec<u8>);
impl Pack {
    pub fn put(&mut self, b: impl AsRef<[u8]>) -> &mut Self {
        let b = b.as_ref();
        self.0.extend((b.len() as u32).to_le_bytes());
        self.0.extend(b);
        self
    }
    pub fn num(&mut self, n: u32) -> &mut Self {
        self.put(n.to_le_bytes())
    }
}
pub struct Open<'a>(pub &'a [u8]);
impl<'a> Open<'a> {
    pub fn take(&mut self) -> Option<&'a [u8]> {
        let n = u32::from_le_bytes(self.0.get(..4)?.try_into().ok()?) as usize;
        let b = self.0.get(4..4usize.checked_add(n)?)?;
        self.0 = &self.0[4 + n..];
        Some(b)
    }
    pub fn str(&mut self) -> Option<String> {
        String::from_utf8(self.take()?.to_vec()).ok()
    }
    pub fn num(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take()?.try_into().ok()?))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn grava_sem_passar_por_cima_de_ninguem() {
        let d = std::env::temp_dir().join(format!("smooth-troca-{}", std::process::id()));
        let read = |n: &str| std::fs::read_to_string(d.join(n)).unwrap();
        assert!(super::swap(&d.join("a.txt"), b"um"));
        std::fs::write(d.join("a.novo"), "da pessoa").unwrap();
        std::fs::write(d.join("~a.txt-0.novo"), "de uma queda").unwrap();
        assert!(super::swap(&d.join("a.txt"), b"dois"));
        assert_eq!([read("a.txt"), read("a.novo"), read("~a.txt-0.novo")], ["dois", "da pessoa", "de uma queda"]);
        // Não deu: nada fica no caminho.
        std::fs::create_dir(d.join("pasta")).unwrap();
        assert!(!super::swap(&d.join("pasta"), b"x"));
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 4);
        std::fs::remove_dir_all(d).unwrap();
    }
}
