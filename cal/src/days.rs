//! Os feriados nacionais do Brasil, contados e não baixados.
use crate::ics::Event;
use crate::time::{day, DAY};

/// O domingo de Páscoa (algoritmo de Meeus).
fn easter(y: i32) -> i64 {
    let (a, b, c) = (y % 19, y / 100, y % 100);
    let h = (19 * a + b - b / 4 - (b - (b + 8) / 25 + 1) / 3 + 15) % 30;
    let l = (32 + 2 * (b % 4) + 2 * (c / 4) - h - c % 4) % 7;
    let n = h + l - 7 * ((a + 11 * h + 22 * l) / 451) + 114;
    day(y, (n / 31) as u32, (n % 31 + 1) as u32)
}
pub fn all(from: i32, to: i32) -> Vec<Event> {
    let mut v = vec![];
    for y in from..=to {
        let e = easter(y);
        let mut put = |d: i64, title: &str| v.push(Event { title: title.into(), start: d * DAY, len: DAY, all: true, ..Default::default() });
        for (m, d, t) in [(1, 1, "Confraternização Universal"), (4, 21, "Tiradentes"), (5, 1, "Dia do Trabalho"), (9, 7, "Independência"), (10, 12, "Nossa Senhora Aparecida"), (11, 2, "Finados"), (11, 15, "Proclamação da República"), (12, 25, "Natal")] {
            put(day(y, m, d), t);
        }
        // Nacional desde a lei 14.759, de 2023.
        if y >= 2024 {
            put(day(y, 11, 20), "Consciência Negra");
        }
        for (n, t) in [(-48, "Carnaval (facultativo)"), (-47, "Carnaval (facultativo)"), (-2, "Sexta-feira Santa"), (0, "Páscoa"), (60, "Corpus Christi (facultativo)")] {
            put(e + n, t);
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pascoa() {
        for (y, m, d) in [(2024, 3, 31), (2025, 4, 20), (2026, 4, 5), (2027, 3, 28), (2038, 4, 25)] {
            assert_eq!(easter(y), day(y, m, d));
        }
        let v = all(2026, 2026);
        assert!(v.iter().any(|e| e.start == day(2026, 2, 17) * DAY) && v.iter().any(|e| e.start == day(2026, 6, 4) * DAY));
    }
}
