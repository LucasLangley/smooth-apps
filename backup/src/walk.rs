//! O que há numa pasta, inteiro. Só lê, e diz também o que não conseguiu ler: o que não se viu não
//! pode passar por apagado.
use crate::names::{fits, key};
use std::collections::{BTreeMap, HashSet};
use std::io;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// Só existe na nuvem: abrir o arquivo o baixaria. OFFLINE, RECALL_ON_OPEN e RECALL_ON_DATA_ACCESS.
pub const AWAY: u32 = 0x1000 | 0x40000 | 0x400000;
/// Numa pasta, só RECALL_ON_OPEN quer dizer que ela não está aqui; as outras podem ter arquivos locais dentro.
const AWAY_DIR: u32 = 0x40000;
/// Restos nossos e pastas do próprio Windows na raiz de um disco: nunca entram.
const NEVER: [&str; 3] = ["$recycle.bin", "system volume information", "~smooth-*.parcial"];

#[derive(Clone, Debug)]
pub struct File {
    /// A partir da pasta escolhida.
    pub rel: PathBuf,
    pub size: u64,
    /// Como o Windows guarda: centenas de nanossegundos desde 1601.
    pub time: u64,
}
#[derive(Default)]
pub struct Tree {
    pub files: BTreeMap<String, File>,
    pub dirs: BTreeMap<String, PathBuf>,
    /// O que existe e não foi olhado por dentro: links, nuvem, excluídos, pastas fechadas.
    pub blind: HashSet<String>,
    pub denied: Vec<(PathBuf, io::Error)>,
    /// Nomes iguais a não ser pelas maiúsculas: no destino só cabe um.
    pub twins: Vec<PathBuf>,
    pub cloud: u64,
    pub links: u64,
    pub bytes: u64,
}
impl Tree {
    /// Este caminho, ou uma pasta acima dele, não foi olhado.
    pub fn hides(&self, k: &str) -> bool {
        !self.blind.is_empty() && (self.blind.contains(k) || k.match_indices('\\').any(|(i, _)| self.blind.contains(&k[..i])))
    }
}
pub fn halted() -> io::Error {
    io::ErrorKind::Interrupted.into()
}
/// Erro só quando a própria `root` não se deixa ler.
pub fn walk(root: &Path, skip: &[String], stop: &AtomicBool) -> io::Result<Tree> {
    let mut t = Tree::default();
    let mut todo = vec![PathBuf::new()];
    while let Some(up) = todo.pop() {
        if let Err(e) = read(root, &up, skip, stop, &mut t, &mut todo) {
            if up.as_os_str().is_empty() || e.kind() == io::ErrorKind::Interrupted {
                return Err(e);
            }
            t.blind.insert(key(&up));
            t.denied.push((up, e));
        }
    }
    Ok(t)
}
fn read(root: &Path, up: &Path, skip: &[String], stop: &AtomicBool, t: &mut Tree, todo: &mut Vec<PathBuf>) -> io::Result<()> {
    for e in std::fs::read_dir(if up.as_os_str().is_empty() { root.to_path_buf() } else { root.join(up) })? {
        if stop.load(Ordering::Relaxed) {
            return Err(halted());
        }
        // Um erro no meio da lista deixa a pasta toda como não lida: ninguém sabe o que faltou.
        let e = e?;
        let rel = up.join(e.file_name());
        let k = key(&rel);
        let name = key(Path::new(&e.file_name()));
        if NEVER.iter().any(|p| fits(p, &name)) || skip.iter().any(|p| fits(p, &name)) {
            t.blind.insert(k);
            continue;
        }
        let m = e.metadata()?;
        if m.file_type().is_symlink() {
            t.links += 1;
            t.blind.insert(k);
        } else if m.file_attributes() & if m.is_dir() { AWAY_DIR } else { AWAY } != 0 {
            t.cloud += 1;
            t.blind.insert(k);
        } else if t.files.contains_key(&k) || t.dirs.contains_key(&k) {
            t.twins.push(rel);
        } else if m.is_dir() {
            t.dirs.insert(k, rel.clone());
            todo.push(rel);
        } else {
            t.bytes += m.file_size();
            t.files.insert(k, File { rel, size: m.file_size(), time: m.last_write_time() });
        }
    }
    Ok(())
}
