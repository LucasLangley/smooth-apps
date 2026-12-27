//! O motor contra um computador de mentira, que só sabe que teclas estão apertadas.
use super::*;
use std::cell::RefCell;

const A: Key = 0x41;
const B: Key = 0x42;
const C: Key = 0x43;
const J: Key = 0x4a;
const DOT: Key = 0xbe;

thread_local! {
    static PC: RefCell<Vec<Key>> = const { RefCell::new(vec![]) };
}
fn down(k: Key) -> bool {
    PC.with_borrow(|p| p.contains(&k))
}
fn sign(k: Key, shift: bool, gr: bool) -> Sign {
    match k {
        0x30..=0x39 | 0x41..=0x5a if gr => Sign::Char('€'),
        0x41..=0x5a => Sign::Char(if shift { k as u8 as char } else { (k as u8 as char).to_ascii_lowercase() }),
        0x30..=0x39 | SPACE => Sign::Char(k as u8 as char),
        DOT => Sign::Char(if shift { ':' } else { ';' }),
        0xde => Sign::Dead,
        _ => Sign::None,
    }
}
/// As teclas do teclado de mentira, e o lugar delas.
fn scan(k: Key) -> u16 {
    if extended(k) { 0xe000 | (k & 0xff) } else { k & 0xff }
}
struct Pc {
    e: Engine,
    /// O que chegou aos programas.
    log: Vec<(Key, bool)>,
    asked: Vec<(usize, usize)>,
    heard: Vec<Chord>,
    panic: bool,
    now: u32,
}
impl Pc {
    fn new(rules: Vec<Rule>, short: &[&str]) -> Pc {
        PC.set(vec![]);
        let mut e = Engine::new(World { down, sign });
        e.load(rules, &short.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        e.blind(false);
        Pc { e, log: vec![], asked: vec![], heard: vec![], panic: false, now: 0 }
    }
    fn arrive(&mut self, k: Key, on: bool) {
        PC.with_borrow_mut(|p| {
            p.retain(|x| *x != k);
            if on {
                p.push(k);
            }
        });
        self.log.push((k, on));
    }
    /// Manda o que o motor pediu.
    fn drain(&mut self) {
        for d in std::mem::take(&mut self.e.out) {
            match d {
                Do::Key(k, on) => {
                    // O Windows inventa um Ctrl também para o AltGr que nós mandamos; o `hook` não o traz ao motor.
                    if k == RALT && down(RALT) != on {
                        self.arrive(LCTRL, on);
                    }
                    self.arrive(k, on);
                }
                Do::Text(i, n) => self.asked.push((i, n)),
                Do::Panic => self.panic = true,
                Do::Heard(c) => self.heard.push(c),
                Do::Look => {}
            }
        }
    }
    fn feed(&mut self, i: In) {
        let pass = self.e.key(i, self.now);
        self.drain();
        if pass {
            self.arrive(i.key, i.down);
        }
    }
    fn finger(&mut self, k: Key, on: bool) {
        if k == RALT {
            self.feed(In { key: LCTRL, scan: GHOST | 0x1d, down: on, foreign: false });
        }
        self.feed(In { key: k, scan: scan(k), down: on, foreign: false });
    }
    fn tap(&mut self, k: Key) {
        self.finger(k, true);
        self.finger(k, false);
    }
    fn finish(&mut self, done: bool) {
        self.e.finish(done);
        self.drain();
    }
    /// "+A" desceu, "-A" subiu; sem as teclas em branco.
    fn said(&mut self) -> String {
        let v = std::mem::take(&mut self.log);
        v.iter().filter(|x| x.0 != BLANK).map(|(k, on)| format!("{}{}", if *on { '+' } else { '-' }, Chord::new(0, *k).text())).collect::<Vec<_>>().join(" ")
    }
    fn calm(&self) {
        assert!(PC.with_borrow(|p| p.is_empty()), "ficou apertada: {:x?}", PC.with_borrow(|p| p.clone()));
        assert!(self.e.held.is_empty() && self.e.active.is_none() && self.e.wait.is_none(), "{:?}", self.e.held);
    }
}
fn swap(a: Key, b: Key) -> Rule {
    rule(Chord::new(0, a), Chord::new(0, b))
}
fn rule(from: Chord, to: Chord) -> Rule {
    Rule { from, to: To::Press(to), scope: Scope::All }
}

#[test]
fn troca_uma_tecla() {
    let mut p = Pc::new(vec![swap(CAPS, ESC)], &[]);
    p.finger(CAPS, true);
    p.finger(CAPS, true);
    p.finger(CAPS, false);
    assert_eq!(p.said(), "+Esc +Esc -Esc");
    p.tap(A);
    assert_eq!(p.said(), "+A -A");
    p.calm();
}
#[test]
fn uma_pela_outra_sem_laco() {
    let mut p = Pc::new(vec![swap(A, B), swap(B, A)], &[]);
    p.finger(A, true);
    p.finger(B, true);
    p.finger(A, false);
    p.finger(B, false);
    assert_eq!(p.said(), "+B +A -B -A");
    p.calm();
}
#[test]
fn desligada_nao_faz_nada() {
    let mut p = Pc::new(vec![Rule { from: Chord::new(0, LWIN), to: To::Off, scope: Scope::All }], &[]);
    p.tap(LWIN);
    p.finger(LWIN, true);
    p.tap(A);
    p.finger(LWIN, false);
    assert_eq!(p.said(), "+A -A");
    p.calm();
}
#[test]
fn trocada_por_uma_de_segurar() {
    // Caps Lock vira Ctrl, e o Ctrl dele vale para os atalhos.
    let mut p = Pc::new(vec![swap(CAPS, LCTRL), rule(Chord::new(CTRL, J), Chord::new(0, DOWN))], &[]);
    p.finger(CAPS, true);
    p.tap(A);
    p.tap(J);
    p.tap(C);
    p.finger(CAPS, false);
    assert_eq!(p.said(), "+CtrlEsq +A -A -CtrlEsq +Baixo -Baixo +CtrlEsq +C -C -CtrlEsq");
    p.calm();
}
#[test]
fn atalho_por_atalho() {
    let mut p = Pc::new(vec![rule(Chord::new(CTRL, J), Chord::new(ALT, 0x73))], &[]);
    p.finger(RCTRL, true);
    p.finger(J, true);
    p.finger(J, true);
    p.finger(J, false);
    p.finger(RCTRL, false);
    assert_eq!(p.said(), "+CtrlDir -CtrlDir +AltEsq +F4 +F4 -F4 -AltEsq +CtrlDir -CtrlDir");
    // Só o atalho exato: com Shift junto não é ele.
    p.finger(LCTRL, true);
    p.finger(LSHIFT, true);
    p.tap(J);
    p.finger(LCTRL, false);
    p.finger(LSHIFT, false);
    assert_eq!(p.said(), "+CtrlEsq +ShiftEsq +J -J -CtrlEsq -ShiftEsq");
    p.calm();
}
#[test]
fn soltar_o_ctrl_antes_da_letra() {
    let mut p = Pc::new(vec![rule(Chord::new(CTRL, J), Chord::new(0, DOWN))], &[]);
    p.finger(LCTRL, true);
    p.finger(J, true);
    p.finger(LCTRL, false);
    p.finger(J, true);
    p.finger(J, false);
    assert_eq!(p.said(), "+CtrlEsq -CtrlEsq +Baixo +Baixo -Baixo");
    p.calm();
}
#[test]
fn outra_tecla_termina_o_atalho() {
    let mut p = Pc::new(vec![rule(Chord::new(CTRL, J), Chord::new(0, DOWN))], &[]);
    p.finger(LCTRL, true);
    p.finger(J, true);
    p.finger(C, true);
    p.finger(J, false);
    p.finger(C, false);
    p.finger(LCTRL, false);
    assert_eq!(p.said(), "+CtrlEsq -CtrlEsq +Baixo -Baixo +CtrlEsq +C -C -CtrlEsq");
    p.calm();
}
#[test]
fn win_solto_nao_abre_o_menu() {
    let mut p = Pc::new(vec![rule(Chord::new(WIN, J), Chord::new(CTRL, C))], &[]);
    p.finger(LWIN, true);
    p.tap(J);
    p.finger(LWIN, false);
    // Entre cada descida e subida do Win há sempre outra tecla.
    let win: Vec<_> = p.log.windows(2).filter(|w| w[0] == (LWIN, true) && w[1] == (LWIN, false)).collect();
    assert!(win.is_empty() && p.log.iter().filter(|x| x.0 == LWIN).count() == 4, "{:x?}", p.log);
    p.calm();
}
#[test]
fn altgr_nao_e_ctrl_com_alt() {
    let c = Chord::new(CTRL | ALT, J);
    let mut p = Pc::new(vec![rule(c, Chord::new(0, A)), rule(Chord::new(GR, B), Chord::new(0, C))], &[]);
    p.finger(RALT, true);
    p.tap(J);
    assert_eq!(p.said(), "+CtrlEsq +AltDir +J -J");
    p.tap(B);
    assert_eq!(p.said(), "-CtrlEsq -CtrlEsq -AltDir +C -C +CtrlEsq +CtrlEsq +AltDir");
    p.finger(RALT, false);
    p.said();
    p.calm();
    // Com os dois de verdade, sim.
    p.finger(LCTRL, true);
    p.finger(LALT, true);
    p.tap(J);
    assert!(p.said().contains("+A -A"));
    p.finger(LCTRL, false);
    p.finger(LALT, false);
    p.calm();
}
#[test]
fn altgr_trocado_leva_o_ctrl_inventado() {
    let mut p = Pc::new(vec![swap(RALT, ENTER)], &[]);
    p.tap(RALT);
    assert_eq!(p.said(), "+Enter -Enter");
    p.calm();
    // E uma tecla que vira AltGr.
    let mut p = Pc::new(vec![swap(CAPS, RALT)], &[]);
    p.finger(CAPS, true);
    p.tap(A);
    p.finger(CAPS, false);
    p.calm();
}
#[test]
fn duas_teclas_para_a_mesma() {
    let mut p = Pc::new(vec![swap(CAPS, LCTRL)], &[]);
    p.finger(LCTRL, true);
    p.finger(CAPS, true);
    p.finger(CAPS, false);
    // O Ctrl de verdade ainda está embaixo.
    assert!(down(LCTRL));
    p.finger(CAPS, true);
    p.finger(LCTRL, false);
    assert!(down(LCTRL));
    p.finger(CAPS, false);
    p.calm();
}
#[test]
fn so_em_alguns_programas() {
    let only = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let mut p = Pc::new(vec![Rule { scope: Scope::Only(only(&["a.exe"])), ..swap(A, B) }, Rule { scope: Scope::Except(only(&["b.exe"])), ..swap(C, J) }], &[]);
    p.e.front("b.exe");
    p.tap(A);
    p.tap(C);
    assert_eq!(p.said(), "+A -A +C -C");
    p.e.front("a.exe");
    p.finger(A, true);
    // Trocou de janela com a tecla embaixo: sobe a mesma que desceu.
    p.e.front("b.exe");
    p.finger(A, true);
    p.finger(A, false);
    p.tap(C);
    assert_eq!(p.said(), "+B +B -B +C -C");
    // Num programa, a troca dele vale mais que a de todos.
    let mut p = Pc::new(vec![swap(A, B), Rule { scope: Scope::Only(only(&["a.exe"])), ..swap(A, C) }], &[]);
    p.tap(A);
    p.e.front("a.exe");
    p.tap(A);
    assert_eq!(p.said(), "+B -B +C -C");
}
#[test]
fn mandadas_por_outros_passam() {
    let mut p = Pc::new(vec![swap(A, B)], &[";a"]);
    p.tap(DOT);
    p.feed(In { key: A, scan: 0x41, down: true, foreign: true });
    p.feed(In { key: A, scan: 0x41, down: false, foreign: true });
    assert_eq!(p.said(), "+vkBE -vkBE +A -A");
    assert!(p.asked.is_empty());
}
#[test]
fn apertada_antes_de_comecar() {
    let mut p = Pc::new(vec![], &[]);
    p.finger(A, true);
    p.e.load(vec![swap(A, B)], &[]);
    // A repetição de uma tecla que já estava embaixo não vira outra no meio.
    p.finger(A, true);
    p.finger(A, false);
    assert_eq!(p.said(), "+A +A -A");
    p.tap(A);
    assert_eq!(p.said(), "+B -B");
    p.calm();
}
#[test]
fn parar_solta_tudo() {
    let mut p = Pc::new(vec![swap(CAPS, LCTRL), rule(Chord::new(SHIFT, J), Chord::new(ALT | WIN, TAB))], &[]);
    p.finger(CAPS, true);
    p.finger(CAPS, false);
    p.finger(LSHIFT, true);
    p.finger(J, true);
    assert!(down(LALT) && down(LWIN) && down(TAB));
    p.e.stop();
    p.drain();
    PC.with_borrow(|v| assert!(v.is_empty(), "{v:x?}"));
    p.said();
    // Parado, tudo passa.
    p.finger(J, false);
    p.finger(LSHIFT, false);
    p.tap(CAPS);
    assert_eq!(p.said(), "-J -ShiftEsq +CapsLock -CapsLock");
}
#[test]
fn a_saida_de_emergencia() {
    // Mesmo com o Ctrl e o Shift desligados.
    let off = |k| Rule { from: Chord::new(0, k), to: To::Off, scope: Scope::All };
    let all = || vec![off(LCTRL), off(LALT), off(LSHIFT), swap(RSHIFT, LCTRL), swap(PAUSE, A)];
    let mut p = Pc::new(all(), &[]);
    p.finger(LCTRL, true);
    p.finger(LALT, true);
    assert!(!p.panic);
    // Com o Ctrl embaixo, a tecla Pause chega com outro número.
    p.finger(BREAK, true);
    assert!(p.panic);
    let mut p = Pc::new(all(), &[]);
    p.finger(LSHIFT, true);
    p.finger(RSHIFT, true);
    assert!(p.e.both() && down(LCTRL));
    p.now = PANIC - 1;
    p.e.tick(p.now);
    p.finger(RSHIFT, true);
    assert!(!p.panic);
    p.now = PANIC;
    p.e.tick(p.now);
    p.drain();
    assert!(p.panic && !down(LCTRL));
    // Soltar um deles recomeça a conta.
    let mut p = Pc::new(all(), &[]);
    p.finger(LSHIFT, true);
    p.finger(RSHIFT, true);
    p.now = 2000;
    p.finger(LSHIFT, false);
    p.finger(LSHIFT, true);
    p.now = 4000;
    p.e.tick(p.now);
    p.drain();
    assert!(!p.panic);
}
#[test]
fn ouve_uma_tecla() {
    let mut p = Pc::new(vec![swap(A, B)], &[]);
    // Uma tecla sozinha, sem a troca que ela já tem, e sem chegar a programa nenhum.
    p.e.listen(true);
    p.tap(A);
    p.e.listen(true);
    p.finger(LWIN, true);
    p.finger(LCTRL, true);
    p.finger(0x54, true);
    p.finger(0x54, true);
    p.finger(LCTRL, false);
    p.finger(0x54, false);
    p.finger(LWIN, false);
    p.e.listen(true);
    p.tap(RSHIFT);
    p.e.listen(true);
    p.finger(RALT, true);
    p.tap(0x45);
    p.finger(RALT, false);
    assert_eq!(p.said(), "");
    assert_eq!(p.heard, [Chord::new(0, A), Chord::new(WIN | CTRL, 0x54), Chord::new(0, RSHIFT), Chord::new(GR, 0x45)]);
    // O Enter que apertou o botão não é a resposta.
    p.finger(ENTER, true);
    p.e.listen(true);
    p.finger(ENTER, true);
    p.finger(ENTER, false);
    assert_eq!((p.heard.len(), p.said().as_str()), (4, "+Enter +Enter -Enter"));
    p.tap(C);
    p.tap(A);
    assert_eq!((p.heard.len(), p.said().as_str()), (5, "+B -B"));
    p.calm();
}

#[test]
fn abreviacao_vira_texto() {
    let mut p = Pc::new(vec![], &[";fim"]);
    let word = |p: &mut Pc, s: &str| s.chars().for_each(|c| p.tap(if c == ';' { DOT } else { c.to_ascii_uppercase() as Key }));
    word(&mut p, "a;fi");
    p.tap(B);
    p.tap(BACK);
    assert!(p.asked.is_empty());
    p.said();
    word(&mut p, "m");
    assert_eq!(p.asked, [(0, 3)]);
    // Enquanto o texto é escrito, o que se digita espera, na ordem.
    p.tap(A);
    p.finger(LSHIFT, true);
    p.tap(B);
    assert_eq!(p.said(), "");
    p.finish(true);
    assert_eq!(p.said(), "+A -A +ShiftEsq +B -B");
    p.finger(LSHIFT, false);
    p.calm();
    // Quem escreve desistiu: a última letra aparece como sempre.
    p.said();
    word(&mut p, ";fim");
    p.finish(false);
    assert!(p.said().ends_with("+I -I +M -M"));
    p.calm();
}
#[test]
fn o_que_esvazia_as_letras() {
    let break_at = |f: &dyn Fn(&mut Pc)| {
        let mut p = Pc::new(vec![], &[";fim"]);
        [DOT, 0x46, 0x49].iter().for_each(|k| p.tap(*k));
        f(&mut p);
        p.tap(0x4d);
        p.asked.len()
    };
    assert_eq!(break_at(&|_| {}), 1);
    for k in [ENTER, LEFT, UP, TAB, ESC, 0x24, 0x2e, SPACE, 0xde] {
        assert_eq!(break_at(&|p| p.tap(k)), 0, "{k:x}");
    }
    assert_eq!(break_at(&|p| p.e.front("outro.exe")), 0);
    assert_eq!(break_at(&|p| p.e.forget()), 0);
    assert_eq!(break_at(&|p| p.e.blind(true)), 0);
    let ctrl = |p: &mut Pc| {
        p.finger(LCTRL, true);
        p.tap(C);
        p.finger(LCTRL, false);
    };
    assert_eq!(break_at(&ctrl), 0);
    // Num campo de senha nada é anotado, nem fica na memória.
    let mut p = Pc::new(vec![], &[";fim"]);
    p.e.blind(true);
    [DOT, 0x46, 0x49, 0x4d].iter().for_each(|k| p.tap(*k));
    assert!(p.asked.is_empty() && p.e.typed.is_empty());
    // Sem textos rápidos também não.
    let mut p = Pc::new(vec![swap(A, B)], &[]);
    p.tap(C);
    assert!(p.e.typed.is_empty());
}
#[test]
fn abreviacao_com_shift_embaixo() {
    let mut p = Pc::new(vec![], &["ab:"]);
    p.tap(A);
    p.tap(B);
    p.finger(LSHIFT, true);
    p.finger(DOT, true);
    // O texto não pode sair com o Shift apertado.
    assert_eq!(p.asked, [(0, 2)]);
    assert!(!down(LSHIFT));
    p.finish(true);
    assert!(down(LSHIFT));
    p.finger(DOT, false);
    p.finger(LSHIFT, false);
    p.calm();
}

struct Dice(u64);
impl Dice {
    fn roll(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}
const KEYS: [Key; 16] = [A, B, C, J, DOT, CAPS, ENTER, LEFT, LCTRL, RCTRL, LSHIFT, RSHIFT, LALT, RALT, LWIN, PAD_ENTER];

fn chance(d: &mut Dice) -> Vec<Rule> {
    let exe = ["a.exe", "b.exe"];
    (0..d.roll(7))
        .map(|_| {
            let plain = [A, B, C, J, DOT, ENTER, LEFT];
            let from = if d.roll(2) == 0 { Chord::new(0, KEYS[d.roll(16)]) } else { Chord::new(1 + d.roll(31) as u8, plain[d.roll(7)]) };
            let to = match d.roll(5) {
                0 => To::Off,
                1 | 2 => To::Press(Chord::new(0, KEYS[d.roll(16)])),
                _ => To::Press(Chord::new(d.roll(32) as u8, plain[d.roll(7)])),
            };
            let scope = match d.roll(4) {
                0 => Scope::Only(vec![exe[d.roll(2)].into()]),
                1 => Scope::Except(vec![exe[d.roll(2)].into()]),
                _ => Scope::All,
            };
            Rule { from, to, scope }
        })
        .collect()
}
/// Milhares de sequências ao acaso, com trocas ao acaso. No fim nada fica apertado.
#[test]
fn nada_fica_apertado() {
    for seed in 1..=20_000u64 {
        let mut d = Dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        let rules = chance(&mut d);
        let mut p = Pc::new(rules.clone(), &[";a", "bc"]);
        let mut hands: Vec<Key> = vec![];
        for _ in 0..d.roll(60) {
            match d.roll(24) {
                0 => p.e.front(["a.exe", "b.exe", "c.exe"][d.roll(3)]),
                1 if p.e.waiting() => p.finish(d.roll(2) == 0),
                2 if d.roll(4) == 0 => {
                    p.e.load(chance(&mut d), &["ab".into()]);
                    p.e.blind(false);
                    p.drain();
                }
                3 => p.e.blind(d.roll(2) == 0),
                // O teclado repete só a última.
                4..=7 if !hands.is_empty() => p.finger(hands[hands.len() - 1], true),
                8..=13 if !hands.is_empty() => {
                    let k = hands.remove(d.roll(hands.len()));
                    p.finger(k, false);
                }
                _ => {
                    let k = KEYS[d.roll(16)];
                    // Os dois Shifts juntos e o tempo parado não disparam a emergência.
                    if !hands.contains(&k) && hands.len() < 6 {
                        hands.push(k);
                        p.finger(k, true);
                    }
                }
            }
            // Sem nada no meio do caminho, quem passou está apertada mesmo.
            if p.e.active.is_none() && !p.e.waiting() {
                for h in &p.e.held {
                    assert!(!h.lifted && h.gives().is_none_or(down), "semente {seed}: {h:?} {rules:?}");
                }
            }
        }
        while !hands.is_empty() {
            let k = hands.remove(d.roll(hands.len()));
            p.finger(k, false);
        }
        while p.e.waiting() {
            p.finish(d.roll(2) == 0);
        }
        PC.with_borrow(|v| assert!(v.is_empty(), "semente {seed}: {v:x?} {rules:?}"));
        p.calm();
        assert!(!p.panic);
    }
}
/// Parar no meio de qualquer coisa solta tudo o que não está debaixo de um dedo.
#[test]
fn parar_a_qualquer_hora() {
    for seed in 1..=5_000u64 {
        let mut d = Dice(seed.wrapping_mul(0x2545_f491_4f6c_dd1d) | 1);
        let mut p = Pc::new(chance(&mut d), &[";a", "bc"]);
        let mut hands: Vec<Key> = vec![];
        for _ in 0..d.roll(30) {
            let k = KEYS[d.roll(16)];
            let i = hands.iter().position(|x| *x == k);
            match i {
                Some(i) => {
                    hands.remove(i);
                }
                None => hands.push(k),
            }
            p.finger(k, i.is_none());
        }
        p.e.stop();
        p.drain();
        let left = PC.with_borrow(|v| v.clone());
        // O AltGr embaixo traz o Ctrl inventado com ele.
        let gr = hands.contains(&RALT);
        assert!(left.iter().all(|k| hands.contains(k) || gr && *k == LCTRL), "semente {seed}: {left:x?} {hands:x?}");
        for k in hands {
            p.finger(k, false);
        }
        PC.with_borrow(|v| assert!(v.is_empty(), "semente {seed}: {v:x?}"));
    }
}
/// Um programa de fora das trocas recebe exatamente o que o teclado mandou.
#[test]
fn programa_excluido_intocado() {
    for seed in 1..=3_000u64 {
        let mut d = Dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        let rules = chance(&mut d).into_iter().map(|r| Rule { scope: Scope::Except(vec!["jogo.exe".into()]), ..r }).collect();
        let mut p = Pc::new(rules, &[]);
        p.e.front("jogo.exe");
        let (mut hands, mut sent): (Vec<Key>, Vec<(Key, bool)>) = (vec![], vec![]);
        for _ in 0..40 {
            let k = KEYS[d.roll(16)];
            let on = !hands.contains(&k);
            // O Ctrl inventado se mistura com o de verdade; ele tem o seu teste.
            if k == RALT {
                continue;
            }
            if on { hands.push(k) } else { hands.retain(|x| *x != k) }
            sent.push((k, on));
            p.finger(k, on);
        }
        assert_eq!(p.log, sent, "semente {seed}");
    }
}
/// Com trocas de uma por outra, a ordem do que sai é a do que entrou.
#[test]
fn a_ordem_nao_muda() {
    for seed in 1..=3_000u64 {
        let mut d = Dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        // Um giro das teclas: cada uma vira outra, sem duas iguais.
        let by = 1 + d.roll(6);
        let ring = [A, B, C, J, DOT, ENTER, LEFT];
        let to = |k: Key| ring.iter().position(|x| *x == k).map_or(k, |i| ring[(i + by) % 7]);
        let mut p = Pc::new(ring.iter().map(|k| swap(*k, to(*k))).collect(), &[]);
        let (mut hands, mut want): (Vec<Key>, Vec<(Key, bool)>) = (vec![], vec![]);
        for _ in 0..60 {
            let k = [A, B, C, J, DOT, ENTER, LEFT, CAPS, LSHIFT][d.roll(9)];
            let on = !hands.contains(&k) || d.roll(3) == 0;
            hands.retain(|x| *x != k);
            if on {
                hands.push(k);
            }
            want.push((to(k), on));
            p.finger(k, on);
        }
        assert_eq!(p.log, want, "semente {seed}");
    }
}
/// O que se digita enquanto um texto é escrito aparece depois dele, sem faltar nem trocar nada.
#[test]
fn a_ordem_com_textos() {
    for seed in 1..=3_000u64 {
        let mut d = Dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        let mut p = Pc::new(vec![swap(CAPS, C)], &[";a", "bcb"]);
        let texts = ["<um>", "<dois>"];
        let (mut page, mut want) = (String::new(), String::new());
        let mut last: Option<Key> = None;
        // Põe na página o que chegou aos programas.
        let print = |p: &mut Pc, page: &mut String| {
            for (k, on) in std::mem::take(&mut p.log) {
                if let (true, Sign::Char(c)) = (on, sign(k, false, false)) {
                    page.push(c);
                }
            }
        };
        let write = |p: &mut Pc, page: &mut String| {
            let (i, n) = p.asked.remove(0);
            page.truncate(page.len() - n);
            page.push_str(texts[i]);
            p.finish(true);
        };
        for _ in 0..80 {
            // Como quem digita depressa: a próxima desce antes de a anterior subir.
            let k = [A, B, CAPS, DOT, A][d.roll(5)];
            if last == Some(k) {
                p.finger(k, false);
                last = None;
            }
            p.finger(k, true);
            want.push(match sign(if k == CAPS { C } else { k }, false, false) {
                Sign::Char(c) => c,
                _ => unreachable!(),
            });
            for (s, t) in [(";a", texts[0]), ("bcb", texts[1])] {
                if want.ends_with(s) {
                    want.truncate(want.len() - s.len());
                    want.push_str(t);
                }
            }
            if let Some(l) = last.replace(k) {
                p.finger(l, false);
            }
            print(&mut p, &mut page);
            if !p.asked.is_empty() && d.roll(3) == 0 {
                write(&mut p, &mut page);
                print(&mut p, &mut page);
            }
        }
        while !p.asked.is_empty() {
            write(&mut p, &mut page);
            print(&mut p, &mut page);
        }
        assert_eq!(page, want, "semente {seed}");
    }
}
