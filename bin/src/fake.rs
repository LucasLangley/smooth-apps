//! Dados inventados: os programas de teste nunca olham nem mexem na Lixeira de ninguém.
use super::trash::Thing;
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;

const MINUTE: u64 = 600_000_000;
/// Nome, pasta, há quantos minutos saiu, tamanho. Sem ponto no nome é uma pasta.
const ALL: [(&str, &str, u64, u64); 22] = [
    ("Orçamento da reforma.xlsx", r"C:\Users\ana\Documentos\Casa", 3, 48_200),
    ("praia 014.jpg", r"D:\Fotos\2025\Litoral", 9, 4_310_000),
    ("praia 015.jpg", r"D:\Fotos\2025\Litoral", 9, 4_122_000),
    ("Rascunhos", r"C:\Users\ana\Documentos", 41, 18_700_000),
    ("Apresentação final (cópia).pptx", r"C:\Users\ana\Desktop", 95, 12_900_000),
    ("instalador-do-editor-de-video-versao-completa-64-bits.exe", r"C:\Users\ana\Downloads", 190, 734_000_000),
    ("ata da reunião.docx", r"C:\Users\ana\Documentos\Condomínio\Assembleias\2025\Segundo semestre", 1_300, 91_000),
    ("lista de compras.txt", r"C:\Users\ana\Desktop", 1_700, 612),
    ("trilha.mp3", r"D:\Músicas\Para o vídeo", 1_900, 7_840_000),
    ("viagem - corte 2.mp4", r"D:\Vídeos\Projetos\Viagem", 3_100, 1_920_000_000),
    ("Backup antigo", r"D:\", 4_600, 5_360_000_000),
    ("boleto.pdf", r"C:\Users\ana\Downloads", 6_000, 184_000),
    ("boleto (1).pdf", r"C:\Users\ana\Downloads", 6_001, 184_000),
    ("config.json", r"C:\Projetos\site\src", 7_900, 2_048),
    ("fontes.zip", r"C:\Users\ana\Downloads", 9_300, 26_400_000),
    ("Captura de tela 12.png", r"C:\Users\ana\Imagens\Capturas", 11_000, 812_000),
    ("Captura de tela 13.png", r"C:\Users\ana\Imagens\Capturas", 11_004, 790_000),
    ("receita de bolo.pdf", r"C:\Users\ana\Documentos\Receitas", 14_500, 340_000),
    ("notas.md", r"C:\Projetos\site", 20_000, 5_120),
    ("planta baixa.svg", r"C:\Users\ana\Documentos\Casa", 26_000, 66_000),
    ("Jogo.lnk", r"C:\Users\ana\Desktop", 30_000, 1_900),
    ("vazio.txt", r"C:\Users\ana\Desktop", 41_000, 0),
];

pub fn things() -> Vec<Thing> {
    let now = unsafe { GetSystemTimeAsFileTime() };
    let now = (now.dwHighDateTime as u64) << 32 | now.dwLowDateTime as u64;
    let one = |(i, (name, from, ago, size)): (usize, (&str, &str, u64, u64))| Thing::new(&[i as u8], name.into(), from.into(), now - ago * MINUTE, size, !name.contains('.'), "".into());
    ALL.into_iter().enumerate().map(one).collect()
}
