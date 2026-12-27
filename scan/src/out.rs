//! O que vai para o disco: o PDF, as imagens numeradas, e o jeito de gravar sem estragar o que já existe.
#[cfg(test)]
use crate::paper::west;
pub use crate::paper::{jpeg, Pdf};
use smooth_base::ops;
use smooth_base::tr;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH};

/// Escreve na imagem quantos pontos por polegada ela tem, para sair do tamanho certo na impressora.
pub fn stamp(mut b: Vec<u8>, dpi: f32) -> Vec<u8> {
    if b.starts_with(&[0xff, 0xd8, 0xff, 0xe0]) && b.get(6..11) == Some(b"JFIF\0") && b.len() > 18 {
        let d = (dpi.round() as u16).max(1).to_be_bytes();
        b[13] = 1;
        b[14..18].copy_from_slice(&[d[0], d[1], d[0], d[1]]);
    } else if b.starts_with(b"\x89PNG") && b.len() > 33 {
        // Em pontos por metro, logo depois do cabeçalho; o que já houver sai.
        let d = ((dpi / 0.0254).round() as u32).to_be_bytes();
        let mut c = b"pHYs".to_vec();
        [&d[..], &d[..], &[1]].iter().for_each(|x| c.extend(*x));
        let sum = !c.iter().fold(!0u32, |a, v| (0..8).fold(a ^ *v as u32, |a, _| if a & 1 == 1 { a >> 1 ^ 0xedb8_8320 } else { a >> 1 }));
        let mut n = 9u32.to_be_bytes().to_vec();
        n.extend(c);
        n.extend(sum.to_be_bytes());
        let mut i = 33;
        while let Some(h) = b.get(i..i + 8) {
            let (len, kind) = (u32::from_be_bytes([h[0], h[1], h[2], h[3]]) as usize + 12, h[4..8].to_vec());
            if kind == b"pHYs" {
                b.drain(i..(i + len).min(b.len()));
            } else if kind == b"IDAT" {
                break;
            } else {
                i += len;
            }
        }
        b.splice(33..33, n);
    }
    b
}

/// Nomes para `n` imagens, que nenhum arquivo da pasta tem: "Ata 01.jpg", "Ata 02.jpg"… Se algum já existe, muda o
/// grupo todo: "Ata (2) 01.jpg".
pub fn names(dir: &Path, stem: &str, ext: &str, n: usize) -> Vec<PathBuf> {
    if n == 1 {
        return vec![ops::free(dir, stem, &format!(".{ext}"))];
    }
    let wide = n.to_string().len().max(2);
    (1..).map(|g| {
        let stem = if g == 1 { stem.to_string() } else { format!("{stem} ({g})") };
        (1..=n).map(|i| dir.join(format!("{stem} {i:0wide$}.{ext}"))).collect::<Vec<_>>()
    }).find(|v| !v.iter().any(|p| ops::exists(p))).unwrap_or_default()
}
fn why(e: std::io::Error) -> String {
    match e.kind() {
        ErrorKind::PermissionDenied => tr!("O Windows não deixou salvar aí").into(),
        ErrorKind::AlreadyExists => tr!("Já existe um arquivo com esse nome. Escolha outro.").into(),
        ErrorKind::StorageFull => tr!("Não há espaço no disco para salvar").into(),
        _ => tr!("Não foi possível salvar: {}", e),
    }
}
/// Grava ao lado e só então dá o nome certo: nunca fica um arquivo pela metade. Sem `over`, não troca um que exista.
pub fn land(to: &Path, b: &[u8], over: bool) -> std::result::Result<(), String> {
    let name = to.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let new = ops::free(to.parent().unwrap_or(Path::new(".")), &name, ".parte");
    let go = || -> std::io::Result<()> {
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&new)?;
        f.write_all(b)?;
        f.sync_all()?;
        drop(f);
        let how = if over { MOVEFILE_WRITE_THROUGH | MOVEFILE_REPLACE_EXISTING } else { MOVEFILE_WRITE_THROUGH };
        unsafe { MoveFileExW(&HSTRING::from(&*new), &HSTRING::from(to), how) }.map_err(|e| std::io::Error::from_raw_os_error(e.code().0 & 0xffff))
    };
    go().map_err(|e| {
        let _ = std::fs::remove_file(&new);
        why(e)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bed::fake::write;
    use crate::page::points;
    use crate::read::{self, Word};
    use smooth_base::pic::{Format, Image};
    use windows::Data::Pdf::PdfDocument;
    use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream};
    use windows::Win32::Foundation::RECT;
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

    fn com() {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    }
    fn dir(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("smooth-scan-teste-{n}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    fn word(s: &str, x: f32, y: f32, w: f32) -> Word {
        Word { text: s.into(), r: [x, y, w, 0.03] }
    }
    /// O tamanho de cada página, como o leitor do Windows vê, em 1/72 de polegada.
    fn sizes(b: &[u8]) -> Vec<(f32, f32)> {
        let s = InMemoryRandomAccessStream::new().unwrap();
        let w = DataWriter::CreateDataWriter(&s.GetOutputStreamAt(0).unwrap()).unwrap();
        w.WriteBytes(b).unwrap();
        w.StoreAsync().unwrap().join().unwrap();
        w.FlushAsync().unwrap().join().unwrap();
        let d = PdfDocument::LoadFromStreamAsync(&s).unwrap().join().unwrap();
        (0..d.PageCount().unwrap()).map(|i| {
            let p = d.GetPage(i).unwrap();
            let m = InMemoryRandomAccessStream::new().unwrap();
            p.RenderToStreamAsync(&m).unwrap().join().unwrap();
            assert!(m.Size().unwrap() > 100);
            let z = p.Size().unwrap();
            (z.Width * 0.75, z.Height * 0.75)
        }).collect()
    }
    #[test]
    fn pdf_reaberto() {
        com();
        let mut p = Pdf::new("Ata da reunião");
        for (w, h) in [(827, 1169), (1100, 850)] {
            let j = Image::new(w, h, [230, 240, 250, 255]).encode(Format::Jpeg).unwrap();
            assert_eq!(jpeg(&j), Some((w, h, 3)));
            assert!(p.page(&j, points((w, h), 100.0), &vec![vec![word("Reunião", 0.1, 0.1, 0.2), word("às", 0.32, 0.1, 0.05)], vec![word("дом", 0.1, 0.2, 0.1)]]));
        }
        assert!(!p.page(b"nada disso", (10.0, 10.0), &vec![]));
        let b = p.end();
        let v = sizes(&b);
        assert_eq!(v.len(), 2);
        assert!((v[0].0 - 595.44).abs() < 0.6 && (v[0].1 - 841.68).abs() < 0.6, "{v:?}");
        assert!((v[1].0 - 792.0).abs() < 0.6 && (v[1].1 - 612.0).abs() < 0.6, "{v:?}");
        // O texto está lá, com os acentos na tabela do Windows, e o de outro alfabeto com a tradução dele.
        let s = String::from_utf8_lossy(&b);
        assert!(s.contains("(Reuni\\343o ) Tj") && s.contains("(\\340s) Tj") && s.contains("3 Tr"));
        assert!(s.contains("<000100020003> Tj") && s.contains("<0001> <0434>") && s.contains("<0003> <043C>"));
        // Cada linha da tabela aponta para o começo do seu objeto.
        let x = b.windows(5).rposition(|w| w == b"xref\n").unwrap();
        let x = b[..x].windows(5).rposition(|w| w == b"xref\n").unwrap_or(x);
        for (i, l) in String::from_utf8_lossy(&b[x..]).lines().skip(3).take_while(|l| l.ends_with(" n ")).enumerate() {
            let a: usize = l[..10].parse().unwrap();
            assert!(b[a..].starts_with(format!("{} 0 obj", i + 1).as_bytes()));
        }
    }
    #[test]
    fn palavra_no_lugar() {
        let mut p = Pdf::new("");
        let mut s = vec![];
        // Dez por cento da largura, a um quarto do topo.
        p.line(&mut s, &[Word { text: "casa".into(), r: [0.1, 0.2, 0.1, 0.05] }], (600.0, 800.0));
        // Letra de 40 pontos: quatro letras ocupam 96, e a palavra tem 60.
        assert_eq!(String::from_utf8(s).unwrap(), "/F 40.00 Tf 62.50 Tz 1 0 0 1 60.00 600.00 Tm (casa) Tj\n");
        let mut s = vec![];
        p.line(&mut s, &[word("(a\\b)", 0.0, 0.0, 0.1)], (600.0, 800.0));
        assert!(String::from_utf8(s).unwrap().contains("(\\(a\\\\b\\)) Tj"));
        assert_eq!([west('ã'), west('€'), west('ж'), west('“')], [Some(0xe3), Some(0x80), None, Some(0x93)]);
    }
    /// Escreve, lê e confere que a palavra está onde foi escrita. Sem o leitor de texto no Windows, não há o que conferir.
    #[test]
    fn le_com_acentos() {
        com();
        if !read::able() {
            return;
        }
        let i = write(1200, 400, &[(RECT { left: 100, top: 100, right: 1150, bottom: 300 }, 64, false, "Reunião da associação")]);
        let v = read::read(&i).unwrap();
        assert!(!v.is_empty());
        let s = read::plain(&v);
        // Um leitor de outra língua pode errar os acentos, mas acha a palavra.
        assert!(s.starts_with("Reuni"), "{s}");
        let r = v[0][0].r;
        assert!((r[0] - 100.0 / 1200.0).abs() < 0.02 && r[1] > 0.25 && r[1] + r[3] < 0.5, "{r:?}");
    }
    #[test]
    fn imagens_com_a_resolucao() {
        com();
        let i = Image::new(30, 20, [9, 200, 100, 255]);
        for f in [Format::Jpeg, Format::Png] {
            let b = stamp(stamp(i.encode(f).unwrap(), 150.0), 300.0);
            // Relido, diz o que foi escrito por último.
            let s = crate::page::Src::new(crate::bed::Raw { bytes: b, dpi: 0.0 }).unwrap();
            assert!((s.dpi - 300.0).abs() < 0.5, "{f:?} {}", s.dpi);
            assert_eq!((s.w, s.h), (30, 20));
        }
        assert_eq!(stamp(vec![1, 2, 3], 300.0), [1, 2, 3]);
    }
    #[test]
    fn nomes_que_nao_cobrem_outros() {
        let d = dir("nomes");
        let f = |n: usize| names(&d, "Ata", "jpg", n).iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect::<Vec<_>>();
        assert_eq!(f(1), ["Ata.jpg"]);
        assert_eq!(f(3), ["Ata 01.jpg", "Ata 02.jpg", "Ata 03.jpg"]);
        assert_eq!(f(120)[119], "Ata 120.jpg");
        std::fs::write(d.join("Ata 02.jpg"), b"x").unwrap();
        std::fs::write(d.join("Ata.jpg"), b"x").unwrap();
        assert_eq!(f(1), ["Ata (2).jpg"]);
        assert_eq!(f(2), ["Ata (2) 01.jpg", "Ata (2) 02.jpg"]);
        std::fs::remove_dir_all(&d).unwrap();
    }
    #[test]
    fn grava_inteiro_ou_nada() {
        let d = dir("gravar");
        let p = d.join("Ata.pdf");
        land(&p, b"um", false).unwrap();
        // Sem licença não troca, e não deixa sobras.
        assert!(land(&p, b"dois", false).is_err());
        assert_eq!(std::fs::read(&p).unwrap(), b"um");
        land(&p, b"dois", true).unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"dois");
        assert!(land(&d.join("nao/existe.pdf"), b"x", true).is_err());
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1);
        std::fs::remove_dir_all(&d).unwrap();
    }
}
