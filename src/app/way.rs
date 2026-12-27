//! O caminho da pasta escrito à mão, no lugar dos pedaços clicáveis.
use smooth_base::tr;
use super::*;

/// O que a pessoa escreveu, como um caminho inteiro. `here` é a pasta de onde se parte.
pub(super) fn parse(s: &str, here: &Path) -> Option<PathBuf> {
    let s = s.trim().trim_matches('"').trim();
    if s.is_empty() {
        return None;
    }
    let mut out = String::new();
    let mut rest = s;
    // %APPDATA% e parecidos.
    while let Some((a, b)) = rest.split_once('%') {
        out += a;
        match b.split_once('%').and_then(|(n, c)| Some((std::env::var(n).ok()?, c))) {
            Some((v, c)) => {
                out += &v;
                rest = c;
            }
            None => {
                out.push('%');
                rest = b;
            }
        }
    }
    out += rest;
    if out == "~" || out.starts_with("~\\") || out.starts_with("~/") {
        out = std::env::var("USERPROFILE").ok()? + &out[1..];
    }
    if out.ends_with(':') {
        out.push('\\');
    }
    std::path::absolute(here.join(out)).ok()
}

impl App {
    /// Troca os pedaços por um campo, com tudo marcado.
    pub(super) fn write_way(&mut self) -> Result<()> {
        self.commit()?;
        self.blur();
        let mut f = Field::new(&self.path.to_string_lossy());
        f.mark_all();
        self.way = Some(f);
        self.chrome(None)
    }
    /// Nenhum campo de texto fica com o teclado.
    pub(super) fn blur(&mut self) -> bool {
        let was = self.focus || self.way.is_some() || self.pick.as_ref().is_some_and(|p| p.on);
        self.focus = false;
        self.way = None;
        if let Some(p) = &mut self.pick {
            p.on = false;
        }
        was
    }
    pub(super) fn way_key(&mut self, k: VIRTUAL_KEY) -> Result<()> {
        match k {
            VK_ESCAPE => self.way = None,
            VK_RETURN => return self.go_way(),
            VK_TAB => self.complete(),
            _ => {
                if let Some(f) = &mut self.way {
                    Self::edit(self.hwnd, f, k, |c| !c.is_control());
                }
            }
        }
        self.chrome(None)
    }
    fn go_way(&mut self) -> Result<()> {
        let Some(p) = self.way.as_ref().and_then(|f| parse(&f.string(), &self.path)) else { return self.write_way() };
        // Um computador da rede pode demorar a responder; quem espera é a leitura da pasta.
        if p.to_string_lossy().starts_with("\\\\") || p.is_dir() {
            self.way = None;
            self.chrome(None)?;
            return self.act(Act::Go(p));
        }
        if p.is_file() {
            self.way = None;
            self.chrome(None)?;
            if self.pick.is_some() {
                return self.send(vec![p]);
            }
            launch(p);
            return Ok(());
        }
        self.say(tr!("Não encontrei esse caminho"));
        Ok(())
    }
    /// Completa com a primeira pasta que começa como o que foi escrito.
    fn complete(&mut self) {
        let Some(f) = &mut self.way else { return };
        let s = f.string();
        let at = s.rfind(['\\', '/']).map_or(0, |i| i + 1);
        let (dir, word) = s.split_at(at);
        let Some(p) = (if dir.is_empty() { Some(self.path.clone()) } else { parse(dir, &self.path) }) else { return };
        if p.to_string_lossy().starts_with("\\\\") {
            return;
        }
        let word = files::plain(word);
        let mut v: Vec<String> = files::list(&p).unwrap_or_default().into_iter().filter(|e| e.dir && (files::plain(&e.name).starts_with(&word) || files::plain(e.shown()).starts_with(&word))).map(|e| e.name).collect();
        v.sort_by_key(|n| n.to_lowercase());
        if let Some(n) = v.first() {
            *f = Field::new(&format!("{dir}{n}\\"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn caminhos_escritos_a_mao() {
        let here = Path::new("C:\\Windows");
        let ok = |s: &str| parse(s, here).map(|p| p.to_string_lossy().into_owned());
        assert_eq!(ok(" \"C:\\Users\\\" ").as_deref(), Some("C:\\Users\\"));
        assert_eq!(ok("C:").as_deref(), Some("C:\\"));
        assert_eq!(ok("System32").as_deref(), Some("C:\\Windows\\System32"));
        assert_eq!(ok("..\\Users").as_deref(), Some("C:\\Users"));
        assert_eq!(ok("C:/Users/Public").as_deref(), Some("C:\\Users\\Public"));
        assert_eq!(ok("%SystemRoot%\\Temp").map(|s| s.to_lowercase()).as_deref(), Some("c:\\windows\\temp"));
        assert_eq!(ok("C:\\100% meu").as_deref(), Some("C:\\100% meu"));
        assert_eq!(ok("~"), std::env::var("USERPROFILE").ok());
        assert_eq!(ok("  "), None);
    }
}
