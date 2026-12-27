//! Lê, fora da thread da janela, o que dá para mostrar de um arquivo.
use smooth_base::tr;
use crate::list;
use crate::sheet::{Bad, Sheets};
use crate::{doc, read};
use smooth_base::files::{self, Entry};
use smooth_base::pic::Image;
use std::io::Read;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;

pub enum Thing {
    /// O tamanho verdadeiro e a imagem já no tamanho da tela.
    Photo((u32, u32), Image),
    Pages(Vec<(f32, f32)>),
    /// As linhas, e se o arquivo continua depois delas.
    Text(Vec<String>, bool),
    Film,
    Sound,
    /// Nome, se é pasta, tamanho. E quantos há ao todo.
    List(Vec<(String, bool, u64)>, usize),
    /// Só o ícone e o que se sabe; o texto diz por que não há mais.
    Plain(String),
}
pub enum Said {
    Thing(u64, Entry, Thing),
    Page(u64, usize, Image),
    Gone(u64, PathBuf),
}
pub enum Ask {
    Open(u64, PathBuf, (u32, u32)),
    Page(u64, usize, u32),
}
/// Do texto, só o começo: ninguém lê um registro de 2 GB numa prévia.
const MOST_TEXT: u64 = 512 << 10;
const MOST_LINES: usize = 6000;
/// Letras por linha.
const WIDE: usize = 124;
const MOST_PDF: u64 = 400 << 20;
const MOST_ITEMS: usize = 500;

/// Se os bytes parecem texto, e não outra coisa com nome qualquer.
pub fn textual(b: &[u8]) -> bool {
    if b.starts_with(&[0xFF, 0xFE]) || b.starts_with(&[0xFE, 0xFF]) {
        return true;
    }
    let odd = b.iter().filter(|c| **c < 32 && !matches!(**c, b'\t' | b'\n' | b'\r' | 12 | 27)).count();
    !b.contains(&0) && odd * 50 <= b.len()
}
/// Uma linha longa vira várias, de preferência entre palavras.
fn fold(l: &str) -> Vec<String> {
    let c: Vec<char> = l.chars().collect();
    let (mut out, mut at) = (vec![], 0);
    while c.len() - at > WIDE {
        let end = (at + WIDE / 2..=at + WIDE).rev().find(|i| c[*i] == ' ').unwrap_or(at + WIDE);
        out.push(c[at..end].iter().collect());
        at = end + (c[end] == ' ') as usize;
    }
    out.push(c[at..].iter().collect());
    out
}
pub fn text(b: &[u8], more: bool) -> (Vec<String>, bool) {
    // O corte pode cair no meio de uma letra.
    let b = if more { b.iter().rposition(|c| *c == b'\n').map_or(b, |i| &b[..i]) } else { b };
    let (s, _) = doc::decode(b);
    let clean = |l: &str| l.chars().map(|c| if c.is_control() && c != '\t' { ' ' } else { c }).collect::<String>().replace('\t', "    ");
    let mut v: Vec<String> = s.lines().flat_map(|l| fold(&clean(l))).take(MOST_LINES + 1).collect();
    let cut = v.len() > MOST_LINES;
    v.truncate(MOST_LINES);
    (v, more || cut)
}
fn look(e: &Entry, room: (u32, u32), pdf: &mut Option<Sheets>) -> Thing {
    let plain = |s: &str| Thing::Plain(s.into());
    if e.dir {
        let v = files::list(&e.path).unwrap_or_default();
        let n = v.len();
        return if n == 0 { plain(tr!("Pasta vazia")) } else { Thing::List(v.into_iter().take(MOST_ITEMS).map(|e| (e.shown().to_string(), e.dir, e.size)).collect(), n) };
    }
    // Abrir faria o Windows baixar o arquivo inteiro.
    if e.cloud {
        return plain(tr!("Está só na nuvem. Abra para baixar."));
    }
    let x = e.ext();
    if e.photo() {
        if let Ok(p) = read::read(&e.path, read::Want::Fit(room.0, room.1)) {
            return Thing::Photo((p.w, p.h), Image { w: p.px.w, h: p.px.h, px: p.px.bgra });
        }
    }
    if list::plays(&e.path) {
        return if list::is_video(&e.path) { Thing::Film } else { Thing::Sound };
    }
    if x == "pdf" && e.size <= MOST_PDF {
        return match std::fs::read(&e.path).ok().map(|b| Sheets::open(&b, "")) {
            Some(Ok(s)) => {
                let v = s.sizes();
                *pdf = Some(s);
                Thing::Pages(v)
            }
            Some(Err(Bad::Locked)) => plain(tr!("Este PDF pede senha")),
            _ => plain(tr!("Não consegui ler este PDF")),
        };
    }
    if smooth_zip::known(&e.path) {
        match smooth_zip::Archive::open(&e.path) {
            Ok(a) => {
                let n = a.items.iter().filter(|i| !i.dir).count();
                return Thing::List(a.items.iter().filter(|i| !i.dir).take(MOST_ITEMS).map(|i| (i.name.replace('/', " › "), false, i.size)).collect(), n);
            }
            Err(x) if x.kind() == std::io::ErrorKind::PermissionDenied && x.to_string() == smooth_zip::NO_KEY => return plain(tr!("Este arquivo pede a senha até para mostrar o que tem dentro")),
            Err(x) if x.to_string() == smooth_zip::MISSING => return plain(tr!("Falta um pedaço deste arquivo nesta pasta")),
            Err(_) => {}
        }
    }
    let mut b = vec![];
    if let Ok(f) = std::fs::File::open(&e.path) {
        let _ = f.take(MOST_TEXT).read_to_end(&mut b);
        if !b.is_empty() && textual(&b) {
            let (v, cut) = text(&b, b.len() as u64 >= MOST_TEXT);
            return Thing::Text(v, cut);
        }
    }
    plain(if e.size == 0 { tr!("Arquivo vazio") } else { "" })
}

/// Trabalha até o canal fechar. `now` diz qual pedido ainda interessa.
pub fn work(rx: Receiver<Ask>, tx: Sender<Said>, now: Arc<AtomicU64>, bell: impl Fn()) {
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
    }
    let mut pdf = None;
    while let Ok(a) = rx.recv() {
        let live = |id: u64| now.load(Ordering::SeqCst) == id;
        match a {
            Ask::Open(id, p, room) if live(id) => {
                pdf = None;
                let said = match files::one(&p) {
                    Some(e) => {
                        let t = look(&e, room, &mut pdf);
                        Said::Thing(id, e, t)
                    }
                    None => Said::Gone(id, p),
                };
                let _ = tx.send(said);
            }
            Ask::Page(id, i, wide) if live(id) => {
                if let Some(Ok(m)) = pdf.as_ref().map(|s: &Sheets| s.draw(i, wide, false)) {
                    let _ = tx.send(Said::Page(id, i, m));
                }
            }
            _ => continue,
        }
        bell();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sabe_o_que_e_texto() {
        assert!(textual("Olá, mundo\n\tcom acento".as_bytes()) && textual(b"\xFF\xFEa\0b\0"));
        assert!(!textual(b"MZ\x90\0\x03\0\0\0") && !textual(&[1, 2, 3, 4, 5, 6, 7, 8]));
    }
    #[test]
    fn corta_sem_partir_letra() {
        assert_eq!(text("um\ndois á".as_bytes(), false), (vec!["um".into(), "dois á".into()], false));
        let b = "um\ndois á".as_bytes();
        assert_eq!(text(&b[..b.len() - 1], true), (vec!["um".into()], true));
        assert_eq!(text(b"a\tb\x1bc", false).0, ["a    b c"]);
        let l = "palavra ".repeat(40);
        let v = fold(l.trim_end());
        assert!(v.len() == 3 && v.iter().all(|l| l.chars().count() <= WIDE && l.ends_with("palavra")));
        assert_eq!(fold(&"á".repeat(WIDE + 1)).len(), 2);
        let long = "x\n".repeat(MOST_LINES + 5);
        assert_eq!((text(long.as_bytes(), false).0.len(), text(long.as_bytes(), false).1), (MOST_LINES, true));
    }
}
