//! Duas pastas inventadas, numa pasta temporária, para olhar as telas: `--exemplo`, só na versão de teste.
use smooth_base::pic::{Format, Image};
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

pub fn base() -> PathBuf {
    std::env::temp_dir().join("smooth-compare-exemplo")
}
fn picture(late: bool) -> Vec<u8> {
    let (w, h) = (900i32, 600i32);
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let round = |cx: i32, cy: i32, r: i32| (x - cx).pow(2) + (y - cy).pow(2) < r * r;
            let hill = 400.0 + (x as f32 / 130.0).sin() * 46.0;
            let c: [u8; 3] = if y as f32 > hill + 90.0 {
                if late { [0x2b, 0x4a, 0x5e] } else { [0x4f, 0x8f, 0x5a] }
            } else if y as f32 > hill {
                if late { [0x3a, 0x5f, 0x78] } else { [0x76, 0xb0, 0x6c] }
            } else if round(if late { 640 } else { 250 }, 170, 62) {
                [0xff, 0xe2, 0x9a]
            } else {
                let t = y as f32 / 450.0;
                let (a, b) = if late { ([70.0, 50.0, 110.0], [240.0, 140.0, 110.0]) } else { ([95.0, 160.0, 225.0], [215.0, 235.0, 245.0]) };
                [0, 1, 2].map(|i| (a[i] + (b[i] - a[i]) * t.min(1.0)) as u8)
            };
            px.extend([c[2], c[1], c[0], 255]);
        }
    }
    Image { w: w as u32, h: h as u32, px }.encode(Format::Png).unwrap_or_default()
}
const OLD: &str = "# Receita de pão de forma

Rende um pão. Leva cerca de três horas.

## Ingredientes

- 500 g de farinha de trigo
- 300 ml de água morna
- 10 g de sal
- 7 g de fermento seco
- 1 colher de açúcar
- 2 colheres de manteiga

## Preparo

1. Misture a água, o açúcar e o fermento.
2. Espere cinco minutos.
3. Junte a farinha e o sal.
4. Sove por dez minutos.
5. Deixe crescer por uma hora.

Dica: a massa pronta fica lisa e não gruda.

## No forno

Asse a 200 graus por 30 minutos.
Deixe esfriar antes de cortar.
Guarde num saco de pano.
";
const NEW: &str = "# Receita de pão de forma integral

Rende um pão. Leva cerca de quatro horas.

## Ingredientes

- 350 g de farinha de trigo
- 150 g de farinha integral
- 330 ml de água morna
- 10 g de sal
- 7 g de fermento seco
- 2 colheres de manteiga

## Preparo

1. Misture a água e o fermento.
2. Espere dez minutos.
3. Junte as farinhas e o sal.
4. Sove por dez minutos.
5. Deixe crescer por uma hora.
6. Modele e deixe crescer por mais meia hora.

Dica: a massa pronta fica lisa e não gruda.

## No forno

Asse a 200 graus por 35 minutos.
Deixe esfriar antes de cortar.
";
/// As duas pastas, ou o par de arquivos que `what` pede.
pub fn make(what: &str) -> [PathBuf; 2] {
    let b = base();
    let _ = std::fs::remove_dir_all(&b);
    let sides = [b.join("Receitas"), b.join("Receitas cópia")];
    let put = |i: usize, name: &str, body: &[u8], back: u64| {
        let p = sides[i].join(name);
        let _ = p.parent().map(std::fs::create_dir_all);
        let _ = std::fs::write(&p, body);
        if let Ok(f) = std::fs::OpenOptions::new().write(true).open(&p) {
            let _ = f.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1_772_000_000 - back * 86_400));
        }
    };
    put(0, "Pães/Pão de forma.md", OLD.as_bytes(), 40);
    put(1, "Pães/Pão de forma.md", NEW.replace('\n', "\r\n").as_bytes(), 3);
    put(0, "Fotos/capa.png", &picture(false), 90);
    put(1, "Fotos/capa.png", &picture(true), 12);
    let mut raw: Vec<u8> = (0..70_000u32).map(|i| (i.wrapping_mul(2654435761) >> 24) as u8).collect();
    put(0, "Medidas.bin", &raw, 20);
    raw[41_237] ^= 0x5a;
    put(1, "Medidas.bin", &raw, 8);
    for (i, n) in ["Bolos/Bolo de cenoura.md", "Bolos/Bolo de fubá.md", "Bolos/Bolo de laranja.md", "Pães/Pão de queijo.md", "Lista de compras.txt", "Sopas/Sopa de abóbora.md", "Sopas/Caldo verde.md"].iter().enumerate() {
        let s = format!("# {n}\n\n{}", "Uma linha qualquer da receita.\n".repeat(20 + i * 9));
        put(0, n, s.as_bytes(), 60 + i as u64);
        put(1, n, s.as_bytes(), if i == 4 { 1 } else { 60 + i as u64 });
    }
    for n in 1..=6 {
        put(0, &format!("Rascunhos/Ideia {n}.txt"), format!("Ideia {n}\n").as_bytes(), 100 + n);
    }
    put(0, "Bolos/Cobertura.md", b"# Cobertura\n\nChocolate e leite.\n", 33);
    put(1, "Doces/Brigadeiro.md", "# Brigadeiro\n\nLeite condensado, chocolate e manteiga.\n".as_bytes(), 5);
    put(1, "Sopas/Creme de milho.md", b"# Creme de milho\n", 2);
    let one = match what {
        "texto" => "Pães/Pão de forma.md",
        "imagem" => "Fotos/capa.png",
        "bytes" => "Medidas.bin",
        "igual" => "Pães/Pão de queijo.md",
        _ => return sides,
    };
    sides.map(|s| s.join(one))
}
