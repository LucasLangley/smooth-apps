//! O que tocar: achar os arquivos, ler quem canta e a capa, e as legendas.
use smooth_base::files::{self, Entry, Sort};
use smooth_base::pic::Image;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use windows::core::*;
use windows::Storage::FileProperties::{ThumbnailMode, ThumbnailType};
use windows::Storage::StorageFile;
use windows::Storage::Streams::DataReader;

pub const MUSIC: [&str; 10] = ["mp3", "m4a", "aac", "flac", "wav", "wma", "ogg", "opus", "aif", "aiff"];
pub const VIDEO: [&str; 13] = ["mp4", "m4v", "mkv", "avi", "mov", "wmv", "webm", "mpg", "mpeg", "ts", "m2ts", "3gp", "flv"];

pub fn ext(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}
pub fn is_video(p: &Path) -> bool {
    VIDEO.contains(&ext(p).as_str())
}
pub fn plays(p: &Path) -> bool {
    is_video(p) || MUSIC.contains(&ext(p).as_str())
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Track {
    pub path: PathBuf,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub secs: f64,
}
impl Track {
    pub fn new(p: PathBuf) -> Track {
        Track { title: p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(), path: p, ..Default::default() }
    }
}
fn folder(p: &Path, deep: u32, out: &mut Vec<PathBuf>) {
    let mut v = files::list(p).unwrap_or_default();
    files::sort(&mut v, Sort::Name, false);
    // Primeiro o que está aqui, depois as subpastas.
    out.extend(v.iter().filter(|e| !e.dir && plays(&e.path)).map(|e: &Entry| e.path.clone()));
    if deep > 0 {
        for d in v.into_iter().filter(|e| e.dir && !e.name.starts_with('.')) {
            if out.len() > 5000 {
                return;
            }
            folder(&d.path, deep - 1, out);
        }
    }
}
/// Transforma o que a pessoa abriu numa lista, e diz por onde começar. Um arquivo só traz os
/// vizinhos do mesmo tipo.
pub fn gather(all: &[PathBuf]) -> (Vec<Track>, usize) {
    let mut v = vec![];
    if let [p] = all {
        if p.is_file() {
            if !plays(p) {
                return (vec![], 0);
            }
            if let Some(d) = p.parent() {
                folder(d, 0, &mut v);
                v.retain(|q| is_video(q) == is_video(p));
            }
            let at = v.iter().position(|q| q.file_name() == p.file_name());
            if at.is_none() {
                v = vec![p.clone()];
            }
            return (v.into_iter().map(Track::new).collect(), at.unwrap_or(0));
        }
    }
    for p in all {
        if p.is_dir() { folder(p, 6, &mut v) } else if plays(p) { v.push(p.clone()) }
    }
    (v.into_iter().map(Track::new).collect(), 0)
}

pub enum Found {
    Info(u32, usize, Track),
    Cover(PathBuf, Option<Image>),
}
fn info(p: &Path) -> Result<Track> {
    let f = StorageFile::GetFileFromPathAsync(&HSTRING::from(p))?.join()?;
    let mut t = Track::new(p.to_path_buf());
    let (title, artist, secs) = if is_video(p) {
        let m = f.Properties()?.GetVideoPropertiesAsync()?.join()?;
        (m.Title()?, HSTRING::new(), m.Duration()?)
    } else {
        let m = f.Properties()?.GetMusicPropertiesAsync()?.join()?;
        t.album = m.Album()?.to_string_lossy();
        let a = m.Artist()?;
        (m.Title()?, if a.is_empty() { m.AlbumArtist()? } else { a }, m.Duration()?)
    };
    if !title.to_string_lossy().trim().is_empty() {
        t.title = title.to_string_lossy();
    }
    t.artist = artist.to_string_lossy();
    t.secs = secs.Duration as f64 / 1e7;
    Ok(t)
}
/// Lê os dados de cada um numa thread só; `live` muda quando a lista é outra.
pub fn study(all: Vec<PathBuf>, id: u32, live: Arc<AtomicU32>, tx: Sender<Found>, bell: impl Fn() + Send + 'static) {
    std::thread::spawn(move || {
        for (i, p) in all.into_iter().enumerate() {
            if live.load(Ordering::Relaxed) != id {
                return;
            }
            if let Ok(t) = info(&p) {
                if tx.send(Found::Info(id, i, t)).is_err() {
                    return;
                }
                if i % 12 == 0 {
                    bell();
                }
            }
        }
        bell();
    });
}
pub fn cover(p: PathBuf, tx: Sender<Found>, bell: impl Fn() + Send + 'static) {
    std::thread::spawn(move || {
        let go = || -> Result<Option<Image>> {
            let f = StorageFile::GetFileFromPathAsync(&HSTRING::from(p.as_path()))?.join()?;
            let t = f.GetThumbnailAsyncOverloadDefaultOptions(ThumbnailMode::MusicView, 600)?.join()?;
            // Sem capa, o Windows devolve o desenho do programa.
            if t.Type()? != ThumbnailType::Image {
                return Ok(None);
            }
            let n = t.Size()? as u32;
            let r = DataReader::CreateDataReader(&t.GetInputStreamAt(0)?)?;
            r.LoadAsync(n)?.join()?;
            let mut b = vec![0; n as usize];
            r.ReadBytes(&mut b)?;
            Ok(Image::read(&b).ok())
        };
        let c = go().ok().flatten();
        let _ = tx.send(Found::Cover(p, c));
        bell();
    });
}

pub struct Line {
    pub from: f64,
    pub to: f64,
    pub text: String,
}
/// Legendas de um `.srt` (ou `.vtt`) com o mesmo nome do vídeo.
pub fn subtitles(p: &Path) -> Vec<Line> {
    ["srt", "vtt"].iter().find_map(|e| std::fs::read(p.with_extension(e)).ok()).map(|b| read_srt(&decode(&b))).unwrap_or_default()
}
fn decode(b: &[u8]) -> String {
    match b {
        [0xff, 0xfe, r @ ..] => String::from_utf16_lossy(&r.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()),
        // Muita legenda em português ainda é do tempo do Windows-1252.
        _ => String::from_utf8(b.to_vec()).unwrap_or_else(|_| b.iter().map(|c| *c as char).collect()),
    }
}
fn clock(s: &str) -> Option<f64> {
    let s = s.trim().split_whitespace().next()?.replace(',', ".");
    s.split(':').try_fold(0.0, |a, p| Some(a * 60.0 + p.parse::<f64>().ok()?))
}
pub fn read_srt(s: &str) -> Vec<Line> {
    let s = s.replace("\r\n", "\n");
    let mut v = vec![];
    for block in s.split("\n\n") {
        let mut l = block.lines().skip_while(|l| !l.contains("-->"));
        let Some((a, b)) = l.next().and_then(|t| t.split_once("-->")) else { continue };
        let (Some(from), Some(to)) = (clock(a), clock(b)) else { continue };
        let mut text = String::new();
        let mut tag = false;
        for c in l.collect::<Vec<_>>().join("\n").chars() {
            match c {
                '<' | '{' => tag = true,
                '>' | '}' if tag => tag = false,
                _ if !tag => text.push(c),
                _ => {}
            }
        }
        if !text.trim().is_empty() {
            v.push(Line { from, to, text: text.trim().into() });
        }
    }
    v
}

/// Uma ordem qualquer que começa em `first`.
pub fn shuffled(n: usize, first: usize, seed: u64) -> Vec<usize> {
    let mut v: Vec<usize> = (0..n).filter(|i| *i != first).collect();
    let mut s = seed | 1;
    for i in (1..v.len()).rev() {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        v.swap(i, (s % (i as u64 + 1)) as usize);
    }
    if first < n {
        v.insert(0, first);
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn le_legendas() {
        let v = read_srt("1\r\n00:00:01,500 --> 00:00:03,000\r\n<i>Olá</i>, você\r\nde novo\r\n\r\n2\r\n01:00:00,000 --> 01:00:02,250 X1:10\r\n{\\an8}Fim\r\n");
        assert_eq!(v.len(), 2);
        assert_eq!((v[0].from, v[0].to, v[0].text.as_str()), (1.5, 3.0, "Olá, você\nde novo"));
        assert_eq!((v[1].from, v[1].text.as_str()), (3600.0, "Fim"));
        assert_eq!(decode(&[b'v', 0xea]), "vê");
    }
    #[test]
    fn embaralha_sem_perder_nenhum() {
        let mut v = shuffled(50, 7, 12345);
        assert_eq!(v[0], 7);
        assert_ne!(v[1..5], [0, 1, 2, 3]);
        v.sort();
        assert_eq!(v, (0..50).collect::<Vec<_>>());
        assert!(shuffled(0, 0, 1).is_empty());
    }
    #[test]
    fn um_arquivo_traz_os_vizinhos() {
        let d = std::env::temp_dir().join(format!("smooth-play-{}", std::process::id()));
        std::fs::create_dir_all(d.join("mais")).unwrap();
        for n in ["faixa 10.mp3", "faixa 2.mp3", "filme.mp4", "nota.txt", "mais/faixa 3.flac"] {
            std::fs::write(d.join(n), b"").unwrap();
        }
        let (v, at) = gather(&[d.join("faixa 10.mp3")]);
        assert_eq!((v.iter().map(|t| t.title.as_str()).collect::<Vec<_>>(), at), (vec!["faixa 2", "faixa 10"], 1));
        assert_eq!(gather(&[d.clone()]).0.len(), 4);
        assert!(gather(&[d.join("nota.txt")]).0.is_empty());
        std::fs::remove_dir_all(d).unwrap();
    }
}
