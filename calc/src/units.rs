//! O conversor. Cada unidade diz quanto vale na unidade principal do grupo.
pub struct Unit {
    pub name: &'static str,
    pub sign: &'static str,
    pub worth: f64,
}
pub struct Kind {
    pub name: &'static str,
    pub icon: char,
    pub units: &'static [Unit],
    /// Quais aparecem primeiro.
    pub start: (usize, usize),
}
const fn u(name: &'static str, sign: &'static str, worth: f64) -> Unit {
    Unit { name, sign, worth }
}
pub const ALL: [Kind; 9] = [
    Kind { name: "Comprimento", icon: '\u{ECC6}', start: (3, 8), units: &[u("Milímetro", "mm", 0.001), u("Centímetro", "cm", 0.01), u("Metro", "m", 1.0), u("Quilômetro", "km", 1000.0), u("Polegada", "pol", 0.0254), u("Pé", "pé", 0.3048), u("Jarda", "jd", 0.9144), u("Milha náutica", "mn", 1852.0), u("Milha", "mi", 1609.344)] },
    Kind { name: "Peso", icon: '\u{EA8C}', start: (2, 5), units: &[u("Miligrama", "mg", 1e-6), u("Grama", "g", 0.001), u("Quilo", "kg", 1.0), u("Tonelada", "t", 1000.0), u("Onça", "oz", 0.028349523125), u("Libra", "lb", 0.45359237), u("Arroba", "@", 15.0)] },
    Kind { name: "Temperatura", icon: '\u{E9CA}', start: (0, 1), units: &[u("Celsius", "°C", 1.0), u("Fahrenheit", "°F", 1.0), u("Kelvin", "K", 1.0)] },
    Kind { name: "Área", icon: '\u{E9A6}', start: (1, 2), units: &[u("Centímetro quadrado", "cm²", 1e-4), u("Metro quadrado", "m²", 1.0), u("Hectare", "ha", 1e4), u("Quilômetro quadrado", "km²", 1e6), u("Pé quadrado", "pé²", 0.09290304), u("Acre", "ac", 4046.8564224), u("Alqueire paulista", "alq", 24200.0), u("Alqueire mineiro", "alq", 48400.0)] },
    Kind { name: "Volume", icon: '\u{EB42}', start: (1, 5), units: &[u("Mililitro", "ml", 0.001), u("Litro", "l", 1.0), u("Metro cúbico", "m³", 1000.0), u("Colher de sopa", "cs", 0.015), u("Colher de chá", "cc", 0.005), u("Xícara", "xíc", 0.24), u("Onça líquida", "fl oz", 0.0295735295625), u("Galão americano", "gal", 3.785411784)] },
    Kind { name: "Velocidade", icon: '\u{EC4A}', start: (0, 1), units: &[u("Quilômetro por hora", "km/h", 1.0 / 3.6), u("Metro por segundo", "m/s", 1.0), u("Milha por hora", "mph", 0.44704), u("Nó", "nó", 1852.0 / 3600.0)] },
    Kind { name: "Tempo", icon: '\u{E823}', start: (2, 1), units: &[u("Segundo", "s", 1.0), u("Minuto", "min", 60.0), u("Hora", "h", 3600.0), u("Dia", "d", 86400.0), u("Semana", "sem", 604800.0), u("Mês de 30 dias", "mês", 2592000.0), u("Ano de 365 dias", "ano", 31536000.0)] },
    Kind { name: "Dados", icon: '\u{EDA2}', start: (4, 7), units: &[u("Bit", "bit", 0.125), u("Byte", "B", 1.0), u("Quilobyte", "KB", 1e3), u("Megabyte", "MB", 1e6), u("Gigabyte", "GB", 1e9), u("Terabyte", "TB", 1e12), u("Mebibyte", "MiB", 1048576.0), u("Gibibyte", "GiB", 1073741824.0), u("Tebibyte", "TiB", 1099511627776.0)] },
    Kind { name: "Energia", icon: '\u{E945}', start: (2, 4), units: &[u("Joule", "J", 1.0), u("Quilojoule", "kJ", 1000.0), u("Quilocaloria", "kcal", 4184.0), u("Watt-hora", "Wh", 3600.0), u("Quilowatt-hora", "kWh", 3.6e6), u("BTU", "BTU", 1055.05585262)] },
];
pub fn convert(kind: usize, from: usize, to: usize, v: f64) -> f64 {
    let k = &ALL[kind];
    if k.name == "Temperatura" {
        let c = match from {
            0 => v,
            1 => (v - 32.0) / 1.8,
            _ => v - 273.15,
        };
        return match to {
            0 => c,
            1 => c * 1.8 + 32.0,
            _ => c + 273.15,
        };
    }
    v * k.units[from].worth / k.units[to].worth
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn converte() {
        let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-9 * b.abs().max(1.0), "{a} {b}");
        near(convert(2, 0, 1, 100.0), 212.0);
        near(convert(2, 1, 0, -40.0), -40.0);
        near(convert(2, 2, 0, 0.0), -273.15);
        near(convert(0, 8, 3, 1.0), 1.609344);
        near(convert(1, 5, 2, 1.0), 0.45359237);
        near(convert(5, 1, 0, 10.0), 36.0);
        near(convert(7, 4, 7, 1.0), 0.931322574615);
        for k in &ALL {
            assert!(k.start.0 < k.units.len() && k.start.1 < k.units.len());
        }
    }
}
