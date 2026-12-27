//! Os formatos de arquivo: qual é, o que não se entende nele, e como gravar sem estragar o que havia.
use crate::model::{lines, Pic, Text};
use crate::{docx, html, rtf};
use smooth_base::pic::{Format, Image};
use smooth_base::tr;
use std::io::{Error, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Storage::FileSystem::{ReplaceFileW, REPLACEFILE_IGNORE_ACL_ERRORS, REPLACEFILE_IGNORE_MERGE_ERRORS};

/// Mais que isto não se abre.
pub const MOST: u64 = 300 << 20;

/// O que havia no arquivo e não cabe aqui, um bit para cada coisa.
pub mod lost {
    pub const TABLE: u32 = 1;
    pub const HEADER: u32 = 1 << 1;
    pub const COMMENT: u32 = 1 << 2;
    pub const FOOT: u32 = 1 << 3;
    pub const SHAPE: u32 = 1 << 4;
    pub const FIELD: u32 = 1 << 5;
    pub const CHANGES: u32 = 1 << 6;
    pub const STYLE: u32 = 1 << 7;
    pub const SECTION: u32 = 1 << 8;
    pub const TABS: u32 = 1 << 9;
    pub const LETTER: u32 = 1 << 10;
    pub const PARA: u32 = 1 << 11;
    pub const IMAGE: u32 = 1 << 12;
    pub const MATH: u32 = 1 << 13;
    pub const LIST: u32 = 1 << 14;
    pub const MACRO: u32 = 1 << 15;
    pub const PLACE: u32 = 1 << 16;
    pub const OTHER: u32 = 1 << 17;
    pub const RAW: u32 = 1 << 18;
}
pub fn names(l: u32) -> Vec<&'static str> {
    use lost::*;
    let all = [
        (TABLE, tr!("tabelas (o texto fica, sem as células)")),
        (HEADER, tr!("cabeçalhos e rodapés (o texto vai para o fim)")),
        (COMMENT, tr!("comentários (o texto vai para o fim)")),
        (FOOT, tr!("notas de rodapé (o texto vai para o fim)")),
        (SHAPE, tr!("caixas de texto, desenhos e objetos")),
        (FIELD, tr!("campos automáticos, como índice e número de página")),
        (CHANGES, tr!("alterações controladas")),
        (STYLE, tr!("nomes de estilos próprios (a aparência fica)")),
        (SECTION, tr!("colunas e seções")),
        (TABS, tr!("paradas de tabulação")),
        (LETTER, tr!("efeitos de letra, como sobrescrito e versalete")),
        (PARA, tr!("bordas, fundos e regras de parágrafo")),
        (IMAGE, tr!("imagens num formato que não abre aqui, ou cortadas")),
        (MATH, tr!("equações (fica só o texto)")),
        (LIST, tr!("desenhos de marcador e numerações próprias")),
        (MACRO, tr!("macros")),
        (PLACE, tr!("indicadores e links para dentro do texto")),
        (OTHER, tr!("outros dados do programa que o criou")),
        (RAW, tr!("sinais de controle ou fins de linha misturados")),
    ];
    all.iter().filter(|a| l & a.0 != 0).map(|a| a.1).collect()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Enc {
    Utf8,
    Bom,
    Le,
    Be,
    Ansi,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Form {
    Docx,
    Rtf,
    /// Como as letras são guardadas, e se as linhas terminam só com LF.
    Txt(Enc, bool),
    /// Só para ler.
    Html,
}
impl Form {
    pub fn of(p: &Path) -> Option<Form> {
        Some(match p.extension()?.to_string_lossy().to_lowercase().as_str() {
            "docx" => Form::Docx,
            "rtf" => Form::Rtf,
            "txt" => Form::Txt(Enc::Utf8, false),
            "html" | "htm" => Form::Html,
            _ => return None,
        })
    }
    pub fn name(self) -> &'static str {
        match self {
            Form::Docx => "Word (.docx)",
            Form::Rtf => "RTF (.rtf)",
            Form::Txt(..) => tr!("Texto simples (.txt)"),
            Form::Html => tr!("Página (.html)"),
        }
    }
}
pub struct Loaded {
    pub text: Text,
    pub lost: u32,
    pub form: Form,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Why {
    Broken,
    Big,
    Locked,
    Old,
    Unknown,
}
impl Why {
    pub fn text(self) -> &'static str {
        match self {
            Why::Broken => tr!("O arquivo está estragado e não foi aberto"),
            Why::Big => tr!("O arquivo é grande demais para abrir aqui"),
            Why::Locked => tr!("O arquivo tem senha e não foi aberto"),
            Why::Old => tr!("É um .doc antigo ou tem senha. Salve como .docx no Word para abrir aqui"),
            Why::Unknown => tr!("Este tipo de arquivo não abre aqui"),
        }
    }
}
/// Descobre o formato pelo conteúdo; o nome só desempata entre texto e página.
pub fn read(b: &[u8], name: &Path) -> Result<Loaded, Why> {
    if b.starts_with(b"PK\x03\x04") {
        let (text, lost) = docx::read(b)?;
        return Ok(Loaded { text, lost, form: Form::Docx });
    }
    if b.starts_with(b"\xD0\xCF\x11\xE0") {
        return Err(Why::Old);
    }
    if b.starts_with(b"{\\rt") {
        let (text, lost) = rtf::read(b)?;
        return Ok(Loaded { text, lost, form: Form::Rtf });
    }
    // Com o nome destes formatos e sem o conteúdo deles, abrir como texto e salvar por cima estragaria mais.
    if !b.is_empty() && matches!(Form::of(name), Some(Form::Docx | Form::Rtf)) {
        return Err(Why::Broken);
    }
    let (s, enc) = decode(b);
    if s.contains('\0') {
        return Err(Why::Unknown);
    }
    if Form::of(name) == Some(Form::Html) {
        return Ok(Loaded { text: html::read(&s), lost: 0, form: Form::Html });
    }
    if b.is_empty() && matches!(Form::of(name), Some(Form::Docx | Form::Rtf)) {
        return Ok(Loaded { text: Text::default(), lost: 0, form: Form::of(name).unwrap() });
    }
    let lf = s.contains('\n') && !s.contains("\r\n");
    let text = Text::plain(&s);
    let same = encode(&crate::model::flat(&text.paras, if lf { "\n" } else { "\r\n" }), enc) == b;
    Ok(Loaded { text, lost: if same { 0 } else { lost::RAW }, form: Form::Txt(enc, lf) })
}
/// Os bytes do arquivo. Antes de devolver, lê de novo o que fez: se o texto não for o mesmo, não grava.
pub fn write(t: &Text, f: Form) -> Result<Vec<u8>, String> {
    let (b, back) = match f {
        Form::Docx => {
            let b = docx::write(t).ok_or_else(|| tr!("O documento é grande demais para este formato").to_string())?;
            let back = docx::read(&b);
            (b, back)
        }
        Form::Rtf => {
            let b = rtf::write(t);
            let back = rtf::read(&b);
            (b, back)
        }
        Form::Txt(e, lf) => return Ok(encode(&crate::model::flat(&t.paras, if lf { "\n" } else { "\r\n" }), e)),
        Form::Html => return Err(Why::Unknown.text().into()),
    };
    let same = |a: &Text| a.paras.len() == t.paras.len() && a.paras.iter().zip(&t.paras).all(|(a, b)| a.text == b.text);
    match back {
        Ok((a, _)) if same(&a) => Ok(b),
        _ => Err(tr!("A cópia conferida não ficou igual ao texto, e nada foi gravado").into()),
    }
}

const HIGH: [u16; 32] = [0x20AC, 0x81, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039, 0x0152, 0x8D, 0x017D, 0x8F, 0x90, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0x9D, 0x017E, 0x0178];
/// Uma letra do Windows-1252.
pub fn west(b: u8) -> char {
    if (0x80..0xA0).contains(&b) { char::from_u32(HIGH[b as usize - 0x80] as u32).unwrap_or('?') } else { b as char }
}
pub fn decode(b: &[u8]) -> (String, Enc) {
    let wide = |b: &[u8], f: fn([u8; 2]) -> u16| String::from_utf16_lossy(&b.chunks_exact(2).map(|c| f([c[0], c[1]])).collect::<Vec<u16>>());
    match b {
        [0xEF, 0xBB, 0xBF, r @ ..] if std::str::from_utf8(r).is_ok() => return (String::from_utf8_lossy(r).into(), Enc::Bom),
        [0xFF, 0xFE, r @ ..] if r.len() % 2 == 0 => return (wide(r, u16::from_le_bytes), Enc::Le),
        [0xFE, 0xFF, r @ ..] if r.len() % 2 == 0 => return (wide(r, u16::from_be_bytes), Enc::Be),
        _ => {}
    }
    match std::str::from_utf8(b) {
        Ok(s) => (s.into(), Enc::Utf8),
        Err(_) => (b.iter().map(|c| west(*c)).collect(), Enc::Ansi),
    }
}
/// Um sinal que o Windows-1252 não tem leva o arquivo para UTF-8, em vez de virar "?".
fn encode(s: &str, e: Enc) -> Vec<u8> {
    let wide = |f: fn(u16) -> [u8; 2]| [0xFEFFu16].into_iter().chain(s.encode_utf16()).flat_map(f).collect();
    match e {
        Enc::Utf8 => s.into(),
        Enc::Bom => [&[0xEF, 0xBB, 0xBF], s.as_bytes()].concat(),
        Enc::Le => wide(u16::to_le_bytes),
        Enc::Be => wide(u16::to_be_bytes),
        Enc::Ansi => s.chars().map(ansi).collect::<Option<Vec<u8>>>().unwrap_or_else(|| encode(s, Enc::Bom)),
    }
}
pub fn ansi(c: char) -> Option<u8> {
    match c as u32 {
        u @ (0..=0x7F | 0xA0..=0xFF) => Some(u as u8),
        u => HIGH.iter().position(|h| *h as u32 == u).map(|i| 0x80 + i as u8),
    }
}

// ---- imagens ---------------------------------------------------------------------------------

/// Largura e altura em pixels, só pelo cabeçalho.
pub fn dims(b: &[u8]) -> Option<(u32, u32)> {
    let be = |i: usize| Some(u32::from_be_bytes(b.get(i..i + 4)?.try_into().ok()?));
    let le = |i: usize| Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?) as u32);
    if b.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some((be(16)?, be(20)?));
    }
    if b.starts_with(b"GIF8") {
        return Some((le(6)?, le(8)?));
    }
    if b.starts_with(b"BM") {
        let n = |i: usize| Some((le(i)? | le(i + 2)? << 16) as i32);
        return Some((n(18)?.unsigned_abs(), n(22)?.unsigned_abs()));
    }
    if !b.starts_with(&[0xff, 0xd8]) {
        return None;
    }
    let mut i = 2;
    loop {
        let m = *b.get(i + 1)?;
        if b[i] != 0xff {
            return None;
        }
        match m {
            0xff => i += 1,
            0xc0..=0xcf if !matches!(m, 0xc4 | 0xc8 | 0xcc) => return Some((be(i + 5)? & 0xffff, be(i + 5)? >> 16)),
            0xda | 0xd9 => return None,
            0x01 | 0xd0..=0xd7 => i += 2,
            _ => i += 2 + (be(i)? & 0xffff) as usize,
        }
    }
}
/// Dá para mostrar sem gastar memória demais.
pub fn fits(b: &[u8]) -> bool {
    dims(b).is_some_and(|(w, h)| w > 0 && h > 0 && w <= 16_000 && h <= 16_000 && w as u64 * h as u64 <= 60_000_000)
}
/// PNG e JPEG ficam como estão; GIF e BMP viram PNG.
pub fn picture(b: Vec<u8>, w: u32, h: u32, alt: String) -> Option<Pic> {
    let size = |v: u32| v.clamp(15, 31680);
    let jpeg = b.starts_with(&[0xff, 0xd8]);
    let data = if jpeg || b.starts_with(b"\x89PNG") {
        dims(&b)?;
        b
    } else if fits(&b) {
        // Quem lê é outra thread, que ainda não falou com o Windows.
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        }
        Image::read(&b).ok()?.encode(Format::Png).ok()?
    } else {
        return None;
    };
    // Sem tamanho dito, o de 96 pontos por polegada.
    let (pw, ph) = dims(&data)?;
    let (w, h) = if w == 0 || h == 0 { (pw.min(20_000) * 15, ph.min(20_000) * 15) } else { (w, h) };
    Some(Pic { data: Arc::new(data), jpeg, w: size(w), h: size(h), alt })
}

// ---- gravar ----------------------------------------------------------------------------------

pub type Stamp = Option<(SystemTime, u64)>;
pub fn stamp(p: &Path) -> Stamp {
    let m = std::fs::metadata(p).ok()?;
    Some((m.modified().ok()?, m.len()))
}
/// Troca o arquivo de uma vez: ou fica o novo inteiro, ou o velho como estava.
pub fn commit(p: &Path, b: &[u8]) -> std::io::Result<()> {
    // Um atalho simbólico continua atalho: quem muda é o arquivo para onde ele aponta.
    let real = if std::fs::symlink_metadata(p).is_ok_and(|m| m.is_symlink()) { std::fs::canonicalize(p)? } else { p.to_path_buf() };
    if std::fs::metadata(&real).is_ok_and(|m| m.permissions().readonly()) {
        return Err(Error::from(ErrorKind::PermissionDenied));
    }
    let name = real.file_name().ok_or(ErrorKind::InvalidInput)?.to_string_lossy().into_owned();
    let new: PathBuf = real.with_file_name(format!("~{name}.{}.tmp", std::process::id()));
    let made = (|| {
        let mut f = std::fs::File::create(&new)?;
        f.write_all(b)?;
        f.sync_all()
    })();
    if let Err(e) = made {
        let _ = std::fs::remove_file(&new);
        return Err(e);
    }
    let w = |p: &Path| HSTRING::from(p.as_os_str());
    // O jeito do Windows mantém a data de criação e as permissões do arquivo trocado.
    if real.exists() && unsafe { ReplaceFileW(&w(&real), &w(&new), PCWSTR::null(), REPLACEFILE_IGNORE_MERGE_ERRORS | REPLACEFILE_IGNORE_ACL_ERRORS, None, None) }.is_ok() {
        return Ok(());
    }
    std::fs::rename(&new, &real).inspect_err(|_| {
        // Se o velho sumiu no meio da troca, o novo é a única cópia: fica.
        if real.exists() {
            let _ = std::fs::remove_file(&new);
        }
    })
}
pub fn trouble(e: &Error) -> String {
    match e.kind() {
        ErrorKind::PermissionDenied => tr!("O Windows não deixou mexer neste arquivo. Ele pode estar aberto em outro programa ou ser só para leitura").into(),
        ErrorKind::NotFound => tr!("O lugar não existe mais").into(),
        ErrorKind::StorageFull => tr!("Não há espaço no disco").into(),
        _ => e.to_string(),
    }
}
/// O começo do texto, para sugerir um nome.
pub fn title(t: &Text) -> String {
    let s = t.paras.iter().map(|p| lines(&p.text).next().unwrap_or("").trim()).find(|s| s.chars().any(char::is_alphanumeric)).unwrap_or("");
    let s: String = s.chars().map(|c| if smooth_base::ops::allowed(c) { c } else { ' ' }).take(50).collect();
    s.trim().trim_end_matches('.').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::tests::{face, Dice, BITS};
    use crate::model::{number, Face, Fmt, Line, List, Mark, Para, Side};
    #[test]
    fn descobre_o_formato() {
        let r = |b: &[u8], n: &str| read(b, Path::new(n)).map(|l| (l.form, l.text.paras.len()));
        assert_eq!(r(b"um\ndois", "a.txt"), Ok((Form::Txt(Enc::Utf8, true), 2)));
        assert_eq!(r(b"a\xe7\xe3o\r\n", "a.txt"), Ok((Form::Txt(Enc::Ansi, false), 2)));
        assert_eq!(r(b"\xD0\xCF\x11\xE0 x", "a.doc"), Err(Why::Old));
        assert_eq!(r(b"texto", "a.docx"), Err(Why::Broken));
        assert_eq!(r(b"PK\x03\x04 nada", "a.docx"), Err(Why::Broken));
        assert_eq!(r(b"MZ\0\0", "a.exe"), Err(Why::Unknown));
        assert_eq!(r(b"", "a.docx"), Ok((Form::Docx, 1)));
    }
    #[test]
    fn texto_volta_igual() {
        for (s, e, lf) in [("ação\r\n\r\nfim", Enc::Ansi, false), ("a\nb\n", Enc::Utf8, true), ("π", Enc::Le, false), ("x\u{2028}y\tz", Enc::Bom, false)] {
            let t = Text::plain(s);
            let b = write(&t, Form::Txt(e, lf)).unwrap();
            assert_eq!(decode(&b), (s.replace('\u{2028}', "\r\n"), e));
        }
        assert_eq!(decode(&encode("só π", Enc::Ansi)), ("só π".into(), Enc::Bom));
        assert!(!Text::plain("a\nb").rich());
    }
    #[test]
    fn troca_sem_deixar_resto() {
        let d = std::env::temp_dir().join(format!("smooth-write-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("carta.docx");
        commit(&p, b"um").unwrap();
        commit(&p, b"dois").unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"dois");
        // Preso por outro programa, o velho continua inteiro e nada sobra ao lado.
        use std::os::windows::fs::OpenOptionsExt;
        let held = std::fs::File::options().read(true).share_mode(1).open(&p).unwrap();
        assert!(commit(&p, b"tres").is_err());
        drop(held);
        assert_eq!(std::fs::read(&p).unwrap(), b"dois");
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1);
        assert!(commit(&d.join("nao/existe.txt"), b"x").is_err());
        std::fs::remove_dir_all(&d).unwrap();
    }
    #[test]
    fn cabecalhos_de_imagem() {
        let png = crate::sample::dot(3, 2);
        assert_eq!(dims(&png), Some((3, 2)));
        assert_eq!(dims(b"\xff\xd8\xff\xe0\x00\x04ab\xff\xc0\x00\x11\x08\x00\x20\x00\x30\x03"), Some((48, 32)));
        let mut d = Dice(5);
        for _ in 0..3000 {
            let n = d.roll(60);
            let mut b: Vec<u8> = (0..n).map(|_| [0xff, 0xd8, 0xc0, 0, 1, d.roll(256) as u8][d.roll(6)]).collect();
            b.splice(0..0, [0xff, 0xd8]);
            dims(&b);
        }
    }

    fn any(d: &mut Dice) -> Text {
        let base = Arc::new(Face { link: None, mark: None, ..face(d) });
        let pics: Vec<Pic> = (1..3).map(|i| picture(crate::sample::dot(3 * i, 2), 300 * i, 450, ["", "um \"laço\" & {só}"][i as usize - 1].into()).unwrap()).collect();
        let mut paras = vec![];
        for _ in 0..1 + d.roll(14) {
            let mark = [Mark::Dot, Mark::Num, Mark::Low, Mark::Up, Mark::RomanLow, Mark::RomanUp][d.roll(6)];
            let list = (d.roll(2) == 0).then(|| List { mark, level: d.roll(4) as u8, close: d.roll(2) == 0 && mark != Mark::Dot, start: (d.roll(5) == 0 && mark != Mark::Dot).then(|| 1 + d.roll(9) as u16) });
            let line = [Line::Times(240), Line::Times(276), Line::Times(480), Line::Exact(300), Line::Least(360)][d.roll(5)];
            let side = [Side::Left, Side::Center, Side::Right, Side::Both][d.roll(4)];
            let pad = if list.is_some() { 720 } else { [0, 0, 500][d.roll(3)] };
            let fmt = Fmt { side, head: if list.is_none() { d.roll(4) as u8 } else { 0 }, list, pad, end: [0, 300][d.roll(2)], first: [0, 360, -360][d.roll(3)], before: [0, 120][d.roll(2)], after: [0, 200][d.roll(2)], line, fresh: d.roll(6) == 0 };
            let end = Arc::new(Face { link: None, ..face(d) });
            let mut p = Para::new(end, fmt);
            for _ in 0..d.roll(7) {
                let mut f = face(d);
                if d.roll(8) == 0 {
                    // As letras em volta de uma imagem não aparecem.
                    f = Face { link: None, ..(*p.face).clone() };
                    p.push_pic(Arc::new(pics[d.roll(2)].clone()), &f);
                } else {
                    f.font = if d.roll(12) == 0 { "Symbol".into() } else { f.font };
                    p.push(BITS[d.roll(BITS.len())], &Arc::new(f));
                }
            }
            paras.push(Arc::new(p));
        }
        Text { paras, base, ..Text::default() }
    }
    fn alike(a: &Text, b: &Text, form: &str) {
        assert_eq!((a.paras.len(), a.paper), (b.paras.len(), b.paper), "{form}");
        // Aspas num endereço viram %22 no RTF; o destino é o mesmo.
        let face = |f: &Face| Face { link: f.link.as_ref().map(|l| l.replace('"', "%22").into()), pic: None, ..f.clone() };
        for (i, (x, y)) in a.paras.iter().zip(&b.paras).enumerate() {
            y.sound();
            let plain = |f: &Fmt| Fmt { list: f.list.map(|l| List { start: None, ..l }), ..*f };
            assert_eq!((&x.text, plain(&x.fmt), face(&x.face)), (&y.text, plain(&y.fmt), face(&y.face)), "{form} {i}");
            if x.fmt.list.is_some() {
                assert_eq!(number(&a.paras, i), number(&b.paras, i), "{form} {i}");
            }
            let parts = |p: &Para| p.spans().filter(|s| s.2.pic.is_none()).map(|(a, b, f)| (a, b, face(f))).collect::<Vec<_>>();
            assert_eq!(parts(x), parts(y), "{form} {i}");
            let pics = |p: &Para| p.spans().filter_map(|s| s.2.pic.clone().map(|p| (s.0, s.1, p.data.to_vec(), p.w, p.h, p.alt.clone()))).collect::<Vec<_>>();
            assert_eq!(pics(x), pics(y), "{form} {i}");
        }
    }
    #[test]
    fn salva_e_abre_igual() {
        for seed in 1..400 {
            let t = any(&mut Dice(seed * 104_729));
            for (f, n) in [(Form::Docx, "docx"), (Form::Rtf, "rtf")] {
                let b = write(&t, f).unwrap();
                let l = read(&b, Path::new("a")).unwrap();
                assert_eq!((l.lost, l.form), (0, f), "{:?}", names(l.lost));
                alike(&t, &l.text, &format!("{n} {seed}"));
            }
        }
        // Com o que o exemplo tem, e guardado para o Python conferir.
        let t = crate::sample::text();
        for (f, n) in [(Form::Docx, "docx"), (Form::Rtf, "rtf")] {
            let b = write(&t, f).unwrap();
            alike(&t, &read(&b, Path::new("a")).unwrap().text, n);
            if let Some(d) = std::env::var_os("SMOOTH_WRITE_OUT") {
                std::fs::write(Path::new(&d).join(format!("exemplo.{n}")), &b).unwrap();
            }
        }
    }
    #[test]
    fn estragado_nao_derruba() {
        let t = crate::sample::text();
        let mut d = Dice(99);
        for f in [Form::Docx, Form::Rtf] {
            let good = write(&t, f).unwrap();
            for _ in 0..250 {
                let mut b = good.clone();
                match d.roll(3) {
                    0 => b.truncate(d.roll(b.len())),
                    1 => (0..1 + d.roll(20)).for_each(|_| {
                        let i = d.roll(b.len());
                        b[i] = d.roll(256) as u8;
                    }),
                    _ => {
                        let (i, n) = (d.roll(b.len()), d.roll(200));
                        b.drain(i..(i + n).min(good.len()));
                    }
                }
                if let Ok(l) = read(&b, Path::new("a.docx")) {
                    l.text.paras.iter().for_each(|p| p.sound());
                }
            }
        }
        // Também com o XML mexido, sem o zip para acusar.
        let whole = write(&t, Form::Docx).unwrap();
        let mut z = crate::pack::Zip::open(&whole).unwrap();
        let names: Vec<String> = z.names().map(|n| n.to_string()).collect();
        let parts: Vec<(String, Vec<u8>)> = names.into_iter().map(|n| (n.clone(), z.read(&n).unwrap().unwrap())).collect();
        for _ in 0..250 {
            let mut v: Vec<(String, Vec<u8>, bool)> = parts.iter().map(|p| (p.0.clone(), p.1.clone(), p.0.contains("media"))).collect();
            let (i, n) = (d.roll(v.len()), 1 + d.roll(4));
            for _ in 0..n {
                let b = &mut v[i].1;
                let (from, to, len) = (d.roll(b.len()), d.roll(b.len()), d.roll(60));
                let bit = b[from..(from + len).min(b.len())].to_vec();
                b.splice(to..(to + d.roll(30)).min(b.len()), bit);
            }
            if let Ok(l) = read(&crate::pack::write(&v).unwrap(), Path::new("a.docx")) {
                l.text.paras.iter().for_each(|p| p.sound());
            }
        }
    }
}
