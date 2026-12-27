//! As teclas: o número que o Windows dá a cada uma, o nome no arquivo e o nome na tela.
use smooth_base::tr;

/// O número da tecla no Windows. O Enter do teclado numérico tem o mesmo número do outro; aqui, não.
pub type Key = u16;
pub const PAD_ENTER: Key = 0x10d;

pub const BACK: Key = 0x08;
pub const TAB: Key = 0x09;
pub const ENTER: Key = 0x0d;
pub const PAUSE: Key = 0x13;
/// O que a tecla Pause vira com o Ctrl apertado.
pub const BREAK: Key = 0x03;
pub const CAPS: Key = 0x14;
pub const ESC: Key = 0x1b;
pub const SPACE: Key = 0x20;
pub const LEFT: Key = 0x25;
pub const UP: Key = 0x26;
pub const RIGHT: Key = 0x27;
pub const DOWN: Key = 0x28;
pub const LWIN: Key = 0x5b;
pub const RWIN: Key = 0x5c;
pub const LSHIFT: Key = 0xa0;
pub const RSHIFT: Key = 0xa1;
pub const LCTRL: Key = 0xa2;
pub const RCTRL: Key = 0xa3;
pub const LALT: Key = 0xa4;
pub const RALT: Key = 0xa5;

/// As que se seguram junto com outra.
pub const CTRL: u8 = 1;
pub const SHIFT: u8 = 2;
pub const ALT: u8 = 4;
pub const WIN: u8 = 8;
/// O Alt direito, nos teclados em que ele dá outros sinais.
pub const GR: u8 = 16;

/// Na ordem em que se escrevem e se apertam, com as teclas que as mandam.
pub const MODS: [(u8, &str, &[Key]); 5] = [(WIN, "Win", &[LWIN]), (CTRL, "Ctrl", &[LCTRL]), (ALT, "Alt", &[LALT]), (GR, "AltGr", &[LCTRL, RALT]), (SHIFT, "Shift", &[LSHIFT])];

pub fn bit(k: Key) -> u8 {
    match k {
        LSHIFT | RSHIFT => SHIFT,
        LCTRL | RCTRL => CTRL,
        LALT | RALT => ALT,
        LWIN | RWIN => WIN,
        _ => 0,
    }
}
/// O Windows quer saber quais são as que vieram depois do teclado de 84 teclas.
pub fn extended(k: Key) -> bool {
    matches!(k, PAD_ENTER | 0x21..=0x28 | 0x2c..=0x2e | LWIN | RWIN | 0x5d | 0x6f | 0x90 | RCTRL | RALT | 0xa6..=0xb7)
}

/// Uma tecla, sozinha ou com outras seguradas.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Chord {
    pub mods: u8,
    pub key: Key,
}
impl Chord {
    pub const fn new(mods: u8, key: Key) -> Chord {
        Chord { mods, key }
    }
    /// Como fica no arquivo: "Ctrl+Alt+N".
    pub fn text(self) -> String {
        self.join(|k| code(k).into_owned())
    }
    /// Como aparece na tela, na língua da pessoa.
    pub fn shown(self) -> String {
        self.parts().join(" + ")
    }
    pub fn parts(self) -> Vec<String> {
        MODS.iter().filter(|m| self.mods & m.0 != 0).map(|m| m.1.to_string()).chain([name(self.key)]).collect()
    }
    fn join(self, f: impl Fn(Key) -> String) -> String {
        MODS.iter().filter(|m| self.mods & m.0 != 0).map(|m| m.1.to_string()).chain([f(self.key)]).collect::<Vec<_>>().join("+")
    }
    pub fn read(s: &str) -> Option<Chord> {
        let mut all: Vec<&str> = s.split('+').map(str::trim).collect();
        let key = decode(all.pop()?)?;
        let mut mods = 0;
        for m in all {
            mods |= MODS.iter().find(|x| x.1.eq_ignore_ascii_case(m))?.0;
        }
        Some(Chord { mods, key })
    }
}

/// O nome no arquivo e o da tela. Sem o segundo, é o mesmo.
const NAMES: &[(Key, &str)] = &[
    (ESC, "Esc"), (TAB, "Tab"), (CAPS, "CapsLock"), (ENTER, "Enter"), (PAD_ENTER, "NumEnter"), (BACK, "Backspace"), (SPACE, "Espaco"),
    (0x2d, "Insert"), (0x2e, "Delete"), (0x24, "Home"), (0x23, "End"), (0x21, "PageUp"), (0x22, "PageDown"),
    (UP, "Cima"), (DOWN, "Baixo"), (LEFT, "Esquerda"), (RIGHT, "Direita"),
    (LCTRL, "CtrlEsq"), (RCTRL, "CtrlDir"), (LSHIFT, "ShiftEsq"), (RSHIFT, "ShiftDir"), (LALT, "AltEsq"), (RALT, "AltDir"), (LWIN, "WinEsq"), (RWIN, "WinDir"), (0x5d, "Menu"),
    (0x2c, "PrintScreen"), (0x91, "ScrollLock"), (PAUSE, "Pause"), (0x90, "NumLock"),
    (0x6f, "NumDividir"), (0x6a, "NumVezes"), (0x6d, "NumMenos"), (0x6b, "NumMais"), (0x6e, "NumDecimal"),
    (0xad, "Mudo"), (0xae, "VolumeMenos"), (0xaf, "VolumeMais"), (0xb3, "Tocar"), (0xb2, "Parar"), (0xb1, "FaixaAnterior"), (0xb0, "ProximaFaixa"),
    (0xa6, "Voltar"), (0xa7, "Avancar"), (0xa8, "Atualizar"), (0xaa, "Procurar"), (0xac, "PaginaInicial"), (0xb4, "Email"), (0xb7, "Calculadora"),
];
/// As de sinais, que cada teclado desenha do seu jeito.
const SIGNS: [Key; 15] = [0xba, 0xbb, 0xbc, 0xbd, 0xbe, 0xbf, 0xc0, 0xc1, 0xc2, 0xdb, 0xdc, 0xdd, 0xde, 0xdf, 0xe2];

fn code(k: Key) -> std::borrow::Cow<'static, str> {
    if let Some(n) = NAMES.iter().find(|n| n.0 == k) {
        return n.1.into();
    }
    match k {
        0x30..=0x39 | 0x41..=0x5a => char::from(k as u8).to_string().into(),
        0x60..=0x69 => format!("Num{}", k - 0x60).into(),
        0x70..=0x87 => format!("F{}", k - 0x6f).into(),
        _ => format!("vk{k:X}").into(),
    }
}
fn decode(s: &str) -> Option<Key> {
    all().into_iter().flat_map(|g| g.1).find(|k| code(*k).eq_ignore_ascii_case(s))
}
pub fn name(k: Key) -> String {
    match k {
        PAD_ENTER => tr!("Enter do numérico"),
        SPACE => tr!("Espaço"),
        UP => tr!("Seta para cima"),
        DOWN => tr!("Seta para baixo"),
        LEFT => tr!("Seta para a esquerda"),
        RIGHT => tr!("Seta para a direita"),
        LCTRL => tr!("Ctrl esquerdo"),
        RCTRL => tr!("Ctrl direito"),
        LSHIFT => tr!("Shift esquerdo"),
        RSHIFT => tr!("Shift direito"),
        LALT => tr!("Alt esquerdo"),
        RALT => tr!("Alt direito (AltGr)"),
        LWIN => tr!("Win esquerdo"),
        RWIN => tr!("Win direito"),
        0x5d => tr!("Tecla de menu"),
        0x21 => "Page Up",
        0x22 => "Page Down",
        0x2c => "Print Screen",
        CAPS => "Caps Lock",
        0x6f => tr!("/ do numérico"),
        0x6a => tr!("* do numérico"),
        0x6d => tr!("− do numérico"),
        0x6b => tr!("+ do numérico"),
        0x6e => tr!("Vírgula do numérico"),
        0xc2 => tr!("Ponto do numérico"),
        0xad => tr!("Tirar o som"),
        0xae => tr!("Abaixar o volume"),
        0xaf => tr!("Aumentar o volume"),
        0xb3 => tr!("Tocar e pausar"),
        0xb2 => tr!("Parar a música"),
        0xb1 => tr!("Faixa anterior"),
        0xb0 => tr!("Próxima faixa"),
        0xa6 => tr!("Voltar no navegador"),
        0xa7 => tr!("Avançar no navegador"),
        0xa8 => tr!("Atualizar a página"),
        0xaa => tr!("Tecla de procurar"),
        0xac => tr!("Página inicial"),
        0xb4 => tr!("E-mail"),
        0xb7 => tr!("Calculadora"),
        0x60..=0x69 => return tr!("{} do numérico", k - 0x60),
        k if SIGNS.contains(&k) => return sign(k),
        _ => return code(k).into_owned(),
    }
    .into()
}
/// O sinal desenhado na tecla, no layout de agora.
fn sign(k: Key) -> String {
    drawn(k).map_or_else(|| tr!("Tecla {}", format!("{k:X}")), |c| c.to_uppercase().to_string())
}
/// Se o teclado de agora tem esta tecla; das que não são de sinais não há como saber.
pub fn here(k: Key) -> bool {
    !SIGNS.contains(&k) || drawn(k).is_some()
}
fn drawn(k: Key) -> Option<char> {
    use windows::Win32::UI::Input::KeyboardAndMouse::{MapVirtualKeyW, MAPVK_VK_TO_CHAR};
    // O bit de cima diz que é um acento, que espera a próxima letra.
    let c = unsafe { MapVirtualKeyW(k as u32, MAPVK_VK_TO_CHAR) } & 0x7fff_ffff;
    char::from_u32(c).filter(|c| !c.is_control() && !c.is_whitespace())
}

/// Todas as que se pode escolher, por grupo.
pub fn all() -> Vec<(&'static str, Vec<Key>)> {
    vec![
        (tr!("Letras"), (0x41..=0x5a).collect()),
        (tr!("Números"), (0x30..=0x39).collect()),
        (tr!("Sinais"), SIGNS.to_vec()),
        (tr!("Escrever e andar"), vec![ESC, TAB, CAPS, ENTER, BACK, SPACE, 0x2d, 0x2e, 0x24, 0x23, 0x21, 0x22, UP, DOWN, LEFT, RIGHT]),
        (tr!("Segurar junto"), vec![LCTRL, RCTRL, LSHIFT, RSHIFT, LALT, RALT, LWIN, RWIN, 0x5d]),
        (tr!("Funções"), (0x70..=0x87).collect()),
        (tr!("Teclado numérico"), (0x60..=0x69).chain([0x6f, 0x6a, 0x6d, 0x6b, 0x6e, PAD_ENTER, 0x90]).collect()),
        (tr!("Som e navegador"), vec![0xad, 0xae, 0xaf, 0xb3, 0xb2, 0xb1, 0xb0, 0xa6, 0xa7, 0xa8, 0xaa, 0xac, 0xb4, 0xb7]),
        (tr!("Outras"), vec![0x2c, 0x91, PAUSE]),
    ]
}

/// Sem ela fica difícil usar o computador.
pub fn vital(k: Key) -> bool {
    matches!(k, ESC | ENTER | SPACE | UP | DOWN | LEFT | RIGHT | LWIN | RWIN | LCTRL | RCTRL)
}

/// O que o Windows já faz com este atalho.
pub fn windows_uses(c: Chord) -> Option<&'static str> {
    const CS: u8 = CTRL | SHIFT;
    const WS: u8 = WIN | SHIFT;
    let l = |c: char| c as Key;
    Some(match (c.mods, c.key) {
        (ALT, TAB) => tr!("trocar de janela"),
        (ALT, 0x73) => tr!("fechar o programa"),
        (ALT, SPACE) => tr!("abrir o menu da janela"),
        (ALT, ESC) => tr!("passar para a janela seguinte"),
        (CTRL, ESC) => tr!("abrir o menu Iniciar"),
        (CS, ESC) => tr!("abrir o Gerenciador de Tarefas"),
        (WIN, TAB) => tr!("mostrar todas as janelas"),
        (WIN, UP | DOWN | LEFT | RIGHT) => tr!("encaixar a janela"),
        (WIN, SPACE) => tr!("trocar o idioma do teclado"),
        (WIN, 0x2c) => tr!("fotografar a tela"),
        (WIN, 0xbe | 0xba) => tr!("abrir os emojis"),
        (WIN, 0xbb | 0xbd) => tr!("abrir a Lupa"),
        (WIN, 0x30..=0x39) => tr!("abrir um programa da barra de tarefas"),
        (WIN, k) if k == l('A') => tr!("abrir os ajustes rápidos"),
        (WIN, k) if k == l('D') => tr!("mostrar a área de trabalho"),
        (WIN, k) if k == l('E') => tr!("abrir os arquivos"),
        (WIN, k) if k == l('G') => tr!("abrir a barra de jogos"),
        (WIN, k) if k == l('H') => tr!("ditar um texto"),
        (WIN, k) if k == l('I') => tr!("abrir as Configurações"),
        (WIN, k) if k == l('K') => tr!("transmitir a tela"),
        (WIN, k) if k == l('L') => tr!("bloquear o computador"),
        (WIN, k) if k == l('M') => tr!("minimizar tudo"),
        (WIN, k) if k == l('N') => tr!("abrir as notificações"),
        (WIN, k) if k == l('P') => tr!("escolher a tela do projetor"),
        (WIN, k) if k == l('R') => tr!("abrir o Executar"),
        (WIN, k) if k == l('S') || k == l('Q') => tr!("pesquisar"),
        (WIN, k) if k == l('V') => tr!("abrir o histórico de cópias"),
        (WIN, k) if k == l('W') => tr!("abrir os widgets"),
        (WIN, k) if k == l('X') => tr!("abrir o menu do botão Iniciar"),
        (WIN, k) if k == l('Z') => tr!("mostrar os encaixes de janela"),
        (WS, k) if k == l('S') => tr!("recortar um pedaço da tela"),
        (m, 0x2e) if m == CTRL | ALT => tr!("abrir a tela de segurança"),
        (m, k) if m == WIN | CTRL && k == l('D') => tr!("criar uma área de trabalho"),
        (m, LEFT | RIGHT) if m == WIN | CTRL => tr!("trocar de área de trabalho"),
        (m, 0x73) if m == WIN | CTRL => tr!("fechar a área de trabalho"),
        (m, k) if m == CTRL && "ACVXZSPF".chars().any(|c| k == l(c)) => tr!("copiar, colar e outras coisas em quase todo programa"),
        _ => return None,
    })
}
/// O Windows não entrega estes a ninguém, nem deixa que alguém os aperte.
pub fn untouchable(c: Chord) -> bool {
    (c.mods, c.key) == (WIN, 0x4c) || c.mods & (CTRL | ALT) == CTRL | ALT && c.key == 0x2e
}
/// A saída de emergência não pode virar outra coisa.
pub fn escape_hatch(c: Chord) -> bool {
    c.mods == CTRL | ALT && matches!(c.key, PAUSE | BREAK)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nomes_vao_e_voltam() {
        let mut seen = vec![];
        for k in all().into_iter().flat_map(|g| g.1) {
            for mods in [0, CTRL, WIN | CTRL, CTRL | ALT | SHIFT, GR] {
                let c = Chord::new(mods, k);
                assert_eq!(Chord::read(&c.text()), Some(c), "{}", c.text());
            }
            assert!(!name(k).is_empty() && !seen.contains(&k), "{k:x}");
            seen.push(k);
        }
        assert_eq!(Chord::new(WIN | CTRL, 0x54).text(), "Win+Ctrl+T");
        assert_eq!(Chord::read(" ctrl + win + t "), Some(Chord::new(WIN | CTRL, 0x54)));
        assert_eq!(Chord::new(CTRL | ALT, SPACE).shown(), "Ctrl + Alt + Espaço");
        for bad in ["", "Ctrl+", "Ctrl", "Foo+A", "A+B", "vkFF"] {
            assert_eq!(Chord::read(bad), None, "{bad}");
        }
    }
    #[test]
    fn o_que_o_windows_ja_usa() {
        assert!(windows_uses(Chord::new(WIN, 0x45)).is_some());
        assert!(windows_uses(Chord::new(WIN | CTRL, 0x54)).is_none());
        assert!(untouchable(Chord::new(WIN, 0x4c)) && untouchable(Chord::new(CTRL | ALT, 0x2e)));
        assert!(!untouchable(Chord::new(CTRL, 0x2e)));
        assert!(escape_hatch(Chord::new(CTRL | ALT, PAUSE)));
        assert!([ESC, ENTER, SPACE, LWIN, RCTRL, LEFT].iter().all(|k| vital(*k)) && !vital(CAPS));
    }
}
