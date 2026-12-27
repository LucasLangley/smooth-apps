//! O computador inventado da versão de teste.
use crate::meter::{num, percent, rate, Dev, Frame, Kind};
use smooth_base::files::size;
use smooth_base::tr;

const GB: f32 = 1073741824.0;
fn wave(t: usize, every: f32, seed: f32) -> f32 {
    let x = t as f32 / every + seed;
    (0.5 + 0.28 * x.sin() + 0.16 * (x * 2.7 + 1.3).sin() + 0.08 * (x * 7.1).sin()).clamp(0.0, 1.0)
}
/// Quase sempre parado, com trancos.
fn burst(t: usize, seed: usize) -> f32 {
    let i = t + seed;
    let on = (i / 23 * 7919 + seed) % 5 < 2;
    if on { wave(i, 5.0, seed as f32) } else { 0.02 * wave(i, 3.0, 1.0) }
}
pub fn frame(t: usize, mine: usize) -> Frame {
    let cores: Vec<f32> = (0..16).map(|i| (wave(t, 11.0 + i as f32, i as f32 * 1.7) * 70.0 + burst(t, i * 31) * 30.0).min(100.0)).collect();
    let cpu = cores.iter().sum::<f32>() / 16.0;
    let used = 13.0 + 3.0 * wave(t, 140.0, 0.4);
    let mut devs = vec![
        Dev {
            id: "cpu".into(),
            kind: Kind::Cpu,
            name: tr!("Processador").into(),
            note: "Exemplo X 8 núcleos 3,8 GHz".into(),
            now: [cpu, 0.0],
            short: percent(cpu),
            facts: [(tr!("Uso"), percent(cpu)), (tr!("Velocidade agora"), "4,42 GHz".into()), (tr!("Velocidade normal"), "3,8 GHz".into()), (tr!("Núcleos lógicos"), "16".into()), (tr!("Usado pelo Windows"), percent(cpu * 0.2)), (tr!("Processos"), "213".into()), (tr!("Linhas de trabalho"), "3120".into()), (tr!("Identificadores"), "98012".into()), (tr!("Esperando a vez"), "0".into()), (tr!("Trocas por segundo"), "31220".into()), (tr!("Interrupções por segundo"), "18204".into()), (tr!("Ligado há"), "5 h 12 min".into())].into(),
            parts: cores,
            heat: None,
        },
        Dev {
            id: "mem".into(),
            kind: Kind::Mem,
            name: tr!("Memória").into(),
            note: "32 GB".into(),
            now: [used / 32.0 * 100.0, 0.0],
            short: tr!("{} de {}", size((used * GB) as u64), "32 GB"),
            facts: [(tr!("Em uso"), tr!("{} de {}", size((used * GB) as u64), "32 GB")), (tr!("Disponível"), size(((32.0 - used) * GB) as u64)), (tr!("Em cache"), "11,2 GB".into()), (tr!("Prometida"), tr!("{} de {}", "21,4 GB", "36 GB")), (tr!("Do Windows, fixa"), "812 MB".into()), (tr!("Do Windows, que sai"), "640 MB".into()), (tr!("Idas ao disco por segundo"), "3".into()), (tr!("Arquivo de paginação"), "4%".into())].into(),
            parts: vec![used * GB, 0.4 * GB, 10.8 * GB, (32.0 - used - 11.2) * GB],
            heat: None,
        },
    ];
    for (n, letters, big) in [(0, "C:", 480e6), (1, "D: E:", 90e6)] {
        let now = [burst(t, 7 + n * 50) * big, burst(t, 19 + n * 40) * big * 0.5];
        let busy = (now[0] + now[1]) / big * 70.0;
        devs.push(Dev { id: format!("disk{n}"), kind: Kind::Disk, name: tr!("Disco {} ({})", n, letters), note: String::new(), now, short: format!("{}   {}", percent(busy), rate(now[0] + now[1])), facts: vec![(tr!("Ocupado"), percent(busy)), (tr!("Lendo"), rate(now[0])), (tr!("Gravando"), rate(now[1])), (tr!("Demora de cada pedido"), format!("{} ms", num(0.31))), (tr!("Pedidos por segundo"), "412".into()), (tr!("Esperando a vez"), "0".into())], parts: vec![], heat: None });
    }
    let now = [burst(t, 3) * 42e6, burst(t, 11) * 3e6];
    devs.push(Dev { id: "net1".into(), kind: Kind::Net, name: "Ethernet".into(), note: tr!("Placa de rede de exemplo").into(), now, short: format!("↓ {}   ↑ {}", rate(now[0]), rate(now[1])), facts: vec![(tr!("Baixando"), rate(now[0])), (tr!("Enviando"), rate(now[1])), (tr!("Velocidade da placa"), "1 Gb/s".into()), (tr!("Baixou desde que ligou"), "8,2 GB".into()), (tr!("Enviou desde que ligou"), "640 MB".into()), (tr!("Pacotes com erro"), "0".into())], parts: vec![], heat: None });
    let v = wave(t, 37.0, 2.0) * 60.0;
    devs.push(Dev { id: "gpu0".into(), kind: Kind::Gpu, name: tr!("Placa de vídeo").into(), note: "Exemplo RX 12 GB".into(), now: [v, 0.0], short: percent(v), facts: vec![(tr!("Uso"), percent(v)), (tr!("Memória da placa"), tr!("{} de {}", "3,1 GB", "12 GB")), (tr!("Memória do computador"), tr!("{} de {}", "210 MB", "16 GB")), ("3D", percent(v)), (tr!("Cópia"), "2%".into()), (tr!("Abrir vídeo"), "0%".into()), (tr!("Temperatura"), format!("{:.0} °C", 42.0 + v * 0.4))], parts: vec![], heat: Some(42.0 + v * 0.4) });
    Frame { devs, mine: (0..mine).map(|i| Some(wave(t, 20.0 + 9.0 * i as f32, i as f32) as f64 * [100.0, 3200.0, 45.0, 1.8e6][i % 4])).collect() }
}
pub fn topics() -> Vec<String> {
    ["Arquivo de paginação", "Cache", "Disco físico", "Memória", "Objetos", "Processador", "Processo", "Rede", "Sistema"].map(String::from).to_vec()
}
pub fn items(t: &str) -> (Vec<String>, Vec<String>) {
    let what = ["% de tempo ocupado", "Bytes por segundo", "Falhas por segundo", "Fila", "Pedidos por segundo"].map(String::from).to_vec();
    (what, if matches!(t, "Disco físico" | "Processo" | "Processador") { ["_Total", "0 C:", "1 D: E:"].map(String::from).to_vec() } else { vec![] })
}
