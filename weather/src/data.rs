//! A previsão: leitura do que a open-meteo responde, horas no fuso da cidade, unidades e escalas.
use smooth_base::{lang, tr};
use std::time::{SystemTime, UNIX_EPOCH};
use windows::core::HSTRING;
use windows::Data::Json::{JsonArray, JsonObject, JsonValueType};

pub const DAY: i64 = 1440;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sky {
    Clear,
    Partly,
    Cloudy,
    Fog,
    Rain,
    Snow,
    Storm,
}
/// Os códigos são os da Organização Meteorológica Mundial.
pub fn sky(code: i64) -> Sky {
    match code {
        0 | 1 => Sky::Clear,
        2 => Sky::Partly,
        45 | 48 => Sky::Fog,
        51..=67 | 80..=82 => Sky::Rain,
        71..=77 | 85 | 86 => Sky::Snow,
        95.. => Sky::Storm,
        _ => Sky::Cloudy,
    }
}
pub fn says(code: i64) -> &'static str {
    match code {
        0 => tr!("Céu limpo"),
        1 => tr!("Quase sem nuvens"),
        2 => tr!("Parcialmente nublado"),
        45 | 48 => tr!("Neblina"),
        51..=55 => tr!("Garoa"),
        56 | 57 | 66 | 67 => tr!("Chuva congelante"),
        61 => tr!("Chuva fraca"),
        63 => tr!("Chuva"),
        65 => tr!("Chuva forte"),
        71 => tr!("Neve fraca"),
        73 | 77 => tr!("Neve"),
        75 => tr!("Neve forte"),
        80..=82 => tr!("Pancadas de chuva"),
        85 | 86 => tr!("Pancadas de neve"),
        95 => tr!("Trovoada"),
        96.. => tr!("Trovoada com granizo"),
        _ => tr!("Nublado"),
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Town {
    pub name: String,
    pub region: String,
    pub lat: f64,
    pub lon: f64,
}
impl Town {
    /// Identifica a cidade, na lista e no nome do arquivo.
    pub fn key(&self) -> String {
        format!("{:.3}_{:.3}", self.lat, self.lon)
    }
}
/// Uma linha para o arquivo de estado.
pub fn write_towns(v: &[Town]) -> String {
    let clean = |s: &str| s.replace(['|', ';', '\n'], " ");
    v.iter().map(|t| format!("{}|{}|{:.4}|{:.4}", clean(&t.name), clean(&t.region), t.lat, t.lon)).collect::<Vec<_>>().join(";")
}
pub fn read_towns(s: &str) -> Vec<Town> {
    let one = |l: &str| {
        let v: Vec<&str> = l.split('|').collect();
        let [name, region, lat, lon] = v[..] else { return None };
        let (lat, lon) = (lat.parse().ok()?, lon.parse().ok()?);
        place(lat, lon).then(|| Town { name: name.into(), region: region.into(), lat, lon })
    };
    s.split(';').filter_map(one).collect()
}
fn place(lat: f64, lon: f64) -> bool {
    (-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon)
}

// ---- JSON: o que falta vira `None`, nunca um erro ---------------------------------------------

fn object(s: &str) -> Option<JsonObject> {
    JsonObject::Parse(&HSTRING::from(s)).ok()
}
fn is(o: &JsonObject, k: &str, t: JsonValueType) -> Option<HSTRING> {
    let k = HSTRING::from(k);
    (o.HasKey(&k).ok()? && o.GetNamedValue(&k).ok()?.ValueType().ok()? == t).then_some(k)
}
fn num(o: &JsonObject, k: &str) -> Option<f64> {
    o.GetNamedNumber(&is(o, k, JsonValueType::Number)?).ok()
}
fn text(o: &JsonObject, k: &str) -> Option<String> {
    Some(o.GetNamedString(&is(o, k, JsonValueType::String)?).ok()?.to_string())
}
fn sub(o: &JsonObject, k: &str) -> Option<JsonObject> {
    o.GetNamedObject(&is(o, k, JsonValueType::Object)?).ok()
}
fn list(o: &JsonObject, k: &str) -> Option<JsonArray> {
    o.GetNamedArray(&is(o, k, JsonValueType::Array)?).ok()
}
fn nums(o: &JsonObject, k: &str) -> Vec<Option<f32>> {
    let Some(a) = list(o, k) else { return vec![] };
    (0..a.Size().unwrap_or(0)).map(|i| a.GetAt(i).ok().filter(|v| v.ValueType() == Ok(JsonValueType::Number)).and_then(|v| v.GetNumber().ok()).map(|v| v as f32)).collect()
}
fn texts(o: &JsonObject, k: &str) -> Vec<String> {
    let Some(a) = list(o, k) else { return vec![] };
    (0..a.Size().unwrap_or(0)).map(|i| a.GetStringAt(i).map(|s| s.to_string()).unwrap_or_default()).collect()
}

pub fn towns(json: &str) -> Vec<Town> {
    let Some(a) = object(json).and_then(|o| list(&o, "results")) else { return vec![] };
    let one = |i| {
        let o = a.GetObjectAt(i).ok()?;
        let region = [text(&o, "admin1"), text(&o, "country")].into_iter().flatten().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(", ");
        let t = Town { name: text(&o, "name")?, region, lat: num(&o, "latitude")?, lon: num(&o, "longitude")? };
        place(t.lat, t.lon).then_some(t)
    };
    (0..a.Size().unwrap_or(0)).filter_map(one).collect()
}

/// Os minutos são contados desde 1970 no relógio da cidade.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hour {
    pub at: i64,
    pub temp: f32,
    pub code: i64,
    pub rain: Option<f32>,
    pub day: bool,
    pub uv: Option<f32>,
    pub sight: Option<f32>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Date {
    pub day: i64,
    pub low: f32,
    pub high: f32,
    pub code: i64,
    pub rise: Option<i64>,
    pub set: Option<i64>,
    pub uv: Option<f32>,
    pub rain: Option<f32>,
    pub chance: Option<f32>,
}
/// Tudo em °C, km/h, mm, metros e hPa.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cast {
    /// Minutos entre o relógio da cidade e o de Londres.
    pub offset: i64,
    pub temp: f32,
    pub code: i64,
    pub day: bool,
    pub feels: Option<f32>,
    pub humid: Option<f32>,
    pub wind: Option<f32>,
    pub gust: Option<f32>,
    /// De onde o vento vem, em graus.
    pub from: Option<f32>,
    pub press: Option<f32>,
    pub hours: Vec<Hour>,
    pub days: Vec<Date>,
    /// Índice europeu de qualidade do ar.
    pub air: Option<f32>,
}

/// "2026-12-24" ou "2026-12-24T11:00".
fn stamp(s: &str) -> Option<i64> {
    let n = |a: usize, b: usize| s.get(a..b)?.parse::<u32>().ok();
    let (m, d) = (n(5, 7).filter(|m| (1..=12).contains(m))?, n(8, 10).filter(|d| (1..=31).contains(d))?);
    let t = if s.len() > 10 { n(11, 13)? * 60 + n(14, 16)? } else { 0 };
    Some(day(n(0, 4)? as i32, m, d) * DAY + t as i64)
}

pub fn read(json: &str) -> Option<Cast> {
    let v = object(json)?;
    let c = sub(&v, "current")?;
    let f = |k: &str| num(&c, k).map(|x| x as f32);
    let mut o = Cast {
        offset: num(&v, "utc_offset_seconds").unwrap_or(0.0) as i64 / 60,
        temp: f("temperature_2m")?,
        code: num(&c, "weather_code").unwrap_or(3.0) as i64,
        day: num(&c, "is_day") != Some(0.0),
        feels: f("apparent_temperature"),
        humid: f("relative_humidity_2m"),
        wind: f("wind_speed_10m"),
        gust: f("wind_gusts_10m"),
        from: f("wind_direction_10m"),
        press: f("pressure_msl"),
        ..Default::default()
    };
    let at = |v: &[Option<f32>], i: usize| v.get(i).copied().flatten();
    if let Some(h) = sub(&v, "hourly") {
        let g = |k| nums(&h, k);
        let (temp, code, rain, lit, uv, sight) = (g("temperature_2m"), g("weather_code"), g("precipitation_probability"), g("is_day"), g("uv_index"), g("visibility"));
        o.hours = texts(&h, "time")
            .iter()
            .enumerate()
            // Uma hora sem temperatura não tem o que mostrar.
            .filter_map(|(i, t)| Some(Hour { at: stamp(t)?, temp: at(&temp, i)?, code: at(&code, i).unwrap_or(3.0) as i64, rain: at(&rain, i), day: at(&lit, i) != Some(0.0), uv: at(&uv, i), sight: at(&sight, i) }))
            .collect();
    }
    if let Some(d) = sub(&v, "daily") {
        let g = |k| nums(&d, k);
        let (low, high, code, uv, rain, chance) = (g("temperature_2m_min"), g("temperature_2m_max"), g("weather_code"), g("uv_index_max"), g("precipitation_sum"), g("precipitation_probability_max"));
        let (rise, set) = (texts(&d, "sunrise"), texts(&d, "sunset"));
        // Perto dos polos o sol pode não nascer: a resposta vem com a hora zerada.
        let sun = |v: &[String], i: usize, day: i64| v.get(i).and_then(|s| stamp(s)).filter(|t| t.div_euclid(DAY) == day);
        o.days = texts(&d, "time")
            .iter()
            .enumerate()
            .filter_map(|(i, t)| {
                let day = stamp(t)?.div_euclid(DAY);
                Some(Date { day, low: at(&low, i)?, high: at(&high, i)?, code: at(&code, i).unwrap_or(3.0) as i64, rise: sun(&rise, i, day), set: sun(&set, i, day).filter(|s| sun(&rise, i, day) != Some(*s)), uv: at(&uv, i), rain: at(&rain, i), chance: at(&chance, i) })
            })
            .collect();
    }
    Some(o)
}
pub fn read_air(json: &str) -> Option<f32> {
    num(&sub(&object(json)?, "current")?, "european_aqi").map(|v| v as f32)
}

impl Cast {
    /// Que horas são lá.
    pub fn now(&self, unix: i64) -> i64 {
        unix.div_euclid(60) + self.offset
    }
    /// A hora em curso e as 23 seguintes.
    pub fn next(&self, now: i64) -> &[Hour] {
        let from = self.hours.iter().position(|h| h.at + 60 > now).unwrap_or(self.hours.len());
        &self.hours[from..(from + 24).min(self.hours.len())]
    }
    pub fn of_day(&self, day: i64) -> &[Hour] {
        let of = |h: &Hour| h.at.div_euclid(DAY) == day;
        let from = self.hours.iter().position(of).unwrap_or(self.hours.len());
        let n = self.hours[from..].iter().take_while(|h| of(h)).count();
        &self.hours[from..from + n]
    }
    /// De hoje em diante: uma previsão guardada pode ter dias que já passaram.
    pub fn ahead(&self, now: i64) -> &[Date] {
        let from = self.days.iter().position(|d| d.day >= now.div_euclid(DAY)).unwrap_or(self.days.len());
        &self.days[from..]
    }
}

// ---- calendário -------------------------------------------------------------------------------

pub fn day(y: i32, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y as i64 - 1 } else { y as i64 };
    let e = y.div_euclid(400);
    let o = y - e * 400;
    let n = (153 * ((m as i64 + 9) % 12) + 2) / 5 + d as i64 - 1;
    e * 146097 + o * 365 + o / 4 - o / 100 + n - 719468
}
pub fn civil(z: i64) -> (i32, u32, u32) {
    let z = z + 719468;
    let e = z.div_euclid(146097);
    let o = z - e * 146097;
    let y = (o - o / 1460 + o / 36524 - o / 146096) / 365;
    let n = o - (365 * y + y / 4 - y / 100);
    let m = (5 * n + 2) / 153;
    let (d, m) = ((n - (153 * m + 2) / 5 + 1) as u32, if m < 10 { m + 3 } else { m - 9 } as u32);
    ((y + e * 400 + (m <= 2) as i64) as i32, m, d)
}
fn weekday(d: i64) -> usize {
    (d + 3).rem_euclid(7) as usize
}
pub fn short_day(d: i64) -> &'static str {
    [tr!("seg"), tr!("ter"), tr!("qua"), tr!("qui"), tr!("sex"), tr!("sáb"), tr!("dom")][weekday(d)]
}
/// "quinta-feira, 31 de dezembro"
pub fn long_day(d: i64) -> String {
    let w = [tr!("segunda-feira"), tr!("terça-feira"), tr!("quarta-feira"), tr!("quinta-feira"), tr!("sexta-feira"), tr!("sábado"), tr!("domingo")][weekday(d)];
    let (_, m, n) = civil(d);
    let m = [tr!("janeiro"), tr!("fevereiro"), tr!("março"), tr!("abril"), tr!("maio"), tr!("junho"), tr!("julho"), tr!("agosto"), tr!("setembro"), tr!("outubro"), tr!("novembro"), tr!("dezembro")][m as usize - 1];
    tr!("{}, {} de {}", w, n, m)
}
pub fn clock(t: i64) -> String {
    format!("{:02}:{:02}", t.rem_euclid(DAY) / 60, t.rem_euclid(60))
}
/// O relógio deste computador, em minutos.
pub fn here(unix: i64) -> i64 {
    if cfg!(debug_assertions) {
        return unix.div_euclid(60) - 180;
    }
    use windows::Win32::{Foundation::SYSTEMTIME, System::Time::SystemTimeToTzSpecificLocalTime};
    let t = unix.div_euclid(60);
    let (y, m, d) = civil(t.div_euclid(DAY));
    let r = t.rem_euclid(DAY) as u16;
    let u = SYSTEMTIME { wYear: y as u16, wMonth: m as u16, wDay: d as u16, wHour: r / 60, wMinute: r % 60, ..Default::default() };
    let mut l = SYSTEMTIME::default();
    if unsafe { SystemTimeToTzSpecificLocalTime(None, &u, &mut l) }.is_err() {
        return t;
    }
    day(l.wYear as i32, l.wMonth as u32, l.wDay as u32) * DAY + l.wHour as i64 * 60 + l.wMinute as i64
}
pub fn unix() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

// ---- unidades ---------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Speed {
    Kmh,
    Ms,
    Mph,
}
pub const SPEEDS: [(Speed, &str); 3] = [(Speed::Kmh, "km/h"), (Speed::Ms, "m/s"), (Speed::Mph, "mph")];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Units {
    pub hot: bool,
    pub speed: Speed,
}
fn point(v: f32, places: usize) -> String {
    format!("{v:.places$}").replace('.', lang::comma())
}
impl Units {
    pub fn degrees(&self, c: f32) -> f32 {
        if self.hot { c * 1.8 + 32.0 } else { c }
    }
    /// Sem o "-0" que sai de -0,4.
    pub fn temp(&self, c: f32) -> String {
        format!("{}°", self.degrees(c).round() as i32)
    }
    pub fn unit(&self) -> &'static str {
        SPEEDS[self.speed as usize].1
    }
    pub fn wind(&self, kmh: f32) -> String {
        let v = match self.speed {
            Speed::Kmh => kmh,
            Speed::Ms => kmh / 3.6,
            Speed::Mph => kmh / 1.609_344,
        };
        // Um metro por segundo já é muita diferença para arredondar.
        if self.speed == Speed::Ms && v < 10.0 { point(v, 1) } else { point(v, 0) }
    }
    pub fn far(&self, m: f32) -> String {
        let (v, unit) = if self.speed == Speed::Mph { (m / 1609.344, "mi") } else { (m / 1000.0, "km") };
        format!("{} {unit}", if v < 10.0 { point(v, 1) } else { point(v, 0) })
    }
}
pub fn water(mm: f32) -> String {
    format!("{} mm", if mm < 10.0 && mm > 0.0 { point(mm, 1) } else { point(mm, 0) })
}
/// De onde vem o vento, em oito direções.
pub fn compass(deg: f32) -> usize {
    ((deg.rem_euclid(360.0) + 22.5) / 45.0) as usize % 8
}

// ---- escalas ----------------------------------------------------------------------------------

/// Os extremos de uma linha de temperaturas. Um dia parado não vira uma montanha-russa: a escala tem
/// pelo menos seis graus.
pub fn span(v: impl Iterator<Item = f32>) -> (f32, f32) {
    let (lo, hi) = v.fold((f32::MAX, f32::MIN), |(a, b), x| (a.min(x), b.max(x)));
    if lo > hi {
        return (0.0, 1.0);
    }
    let more = (6.0 - (hi - lo)).max(0.0) / 2.0;
    (lo - more, hi + more)
}
/// Onde um valor cai entre os extremos, de 0 a 1.
pub fn part(v: f32, (lo, hi): (f32, f32)) -> f32 {
    ((v - lo) / (hi - lo).max(0.001)).clamp(0.0, 1.0)
}

/// Uma curva que passa pelos pontos sem degraus nem passar da conta: seis pedaços por hora.
pub fn smooth(v: &[f32]) -> Vec<f32> {
    const N: usize = 6;
    let at = |i: isize| v[i.clamp(0, v.len() as isize - 1) as usize];
    let mut o = vec![];
    for i in 0..v.len().saturating_sub(1) as isize {
        let (a, b, c, d) = (at(i - 1), at(i), at(i + 1), at(i + 2));
        for j in 0..N {
            let t = j as f32 / N as f32;
            let y = b + 0.5 * t * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a)));
            o.push(y.clamp(b.min(c), b.max(c)));
        }
    }
    o.extend(v.last());
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    const SMALL: &str = r#"{"utc_offset_seconds":-10800,"current":{"time":"2026-12-24T11:15","temperature_2m":5.1,"apparent_temperature":2.0,"wind_speed_10m":9,"wind_direction_10m":200,"relative_humidity_2m":80,"weather_code":61,"is_day":1},
      "hourly":{"time":["2026-12-24T10:00","2026-12-24T11:00","2026-12-24T12:00","2026-12-25T00:00"],"temperature_2m":[4,5,null,7],"weather_code":[3,61,0,95],"precipitation_probability":[1,2],"is_day":[1,1,1,0]},
      "daily":{"time":["2026-12-24","2026-12-25"],"temperature_2m_min":[1,2],"temperature_2m_max":[7,8],"weather_code":[95,null],"sunrise":["2026-12-24T05:20","1970-01-01T00:00"],"sunset":["2026-12-24T18:50"]}}"#;
    #[test]
    fn le_a_resposta() {
        let c = read(SMALL).unwrap();
        assert_eq!((c.offset, c.temp, c.feels, c.wind, c.from, c.humid, c.code, c.day), (-180, 5.1, Some(2.0), Some(9.0), Some(200.0), Some(80.0), 61, true));
        // A hora sem temperatura sai; a chuva que falta é "não sei", não zero.
        assert_eq!(c.hours.len(), 3);
        assert_eq!((c.hours[1].rain, c.hours[2].rain, c.hours[2].day), (Some(2.0), None, false));
        let d = &c.days;
        assert_eq!((d.len(), d[0].low, d[0].high, d[1].code), (2, 1.0, 7.0, 3));
        assert_eq!((d[0].rise.map(clock), d[0].set.map(clock)), (Some("05:20".into()), Some("18:50".into())));
        assert_eq!((d[1].rise, d[1].set, d[1].uv), (None, None, None));
    }
    #[test]
    fn campos_faltando() {
        for s in ["", "nada", "{}", "[]", r#"{"current":{}}"#, r#"{"current":[]}"#, r#"{"current":{"temperature_2m":"5"}}"#, r#"{"error":true,"reason":"x"}"#] {
            assert_eq!(read(s), None, "{s}");
        }
        let c = read(r#"{"current":{"temperature_2m":-0.4},"hourly":{"time":["x","2026-13-01T00:00"],"temperature_2m":[1,2]},"daily":null}"#).unwrap();
        assert_eq!((c.temp, c.feels, c.press, c.hours.len(), c.days.len()), (-0.4, None, None, 0, 0));
        assert!(c.next(0).is_empty() && c.of_day(0).is_empty() && c.ahead(0).is_empty());
        assert_eq!((read_air(r#"{"current":{"european_aqi":32}}"#), read_air(r#"{"current":{"european_aqi":null}}"#), read_air("")), (Some(32.0), None, None));
    }
    #[test]
    fn acha_cidades() {
        let v = towns(r#"{"results":[{"name":"São Modesto","admin1":"Serra","country":"Brasil","latitude":-20.5,"longitude":-45.25},{"name":"Sem lugar"},{"name":"Longe","latitude":95,"longitude":0},{"name":"Só","latitude":1,"longitude":2}]}"#);
        assert_eq!(v.iter().map(|t| (t.name.as_str(), t.region.as_str())).collect::<Vec<_>>(), [("São Modesto", "Serra, Brasil"), ("Só", "")]);
        assert!(towns(r#"{"generationtime_ms":0.5}"#).is_empty() && towns("x").is_empty());
        assert_eq!(read_towns(&write_towns(&v)), v);
        assert!(read_towns("").is_empty() && read_towns("a|b|c|d;e|f|1").is_empty());
        let odd = Town { name: "A|b;c".into(), ..v[1].clone() };
        assert_eq!(read_towns(&write_towns(&[odd]))[0].name, "A b c");
    }
    #[test]
    fn horas_no_fuso_da_cidade() {
        let at = |t: i64| Hour { at: t * 60, temp: t as f32, ..Default::default() };
        let first = day(2026, 12, 24);
        let from = first * 24;
        let mut c = Cast { offset: 14 * 60, hours: (from..from + 72).map(at).collect(), ..Default::default() };
        c.days = (first..first + 3).map(|day| Date { day, ..Default::default() }).collect();
        // 23:40 de 23 em Londres são 13:40 de 24 numa cidade 14 horas à frente.
        let unix = (first * DAY - 20) * 60;
        let now = c.now(unix);
        assert_eq!(clock(now), "13:40");
        let v = c.next(now);
        assert_eq!((v.len(), clock(v[0].at), clock(v[23].at)), (24, "13:00".into(), "12:00".into()));
        // A oeste, ainda é o dia anterior: a lista começa na primeira hora que há.
        c.offset = -3 * 60;
        assert_eq!(c.next(c.now(unix))[0].at, first * DAY);
        assert_eq!(c.of_day(first + 1).len(), 24);
        assert_eq!(c.of_day(first + 9).len(), 0);
        // Perto do fim sobra o que houver, e os dias passados somem.
        assert_eq!(c.next((first + 2) * DAY + 22 * 60).len(), 2);
        assert_eq!(c.ahead((first + 1) * DAY + 5).len(), 2);
        assert_eq!(c.ahead((first + 9) * DAY).len(), 0);
    }
    #[test]
    fn unidades() {
        let c = Units { hot: false, speed: Speed::Kmh };
        let f = Units { hot: true, speed: Speed::Mph };
        assert_eq!((c.temp(-0.4), c.temp(21.5), f.temp(0.0), f.temp(-40.0)), ("0°".into(), "22°".into(), "32°".into(), "-40°".into()));
        assert_eq!((c.wind(36.4), f.wind(100.0), Units { speed: Speed::Ms, ..c }.wind(9.0)), ("36".into(), "62".into(), "2,5".into()));
        assert_eq!((c.far(24140.0), c.far(840.0), f.far(24140.0)), ("24 km".into(), "0,8 km".into(), "15 mi".into()));
        assert_eq!((water(0.0), water(3.24), water(18.6)), ("0 mm".into(), "3,2 mm".into(), "19 mm".into()));
        assert_eq!([0.0, 22.0, 23.0, 90.0, 181.0, 337.0, 338.0, 360.0].map(compass), [0, 0, 1, 2, 4, 7, 0, 0]);
    }
    #[test]
    fn escalas() {
        assert_eq!(span([10.0, 22.0, 15.0].into_iter()), (10.0, 22.0));
        assert_eq!(span([20.0, 21.0].into_iter()), (17.5, 23.5));
        assert_eq!(span(std::iter::empty()), (0.0, 1.0));
        assert_eq!((part(16.0, (10.0, 22.0)), part(5.0, (10.0, 22.0)), part(3.0, (3.0, 3.0))), (0.5, 0.0, 0.0));
    }
    #[test]
    fn curva() {
        let v = [0.0, 0.5, 0.5, 1.0];
        let s = smooth(&v);
        assert_eq!((s.len(), s[0], s[6], s[12], s[18]), (19, 0.0, 0.5, 0.5, 1.0));
        assert!(s.windows(2).all(|w| w[0] <= w[1]));
        assert!(smooth(&[]).is_empty() && smooth(&[0.3]) == [0.3]);
    }
    #[test]
    fn calendario() {
        assert_eq!((day(1970, 1, 1), civil(day(2028, 2, 29))), (0, (2028, 2, 29)));
        assert_eq!(long_day(day(2026, 12, 31)), "quinta-feira, 31 de dezembro");
        assert_eq!([0, 2, 45, 65, 80, 75, 95, 3, 4].map(sky), [Sky::Clear, Sky::Partly, Sky::Fog, Sky::Rain, Sky::Rain, Sky::Snow, Sky::Storm, Sky::Cloudy, Sky::Cloudy]);
    }
}
