//! Onde cada ícone fica: colunas de cima para baixo, da esquerda para a direita, como no Windows.
use std::collections::{HashMap, HashSet};

pub type Cell = (i32, i32);

/// Cada tela tem as suas colunas: as da segunda começam em `STEP`, as da terceira em duas vezes isso.
pub const STEP: i32 = 1000;

/// Todos os lugares, tela por tela.
fn all(rooms: &[Cell]) -> impl Iterator<Item = Cell> + '_ {
    rooms.iter().enumerate().flat_map(|(s, r)| (0..r.0.max(1)).flat_map(move |x| (0..r.1.max(1)).map(move |y| (s as i32 * STEP + x, y))))
}
fn fits(c: Cell, rooms: &[Cell]) -> bool {
    c.0 >= 0 && c.1 >= 0 && rooms.get((c.0 / STEP) as usize).is_some_and(|r| c.0 % STEP < r.0.max(1) && c.1 < r.1.max(1))
}
/// Um lugar para cada nome; `rooms` diz quantas colunas e linhas cada tela tem. Quem tem lugar
/// guardado fica nele; quem não cabe mais, perdeu a tela ou é novo vai para o primeiro livre, sem
/// perder o que estava guardado.
pub fn seat(saved: &HashMap<String, Cell>, names: &[String], rooms: &[Cell]) -> Vec<Cell> {
    let mut used = HashSet::new();
    let mut out: Vec<Option<Cell>> = names.iter().map(|n| saved.get(n).copied().filter(|c| fits(*c, rooms) && used.insert(*c))).collect();
    let mut free = all(rooms).filter(|c| !used.contains(c)).collect::<Vec<_>>().into_iter();
    let last = all(rooms).last().unwrap_or_default();
    for o in &mut out {
        // Com as telas cheias, os que sobram dividem o último lugar.
        o.get_or_insert_with(|| free.next().unwrap_or(last));
    }
    out.into_iter().flatten().collect()
}
/// Os lugares livres mais perto de onde foram soltos, na mesma tela enquanto houver.
pub fn settle(taken: &HashSet<Cell>, want: &[Cell], rooms: &[Cell]) -> Vec<Cell> {
    let mut used = taken.clone();
    want.iter()
        .map(|w| {
            let c = all(rooms).filter(|c| !used.contains(c)).min_by_key(|c| ((c.0 - w.0).pow(2) + (c.1 - w.1).pow(2), c.0, c.1)).unwrap_or(*w);
            used.insert(c);
            c
        })
        .collect()
}
/// O vizinho na direção da seta: o mais perto, com preferência por quem está na mesma linha.
pub fn next(from: Cell, all: &[Cell], (dx, dy): Cell) -> Option<usize> {
    let far = |c: &Cell| {
        let (x, y) = (c.0 - from.0, c.1 - from.1);
        let (on, off) = (x * dx + y * dy, (x * dy).abs() + (y * dx).abs());
        (on > 0).then_some(on + off * 3)
    };
    all.iter().enumerate().filter_map(|(i, c)| Some((far(c)?, i))).min().map(|x| x.1)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cada_um_no_seu_lugar() {
        let names: Vec<String> = ["a", "b", "c", "d"].map(String::from).to_vec();
        let saved = HashMap::from([("b".to_string(), (0, 0)), ("c".to_string(), (9, 9)), ("d".to_string(), (0, 0))]);
        // "c" está fora da tela e "d" repete: vão para os livres.
        assert_eq!(seat(&saved, &names, &[(3, 2)]), [(0, 1), (0, 0), (1, 0), (1, 1)]);
        // Tela pequena demais: ninguém some.
        assert_eq!(seat(&saved, &names, &[(1, 2)]), [(0, 1), (0, 0), (0, 1), (0, 1)]);
        assert_eq!(seat(&saved, &names, &[(0, 0)]).len(), 4);
    }
    #[test]
    fn solta_perto() {
        let taken = HashSet::from([(1, 1)]);
        assert_eq!(settle(&taken, &[(1, 1), (5, 9)], &[(3, 3)]), [(0, 1), (2, 2)]);
        // Dois juntos não caem no mesmo lugar, e com tudo cheio ainda há resposta.
        let v = settle(&HashSet::new(), &[(0, 0), (0, 0), (0, 0)], &[(1, 2)]);
        assert_eq!(v, [(0, 0), (0, 1), (0, 0)]);
    }
    #[test]
    fn duas_telas() {
        let names: Vec<String> = ["a", "b", "c"].map(String::from).to_vec();
        let saved = HashMap::from([("a".to_string(), (STEP + 1, 0)), ("b".to_string(), (0, 0))]);
        assert_eq!(seat(&saved, &names, &[(2, 2), (2, 2)]), [(STEP + 1, 0), (0, 0), (0, 1)]);
        // Sem a segunda tela o ícone vem para a principal; com ela de volta, volta também.
        assert_eq!(seat(&saved, &names, &[(2, 2)]), [(0, 1), (0, 0), (1, 0)]);
        // A principal cheia continua na outra.
        assert_eq!(seat(&HashMap::new(), &names, &[(1, 1), (1, 2)]), [(0, 0), (STEP, 0), (STEP, 1)]);
        // Solto na segunda, fica na segunda até ela encher.
        assert_eq!(settle(&HashSet::from([(STEP, 0)]), &[(STEP, 0), (STEP, 0)], &[(5, 5), (1, 2)]), [(STEP, 1), (4, 0)]);
    }
    #[test]
    fn setas() {
        let all = [(0, 0), (0, 1), (2, 0), (1, 5)];
        assert_eq!(next((0, 0), &all, (0, 1)), Some(1));
        assert_eq!(next((0, 0), &all, (1, 0)), Some(2));
        assert_eq!(next((0, 0), &all, (-1, 0)), None);
        assert_eq!(next((2, 0), &all, (-1, 0)), Some(0));
    }
}
