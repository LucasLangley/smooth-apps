//! O computador inventado da versão de teste.
use crate::table::{Dot, Line};
use crate::{keys, net, parts, services, vars};
use smooth_base::tr;
use windows::Win32::System::Services::{SERVICE_AUTO_START, SERVICE_DEMAND_START, SERVICE_DISABLED};

const DAY: u64 = 864_000_000_000;
fn at(back: u64) -> u64 {
    // 25/12/2025 14:03 em Greenwich.
    134_111_449_800_000_000 - back
}
fn when(t: u64) -> String {
    smooth_base::files::when(t)
}
fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}
pub fn load(page: &str) -> Vec<Line> {
    match page {
        "pc" => [
            ("Windows", tr!("Edição"), "Windows 11 Pro"),
            ("Windows", tr!("Versão"), "25H2 (26300.1200)"),
            ("Windows", tr!("Ligado há"), "3 d 4 h"),
            ("Windows", tr!("Inicialização segura"), tr!("Ligado")),
            (tr!("Computador"), tr!("Fabricante"), "Contoso"),
            (tr!("Computador"), tr!("Modelo"), "Mesa 5000"),
            (tr!("Computador"), "BIOS", "Contoso 1.24, 03/02/2026"),
            (tr!("Processador e memória"), tr!("Processador"), "Exemplo 7 8700, 8-Core"),
            (tr!("Processador e memória"), tr!("Memória"), "32 GB"),
            (tr!("Vídeo"), "Placa Exemplo 4060", "8 GB"),
            (tr!("Vídeo"), "Tela 1", "1920 × 1080, 144 Hz"),
            (tr!("Rede"), "Ethernet", "Placa de rede Exemplo 192.0.2.15"),
        ]
        .iter()
        .map(|(g, k, v)| Line::new(format!("{g}/{k}"), s(&[k, v])).group(*g))
        .collect(),
        "servicos" | "drivers" => {
            let all = [
                ("Áudio do Exemplo", "ExAudio", true, SERVICE_AUTO_START, false, "Cuida do som de todos os programas. Se este serviço parar, os aparelhos de som deixam de funcionar.", 0),
                ("Atualizador do Exemplo", "ExUpdate", false, SERVICE_AUTO_START, true, "Mantém o Exemplo em dia.", 5),
                ("Backup noturno", "ExBackup", false, SERVICE_DEMAND_START, false, "Copia as pastas escolhidas toda noite.", 0),
                ("Fila de impressão", "ExSpooler", true, SERVICE_AUTO_START, false, "Guarda o que está para imprimir e conversa com a impressora.", 0),
                ("Firewall do Exemplo", "ExFire", true, SERVICE_AUTO_START, false, "Decide o que entra e sai pela rede.", 0),
                ("Localização", "ExPlace", false, SERVICE_DEMAND_START, false, "Diz aos programas onde o computador está.", 0),
                ("Registro remoto", "ExRemote", false, SERVICE_DISABLED, false, "Deixa outras pessoas da rede mudarem o Registro deste computador.", 0),
                ("Relógio do Exemplo", "ExTime", true, SERVICE_AUTO_START, true, "Acerta a hora pela internet.", 0),
            ];
            all.iter()
                .map(|(n, id, on, t, late, about, err)| {
                    let mut l = Line::new(*id, s(&[n, if *on { tr!("Em execução") } else { tr!("Parado") }, services::start_name(*t, *late)])).dot(if *on { Dot::Good } else if *err > 0 { Dot::Bad } else { Dot::Off });
                    l.on = *on;
                    l.with(tr!("O que faz"), *about).with(tr!("Conta"), "LocalSystem").with(tr!("Programa"), format!(r"C:\Program Files\Exemplo\{id}.exe -k servico")).with(tr!("Depende de"), if *on { "RpcSs, ExBase" } else { "" }).with(tr!("Nome interno"), *id)
                })
                .collect()
        }
        "eventos" => {
            let all = [
                (2, "ExDisk", 7, 0, "O dispositivo tem um bloco com defeito.\nDisco: 1\nEndereço: 0x41A0"),
                (3, "ExTime", 134, 1, "Não deu para acertar a hora: o servidor não respondeu. Nova tentativa em 15 minutos."),
                (1, "ExPower", 41, 2, "O computador reiniciou sem ter sido desligado direito. Isso acontece quando falta energia ou quando ele trava."),
                (4, "ExUpdate", 19, 3, "Atualização instalada: Exemplo 2.4."),
                (3, "ExPrint", 372, 5, "O documento não foi impresso porque a impressora está desligada."),
            ];
            all.iter()
                .enumerate()
                .map(|(i, (lv, who, id, back, msg))| {
                    let (kind, dot) = crate::events::level(*lv);
                    let t = at(back * DAY / 2);
                    let mut l = Line::new(format!("System/{i}"), s(&[kind, &when(t), msg.lines().next().unwrap_or(""), who, &id.to_string()])).dot(dot).with(tr!("O que aconteceu"), *msg).with(tr!("Quem avisou"), *who).with(tr!("Código"), id.to_string());
                    l.nums = vec![*lv as u64, t, 0, 0, *id];
                    l
                })
                .collect()
        }
        "energia" => {
            let v = |s: &[&str]| s.iter().map(|s| s.to_string()).collect::<Vec<_>>();
            let mut l: Vec<Line> = crate::power::battery(&crate::power::Cell { new: 52_000, full: 43_700, turns: 214 }, 0).into_iter().collect();
            l.extend(crate::power::wakers(&v(&["Teclado de exemplo", "Mouse de exemplo"]), &v(&["Placa de rede Exemplo"])));
            l.extend(crate::power::lines(&spans(), crate::rely::now()));
            l
        }
        "saude" => {
            let v = |s: &[(&str, &str)]| s.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect::<Vec<_>>();
            let app = v(&[("AppName", "exemplo.exe"), ("AppVersion", "2.4.1"), ("ModuleName", "complemento.dll"), ("ExceptionCode", "c0000005"), ("AppPath", r"C:\Program Files\Exemplo\exemplo.exe")]);
            let hang = v(&[("", "desenho.exe"), ("", "7.0"), ("", ""), ("", ""), ("", ""), ("", r"C:\Program Files\Desenho\desenho.exe")]);
            let msi = |n, c| v(&[("", n), ("", "2.4.1"), ("", "1046"), ("", c), ("", "Contoso")]);
            let up = |n| v(&[("errorCode", "0x80070002"), ("updateTitle", n)]);
            // Horas atrás, quem escreveu, qual registro e o que veio nele.
            let all = [
                (3, "Application Error", 1000, app.clone()),
                (5, "Application Error", 1000, app.clone()),
                (27, "Application Error", 1000, app.clone()),
                (30, "MsiInstaller", 1033, msi("Complemento do Exemplo", "0")),
                (52, "Microsoft-Windows-WindowsUpdateClient", 19, up("Atualização cumulativa de exemplo (KB0000001)")),
                (122, "Application Hang", 1002, hang.clone()),
                (170, "Microsoft-Windows-WindowsUpdateClient", 20, up("Driver de exemplo 10.0.1.24")),
                (290, "Microsoft-Windows-WER-SystemErrorReporting", 1001, v(&[("param1", "0x00000116 (0x0, 0x1)"), ("param2", r"C:\Windows\MEMORY.DMP")])),
                (291, "Display", 4101, v(&[("", "exvideo")])),
                (296, "Microsoft-Windows-WindowsUpdateClient", 19, up("Vídeo de exemplo 31.0")),
                (410, "Microsoft-Windows-Kernel-Power", 41, v(&[("BugcheckCode", "0")])),
                (560, "Service Control Manager", 7034, v(&[("param1", "Atualizador do Exemplo")])),
                (590, "MsiInstaller", 1034, msi("Programa antigo", "0")),
            ];
            let now = crate::rely::now();
            crate::rely::lines(all.iter().filter_map(|(h, from, id, v)| crate::rely::read(from, *id, now - h * DAY / 24, v)).collect())
        }
        "aparelhos" => [
            ("Adaptadores de rede", "Placa de rede Exemplo", 0),
            ("Adaptadores de vídeo", "Placa Exemplo 4060", 0),
            ("Som, vídeo e jogos", "Alto-falantes Exemplo", 0),
            ("Som, vídeo e jogos", "Microfone Exemplo", 22),
            ("Teclados", "Teclado USB", 0),
            ("Outros dispositivos", "Aparelho desconhecido", 28),
        ]
        .iter()
        .map(|(g, n, why)| {
            let mut l = Line::new(format!(r"USB\VID_0000\{n}"), s(&[n, if *why == 0 { tr!("Funcionando") } else if *why == 22 { tr!("Desativado") } else { tr!("Sem driver") }, "Contoso", if *why == 28 { "" } else { "10.0.1.24" }])).group(*g).dot(match why { 0 => Dot::Good, 22 => Dot::Off, _ => Dot::Warn });
            l.on = *why != 22;
            l.with(tr!("Quem fez o driver"), "Contoso").with(tr!("Data do driver"), "03/02/2026").with(tr!("Código do aparelho"), format!(r"USB\VID_0000&PID_0000\{n}"))
        })
        .collect(),
        "tarefas" => [
            (tr!("Dos programas"), "Backup das fotos", true, 1, tr!("Todo dia, {}", "22:00")),
            (tr!("Dos programas"), "Atualizar o Exemplo", true, 3, tr!("Ao entrar na conta").to_string()),
            ("Exemplo › Limpeza", "Limpar temporários", false, 40, tr!("Toda semana, {}", "03:00")),
        ]
        .iter()
        .map(|(g, n, on, back, how)| {
            let (a, b) = (at(back * DAY), at(0) + DAY / 3);
            let mut l = Line::new(format!(r"\{n}"), s(&[n, if *on { tr!("Pronta") } else { tr!("Desativada") }, &when(a), &if *on { when(b) } else { String::new() }])).group(*g).dot(if *on { Dot::Good } else { Dot::Off });
            l.on = *on;
            l.nums = vec![0, 0, a, b];
            l.with(tr!("Quando"), how).with(tr!("Programa"), r"C:\Program Files\Exemplo\exemplo.exe --rotina").with(tr!("Quem criou"), "Contoso").with(tr!("Da última vez"), tr!("Deu certo"))
        })
        .collect(),
        "impressoras" => {
            let mut a = Line::new("imp:Impressora da sala", s(&["Impressora da sala", tr!("Imprimindo"), &tr!("{} na fila", 2), tr!("A de sempre")])).group("Impressora da sala").dot(Dot::Good).with(tr!("Driver"), "Exemplo Laser").with(tr!("Porta"), "USB001");
            a.on = true;
            vec![
                a,
                Line::new("doc:3|Impressora da sala", s(&["Contrato.pdf", tr!("Imprimindo"), &tr!("{} páginas", 12), ""])).group("Impressora da sala").with(tr!("De quem"), "ana"),
                Line::new("doc:4|Impressora da sala", s(&["Receita de bolo", tr!("Esperando"), tr!("1 página"), ""])).group("Impressora da sala").with(tr!("De quem"), "ana"),
                Line::new("imp:Salvar em PDF", s(&["Salvar em PDF", tr!("Pronta"), &tr!("{} na fila", 0), ""])).group("Salvar em PDF").dot(Dot::Good),
            ]
        }
        "discos" => [("Disco 0, Exemplo SSD 1 TB, NVMe", "C:\\", "Sistema (C:)", 930, 210), ("Disco 0, Exemplo SSD 1 TB, NVMe", "", "Recuperação", 1, 0), ("Disco 1, Exemplo HD, SATA", "D:\\", "Arquivos (D:)", 1460, 90), ("Disco 1, Exemplo HD, SATA", "", "Sem uso", 400, 0)]
            .iter()
            .map(|(g, id, n, all, free)| {
                let gb = |n: u64| smooth_base::files::size(n << 30);
                let mut l = Line::new(if *n == "Sem uso" { "livre:1:0" } else if id.is_empty() { "0/4" } else { *id }, s(&[n, if id.is_empty() { "" } else { "NTFS" }, &gb(*all), &if id.is_empty() { String::new() } else { gb(*free) }])).group(*g).dot(if id.is_empty() { Dot::Off } else if free * 10 < *all { Dot::Warn } else { Dot::Good });
                l.on = !id.is_empty();
                l.nums = vec![0, 0, *all, *free];
                l
            })
            .collect(),
        "conexoes" => [("navegador", true, "203.0.113.20:443", "192.0.2.15:52011"), ("musica", true, "198.51.100.7:4070", "192.0.2.15:52040"), ("exemplo", false, "", "127.0.0.1:8080")]
            .iter()
            .map(|(n, on, far, here)| {
                let mut l = Line::new(format!("TCP|{here}"), s(&[n, if *on { tr!("Conectado") } else { tr!("Esperando") }, far, here, "TCP"])).dot(if *on { Dot::Good } else { Dot::Off });
                l.on = *on;
                l.with(tr!("Programa"), format!(r"C:\Program Files\Exemplo\{n}.exe")).with(tr!("Processo"), "4120")
            })
            .collect(),
        "firewall" => [("Compartilhar arquivos", true, true, "445"), ("Jogo de exemplo", true, true, "27015-27030"), ("Exemplo antigo", false, false, tr!("Todas"))]
            .iter()
            .map(|(n, on, allow, ports)| {
                let mut l = Line::new(*n, s(&[n, if *allow { tr!("Permite") } else { tr!("Bloqueia") }, if *on { tr!("Ligada") } else { tr!("Desligada") }, "exemplo.exe", ports])).group(tr!("Entrada")).dot(if !on { Dot::Off } else { Dot::Good });
                l.on = *on;
                // A primeira faz as vezes de uma que veio com o Windows.
                l.with("", if *ports == "445" { "" } else { "sua" }).with(tr!("Programa"), r"C:\Program Files\Exemplo\exemplo.exe").with(tr!("Protocolo"), "TCP").with(tr!("Portas daqui"), *ports)
            })
            .collect(),
        "pastas" => vec![Line { on: true, ..Line::new("Filmes", s(&["Filmes", r"D:\Filmes", "Para a TV", "1"])).group(tr!("Compartilhadas por você")).dot(Dot::Good).with(tr!("Pasta"), r"D:\Filmes").with(tr!("Endereço na rede"), r"\\EXEMPLO\Filmes") }, Line::new("ADMIN$", s(&["ADMIN$", r"C:\Windows", "", "0"])).group(tr!("Do próprio Windows")).dot(Dot::Off)],
        "hosts" => ["127.0.0.1 localhost", "192.0.2.10 impressora.casa # sala", "# 0.0.0.0 anuncios.exemplo"]
            .iter()
            .filter_map(|l| {
                let (ip, n, note, on) = net::host(l)?;
                let mut x = Line::new(*l, vec![n, ip.to_string(), if on { tr!("Vale") } else { tr!("Desligado") }.into(), note]).dot(if on { Dot::Good } else { Dot::Off });
                x.on = on;
                Some(x)
            })
            .collect(),
        "contas" => vec![
            Line::new("ana", s(&["ana", tr!("Administrador"), tr!("Você"), &when(at(0))])).dot(Dot::Good).with(tr!("Nome completo"), "Ana Exemplo").with(tr!("Senha"), tr!("Não vence")),
            Line::new("visita", s(&["visita", tr!("Convidado"), tr!("Desativada"), ""])).dot(Dot::Off),
        ],
        "recursos" => [("Hyper-V", "Microsoft-Hyper-V-All", 2), ("Área Restrita do Windows", "Containers-DisposableClientVM", 2), (".NET Framework 3.5", "NetFx3", 3), ("Imprimir em PDF da Microsoft", "Printing-PrintToPDFServices-Features", 1), ("Cliente Telnet", "TelnetClient", 2), ("Recursos de mídia", "WindowsMediaPlayer", 1), ("Subsistema do Windows para Linux", "Microsoft-Windows-Subsystem-Linux", 1)].iter().map(|(n, id, on)| parts::line(id, n, *on)).collect(),
        "senhas" => vec![keys::line(2, "servidor.casa", r"casa\ana", 2, "", at(DAY)), keys::line(1, "git:https://exemplo.com", "ana", 2, "", at(9 * DAY)), keys::line(1, "Exemplo Música", "ana@exemplo.com", 3, tr!("Entrada automática"), at(40 * DAY))],
        "certificados" => vec![
            Line::new("Root|00", s(&["Autoridade Exemplo", "Autoridade Exemplo", "01/01/2040", tr!("Vale")])).group(crate::people::store_name("Root")).dot(Dot::Good).with(tr!("Assinado com"), "SHA-256, RSA").with(tr!("Impressão digital"), "00".repeat(20)),
            Line::new("Root|01", s(&["Autoridade antiga", "Autoridade antiga", "01/01/2020", tr!("Vencido")])).group(crate::people::store_name("Root")).dot(Dot::Off),
        ],
        "variaveis" => {
            let there = |p: &str| !p.contains("antigo");
            vec![vars::line(true, "Path", r"C:\Exemplo\bin;C:\Programa antigo\bin;%USERPROFILE%\bin", there), vars::line(true, "TEMP", r"%USERPROFILE%\AppData\Local\Temp", there), vars::line(false, "EXEMPLO_HOME", r"C:\Exemplo", there), vars::line(false, "Path", r"C:\Windows\system32;C:\Windows", there)]
        }
        "atualizacoes" => [("Atualização cumulativa de exemplo (KB0000003)", true, false, 410, ""), ("Atualização com termos de exemplo", true, false, 12, "Estes são os termos de exemplo."), ("Driver opcional de exemplo 2.4", false, false, 96, ""), ("Driver que deu problema 1.9", true, true, 80, "")]
            .iter()
            .enumerate()
            .map(|(i, (n, main, hidden, mb, terms))| crate::update::line(&crate::update::New { id: i.to_string(), name: n.to_string(), what: "Conserta problemas de segurança do Windows. Pode ser preciso reiniciar o computador.".into(), main: *main, hidden: *hidden, ready: false, bytes: mb << 20, at: at(2 * DAY), terms: terms.to_string(), link: "https://support.example/".into() }))
            .chain([("Atualização cumulativa de exemplo (KB0000001)", true, 1), ("Driver de exemplo 10.0.1.24", true, 6), ("Atualização de exemplo (KB0000002)", false, 9)]
            .iter()
            .map(|(n, ok, back)| Line::new(*n, s(&[n, if *ok { tr!("Instalada") } else { tr!("Falhou") }, &when(at(back * DAY))])).group(tr!("Já passaram")).dot(if *ok { Dot::Good } else { Dot::Bad }).with(tr!("O que é"), "Conserta problemas de segurança do Windows. Pode ser preciso reiniciar o computador.").with(tr!("Por que falhou"), if *ok { "" } else { "0x80070002" })))
            .collect(),
        _ => vec![],
    }
}
/// Um mês inventado: liga de manhã, dorme no almoço, desliga à noite, com uma queda e um despertar sozinho.
pub fn spans() -> Vec<crate::power::Span> {
    use crate::power::{read, Step};
    let now = crate::rely::now();
    let zero = now - crate::rely::local(now) % DAY;
    let v = |s: &[(&str, &str)]| s.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect::<Vec<_>>();
    let mut all: Vec<(u64, Step)> = vec![];
    for n in 0..27u64 {
        let at = |h: f32| zero - n * DAY + (h * DAY as f32 / 24.0) as u64;
        let mut put = |h: f32, from: &str, id, s: &[(&str, &str)]| all.extend(read(from, id, &v(s)).map(|s| (at(h), s)).filter(|s| s.0 < now));
        let wave = (n * 7 % 5) as f32 * 0.4;
        let (g, p, w) = ("Microsoft-Windows-Kernel-General", "Microsoft-Windows-Kernel-Power", "Microsoft-Windows-Power-Troubleshooter");
        if n % 7 == 3 {
            continue;
        }
        put(7.5 + wave, g, 12, &[]);
        if n == 5 {
            // Caiu às três da tarde, e ligou de novo às cinco.
            put(17.0, g, 12, &[]);
        } else {
            put(12.0 + wave / 2.0, p, 42, &[("TargetState", "4"), ("Reason", "7")]);
            put(13.5, w, 1, if n % 4 == 1 { &[("WakeSourceType", "6"), ("WakeTimerContext", "Atualização de exemplo")] } else { &[("WakeSourceType", "5"), ("WakeSourceText", "Teclado de exemplo")] });
        }
        put(21.5 + wave, "User32", 1074, &[("param1", r"C:\Exemplo\menu.exe (PC)"), ("param7", "Ana")]);
        put(21.51 + wave, g, 13, &[]);
    }
    crate::power::spans(all, now, |t| t - DAY / 12)
}
