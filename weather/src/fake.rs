//! Respostas inventadas para a versão de teste: cidades que não existem e um tempo escolhido por
//! `SMOOTH_WEATHER_TEMPO` (sol, parcial, chuva, trovoada, neve, neblina, noite, sem-rede).
use crate::data::{civil, day, unix, Town, DAY};
use smooth_base::files::plain;

const NAMES: [(&str, &str, f64, f64); 4] =
    [("Vila Aurora", "Serra Clara, Brasil", -20.0, -45.0), ("Porto Sereno", "Costa Mansa, Portugal", 40.0, -9.0), ("Monte Alvo", "Alpes de Lã, Suíça", 46.0, 8.0), ("Vila Aurora do Norte", "Rio Largo, Brasil", -5.0, -47.0)];

fn scene() -> String {
    std::env::var("SMOOTH_WEATHER_TEMPO").unwrap_or_default()
}
/// O relógio da versão de teste está parado, para as fotos saírem iguais.
pub fn clock() -> i64 {
    if !cfg!(debug_assertions) {
        return unix();
    }
    let h = if scene() == "noite" { 25 } else { 17 };
    (day(2026, 12, 28) * DAY + h * 60 + 30) * 60
}
pub fn home() -> Vec<Town> {
    NAMES[..3].iter().map(|n| Town { name: n.0.into(), region: n.1.into(), lat: n.2, lon: n.3 }).collect()
}
pub fn towns(q: &str) -> Result<String, String> {
    if scene() == "sem-rede" {
        return Err(smooth_base::tr!("Sem conexão com a internet").into());
    }
    let v: Vec<String> = NAMES.iter().filter(|n| plain(n.0).starts_with(&plain(q))).map(|n| { let (a, c) = n.1.split_once(", ").unwrap(); format!(r#"{{"name":"{}","admin1":"{a}","country":"{c}","latitude":{},"longitude":{}}}"#, n.0, n.2, n.3) }).collect();
    Ok(format!(r#"{{"results":[{}]}}"#, v.join(",")))
}
pub fn cast(t: &Town) -> Result<(String, String), String> {
    let s = scene();
    if s == "sem-rede" {
        return Err(smooth_base::tr!("Sem conexão com a internet").into());
    }
    Ok(make(t, &s, clock()))
}
pub fn make(t: &Town, scene: &str, now: i64) -> (String, String) {
    let (zone, base, first) = match t.lat as i32 {
        -20 | -5 => (-180, 24.0, None),
        46 => (60, -3.0, Some(73)),
        _ => (0, 13.0, Some(2)),
    };
    let code = first.unwrap_or(match scene {
        "chuva" => 63,
        "trovoada" => 95,
        "neve" => 73,
        "neblina" => 45,
        "parcial" => 2,
        _ => 0,
    });
    let base = if first.is_none() && scene == "neve" { -2.0 } else { base };
    let here = now / 60 + zone;
    let today = here.div_euclid(DAY);
    let wet = [51, 63, 95, 73].contains(&code);
    let date = |d: i64| { let (y, m, d) = civil(d); format!("{y:04}-{m:02}-{d:02}") };
    let when = |t: i64| format!("{}T{}", date(t.div_euclid(DAY)), crate::data::clock(t));
    // De manhã frio, às três da tarde quente; cada dia um pouco diferente.
    let temp = |t: i64| { let (d, h) = (t.div_euclid(DAY) - today, t.rem_euclid(DAY) as f64 / 60.0); base - 0.4 * (d % 4) as f64 + if wet { 2.5 } else { 5.5 } * ((h - 15.0) / 24.0 * std::f64::consts::TAU).cos() };
    let sky = |t: i64| match (t.div_euclid(DAY) - today, t.rem_euclid(DAY) / 60) {
        (0, _) => code,
        (d, h) => [[code, 2, 2, 3], [0, 1, 2, 1], [3, 61, 80, 61], [2, 95, 95, 3], [1, 0, 0, 2]][(d as usize) % 5][h as usize / 6],
    };
    let chance = |t: i64| { let h = t.rem_euclid(DAY) / 60; match sky(t) { 95 => 85, 61.. => (50 + (h * 7) % 35).min(90), 45 => 10, 3 => 20, 2 => 10 + h % 9, _ => 0 } };
    let lit = |t: i64| (320..1130).contains(&t.rem_euclid(DAY));
    let hours: Vec<i64> = (0..240).map(|h| today * DAY + h * 60).collect();
    let days: Vec<i64> = (today..today + 10).collect();
    let row = |v: Vec<String>| v.join(",");
    let h = |f: &dyn Fn(i64) -> String| row(hours.iter().map(|t| f(*t)).collect());
    let d = |f: &dyn Fn(i64) -> String| row(days.iter().map(|t| f(*t)).collect());
    let noon = |d: i64| d * DAY + 15 * 60;
    let day = lit(here) as u8;
    let main = format!(
        r#"{{"utc_offset_seconds":{},"current":{{"time":"{}","temperature_2m":{:.1},"apparent_temperature":{:.1},"relative_humidity_2m":{},"is_day":{day},"weather_code":{code},"pressure_msl":1013.6,"wind_speed_10m":14.2,"wind_direction_10m":135,"wind_gusts_10m":28.4}},"hourly":{{"time":[{}],"temperature_2m":[{}],"weather_code":[{}],"precipitation_probability":[{}],"is_day":[{}],"uv_index":[{}],"visibility":[{}]}},"daily":{{"time":[{}],"weather_code":[{}],"temperature_2m_max":[{}],"temperature_2m_min":[{}],"sunrise":[{}],"sunset":[{}],"uv_index_max":[{}],"precipitation_sum":[{}],"precipitation_probability_max":[{}]}}}}"#,
        zone * 60,
        when(here),
        temp(here),
        temp(here) + 1.6,
        if wet { 88 } else { 54 },
        h(&|t| format!("\"{}\"", when(t))),
        h(&|t| format!("{:.1}", temp(t))),
        h(&|t| sky(t).to_string()),
        h(&|t| chance(t).to_string()),
        h(&|t| (lit(t) as u8).to_string()),
        h(&|t| format!("{:.1}", if lit(t) { 9.0 * ((t.rem_euclid(DAY) - 720) as f64 / 420.0 * 1.5).cos().max(0.0) } else { 0.0 })),
        h(&|_| if code == 45 { "600".into() } else { "24140".to_string() }),
        d(&|x| format!("\"{}\"", date(x))),
        d(&|x| sky(noon(x)).to_string()),
        d(&|x| format!("{:.1}", temp(noon(x)))),
        d(&|x| format!("{:.1}", temp(x * DAY + 3 * 60))),
        d(&|x| format!("\"{}\"", when(x * DAY + 321))),
        d(&|x| format!("\"{}\"", when(x * DAY + 1129))),
        d(&|_| "9.1".into()),
        d(&|x| if chance(noon(x)) > 40 { "12.4".into() } else { "0".to_string() }),
        d(&|x| chance(noon(x)).to_string()),
    );
    (main, r#"{"current":{"european_aqi":32}}"#.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data;
    #[test]
    fn a_resposta_inventada_se_le() {
        for t in home() {
            for s in ["sol", "chuva", "noite", "neve"] {
                let (a, b) = make(&t, s, clock());
                let c = data::read(&a).unwrap();
                assert_eq!((c.hours.len(), c.days.len(), data::read_air(&b)), (240, 10, Some(32.0)));
                let now = c.now(clock());
                assert_eq!((c.next(now).len(), c.ahead(now).len()), (24, 10));
                assert!(c.next(now)[0].at <= now && now < c.next(now)[1].at);
            }
        }
        assert_eq!(data::towns(&towns("vila").unwrap()).len(), 2);
    }
}
