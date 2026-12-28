//! Os modelos do Claude: a família, e a versão quando a pessoa quer uma certa.
//! Só a família ("opus") é sempre a versão mais nova; quem resolve isso é o Claude Code.

/// As versões que dá para escolher, da mais nova para a mais velha.
const KNOWN: [(&str, &str, &[&str]); 4] = [("fable", "Fable", &["5.2", "5"]), ("opus", "Opus", &["5.6", "5.5", "5", "4.8"]), ("sonnet", "Sonnet", &["5.6", "5", "4.6"]), ("haiku", "Haiku", &["5.5", "4.5"])];

pub fn families() -> impl Iterator<Item = &'static str> {
    KNOWN.iter().map(|k| k.0)
}
pub fn family(m: &str) -> Option<&'static str> {
    families().find(|f| m.contains(f))
}
/// "claude-haiku-4-5-20251001" é a 4.5; só "haiku" não diz versão.
pub fn version(m: &str) -> String {
    let Some(f) = family(m) else { return String::new() };
    let rest = m.split(f).nth(1).unwrap_or("").split('[').next().unwrap_or("");
    rest.split('-').skip(1).take_while(|p| (1..3).contains(&p.len()) && p.bytes().all(|c| c.is_ascii_digit())).collect::<Vec<_>>().join(".")
}
/// O nome por inteiro, como o Claude Code entende.
pub fn full(family: &str, version: &str) -> String {
    format!("claude-{family}-{}", version.replace('.', "-"))
}
/// As versões de uma família, com as que os agentes já usaram e este programa ainda não conhecia.
pub fn versions<'a>(family: &str, used: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut v: Vec<String> = KNOWN.iter().filter(|k| k.0 == family).flat_map(|k| k.2).map(|s| s.to_string()).collect();
    v.extend(used.filter(|m| self::family(m) == Some(family)).map(version).filter(|s| !s.is_empty()));
    let key = |s: &String| s.split('.').map(|p| p.parse::<u32>().unwrap_or(0)).collect::<Vec<_>>();
    v.sort_by_key(|s| std::cmp::Reverse(key(s)));
    v.dedup();
    v
}
/// "Opus 5.6": o que foi escolhido, com a versão que ele usou de verdade quando a escolha não diz.
pub fn name(chosen: &str, used: &str) -> String {
    let Some(f) = family(if chosen.is_empty() { used } else { chosen }) else { return String::new() };
    let v = Some(version(chosen)).filter(|v| !v.is_empty()).unwrap_or(if family(used) == Some(f) { version(used) } else { String::new() });
    let label = KNOWN.iter().find(|k| k.0 == f).map_or("", |k| k.1);
    format!("{label} {v}").trim_end().into()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_versao_que_se_ve() {
        assert_eq!([version("claude-opus-5-6[1m]"), version("claude-haiku-4-5-20251001"), version("claude-opus-5"), version("opus")], ["5.6", "4.5", "5", ""]);
        assert_eq!([name("opus", "claude-opus-5-6"), name("claude-opus-5-5", "claude-opus-5-6"), name("opus", "claude-haiku-5-5"), name("", "claude-sonnet-5-6"), name("", "")], ["Opus 5.6", "Opus 5.5", "Opus", "Sonnet 5.6", ""]);
        assert_eq!(full("opus", "5.6"), "claude-opus-5-6");
        // Uma que saiu depois deste programa aparece, e no alto.
        assert_eq!(versions("haiku", ["claude-haiku-5-10", "claude-haiku-5-5", "claude-opus-9"].into_iter()), ["5.10", "5.5", "4.5"]);
    }
}
