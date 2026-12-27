//! O mundo da versão de teste: pastas inventadas dentro da pasta temporária, que ela mesma cria e
//! apaga. Nenhum disco nem pasta da pessoa entra aqui.
use crate::names::{long, now, DAY};
use crate::round::{self, Ask, Ctl, Room, World};
use crate::set::{Folder, Set};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// `--caso=vazio|sumiu|cheio|fora|lento|preso` monta cada situação, para olhar as telas.
#[derive(Clone, Copy, Default)]
pub struct Fake {
    slow: bool,
    full: bool,
}
impl World for Fake {
    fn step(&self) -> std::io::Result<()> {
        if self.slow {
            std::thread::sleep(Duration::from_millis(60));
        }
        Ok(())
    }
    fn room(&self, _: &Path) -> Option<Room> {
        Some(Room { free: if self.full { 20 << 20 } else { 412 << 30 }, total: 931 << 30, unit: 4096, most: u64::MAX })
    }
}
pub struct Demo {
    pub base: PathBuf,
    pub world: Fake,
    pub set: Set,
    /// O programa segura este arquivo, como faria outro que o estivesse usando.
    _held: Option<fs::File>,
}
impl Drop for Demo {
    fn drop(&mut self) {
        // Só a pasta que `make` criou, com o número deste processo.
        let _ = fs::remove_dir_all(long(&self.base));
    }
}
fn file(p: &Path, kb: u64, days: i64) {
    let _ = fs::create_dir_all(p.parent().unwrap());
    if let Ok(f) = fs::File::create(p) {
        let _ = f.set_len(kb << 10);
        let _ = f.set_modified(SystemTime::now() - Duration::from_secs((days * DAY) as u64 + kb * 37 % 40_000));
    }
}
pub fn make() -> Demo {
    let case = std::env::args().find_map(|a| a.strip_prefix("--caso=").map(String::from)).unwrap_or_default();
    let base = std::env::temp_dir().join(format!("smooth-backup-demo-{}", std::process::id()));
    let (home, dest) = (base.join("casa"), base.join("externo"));
    let _ = fs::create_dir_all(&dest);
    let (docs, pics, desk) = (home.join("Documentos"), home.join("Imagens"), home.join("Área de trabalho"));
    let mut set = Set::new("demo".into(), "Computador".into());
    for (n, kb, d) in [
        ("Orçamento 2026.xlsx", 84, 40), ("Contrato do apartamento.pdf", 1240, 210), ("Currículo.docx", 52, 90), ("Receitas da família.docx", 310, 33), ("Lista de compras.txt", 1, 12),
        ("Trabalho/Apresentação de janeiro.pptx", 5200, 15), ("Trabalho/Ata da reunião.docx", 44, 14), ("Trabalho/Relatório final.docx", 260, 20), ("Trabalho/Propostas/Proposta A.pdf", 900, 60), ("Trabalho/Propostas/Proposta B.pdf", 870, 58),
        ("Faculdade/Monografia.docx", 2100, 300), ("Faculdade/Artigo.pdf", 640, 320), ("Notas/Ideias.txt", 3, 25),
    ] {
        file(&docs.join(n), kb, d);
    }
    for i in 1..=24 {
        file(&pics.join(format!("Praia/foto {i}.jpg")), 1400 + i * 37, 200 + i as i64);
    }
    for i in 1..=9 {
        file(&pics.join(format!("Aniversário da Bia/IMG_{:04}.jpg", 210 + i)), 2100 + i * 53, 50);
    }
    file(&desk.join("Senha do wifi.txt"), 1, 100);
    file(&desk.join("Planilha rápida.xlsx"), 33, 30);
    let mut d = Demo { base, world: Fake::default(), set: set.clone(), _held: None };
    if case == "vazio" {
        return d;
    }
    let folders = [docs.clone(), pics.clone()];
    let root = crate::place::root(&dest, &set.house);
    let at = now();
    let go = |days: i64, hour: i64| {
        let a = Ask { root: &root, id: "demo", fresh: true, folders: &folders, skip: &set.skip, keep: Some(90), check: false, allow: &[], now: (at / DAY - days) * DAY + hour * 3600 + 420, calm: false };
        round::run(&Fake::default(), &a, &Ctl::default())
    };
    go(12, 20);
    file(&docs.join("Orçamento 2026.xlsx"), 91, 10);
    file(&docs.join("Trabalho/Relatório final.docx"), 275, 10);
    go(9, 20);
    file(&docs.join("Orçamento 2026.xlsx"), 97, 6);
    file(&docs.join("Trabalho/Relatório final.docx"), 301, 5);
    let _ = fs::remove_file(docs.join("Faculdade/Artigo.pdf"));
    for i in 1..=6 {
        file(&pics.join(format!("Natal/IMG_{:04}.jpg", 300 + i)), 1900 + i * 41, 4);
    }
    go(4, 21);
    file(&docs.join("Notas/Ideias.txt"), 4, 1);
    file(&docs.join("Trabalho/Relatório final.docx"), 322, 1);
    let held = (case == "preso").then(|| {
        use std::os::windows::fs::OpenOptionsExt;
        file(&docs.join("Trabalho/Ata da reunião.docx"), 47, 1);
        fs::File::options().read(true).share_mode(0).open(docs.join("Trabalho/Ata da reunião.docx")).unwrap()
    });
    let o = go(1, 19);
    d._held = held;
    set.folders = o.sizes.iter().map(|s| Folder { path: s.0.clone(), size: Some((s.1, s.2)), safe: true }).collect();
    (set.dest, set.begun, set.last) = (Some(dest.clone()), true, (at / DAY - 1) * DAY + 19 * 3600 + 420);
    set.tried = set.last;
    match &*case {
        "sumiu" => {
            let _ = fs::remove_dir_all(pics.join("Praia"));
        }
        "fora" => {
            let _ = fs::rename(&dest, d.base.join("desligado"));
        }
        "cheio" | "lento" => {
            for i in 1..=40 {
                file(&pics.join(format!("Viagem/IMG_{:04}.jpg", 400 + i)), 1500 + i * 11, 0);
            }
            (d.world.full, d.world.slow) = (case == "cheio", case == "lento");
        }
        _ => {}
    }
    d.set = set;
    d
}
/// O caminho como apareceria no computador de alguém.
pub fn mask(base: &Path, p: &Path) -> String {
    let s = p.to_string_lossy();
    let of = |n: &str| base.join(n).to_string_lossy().into_owned();
    if let Some(r) = s.strip_prefix(&of("casa")) {
        return format!(r"C:\Users\Ana{r}");
    }
    match s.strip_prefix(&of("externo")) {
        Some(r) => format!(r"E:\{}", r.trim_start_matches('\\')),
        None => s.into_owned(),
    }
}
