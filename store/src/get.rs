//! O winget, que já vem no Windows: procurar, listar, instalar, atualizar e tirar programas.
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Item {
    pub name: String,
    pub id: String,
    pub ver: String,
    /// A versão nova, se houver uma.
    pub new: String,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Verb {
    Add,
    Raise,
    Drop,
}

pub fn exe() -> Option<PathBuf> {
    let p = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join(r"Microsoft\WindowsApps\winget.exe");
    // É um atalho especial da loja: existe, mas não se abre como um arquivo comum.
    std::fs::symlink_metadata(&p).is_ok().then_some(p)
}
/// Roda até o fim, sem janela e sem ninguém para responder. Devolve o código e o que escreveu.
fn run(args: &[&str]) -> Option<(i32, String)> {
    let o = Command::new(exe()?).args(args).arg("--disable-interactivity").stdin(Stdio::null()).stderr(Stdio::null()).creation_flags(0x0800_0000).output().ok()?;
    Some((o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout).into_owned()))
}
/// Largura na tabela: letras orientais ocupam duas casas.
fn cells(c: char) -> usize {
    match c as u32 {
        0x200B..=0x200F | 0xFE00..=0xFE0F | 0x0300..=0x036F => 0,
        0x1100..=0x115F | 0x2E80..=0xA4CF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF | 0xFE30..=0xFE6F | 0xFF00..=0xFF60 | 0xFFE0..=0xFFE6 | 0x1F300..=0x1FAFF => 2,
        _ => 1,
    }
}
/// Corta a linha onde as colunas começam. `None` se a tabela saiu torta nesta linha.
fn slice(l: &str, at: &[usize]) -> Option<Vec<String>> {
    let (mut out, mut x, mut col, mut last) = (vec![String::new(); at.len()], 0, 0, ' ');
    for c in l.chars() {
        while col + 1 < at.len() && x >= at[col + 1] {
            if last != ' ' {
                return None;
            }
            col += 1;
        }
        out[col].push(c);
        x += cells(c);
        last = c;
    }
    Some(out.into_iter().map(|s| s.trim().to_string()).collect())
}
/// As tabelas do que ele escreveu. Os títulos mudam com a língua do Windows; a ordem, não.
pub fn table(s: &str) -> Vec<Item> {
    let lines: Vec<&str> = s.split(['\n', '\r']).filter(|l| !l.trim().is_empty()).collect();
    let (mut at, mut out): (Vec<usize>, Vec<Item>) = (vec![], vec![]);
    for (i, l) in lines.iter().enumerate() {
        if i > 0 && l.trim().len() >= 10 && l.trim().chars().all(|c| c == '-') {
            at.clear();
            let (mut x, mut gap) = (0, true);
            for c in lines[i - 1].chars() {
                if c != ' ' && gap {
                    at.push(x);
                }
                gap = c == ' ';
                x += cells(c);
            }
            at.truncate(4);
            continue;
        }
        // O título da tabela que vem a seguir não é linha desta.
        if at.len() < 3 || lines.get(i + 1).is_some_and(|n| n.trim().len() >= 10 && n.trim().chars().all(|c| c == '-')) {
            continue;
        }
        let Some(v) = slice(l, &at) else { continue };
        if valid(&v[1]) && !v[0].is_empty() && !out.iter().any(|o| o.id == v[1]) {
            out.push(Item { name: v[0].clone(), id: v[1].clone(), ver: v[2].clone(), new: v.get(3).cloned().unwrap_or_default() });
        }
    }
    out
}
/// O nome interno vai para a linha de comando: só o que o winget aceita como nome.
pub fn valid(id: &str) -> bool {
    id.contains('.') && id.starts_with(|c: char| c.is_ascii_alphanumeric()) && !id.contains(|c: char| c.is_whitespace() || c.is_control() || "\"\\/:*?<>|".contains(c))
}
pub fn find(q: &str) -> Vec<Item> {
    if cfg!(debug_assertions) {
        std::thread::sleep(std::time::Duration::from_millis(300));
        return table(FOUND);
    }
    let mut v = run(&["search", "--query", q, "--source", "winget", "--count", "60"]).map_or(vec![], |r| table(&r.1));
    // Aqui a última coluna diz por que foi achado, não uma versão.
    v.iter_mut().for_each(|i| i.new.clear());
    sort(&mut v, q);
    v
}
/// Primeiro os que têm o nome procurado, depois os que só o citam.
fn sort(v: &mut [Item], q: &str) {
    let q = q.to_lowercase();
    v.sort_by_key(|i| {
        let n = i.name.to_lowercase();
        if n == q { 0 } else if n.starts_with(&q) { 1 } else if n.contains(&q) { 2 } else { 3 }
    });
}
/// O que o winget reconhece neste computador, com a versão nova de quem tem.
pub fn mine() -> Vec<Item> {
    if cfg!(debug_assertions) {
        return table(MINE);
    }
    let mut v = run(&["list", "--source", "winget"]).map_or(vec![], |r| table(&r.1));
    tidy(&mut v);
    v
}
fn tidy(v: &mut [Item]) {
    for i in v.iter_mut() {
        // Sem saber a versão daqui, não dá para dizer que há outra mais nova.
        if !i.ver.contains(|c: char| c.is_ascii_digit()) {
            i.new.clear();
        }
    }
    v.sort_by_key(|i| i.name.to_lowercase());
}
/// O que quem publica diz do programa: (o quê, texto), como o winget escreve.
pub fn about(id: &str) -> Vec<(String, String)> {
    let s = if cfg!(debug_assertions) { SHOWN.to_string() } else { run(&["show", "--id", id, "--exact", "--source", "winget"]).filter(|r| r.0 == 0).map_or(String::new(), |r| r.1) };
    facts(&s)
}
fn facts(s: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = vec![];
    for l in s.split(['\n', '\r']) {
        if l.trim().is_empty() {
            continue;
        }
        // Recuado é continuação do de cima: uma lista, ou um texto de várias linhas.
        if l.starts_with(' ') {
            if let Some(o) = out.last_mut().filter(|o| o.1.len() < 1200) {
                o.1 += if o.1.is_empty() { "" } else { "\n" };
                o.1 += l.trim();
            }
        } else if let Some((k, v)) = l.split_once(':').filter(|(k, _)| k.chars().count() < 40 && !k.contains('[')) {
            out.push((k.trim().into(), v.trim().into()));
        }
    }
    out.retain(|o| !o.1.is_empty());
    out
}
/// Faz de verdade. `Err` traz o motivo na língua do Windows.
pub fn act(verb: Verb, id: &str) -> Result<(), String> {
    if cfg!(debug_assertions) {
        std::thread::sleep(std::time::Duration::from_millis(1500));
        return if id.starts_with("Fabrikam") { Err("Não há rede.".into()) } else { Ok(()) };
    }
    if !valid(id) {
        return Err(String::new());
    }
    let mut a = vec![match verb { Verb::Add => "install", Verb::Raise => "upgrade", Verb::Drop => "uninstall" }, "--id", id, "--exact", "--source", "winget"];
    if verb != Verb::Drop {
        // A janela avisa da licença antes de chegar aqui.
        a.push("--accept-package-agreements");
    }
    match run(&a) {
        Some((0, _)) => Ok(()),
        Some((code, _)) => Err(why(code)),
        None => Err(String::new()),
    }
}
fn why(code: i32) -> String {
    // A primeira linha é o código; a segunda, a frase.
    run(&["error", &format!("0x{code:08x}")]).and_then(|r| r.1.lines().map(str::trim).filter(|l| !l.is_empty()).nth(1).map(str::to_string)).unwrap_or_else(|| format!("0x{code:08x}"))
}

const FOUND: &str = "Nome                 ID                       Versão  Correspondência\n----------------------------------------------------------------------\nPaint Contoso        Contoso.Paint            5.2.1   Tag: paint\nTela Livre           Exemplo.TelaLivre        3.2.6   Tag: paint\nNuvem Fabrikam       Fabrikam.Nuvem           2.0.1   Tag: paint\nPincel               Exemplo.Pincel           1.2.5   Tag: paint\n<entradas adicionais truncadas devido ao limite de resultado>\n";
const MINE: &str = "Nome                 ID                       Versão   Disponível\n-----------------------------------------------------------------\nNavegador Contoso    Contoso.Navegador        142.0    143.0.1\nNuvem Fabrikam       Fabrikam.Nuvem           1.9      2.0.1\nTela Livre           Exemplo.TelaLivre        3.2.6\nTocador Exemplo      Exemplo.Tocador          3.0.21   3.0.23\nEditor de Código     Contoso.Codigo           1.107\n";
const SHOWN: &str = "Encontrado Paint Contoso [Contoso.Paint]\nVersão: 5.2.1\nFornecedor: Contoso\nDescrição: Edita fotos e desenhos em camadas. Abre os formatos mais comuns e tem dezenas de efeitos.\nPágina inicial: https://contoso.example/paint\nLicença: Gratuito\nURL da licença: https://contoso.example/licenca\nNotas de Versão:\n  Abre mais rápido.\n  Corrige o recorte.\n";

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn le_as_tabelas() {
        let v = table(FOUND);
        assert_eq!(v.len(), 4);
        assert_eq!(v[1], Item { name: "Tela Livre".into(), id: "Exemplo.TelaLivre".into(), ver: "3.2.6".into(), new: "Tag: paint".into() });
        let v = table(MINE);
        assert_eq!((v.len(), v[0].new.as_str(), v[2].new.as_str()), (5, "143.0.1", ""));
        // Duas tabelas, letras largas e uma linha torta.
        let s = "Name   Id     Version Available\n---------------------------\n画図   A.B    1       2\nCompridoC.D    1       2\n\nThe following:\nName  Id   Version Available\n---------------------------\nOutro X.Y  1       3\n2 upgrades available.\n";
        let v = table(s);
        assert_eq!(v.iter().map(|i| (i.name.as_str(), i.id.as_str(), i.new.as_str())).collect::<Vec<_>>(), [("画図", "A.B", "2"), ("Outro", "X.Y", "3")]);
        assert!(table("Nenhum pacote encontrado.").is_empty());
    }
    #[test]
    fn so_nomes_de_verdade() {
        assert!(valid("dotPDN.PaintDotNet") && valid("7zip.7zip") && valid("Notepad++.Notepad++"));
        assert!(!valid("--id.x") && !valid("a b.c") && !valid("semponto") && !valid("a.b\"c") && !valid(""));
    }
    #[test]
    fn versao_desconhecida_nao_conta() {
        let mut v = vec![Item { ver: "Unknown".into(), new: "3".into(), ..Default::default() }, Item { ver: "< 2.0".into(), new: "3".into(), ..Default::default() }];
        tidy(&mut v);
        assert_eq!((v[0].new.as_str(), v[1].new.as_str()), ("", "3"));
    }
    #[test]
    fn o_procurado_primeiro() {
        let mut v: Vec<Item> = ["My Paint", "Outro", "paint", "Paint 2"].map(|n| Item { name: n.into(), ..Default::default() }).into();
        sort(&mut v, "Paint");
        assert_eq!(v.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(), ["paint", "Paint 2", "My Paint", "Outro"]);
    }
    #[test]
    fn detalhes() {
        let v = facts(SHOWN);
        assert_eq!(v[0], ("Versão".into(), "5.2.1".into()));
        assert_eq!(v.last().unwrap().1, "Abre mais rápido.\nCorrige o recorte.");
        assert!(v.iter().any(|x| x.1 == "https://contoso.example/paint"));
    }
    /// Só pergunta; não instala nada.
    #[test]
    #[ignore]
    fn winget_de_verdade() {
        let r = run(&["search", "--query", "paint", "--source", "winget", "--count", "10"]).unwrap();
        assert!(r.0 == 0 && table(&r.1).iter().any(|i| i.id == "dotPDN.PaintDotNet"), "{}", r.1);
        assert!(why(0x8A15010C_u32 as i32).len() > 12);
        assert!(!run(&["list", "--source", "winget"]).map(|r| table(&r.1)).unwrap().is_empty());
    }
}
