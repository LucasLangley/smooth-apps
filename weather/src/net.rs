//! O que vai e vem da internet: só à open-meteo, com a cidade procurada ou as coordenadas da
//! escolhida, e nada mais. A versão de teste responde de dentro do programa.
use crate::data::Town;
use smooth_base::{lang, tr};

/// O que se pede tem de caber numa resposta de dezenas de kB.
const LIMIT: usize = 2 << 20;

fn encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}
fn get(url: &str) -> Result<String, String> {
    let b = smooth_base::net::fetch(url, LIMIT, |_| true).map_err(|e| {
        // Quando o servidor responde outra coisa que não 200, a rede está boa.
        if e.code().0 as u32 >> 16 == 0x8019 { tr!("O serviço de previsão não respondeu").to_string() } else { tr!("Sem conexão com a internet").into() }
    })?;
    String::from_utf8(b).map_err(|_| tr!("O serviço de previsão não respondeu").into())
}
/// A previsão e, se vier, a qualidade do ar.
pub fn cast(t: &Town) -> Result<(String, String), String> {
    if cfg!(debug_assertions) {
        return crate::fake::cast(t);
    }
    let at = format!("latitude={:.3}&longitude={:.3}&timezone=auto", t.lat, t.lon);
    let main = get(&format!(
        "https://api.open-meteo.com/v1/forecast?{at}&forecast_days=10\
         &current=temperature_2m,apparent_temperature,relative_humidity_2m,is_day,weather_code,pressure_msl,wind_speed_10m,wind_direction_10m,wind_gusts_10m\
         &hourly=temperature_2m,weather_code,precipitation_probability,is_day,uv_index,visibility\
         &daily=weather_code,temperature_2m_max,temperature_2m_min,sunrise,sunset,uv_index_max,precipitation_sum,precipitation_probability_max"
    ))?;
    let air = get(&format!("https://air-quality-api.open-meteo.com/v1/air-quality?{at}&current=european_aqi")).unwrap_or_default();
    Ok((main, air))
}
pub fn towns(name: &str) -> Result<String, String> {
    if cfg!(debug_assertions) {
        return crate::fake::towns(name);
    }
    let lang = if lang::english() { "en" } else { "pt" };
    get(&format!("https://geocoding-api.open-meteo.com/v1/search?count=8&language={lang}&name={}", encode(name)))
}

#[cfg(test)]
mod tests {
    #[test]
    fn endereco_sem_surpresa() {
        assert_eq!(super::encode("São João & cia"), "S%C3%A3o%20Jo%C3%A3o%20%26%20cia");
    }
}
