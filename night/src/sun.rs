//! A que horas o sol nasce e se põe, só com a conta: nada é perguntado à internet.

/// Dias desde 1970 numa data do calendário.
pub fn day(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Sun {
    /// Minutos do dia em que nasce e em que se põe, no horário daqui.
    Turns(u32, u32),
    /// Perto dos polos há dias sem noite e dias sem sol.
    Up,
    Down,
}
/// `off`: quantos minutos o relógio daqui está à frente do de Greenwich.
pub fn sun(lat: f64, lon: f64, day: i64, off: i64) -> Sun {
    let (sin, cos) = (|d: f64| d.to_radians().sin(), |d: f64| d.to_radians().cos());
    // A equação do nascer do sol, com o dia contado a partir de 2000.
    let j = (day - 10_957) as f64 - lon / 360.0;
    let m = (357.5291 + 0.98560028 * j).rem_euclid(360.0);
    let c = 1.9148 * sin(m) + 0.02 * sin(2.0 * m) + 0.0003 * sin(3.0 * m);
    let l = (m + c + 282.9372).rem_euclid(360.0);
    let noon = j + 0.0053 * sin(m) - 0.0069 * sin(2.0 * l);
    let tilt = (sin(l) * sin(23.4397)).asin().to_degrees();
    let w = (sin(-0.833) - sin(lat) * sin(tilt)) / (cos(lat) * cos(tilt));
    if w <= -1.0 {
        return Sun::Up;
    }
    if w >= 1.0 {
        return Sun::Down;
    }
    let half = w.acos().to_degrees() / 360.0;
    // Aqui o dia começa ao meio-dia de Greenwich.
    let at = |t: f64| ((t + 0.5) * 1440.0).round() as i64 + off;
    Sun::Turns(at(noon - half).rem_euclid(1440) as u32, at(noon + half).rem_euclid(1440) as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dias() {
        assert_eq!((day(1970, 1, 1), day(2000, 1, 1), day(2024, 2, 29), day(2024, 3, 1)), (0, 10_957, 19_782, 19_783));
    }
    /// Horários publicados destas cidades, com folga de 3 minutos.
    #[test]
    fn nasce_e_se_poe() {
        let near = |s: Sun, rise: (u32, u32), set: (u32, u32)| {
            let Sun::Turns(a, b) = s else { panic!("{s:?}") };
            assert!(a.abs_diff(rise.0 * 60 + rise.1) <= 3 && b.abs_diff(set.0 * 60 + set.1) <= 3, "{}:{:02} {}:{:02}", a / 60, a % 60, b / 60, b % 60);
        };
        near(sun(51.5, -0.12, day(2026, 6, 21), 60), (4, 43), (21, 21));
        near(sun(-23.55, -46.63, day(2026, 12, 21), -180), (5, 17), (18, 52));
        near(sun(-23.55, -46.63, day(2026, 6, 21), -180), (6, 47), (17, 28));
        assert_eq!((sun(78.2, 15.6, day(2026, 6, 21), 120), sun(78.2, 15.6, day(2026, 12, 21), 60)), (Sun::Up, Sun::Down));
    }
}
