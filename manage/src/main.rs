//! A administração do Windows num lugar só: o computador, serviços, eventos, dispositivos, tarefas
//! agendadas, impressoras, discos, rede, contas, senhas guardadas, certificados e variáveis.
#![windows_subsystem = "windows"]
mod acts;
mod devices;
mod events;
mod fake;
mod keys;
mod net;
mod parts;
mod pc;
mod people;
mod prints;
mod power;
mod rely;
mod services;
mod table;
mod tasks;
mod update;
mod util;
mod vars;

use smooth_base::field::{Did, Field};
use smooth_base::menu::{Item, Row};
use smooth_base::shell::{self, About, Desk, Program, Reply, Tone, Ui, BAR, MINE, PAD};
use smooth_base::win::{self, Ev};
use smooth_base::{moment, ops, pick, style, tr};
use smooth_compose::{Align, Painter, TextStyle};
use smooth_shapes::color::{Color, Palette};
use smooth_shapes::{rect, Rect};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use table::{see, Dot, Line, Seen};
use windows::core::Result;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

#[derive(Clone, Copy, PartialEq)]
enum Op {
    Start,
    Stop,
    Restart,
    Auto,
    Late,
    Manual,
    Never,
    On,
    Off,
    Scan,
    Run,
    End,
    Prefer,
    Pause,
    Resume,
    Clear,
    CancelDoc,
    NewMine,
    NewAll,
    Edit,
    Delete,
    Show,
    Analyse,
    Save,
    Web,
    Install,
    All,
    Hide,
    Unhide,
    /// O nosso programa dos discos.
    Care,
}
#[derive(Clone, Copy, PartialEq)]
enum Act {
    Page(usize),
    Sort(usize),
    Pick(usize),
    /// Uma linha pelo lugar dela na lista inteira.
    Line(usize),
    Find,
    Only,
    Log(usize),
    Day(u64),
    More,
    Fresh,
    Copy,
    CopyAll,
    Export,
    Menu,
    Do(Op),
    Sure(Op),
    Field(usize),
    /// Quando a tarefa roda, e em que dias da semana.
    When(usize),
    Weekday(u8),
    Browse,
    Keep,
    Leave,
}
struct Page {
    id: &'static str,
    icon: char,
    name: fn() -> &'static str,
    /// Nome, largura mínima e quanto cresce.
    cols: &'static [(fn() -> &'static str, f32, f32)],
    grouped: bool,
    /// Muda sozinho: ler de novo a cada poucos segundos.
    live: bool,
    /// Começa um grupo na coluna da esquerda.
    gap: bool,
}
macro_rules! n {
    ($s:literal) => {
        || tr!($s)
    };
}
const PAGES: [Page; 19] = [
    Page { id: "pc", icon: '\u{E977}', name: n!("Este computador"), cols: &[(n!("O quê"), 190.0, 0.3), (n!("Valor"), 200.0, 1.0)], grouped: true, live: false, gap: false },
    Page { id: "discos", icon: '\u{EDA2}', name: n!("Discos"), cols: &[(n!("Nome"), 170.0, 1.0), (n!("Formato"), 80.0, 0.1), (n!("Tamanho"), 90.0, 0.1), (n!("Livre"), 90.0, 0.1)], grouped: true, live: false, gap: false },
    Page { id: "eventos", icon: '\u{E7BA}', name: n!("Eventos"), cols: &[(n!("Tipo"), 96.0, 0.0), (n!("Quando"), 130.0, 0.0), (n!("O que aconteceu"), 180.0, 1.0), (n!("Quem"), 120.0, 0.2), (n!("Código"), 62.0, 0.0)], grouped: false, live: false, gap: false },
    Page { id: "saude", icon: '\u{E95E}', name: n!("Confiabilidade"), cols: &[(n!("O que aconteceu"), 230.0, 1.0), (n!("Hora"), 64.0, 0.0), (n!("Quem"), 130.0, 0.3)], grouped: true, live: false, gap: false },
    Page { id: "energia", icon: '\u{E945}', name: n!("Energia"), cols: &[(n!("O que aconteceu"), 190.0, 0.7), (n!("Hora"), 60.0, 0.0), (n!("Por quanto tempo"), 150.0, 0.2), (n!("Por quê"), 150.0, 0.7)], grouped: true, live: false, gap: false },
    Page { id: "atualizacoes", icon: '\u{E777}', name: n!("Atualizações"), cols: &[(n!("Nome"), 220.0, 1.0), (n!("Resultado"), 90.0, 0.0), (n!("Quando"), 130.0, 0.0)], grouped: true, live: false, gap: false },
    Page { id: "recursos", icon: '\u{E74C}', name: n!("Recursos do Windows"), cols: &[(n!("Nome"), 210.0, 1.0), (n!("Estado"), 110.0, 0.0), (n!("Nome interno"), 150.0, 0.5)], grouped: false, live: false, gap: false },
    Page { id: "servicos", icon: '\u{E9F5}', name: n!("Serviços"), cols: &[(n!("Nome"), 200.0, 1.0), (n!("Estado"), 100.0, 0.0), (n!("Começa"), 160.0, 0.1)], grouped: false, live: true, gap: true },
    Page { id: "tarefas", icon: '\u{E787}', name: n!("Tarefas agendadas"), cols: &[(n!("Nome"), 190.0, 1.0), (n!("Estado"), 90.0, 0.0), (n!("Última vez"), 130.0, 0.0), (n!("Próxima vez"), 130.0, 0.0)], grouped: true, live: false, gap: false },
    Page { id: "drivers", icon: '\u{E950}', name: n!("Drivers"), cols: &[(n!("Nome"), 200.0, 1.0), (n!("Estado"), 100.0, 0.0), (n!("Começa"), 160.0, 0.1)], grouped: false, live: false, gap: false },
    Page { id: "aparelhos", icon: '\u{E772}', name: n!("Dispositivos"), cols: &[(n!("Nome"), 210.0, 1.0), (n!("Estado"), 130.0, 0.0), (n!("Fabricante"), 120.0, 0.4), (n!("Driver"), 100.0, 0.0)], grouped: true, live: false, gap: true },
    Page { id: "impressoras", icon: '\u{E749}', name: n!("Impressoras"), cols: &[(n!("Nome"), 190.0, 1.0), (n!("Estado"), 130.0, 0.0), (n!("Tamanho"), 90.0, 0.0), ((|| ""), 90.0, 0.0)], grouped: true, live: true, gap: false },
    Page { id: "conexoes", icon: '\u{E839}', name: n!("Conexões"), cols: &[(n!("Programa"), 130.0, 0.5), (n!("Estado"), 130.0, 0.0), (n!("Com quem"), 160.0, 0.5), (n!("Daqui"), 150.0, 0.4), (n!("Tipo"), 54.0, 0.0)], grouped: false, live: true, gap: true },
    Page { id: "firewall", icon: '\u{EA18}', name: n!("Firewall"), cols: &[(n!("Regra"), 190.0, 1.0), (n!("Faz"), 80.0, 0.0), (n!("Estado"), 90.0, 0.0), (n!("Programa"), 120.0, 0.3), (n!("Portas"), 90.0, 0.2)], grouped: true, live: false, gap: false },
    Page { id: "pastas", icon: '\u{E8DE}', name: n!("Compartilhadas"), cols: &[(n!("Nome"), 120.0, 0.4), (n!("Pasta"), 170.0, 1.0), (n!("Anotação"), 120.0, 0.4), (n!("Usando"), 70.0, 0.0)], grouped: true, live: false, gap: false },
    Page { id: "hosts", icon: '\u{E774}', name: n!("Nomes da rede"), cols: &[(n!("Nome"), 170.0, 1.0), (n!("Endereço"), 130.0, 0.2), (n!("Estado"), 90.0, 0.0), (n!("Anotação"), 100.0, 0.4)], grouped: false, live: false, gap: false },
    Page { id: "contas", icon: '\u{E77B}', name: n!("Contas"), cols: &[(n!("Nome"), 150.0, 1.0), (n!("Tipo"), 120.0, 0.0), (n!("Estado"), 100.0, 0.0), (n!("Entrou por último"), 140.0, 0.0)], grouped: false, live: false, gap: true },
    Page { id: "senhas", icon: '\u{E8D7}', name: n!("Senhas guardadas"), cols: &[(n!("Para onde"), 200.0, 1.0), (n!("Usuário"), 130.0, 0.5), (n!("Mudou em"), 130.0, 0.0)], grouped: true, live: false, gap: false },
    Page { id: "certificados", icon: '\u{EB95}', name: n!("Certificados"), cols: &[(n!("Nome"), 190.0, 1.0), (n!("Quem emitiu"), 160.0, 0.6), (n!("Vale até"), 130.0, 0.0), (n!("Estado"), 80.0, 0.0)], grouped: true, live: false, gap: false },
];
/// As variáveis ficam numa página à parte, a última.
const VARS: Page = Page { id: "variaveis", icon: '\u{E943}', name: n!("Variáveis"), cols: &[(n!("Nome"), 170.0, 0.4), (n!("Valor"), 200.0, 1.0)], grouped: true, live: false, gap: false };
/// Se esta linha é deste dia. A que diz quanto durou vale para todos os dias por onde passou.
fn falls(l: &Line, d: u64) -> bool {
    let n = |i| l.nums.get(i).copied().unwrap_or(0);
    n(1) > 0 && (rely::day(n(1))..=rely::day(n(1) + n(2))).contains(&d)
}
fn page(i: usize) -> &'static Page {
    PAGES.get(i).unwrap_or(&VARS)
}
const COUNT: usize = PAGES.len() + 1;

const LIVE: usize = MINE;
const SIDE: f32 = 196.0;
const ITEM: f32 = 33.0;
const GAP: f32 = 9.0;
const ROW: f32 = 34.0;
const HEAD: f32 = 34.0;
const TOP: f32 = BAR + 48.0;
const CHART: f32 = 148.0;
/// O desenho de cada disco, e quantos aparecem.
const DISK: f32 = 62.0;
const DISKS: usize = 3;
const FIND: usize = 0;
const NAME: usize = 1;
const VALUE: usize = 2;
const NOTE: usize = 3;

enum Back {
    /// Página, pedido e o que veio.
    Lines(usize, u64, Result<Vec<Line>>),
    Shields([bool; 3]),
    /// Desde quando o diário do Windows guarda.
    Since(u64),
    Power(Vec<power::Span>),
    Done(Op, Result<()>),
}
/// O que está sendo escrito no painel da direita.
struct Form {
    title: &'static str,
    /// O nome não muda quando é de algo que já existe.
    fixed: bool,
    /// O que era antes, e o que será.
    id: String,
    /// Uma pasta por linha.
    list: bool,
    /// A escolha do alto. De uma tarefa, a posição em `HOWS`, e um bit por dia da semana a partir
    /// do domingo; de uma regra, bloquear ou permitir; de uma pasta, só ver ou também mudar.
    how: usize,
    days: u8,
}
const HOWS: [&str; 4] = ["uma", "dia", "semana", "entrar"];
struct Manage {
    at: usize,
    lines: Vec<Line>,
    seen: Vec<Seen>,
    /// O escolhido, pelo código: a lista muda sozinha e ele continua.
    pick: Option<String>,
    sort: Option<(usize, bool)>,
    only: bool,
    log: usize,
    most: usize,
    fields: [Field; 4],
    focus: usize,
    left: [f32; 4],
    held: bool,
    area: smooth_base::area::Area,
    form: Option<Form>,
    shields: Option<[bool; 3]>,
    /// O dia escolhido no gráfico da confiabilidade, e o primeiro que se conhece.
    day: Option<u64>,
    since: u64,
    /// Quando esteve ligado, para o gráfico da energia.
    spans: Vec<power::Span>,
    wrong: String,
    loading: bool,
    busy: bool,
    /// A próxima leitura das atualizações pergunta à Microsoft.
    ask: bool,
    turn: u64,
    /// Quanto o painel da direita está rolado, e até onde dá.
    down: f32,
    deep: f32,
    tx: Sender<Back>,
    rx: Receiver<Back>,
}
impl Manage {
    fn page(&self) -> &'static Page {
        page(self.at)
    }
    fn one(&self) -> Option<&Line> {
        let id = self.pick.as_ref()?;
        self.lines.iter().find(|l| l.id == *id)
    }
    fn load(&mut self, d: &mut Desk<Self>, quiet: bool) {
        self.turn += 1;
        self.loading = !quiet;
        let (at, turn, tx, ring) = (self.at, self.turn, self.tx.clone(), d.bell());
        let (log, only, most) = (events::LOGS[self.log], self.only, self.most);
        let ask = std::mem::take(&mut self.ask);
        std::thread::spawn(move || {
            let id = page(at).id;
            let r = if cfg!(debug_assertions) {
                if id == "energia" {
                    let _ = tx.send(Back::Power(fake::spans()));
                }
                if ask {
                    std::thread::sleep(std::time::Duration::from_millis(400));
                }
                Ok(fake::load(id))
            } else {
                match id {
                    "energia" => power::load().map(|(s, l)| {
                        // O histórico aparece logo, e os aparelhos chegam depois.
                        let _ = tx.send(Back::Power(s));
                        let _ = tx.send(Back::Lines(at, turn, Ok(l.clone())));
                        ring();
                        power::whole(l)
                    }),
                    "pc" => pc::about(),
                    "discos" => pc::disks(),
                    "eventos" => events::load(log, only, most),
                    "saude" => rely::load(),
                    "atualizacoes" => update::load(ask),
                    "servicos" => services::load(false),
                    "drivers" => services::load(true),
                    "tarefas" => tasks::load(),
                    "aparelhos" => devices::load(),
                    "impressoras" => prints::load(),
                    "conexoes" => net::connections(),
                    "firewall" => net::firewall(),
                    "pastas" => net::shares(),
                    "hosts" => net::hosts(),
                    "contas" => people::users(),
                    "certificados" => people::certs(),
                    "recursos" => parts::load(),
                    "senhas" => keys::load(),
                    _ => vars::load(),
                }
            };
            let _ = tx.send(Back::Lines(at, turn, r));
            if id == "saude" {
                let _ = tx.send(Back::Since(if cfg!(debug_assertions) { rely::now() - 26 * rely::DAY } else { rely::since() }));
            }
            if id == "firewall" {
                let s = if cfg!(debug_assertions) { Some([true, true, false]) } else { net::shields() };
                if let Some(s) = s {
                    let _ = tx.send(Back::Shields(s));
                }
            }
            ring();
        });
    }
    fn look(&mut self) {
        let p = self.page();
        let bad = self.only && p.id != "eventos";
        let keep = |l: &Line| match p.id {
            "servicos" | "drivers" => l.on,
            "conexoes" | "firewall" | "tarefas" | "recursos" => l.on,
            _ => matches!(l.dot, Dot::Warn | Dot::Bad),
        };
        self.seen = see(&self.lines, &self.fields[FIND].string(), self.sort, p.grouped, |l| (!bad || keep(l)) && self.day.is_none_or(|d| falls(l, d)));
    }
    /// O nome do filtro desta página, se ela tem um.
    fn filter(&self) -> Option<&'static str> {
        Some(match self.page().id {
            "eventos" => tr!("Só erros e avisos"),
            "servicos" | "drivers" => tr!("Só em execução"),
            "conexoes" => tr!("Só conectados"),
            "firewall" => tr!("Só ligadas"),
            "tarefas" => tr!("Só ativas"),
            "recursos" => tr!("Só ligados"),
            "aparelhos" | "atualizacoes" | "saude" => tr!("Só com problema"),
            "energia" => tr!("Só o inesperado"),
            _ => return None,
        })
    }
    fn go(&mut self, d: &mut Desk<Self>, i: usize) {
        (self.at, self.sort, self.pick, self.form, self.down) = (i, None, None, None, 0.0);
        self.only = page(i).id == "eventos";
        self.day = None;
        self.wrong.clear();
        self.fields[NOTE].wipe();
        self.fields[FIND].wipe();
        self.focus = FIND;
        self.most = 400;
        self.lines.clear();
        self.seen.clear();
        d.sub = (page(i).name)().into();
        d.jump(0.0);
        self.load(d, false);
    }
    /// Os botões do que está escolhido: o que fazem e se dá agora.
    fn does(&self) -> Vec<(Op, &'static str, char, bool)> {
        let Some(l) = self.one() else { return vec![] };
        let is = |s: &str| l.more.iter().any(|m| m.0.is_empty() && m.1 == s);
        match self.page().id {
            "atualizacoes" if l.id.starts_with("nova:") => {
                let mut v = if l.on { vec![(Op::Install, tr!("Instalar"), '\u{E896}', true), (Op::Hide, tr!("Esconder"), '\u{ED1A}', true)] } else { vec![(Op::Unhide, tr!("Mostrar de novo"), '\u{E890}', true)] };
                if self.link().is_some() {
                    v.push((Op::Web, tr!("Mais sobre isto"), '\u{E774}', true));
                }
                v
            }
            "atualizacoes" if l.id == "reiniciar" => vec![],
            "servicos" => vec![(Op::Start, tr!("Iniciar"), '\u{E768}', !l.on), (Op::Stop, tr!("Parar"), '\u{E71A}', l.on), (Op::Restart, tr!("Reiniciar"), '\u{E72C}', l.on)],
            "tarefas" => {
                let run = is("rodando");
                let mut v = vec![if run { (Op::End, tr!("Parar"), '\u{E71A}', true) } else { (Op::Run, tr!("Rodar agora"), '\u{E768}', l.on) }, if l.on { (Op::Off, tr!("Desativar"), '\u{E733}', true) } else { (Op::On, tr!("Ativar"), '\u{E73E}', true) }];
                if tasks::own(&l.id) {
                    v.push((Op::Delete, tr!("Apagar"), '\u{E74D}', !run));
                }
                v
            }
            "aparelhos" => vec![if l.on { (Op::Off, tr!("Desativar"), '\u{E733}', !is("fixo")) } else { (Op::On, tr!("Ativar"), '\u{E73E}', true) }],
            "impressoras" if l.id.starts_with("doc:") => vec![(Op::CancelDoc, tr!("Cancelar"), '\u{E711}', true)],
            "impressoras" => vec![(Op::Prefer, tr!("Usar sempre"), '\u{E735}', !l.on), if l.cells[1] == tr!("Pausada") { (Op::Resume, tr!("Continuar"), '\u{E768}', true) } else { (Op::Pause, tr!("Pausar"), '\u{E769}', true) }, (Op::Clear, tr!("Limpar a fila"), '\u{E74D}', true)],
            "firewall" => {
                let mut v = vec![if l.on { (Op::Off, tr!("Desligar"), '\u{E733}', true) } else { (Op::On, tr!("Ligar"), '\u{E73E}', true) }];
                if is("sua") {
                    v.push((Op::Delete, tr!("Apagar"), '\u{E74D}', true));
                }
                v
            }
            "recursos" => vec![if l.on { (Op::Off, tr!("Desligar"), '\u{E733}', true) } else { (Op::On, tr!("Ligar"), '\u{E73E}', true) }],
            "hosts" => vec![if l.on { (Op::Off, tr!("Desligar"), '\u{E733}', true) } else { (Op::On, tr!("Ligar"), '\u{E73E}', true) }, (Op::Edit, tr!("Editar"), '\u{E70F}', true), (Op::Delete, tr!("Apagar"), '\u{E74D}', true)],
            "variaveis" => vec![(Op::Edit, tr!("Editar"), '\u{E70F}', true), (Op::Delete, tr!("Apagar"), '\u{E74D}', true)],
            "discos" if l.on => vec![(Op::Show, tr!("Abrir"), '\u{E8E5}', true), (Op::Analyse, tr!("Ver o que ocupa"), '\u{EB05}', ops::sibling("Disk").is_some()), (Op::Care, tr!("Nome, letra e saúde"), '\u{E90F}', ops::sibling("Drives").is_some())],
            "energia" if l.id.starts_with("acorda:") => vec![if l.on { (Op::Off, tr!("Não deixar acordar"), '\u{E733}', true) } else { (Op::On, tr!("Deixar acordar"), '\u{E73E}', true) }],
            "saude" if self.file().is_none() => vec![],
            "conexoes" | "saude" => vec![(Op::Show, tr!("Mostrar o programa"), '\u{E838}', self.file().is_some())],
            "senhas" => vec![(Op::Delete, tr!("Apagar"), '\u{E74D}', true)],
            "certificados" => vec![(Op::Save, tr!("Salvar uma cópia"), '\u{E74E}', true)],
            "atualizacoes" => vec![(Op::Web, tr!("Mais sobre isto"), '\u{E774}', self.link().is_some())],
            "pastas" => {
                let mut v = vec![(Op::Show, tr!("Abrir"), '\u{E8E5}', self.file().is_some())];
                if l.on && net::share_name(&l.id) {
                    v.push((Op::Delete, tr!("Tirar da rede"), '\u{E711}', true));
                }
                v
            }
            _ => vec![],
        }
    }
    fn fact(&self, what: &str) -> Option<&str> {
        self.one()?.more.iter().find(|m| m.0 == what).map(|m| m.1.as_str())
    }
    fn file(&self) -> Option<PathBuf> {
        self.fact(tr!("Programa")).or(self.fact(tr!("Pasta"))).map(PathBuf::from).filter(|p| p.is_absolute())
    }
    fn link(&self) -> Option<&str> {
        self.fact(tr!("Mais sobre isto")).filter(|s| s.starts_with("https://") || s.starts_with("http://"))
    }
    /// O pedido, no jeito que `acts` entende.
    fn order(&self, op: Op) -> Option<Vec<String>> {
        let l = self.one();
        let id = l.map(|l| l.id.clone()).unwrap_or_default();
        let v = |s: &[&str]| Some(s.iter().map(|s| s.to_string()).chain([id.clone()]).collect::<Vec<_>>());
        let name = id.split_once(':').map(|x| x.1).unwrap_or_default().to_string();
        let printer = |what: &str| Some(vec!["impressora".to_string(), what.into(), name.clone()]);
        match (self.page().id, op) {
            (_, Op::Scan) => Some(vec!["aparelho".into(), "procurar".into()]),
            (_, Op::All) => Some(vec!["atualizar".into(), "instalar".into(), update::ALL.into()]),
            _ if l.is_none() => None,
            ("atualizacoes", Op::Install) => Some(vec!["atualizar".into(), "instalar".into(), name]),
            ("atualizacoes", Op::Hide) => Some(vec!["atualizar".into(), "esconder".into(), name]),
            ("atualizacoes", Op::Unhide) => Some(vec!["atualizar".into(), "mostrar".into(), name]),
            ("servicos", Op::Start) => v(&["servico", "iniciar"]),
            ("servicos", Op::Stop) => v(&["servico", "parar"]),
            ("servicos", Op::Restart) => v(&["servico", "reiniciar"]),
            ("servicos", Op::Auto) => v(&["servico", "auto"]),
            ("servicos", Op::Late) => v(&["servico", "depois"]),
            ("servicos", Op::Manual) => v(&["servico", "manual"]),
            ("servicos", Op::Never) => v(&["servico", "nunca"]),
            ("tarefas", Op::Run) => v(&["tarefa", "rodar"]),
            ("tarefas", Op::End) => v(&["tarefa", "parar"]),
            ("tarefas", Op::On) => v(&["tarefa", "ligar"]),
            ("tarefas", Op::Off) => v(&["tarefa", "desligar"]),
            ("tarefas", Op::Delete) => v(&["tarefa", "apagar"]),
            ("energia", Op::On) => Some(vec!["despertar".into(), "ligar".into(), name]),
            ("energia", Op::Off) => Some(vec!["despertar".into(), "desligar".into(), name]),
            ("aparelhos", Op::On) => v(&["aparelho", "ligar"]),
            ("aparelhos", Op::Off) => v(&["aparelho", "desligar"]),
            ("firewall", Op::On) => v(&["regra", "ligar"]),
            ("firewall", Op::Off) => v(&["regra", "desligar"]),
            ("firewall", Op::Delete) => v(&["regra", "apagar"]),
            ("pastas", Op::Delete) => v(&["pasta", "fechar"]),
            ("recursos", Op::On) => v(&["recurso", "ligar"]),
            ("recursos", Op::Off) => v(&["recurso", "desligar"]),
            ("senhas", Op::Delete) => v(&["senha", "apagar"]),
            ("impressoras", Op::Prefer) => printer("preferir"),
            ("impressoras", Op::Pause) => printer("pausar"),
            ("impressoras", Op::Resume) => printer("seguir"),
            ("impressoras", Op::Clear) => printer("limpar"),
            ("impressoras", Op::CancelDoc) => Some(vec!["documento".into(), name]),
            ("hosts", Op::On) => Some(vec!["host".into(), id.clone(), id.trim_start_matches(['#', ' ']).into()]),
            ("hosts", Op::Off) => Some(vec!["host".into(), id.clone(), format!("# {id}")]),
            ("hosts", Op::Delete) => Some(vec!["host".into(), id, String::new()]),
            ("variaveis", Op::Delete) => Some(vec!["variavel".into(), id]),
            _ => None,
        }
    }
    fn send(&mut self, d: &mut Desk<Self>, op: Op, v: Vec<String>) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.wrong.clear();
        if v[0] == "recurso" {
            self.wrong = tr!("O Windows está mudando isto. Pode levar alguns minutos.").into();
        }
        if v[0] == "atualizar" && v[1] == "instalar" {
            self.wrong = tr!("O Windows está baixando e instalando. Pode levar vários minutos, e dá para continuar usando o computador.").into();
        }
        let (tx, ring) = (self.tx.clone(), d.bell());
        std::thread::spawn(move || {
            let r = acts::run(&v);
            // Uma senha não fica solta na memória.
            v.into_iter().for_each(|s| s.into_bytes().iter_mut().for_each(|b| unsafe { std::ptr::write_volatile(b, 0) }));
            let _ = tx.send(Back::Done(op, r));
            ring();
        });
    }
    /// O que perguntar antes, quando a ação pode atrapalhar a pessoa.
    fn warn(&self, op: Op) -> Option<(String, String, &'static str)> {
        if op == Op::All {
            return Some((tr!("Instalar todas?").into(), tr!("Entram as que o Windows recomenda. As opcionais ficam de fora. Pode ser preciso reiniciar no fim.").into(), tr!("Instalar")));
        }
        let l = self.one()?;
        let n = &l.cells[0];
        Some(match (self.page().id, op) {
            ("atualizacoes", Op::Install) => {
                let s = if self.fact(tr!("Termos de uso")).is_some() { tr!("Instalar é aceitar os termos de uso dela, que estão no painel da direita. Pode ser preciso reiniciar no fim.") } else { tr!("Pode ser preciso reiniciar no fim.") };
                (tr!("Instalar esta atualização?").into(), s.into(), tr!("Instalar"))
            }
            ("servicos", Op::Stop | Op::Restart) => {
                let more = if cfg!(debug_assertions) { vec!["Exemplo dois".to_string()] } else { services::leaning(&l.id) };
                let s = if more.is_empty() { tr!("O que depende dele para de funcionar até ele voltar.").to_string() } else { tr!("Estes param junto: {}.", more.join(", ")) };
                if op == Op::Stop { (tr!("Parar {}?", n), s, tr!("Parar")) } else { (tr!("Reiniciar {}?", n), s, tr!("Reiniciar")) }
            }
            ("servicos", Op::Never) => (tr!("Desativar {}?", n), tr!("Ele não começa mais, nem quando um programa precisar dele. Dá para voltar atrás aqui mesmo.").into(), tr!("Desativar")),
            ("aparelhos", Op::Off) => (tr!("Desativar {}?", n), tr!("Ele para de funcionar até você ativar de novo. Cuidado com o teclado, o mouse e a tela que você está usando.").into(), tr!("Desativar")),
            ("impressoras", Op::Clear) => (tr!("Limpar a fila de {}?", n), tr!("Os documentos que ainda não saíram não vão ser impressos.").into(), tr!("Limpar")),
            ("firewall", Op::On) if l.cells[1] == tr!("Permite") => (tr!("Ligar esta regra?").into(), tr!("{} vai poder passar pelo firewall.", n), tr!("Ligar")),
            ("firewall", Op::Delete) => {
                let s = if l.cells[1] == tr!("Permite") { tr!("O que ela deixava entrar pode parar de funcionar. Não dá para desfazer.") } else { tr!("O que ela bloqueava volta a passar. Não dá para desfazer.") };
                (tr!("Apagar {}?", n), s.into(), tr!("Apagar"))
            }
            ("pastas", Op::Delete) => (tr!("Tirar {} da rede?", n), tr!("Quem está usando perde o acesso. A pasta e os arquivos continuam aqui.").into(), tr!("Tirar")),
            ("variaveis", Op::Delete) => (tr!("Apagar {}?", n), tr!("Programas que usam esta variável podem parar de funcionar. O valor de agora: {}", l.cells[1].chars().take(200).collect::<String>()), tr!("Apagar")),
            ("recursos", Op::On) => (tr!("Ligar {}?", n), tr!("O Windows instala esta parte, e às vezes baixa arquivos da Microsoft. Pode ser preciso reiniciar o computador.").into(), tr!("Ligar")),
            ("recursos", Op::Off) => (tr!("Desligar {}?", n), tr!("Os programas que usam esta parte param de funcionar. Dá para ligar de novo aqui mesmo. Pode ser preciso reiniciar o computador.").into(), tr!("Desligar")),
            ("tarefas", Op::Delete) => (tr!("Apagar {}?", n), tr!("Ela não roda mais, e não dá para desfazer. Se foi um programa que criou, ele pode sentir falta.").into(), tr!("Apagar")),
            ("senhas", Op::Delete) => (tr!("Apagar a senha de {}?", n), tr!("Quem usa esta senha vai pedir para você entrar de novo. Não dá para desfazer.").into(), tr!("Apagar")),
            ("hosts", Op::Delete) => (tr!("Apagar esta linha?").into(), l.id.clone(), tr!("Apagar")),
            _ => return None,
        })
    }
    fn open(&mut self, id: String, title: &'static str, values: [&str; 3], fixed: bool) {
        for (i, v) in values.into_iter().enumerate() {
            self.fields[NAME + i] = Field::new(v);
        }
        let list = id.get(1..2) == Some(":") && vars::many(values[1]);
        if list {
            self.fields[VALUE] = Field::new(&values[1].split(';').filter(|s| !s.trim().is_empty()).collect::<Vec<_>>().join("\n"));
        }
        // O programa ou a pasta vem primeiro, e o nome sai dele.
        let first = fixed || matches!(self.page().id, "firewall" | "pastas");
        self.focus = if first { VALUE } else { NAME };
        self.form = Some(Form { title, fixed, id, list, how: (self.page().id == "tarefas").into(), days: 0 });
        self.area = Default::default();
        self.wrong.clear();
    }
    /// Os campos do que está aberto, na ordem do Tab.
    fn order_fields(&self) -> Vec<usize> {
        match &self.form {
            Some(f) if f.fixed => vec![VALUE],
            // Bloquear um programa não pede porta.
            Some(f) if self.page().id == "firewall" && f.how == 1 => vec![VALUE, NOTE, NAME],
            Some(_) if matches!(self.page().id, "firewall" | "pastas") => vec![VALUE, NAME],
            // Ao entrar na conta não tem hora.
            Some(f) if self.page().id == "tarefas" && f.how != 3 => vec![NAME, VALUE, NOTE],
            Some(_) if matches!(self.page().id, "hosts" | "senhas") => vec![NAME, VALUE, NOTE],
            Some(_) => vec![NAME, VALUE],
            None => vec![FIND],
        }
    }
    /// O pedido de uma tarefa nova, ou o que falta.
    fn task(&self, f: &Form) -> std::result::Result<Vec<String>, String> {
        let s = |i: usize| self.fields[i].string().trim().to_string();
        if !tasks::named(&s(NAME)) {
            return Err(tr!("O nome não pode ficar vazio nem ter sinais como / : * ?").into());
        }
        if self.lines.iter().any(|l| l.id.to_lowercase() == format!("\\{}", s(NAME)).to_lowercase()) {
            return Err(tr!("Já existe uma tarefa com esse nome.").into());
        }
        if tasks::command(&s(VALUE)).is_none() {
            return Err(tr!("Escolha um programa que exista. O caminho vai inteiro, e o que passar a ele vem depois.").into());
        }
        let now = moment::now();
        let at = match f.how {
            0 => moment::parse(&s(NOTE), false).ok_or_else(|| tr!("Escreva o dia e a hora assim: {}", self.sooner(true)))?,
            3 => now,
            _ => {
                let c = moment::clock(&s(NOTE)).ok_or_else(|| tr!("Escreva a hora assim: 14:30").to_string())?;
                let t = windows::Win32::Foundation::SYSTEMTIME { wHour: c.wHour, wMinute: c.wMinute, wSecond: c.wSecond, wMilliseconds: 0, ..now };
                // A hora de hoje já passou: começa amanhã, em vez de rodar agora.
                if moment::before(&now, &t) { t } else { moment::tomorrow(&t) }
            }
        };
        if f.how == 0 && !moment::before(&now, &at) {
            return Err(tr!("Essa hora já passou.").into());
        }
        if f.how == 2 && f.days == 0 {
            return Err(tr!("Escolha pelo menos um dia da semana.").into());
        }
        Ok(vec!["tarefa".into(), "criar".into(), s(NAME), s(VALUE), HOWS[f.how].into(), moment::plain(&at), f.days.to_string()])
    }
    /// O nome que a regra ou a pasta ganha quando a pessoa não escreve um.
    fn call(&self, how: usize) -> String {
        let s = |i: usize| self.fields[i].string().trim().trim_matches('"').to_string();
        let at = s(VALUE);
        let leaf = util::leaf(at.trim_end_matches('\\'));
        if self.page().id == "pastas" {
            return if net::share_name(leaf) { leaf.into() } else { String::new() };
        }
        let who = leaf.rsplit_once('.').map_or(leaf, |x| x.0);
        match (how, who.is_empty()) {
            (0, false) => tr!("Bloquear {}", who),
            (1, false) => tr!("Permitir {}", who),
            (1, true) if !s(NOTE).is_empty() => tr!("Permitir porta {}", s(NOTE)),
            _ => String::new(),
        }
    }
    /// O pedido de uma regra ou de uma pasta nova, ou o que falta.
    fn gate(&self, f: &Form) -> std::result::Result<Vec<String>, String> {
        let s = |i: usize| self.fields[i].string().trim().to_string();
        let name = Some(s(NAME)).filter(|n| !n.is_empty()).unwrap_or_else(|| self.call(f.how));
        if self.page().id == "pastas" {
            let dir = net::shareable(&s(VALUE)).ok_or(tr!("Escolha uma pasta deste computador. Um disco inteiro e a pasta do Windows não entram."))?;
            if !net::share_name(&name) {
                return Err(tr!("O nome na rede não pode ter sinais como / : * ? $").into());
            }
            if self.lines.iter().any(|l| l.id.eq_ignore_ascii_case(&name)) {
                return Err(tr!("Já existe uma pasta na rede com esse nome.").into());
            }
            return Ok(vec!["pasta".into(), "abrir".into(), name, dir.to_string_lossy().into(), if f.how == 1 { "mudar" } else { "ver" }.into()]);
        }
        let exe = s(VALUE);
        let gates = if f.how == 1 { s(NOTE) } else { String::new() };
        if exe.is_empty() && f.how == 1 && gates.is_empty() {
            return Err(tr!("Diga qual programa, qual porta, ou os dois.").into());
        }
        if net::app(&exe).is_none() && !(exe.is_empty() && f.how == 1) {
            return Err(tr!("Escolha um programa que exista, com o caminho inteiro e .exe no fim.").into());
        }
        if !gates.is_empty() && net::ports(&gates).is_none() {
            return Err(tr!("Escreva as portas assim: 80, 443, 5000-5010").into());
        }
        if !net::rule_name(&name) {
            return Err(tr!("Escolha outro nome para a regra.").into());
        }
        let exe = net::app(&exe).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
        Ok(vec!["regra".into(), "criar".into(), if f.how == 1 { "permitir" } else { "bloquear" }.into(), name, exe, gates])
    }
    /// Um exemplo de quando: a próxima hora cheia.
    fn sooner(&self, day: bool) -> String {
        let n = moment::now();
        let t = windows::Win32::Foundation::SYSTEMTIME { wHour: (n.wHour + 1) % 24, wMinute: 0, wSecond: 0, wMilliseconds: 0, ..n };
        let t = if n.wHour == 23 { moment::tomorrow(&t) } else { t };
        let at = format!("{:02}:{:02}", t.wHour, t.wMinute);
        if day { tr!("{}/{}/{} {}", format_args!("{:02}", t.wDay), format_args!("{:02}", t.wMonth), t.wYear, at) } else { at }
    }
    fn keep_form(&mut self, d: &mut Desk<Self>) {
        let Some(f) = &self.form else { return };
        let s = |i: usize| self.fields[i].string();
        let v = if self.page().id == "hosts" {
            let note = s(NOTE).replace('#', " ");
            let line = format!("{} {}{}", s(VALUE).trim(), s(NAME).split_whitespace().collect::<Vec<_>>().join(" "), if note.trim().is_empty() { String::new() } else { format!(" # {}", note.trim()) });
            if net::host(&line).is_none() {
                self.wrong = tr!("O endereço tem de ser um IP, como 192.168.0.10, e o nome não pode ter símbolos.").into();
                d.paint();
                return;
            }
            // Uma linha desligada continua desligada depois de editada.
            let line = if f.id.starts_with('#') { format!("# {line}") } else { line };
            vec!["host".to_string(), f.id.clone(), line]
        } else if matches!(self.page().id, "tarefas" | "firewall" | "pastas") {
            match if self.page().id == "tarefas" { self.task(f) } else { self.gate(f) } {
                Ok(v) => v,
                Err(s) => {
                    self.wrong = s;
                    d.paint();
                    return;
                }
            }
        } else if self.page().id == "senhas" {
            let Some(to) = keys::address(&s(NAME)).filter(|_| !s(VALUE).trim().is_empty() && !s(NOTE).is_empty()) else {
                self.wrong = tr!("Preencha os três. O endereço é o nome ou o IP do outro computador, sem espaços.").into();
                d.paint();
                return;
            };
            vec!["senha".into(), "guardar".into(), to, s(VALUE).trim().into(), s(NOTE)]
        } else {
            let name = if f.fixed { f.id.clone() } else { format!("{}{}", f.id, s(NAME).trim()) };
            if !f.fixed && !vars::valid(&s(NAME)) {
                self.wrong = tr!("O nome não pode ficar vazio nem ter o sinal de igual.").into();
                d.paint();
                return;
            }
            if !f.fixed && self.lines.iter().any(|l| l.id.eq_ignore_ascii_case(&name)) {
                self.wrong = tr!("Já existe uma variável com esse nome.").into();
                d.paint();
                return;
            }
            let value = if f.list { s(VALUE).lines().map(str::trim).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(";") } else { s(VALUE).replace(['\r', '\n'], " ") };
            vec!["variavel".into(), name, value]
        };
        self.send(d, Op::Edit, v);
    }
    fn panel(&self, (w, h): (f32, f32)) -> Rect {
        let pw = if w >= 1060.0 { 330.0 } else { 270.0 };
        rect(w - PAD - pw, BAR, pw, h - BAR - PAD)
    }
    fn list(&self, size: (f32, f32)) -> Rect {
        let x = SIDE + PAD;
        // O computador é só para ler: sem painel ao lado.
        let right = if self.page().id == "pc" { size.0 - PAD } else { self.panel(size).x - PAD };
        rect(x, TOP, right - x, size.1 - TOP - PAD)
    }
    /// Onde fica cada coluna; as que não cabem somem, da última para a primeira.
    fn cols(&self, w: f32) -> Vec<(f32, f32)> {
        let c = self.page().cols;
        let room = w - 46.0;
        let mut n = c.len();
        while n > 1 && c[..n].iter().map(|c| c.1).sum::<f32>() > room {
            n -= 1;
        }
        // Dos eventos, o que aconteceu interessa mais que quem avisou.
        let more = (room - c[..n].iter().map(|c| c.1).sum::<f32>()).max(0.0);
        let parts = c[..n].iter().map(|c| c.2).sum::<f32>().max(0.01);
        let mut x = 34.0;
        c[..n]
            .iter()
            .map(|c| {
                let w = c.1 + more * c.2 / parts;
                x += w;
                (x - w, w - 10.0)
            })
            .collect()
    }
    fn tall(&self) -> f32 {
        self.seen.iter().map(|s| if matches!(s, Seen::Head(..)) { HEAD } else { ROW }).sum::<f32>() + 8.0
    }
    fn top(&self, n: usize) -> f32 {
        4.0 + self.seen[..n].iter().map(|s| if matches!(s, Seen::Head(..)) { HEAD } else { ROW }).sum::<f32>()
    }
    /// O que há em cada disco, na ordem em que está nele.
    fn disks(&self) -> Vec<(&str, Vec<usize>)> {
        let mut v: Vec<(&str, Vec<usize>)> = vec![];
        // O que não está num disco daqui, como uma pasta de rede com letra, não tem desenho.
        for (i, l) in self.lines.iter().enumerate().filter(|(_, l)| l.group != tr!("Outros")) {
            match v.last_mut().filter(|x| x.0 == l.group) {
                Some(x) => x.1.push(i),
                None => v.push((&l.group, vec![i])),
            }
        }
        v.truncate(DISKS);
        v
    }
    fn chart(&self) -> f32 {
        match self.page().id {
            "saude" | "energia" => CHART,
            "discos" => self.disks().len() as f32 * DISK + if self.lines.is_empty() { 0.0 } else { 12.0 },
            _ => 0.0,
        }
    }
    /// Uma barra por disco, com cada parte do tamanho que ela tem.
    fn draw_disks(&self, p: &mut Painter, ui: &mut Ui<Act>, r: Rect) {
        let pal = ui.pal;
        let (x, w) = (r.x + 16.0, r.w - 32.0);
        for (n, (name, parts)) in self.disks().into_iter().enumerate() {
            let y = r.y + 8.0 + n as f32 * DISK;
            p.text(name, rect(x, y, w, 18.0), style(12.0, 600, pal.dim, Align::Left));
            let len = |i: usize| self.lines[i].nums.get(2).copied().unwrap_or(0) as f32;
            let all: f32 = parts.iter().map(|i| len(*i)).sum::<f32>().max(1.0);
            // As pequenas demais para o tamanho delas ganham um mínimo, tirado das outras.
            const LEAST: f32 = 12.0;
            let room = w - LEAST * parts.len() as f32;
            let mut at = x;
            for i in parts {
                let l = &self.lines[i];
                let pw = LEAST + room * len(i) / all;
                let b = rect(at, y + 22.0, pw - 3.0, 30.0);
                at += pw;
                let free = l.id.starts_with("livre:");
                let c = if l.on { pal.accent } else { pal.faint };
                if free {
                    p.stroke(b, 7.0, 1.0, pal.line);
                } else {
                    p.fill(b, 7.0, c.alpha(0.18));
                    // Quanto já está ocupado.
                    let (size, left) = (len(i), l.nums.get(3).copied().unwrap_or(0) as f32);
                    if l.on && size > 0.0 {
                        p.clip(rect(b.x, b.y, b.w * (1.0 - left / size), b.h));
                        p.fill(b, 7.0, c.alpha(0.34));
                        p.unclip();
                    }
                }
                if self.pick.as_ref() == Some(&l.id) {
                    p.stroke(b, 7.0, 1.6, pal.accent);
                }
                if b.w > 60.0 {
                    p.text(&l.cells[0], rect(b.x + 9.0, b.y, b.w - 14.0, b.h), style(12.0, 600, if free { pal.dim } else { pal.text }, Align::Left));
                }
                ui.round(b, 7.0, Act::Line(i));
            }
        }
    }
    /// Um traço por dia, mais alto quanto mais coisas falharam; embaixo, um ponto nos dias em que algo mudou.
    fn draw_days(&mut self, p: &mut Painter, ui: &mut Ui<Act>, r: Rect) {
        let pal = ui.pal;
        let red = pal.bad;
        let today = rely::day(rely::now());
        let all = rely::days(&self.lines, today);
        let bad: u32 = all.iter().map(|d| d[0]).sum();
        let clean = all.iter().rev().take_while(|d| d[0] == 0).count();
        let (x, w) = (r.x + 16.0, r.w - 32.0);
        if !self.loading || !self.lines.is_empty() {
            let s = match bad {
                0 => tr!("Nenhum problema em 30 dias").to_string(),
                1 => tr!("1 problema em 30 dias").to_string(),
                _ => tr!("{} problemas em 30 dias", bad),
            };
            p.text(&s, rect(x, r.y + 10.0, w, 24.0), style(15.0, 650, if bad == 0 { pal.good } else { pal.text }, Align::Left));
            let s = match clean {
                _ if bad == 0 => String::new(),
                0 => tr!("O último foi hoje").to_string(),
                1 => tr!("O último foi ontem").to_string(),
                _ => tr!("O último foi há {} dias", clean),
            };
            p.text(&s, rect(x, r.y + 10.0, w, 24.0), style(12.5, 500, pal.dim, Align::Right));
        }
        let (top, step) = (r.y + 42.0, w / rely::DAYS as f32);
        const TALL: f32 = 62.0;
        let most = all.iter().map(|d| d[0] + d[1]).max().unwrap_or(0).max(4) as f32;
        for (i, d) in all.iter().enumerate() {
            let n = today + 1 + i as u64 - rely::DAYS as u64;
            let c = rect(x + i as f32 * step, top - 4.0, step, TALL + 16.0);
            let known = n >= self.since;
            if self.day == Some(n) {
                p.fill(c.inset(0.5, 0.0), 7.0, pal.accent.alpha(0.2));
            }
            let bw = (step - 5.0).clamp(4.0, 16.0);
            let b = rect(c.cx() - bw / 2.0, top, bw, TALL);
            // O dia de que não se sabe nada fica só no contorno.
            if known { p.fill(b, 4.0, pal.track) } else { p.stroke(b, 4.0, 1.0, pal.line) }
            // Os avisos por cima dos problemas, os dois na mesma escala.
            let (one, two) = (d[0] as f32 / most * TALL, d[1] as f32 / most * TALL);
            if d[0] + d[1] > 0 {
                p.fill(rect(b.x, b.bottom() - one - two, bw, one + two), 4.0, if d[1] > 0 { pal.warn } else { red });
                if d[0] > 0 && d[1] > 0 {
                    p.fill(rect(b.x, b.bottom() - one, bw, one), 4.0, red);
                }
            }
            if d[2] > 0 {
                p.circle(c.cx(), b.bottom() + 6.0, 2.2, pal.accent);
            }
            if known {
                ui.round(c.inset(0.5, 0.0), 7.0, Act::Day(n));
            }
        }
        let y = top + TALL + 14.0;
        let small = |a| style(11.5, 500, pal.faint, a);
        p.text(&rely::name(today + 1 - rely::DAYS as u64), rect(x, y, 120.0, 18.0), small(Align::Left));
        p.text(tr!("hoje"), rect(x + w - 60.0, y, 60.0, 18.0), small(Align::Right));
        self.key(p, &pal, r.cx(), y, w, &[(red, tr!("Problema")), (pal.warn, tr!("Aviso")), (pal.accent, tr!("Algo mudou"))]);
        p.fill(rect(r.x + 1.0, r.bottom() - 1.0, r.w - 2.0, 1.0), 0.0, pal.line);
    }
    /// Cada dia é uma coluna, da meia-noite no alto à outra embaixo, pintada nas horas em que ficou ligado.
    fn draw_power(&mut self, p: &mut Painter, ui: &mut Ui<Act>, r: Rect) {
        use power::State;
        let pal = ui.pal;
        let now = rely::now();
        let today = rely::day(now);
        let all = power::days(&self.spans, now);
        let (x, w) = (r.x + 46.0, r.w - 62.0);
        let mean = power::mean(&all, self.since, today);
        if !self.spans.is_empty() {
            let s = mean.map_or(tr!("Ligado hoje").to_string(), |t| tr!("Ligado {} por dia, em média", power::long(t)));
            p.text(&s, rect(r.x + 16.0, r.y + 10.0, r.w - 32.0, 24.0), style(15.0, 650, pal.text, Align::Left));
            let left = r.w - 48.0 - p.measure(&s, 15.0, 650);
            let lost = self.spans.iter().filter(|s| s.state == State::Lost && today - rely::day(s.from) < rely::DAYS as u64).count();
            let s = match lost {
                0 => String::new(),
                1 => tr!("Desligou de repente 1 vez").to_string(),
                _ => tr!("Desligou de repente {} vezes", lost),
            };
            // Sem lugar, fica só a marca vermelha no gráfico.
            if p.measure(&s, 12.5, 500) < left {
                p.text(&s, rect(r.x + 16.0, r.y + 10.0, r.w - 32.0, 24.0), style(12.5, 500, pal.bad, Align::Right));
            }
        }
        const TALL: f32 = 72.0;
        let (top, step) = (r.y + 42.0, w / rely::DAYS as f32);
        let small = |a| style(11.5, 500, pal.faint, a);
        for (h, y) in [("0 h", 0.0), ("12 h", 0.5), ("24 h", 1.0)] {
            p.text(h, rect(r.x + 8.0, top + TALL * y - 8.0, 32.0, 16.0), small(Align::Right));
        }
        for (i, d) in all.iter().enumerate() {
            let n = today + 1 + i as u64 - rely::DAYS as u64;
            let c = rect(x + i as f32 * step, top - 4.0, step, TALL + 8.0);
            if self.day == Some(n) {
                p.fill(c.inset(0.5, 0.0), 7.0, pal.accent.alpha(0.2));
            }
            let bw = (step - 5.0).clamp(4.0, 16.0);
            let b = rect(c.cx() - bw / 2.0, top, bw, TALL);
            let known = n >= self.since;
            if known { p.fill(b, 3.0, pal.track) } else { p.stroke(b, 3.0, 1.0, pal.line) }
            for (from, to, s) in d {
                let q = rect(b.x, b.y + from * TALL, bw, ((to - from) * TALL).max(1.5));
                match s {
                    State::On => p.fill(q, 2.0, pal.accent),
                    State::Sleep | State::Deep => p.fill(q, 2.0, pal.accent.alpha(0.35)),
                    // Só o instante da queda: até ligar de novo ele esteve desligado.
                    State::Lost => p.fill(rect(q.x - 1.0, q.y - 1.5, q.w + 2.0, 3.0), 1.5, pal.bad),
                    State::Off => {}
                }
            }
            if known {
                ui.round(c.inset(0.5, 0.0), 7.0, Act::Day(n));
            }
        }
        let y = top + TALL + 8.0;
        p.text(&rely::name(today + 1 - rely::DAYS as u64), rect(x, y, 120.0, 18.0), small(Align::Left));
        p.text(tr!("hoje"), rect(x + w - 60.0, y, 60.0, 18.0), small(Align::Right));
        self.key(p, &pal, r.cx(), y, w, &[(pal.accent, tr!("Ligado")), (pal.accent.alpha(0.35), tr!("Dormindo")), (pal.bad, tr!("Desligou de repente"))]);
        p.fill(rect(r.x + 1.0, r.bottom() - 1.0, r.w - 2.0, 1.0), 0.0, pal.line);
    }
    /// O que cada cor quer dizer, no meio, quando cabe.
    fn key(&self, p: &Painter, pal: &Palette, cx: f32, y: f32, w: f32, key: &[(Color, &str)]) {
        let full: f32 = key.iter().map(|k| p.measure(k.1, 11.5, 500) + 28.0).sum();
        if full < w - 200.0 {
            let mut kx = cx - full / 2.0;
            for (c, s) in key {
                p.circle(kx + 5.0, y + 9.5, 3.5, *c);
                let tw = p.measure(s, 11.5, 500);
                p.text(s, rect(kx + 14.0, y, tw + 4.0, 18.0), style(11.5, 500, pal.faint, Align::Left));
                kx += tw + 28.0;
            }
        }
    }
    fn draw_panel(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (pal, r) = (ui.pal, self.panel(ui.size));
        ui.card(p, r);
        let (x, w) = (r.x + 16.0, r.w - 32.0);
        let soft = |s: &str, y: f32, p: &Painter, c| {
            let t = p.height(s, 13.0, 450, w);
            p.text(s, rect(x, y, w, t + 2.0), TextStyle { wrap: true, ..style(13.0, 450, c, Align::Left) });
            t
        };
        if self.form.is_some() {
            return self.draw_form(p, ui, r);
        }
        let Some(l) = self.one().cloned() else {
            let mut y = r.y + 18.0;
            if let (Some(s), "firewall") = (self.shields, self.page().id) {
                p.text(tr!("Firewall do Windows"), rect(x, y, w, 24.0), style(16.0, 650, pal.text, Align::Left));
                y += 36.0;
                for (n, on) in [tr!("Rede de domínio"), tr!("Rede privada"), tr!("Rede pública")].into_iter().zip(s) {
                    p.text(n, rect(x, y, w - 90.0, 26.0), style(13.0, 450, pal.dim, Align::Left));
                    p.text(if on { tr!("Ligado") } else { tr!("Desligado") }, rect(x, y, w, 26.0), style(13.0, 600, if on { pal.good } else { pal.warn }, Align::Right));
                    y += 28.0;
                }
                y += 14.0;
            }
            let s = match self.page().id {
                "eventos" => tr!("Escolha um evento para ler tudo o que ele diz."),
                "saude" => tr!("O que parou de funcionar, e o que foi instalado por perto. Quando algo começa a falhar, a causa costuma ser o que mudou pouco antes. Clique num dia para ver só ele."),
                "energia" => tr!("Quando o computador ligou, dormiu e desligou, e por quê. No alto da lista está o que pode acordá-lo: dá para tirar essa licença de um mouse ou de uma placa de rede. Clique num dia para ver só ele."),
                "hosts" => tr!("Aqui um nome leva direto a um endereço, sem perguntar à internet. É o arquivo hosts do Windows."),
                "variaveis" => tr!("Valores que os programas consultam ao abrir, como as pastas do Path."),
                "firewall" => tr!("O firewall decide o que entra e sai pela rede. No + dá para tirar a internet de um programa, ou deixar um jogo ou servidor receber conexões."),
                "pastas" => tr!("O que os outros computadores da rede enxergam neste. No + dá para pôr uma pasta."),
                "recursos" => tr!("Partes do Windows que vêm desligadas, ou que dá para tirar. Mudar uma pede o administrador."),
                "senhas" => tr!("O que os programas e a rede guardaram para não perguntar de novo. As senhas não aparecem em lugar nenhum daqui."),
                "drivers" => tr!("Programas que fazem o Windows conversar com cada peça. Aqui é só para ver."),
                _ => tr!("Escolha um item para ver os detalhes."),
            };
            soft(s, y, p, pal.dim);
            return;
        };
        let does = self.does();
        // Embaixo, os botões; no meio, o que se sabe.
        let two = |n: usize| n.div_ceil(2) as f32;
        let service = self.page().id == "servicos";
        let foot = if does.is_empty() { 0.0 } else { two(does.len()) * 42.0 + 10.0 } + if service { 118.0 } else { 0.0 } + if self.wrong.is_empty() { 0.0 } else { p.height(&self.wrong, 12.5, 500, w) + 14.0 };
        let view = rect(r.x, r.y + 1.0, r.w, r.h - 2.0 - foot);
        p.clip(view);
        let mut y = r.y + 16.0 - self.down;
        let name = if self.page().id == "eventos" { l.cells[0].clone() + ", " + &l.cells[1] } else { l.cells[0].clone() };
        let t = p.height(&name, 16.0, 650, w).min(66.0);
        p.text(&name, rect(x, y, w, t + 2.0), TextStyle { wrap: true, ..style(16.0, 650, pal.text, Align::Left) });
        y += t + 12.0;
        for (k, v) in l.more.iter().filter(|m| !m.0.is_empty()) {
            p.text(k, rect(x, y, w, 16.0), style(11.5, 600, pal.faint, Align::Left));
            y += 18.0;
            // Um texto sem espaços, como um código comprido, também tem de caber.
            let v = &v.chars().take(4000).collect::<String>();
            y += soft(v, y, p, pal.text) + 12.0;
        }
        p.unclip();
        self.deep = (y + self.down - view.y - view.h).max(0.0);
        if self.down > self.deep {
            self.down = self.deep;
            // O escolhido tem menos texto que o de antes.
            return self.draw_panel(p, ui);
        }
        if self.deep > 0.0 {
            let all = view.h + self.deep;
            let (th, tt) = ((view.h * view.h / all).max(24.0), view.h - 12.0);
            p.fill(rect(r.right() - 7.0, view.y + 6.0 + (tt - th) * self.down / self.deep, 3.0, th), 1.5, pal.faint);
        }
        if foot > 0.0 {
            let mut y = r.bottom() - foot;
            p.fill(rect(r.x + 1.0, y, r.w - 2.0, 1.0), 0.0, pal.line);
            y += 10.0;
            if service {
                p.text(tr!("Como começa"), rect(x, y, w, 16.0), style(11.5, 600, pal.faint, Align::Left));
                let now = &l.cells[2];
                let on = [tr!("Automático"), tr!("Automático, mais tarde"), tr!("Manual"), tr!("Desativado")].iter().position(|s| s == now).unwrap_or(9);
                ui.choice(p, rect(x, y + 22.0, w, 36.0), &[(tr!("Automático"), Act::Do(Op::Auto)), (tr!("Mais tarde"), Act::Do(Op::Late))], on);
                ui.choice(p, rect(x, y + 64.0, w, 36.0), &[(tr!("Manual"), Act::Do(Op::Manual)), (tr!("Desativado"), Act::Do(Op::Never))], on.wrapping_sub(2));
                y += 112.0;
            }
            let bw = (w - 8.0) / 2.0;
            for (i, (op, s, icon, can)) in does.iter().enumerate() {
                let wide = does.len() % 2 == 1 && i == does.len() - 1;
                let b = rect(x + (i % 2) as f32 * (bw + 8.0), y + (i / 2) as f32 * 42.0, if wide { w } else { bw }, 36.0);
                self.pill(p, ui, b, *icon, s, *can && !self.busy, *op);
            }
            if !self.wrong.is_empty() {
                let t = p.height(&self.wrong, 12.5, 500, w);
                p.text(&self.wrong, rect(x, r.bottom() - t - 10.0, w, t + 2.0), TextStyle { wrap: true, ..style(12.5, 500, pal.warn, Align::Left) });
            }
        }
    }
    fn pill(&self, p: &Painter, ui: &mut Ui<Act>, r: Rect, icon: char, s: &str, can: bool, op: Op) {
        let pal = ui.pal;
        let ink = if can { pal.text } else { pal.faint };
        p.fill(r, 11.0, pal.track.alpha(pal.track.a * if can { 1.0 } else { 0.5 }));
        let tw = p.measure(s, 12.5, 600).min(r.w - 36.0);
        let x = r.x + (r.w - tw - 22.0) / 2.0;
        p.icon(icon, rect(x, r.y, 16.0, r.h), 13.0, ink);
        p.text(s, rect(x + 22.0, r.y, r.right() - x - 26.0, r.h), style(12.5, 600, ink, Align::Left));
        if can {
            ui.round(r, 11.0, Act::Do(op));
        }
    }
    fn draw_form(&mut self, p: &mut Painter, ui: &mut Ui<Act>, r: Rect) {
        let pal = ui.pal;
        let (x, w) = (r.x + 16.0, r.w - 32.0);
        let Some(f) = &self.form else { return };
        if self.page().id == "tarefas" {
            return self.draw_task(p, ui, r, f.how, f.days);
        }
        if matches!(self.page().id, "firewall" | "pastas") {
            return self.draw_gate(p, ui, r, f.title, f.how);
        }
        let (host, list, key) = (self.page().id == "hosts", f.list, self.page().id == "senhas");
        p.text(f.title, rect(x, r.y + 14.0, w, 24.0), style(16.0, 650, pal.text, Align::Left));
        let mut y = r.y + 50.0;
        let label = |p: &Painter, s: &str, y: f32| p.text(s, rect(x + 2.0, y, w, 16.0), style(11.5, 600, pal.faint, Align::Left));
        if f.fixed {
            p.text(f.id.get(2..).unwrap_or_default(), rect(x, y - 6.0, w, 22.0), style(13.5, 600, pal.accent, Align::Left));
            y += 24.0;
        } else {
            label(p, if key { tr!("Outro computador da rede") } else { tr!("Nome") }, y);
            self.left[NAME] = ui.field(p, rect(x, y + 20.0, w, 38.0), '\0', if host { "impressora.casa" } else if key { "192.168.0.10" } else { "" }, &self.fields[NAME], self.focus == NAME, Act::Field(NAME));
            y += 70.0;
        }
        label(p, if list { tr!("Uma pasta por linha") } else if host { tr!("Endereço") } else if key { tr!("Usuário") } else { tr!("Valor") }, y);
        if list {
            let a = rect(x, y + 20.0, w, r.bottom() - y - 20.0 - 60.0 - if self.wrong.is_empty() { 0.0 } else { 40.0 });
            p.fill(a, 11.0, pal.well);
            p.stroke(a, 11.0, 1.4, pal.accent.alpha(0.85));
            ui.text(a, Act::Field(VALUE));
            let c = self.area.draw(p, &pal, a.inset(10.0, 8.0), &self.fields[VALUE], true);
            ui.caret = c;
            y = a.bottom();
        } else {
            self.left[VALUE] = ui.field(p, rect(x, y + 20.0, w, 38.0), '\0', if host { "192.168.0.10" } else { "" }, &self.fields[VALUE], self.focus == VALUE, Act::Field(VALUE));
            y += 70.0;
            if host || key {
                label(p, if key { tr!("Senha") } else { tr!("Anotação") }, y);
                let f = if key { self.fields[NOTE].dots() } else { self.fields[NOTE].clone() };
                self.left[NOTE] = ui.field(p, rect(x, y + 20.0, w, 38.0), '\0', if key { "" } else { tr!("Se quiser") }, &f, self.focus == NOTE, Act::Field(NOTE));
                y += 70.0;
            }
        }
        if !self.wrong.is_empty() {
            let t = p.height(&self.wrong, 12.5, 500, w);
            p.text(&self.wrong, rect(x, y + 4.0, w, t + 2.0), TextStyle { wrap: true, ..style(12.5, 500, pal.warn, Align::Left) });
        }
        let (bw, y) = ((w - 8.0) / 2.0, r.bottom() - 52.0);
        ui.button(p, rect(x, y, bw, 38.0), tr!("Cancelar"), Tone::Plain, Act::Leave);
        ui.button(p, rect(x + bw + 8.0, y, bw, 38.0), if self.busy { tr!("Guardando…") } else { tr!("Guardar") }, Tone::Accent, Act::Keep);
    }
    /// Uma regra do firewall ou uma pasta da rede.
    fn draw_gate(&mut self, p: &mut Painter, ui: &mut Ui<Act>, r: Rect, title: &str, how: usize) {
        let pal = ui.pal;
        let (x, w, dir) = (r.x + 16.0, r.w - 32.0, self.page().id == "pastas");
        let label = |p: &Painter, s: &str, y: f32| p.text(s, rect(x + 2.0, y, w, 16.0), style(11.5, 600, pal.faint, Align::Left));
        p.text(title, rect(x, r.y + 14.0, w, 24.0), style(16.0, 650, pal.text, Align::Left));
        let mut y = r.y + 50.0;
        label(p, if dir { tr!("Quem entrar pode") } else { tr!("O que fazer") }, y);
        let two = if dir { [tr!("Só ver"), tr!("Ver e mudar")] } else { [tr!("Bloquear"), tr!("Permitir")] };
        ui.choice(p, rect(x, y + 20.0, w, 36.0), &[(two[0], Act::When(0)), (two[1], Act::When(1))], how);
        y += 68.0;
        label(p, if dir { tr!("Pasta") } else if how == 1 { tr!("Programa, se quiser") } else { tr!("Programa") }, y);
        self.left[VALUE] = ui.field(p, rect(x, y + 20.0, w - 44.0, 38.0), '\0', if dir { r"C:\…\Filmes" } else { r"C:\…\programa.exe" }, &self.fields[VALUE], self.focus == VALUE, Act::Field(VALUE));
        ui.icon(p, rect(x + w - 38.0, y + 20.0, 38.0, 38.0), '\u{E8E5}', false, if dir { tr!("Escolher a pasta") } else { tr!("Escolher o programa") }, Act::Browse);
        y += 70.0;
        if !dir && how == 1 {
            label(p, tr!("Portas, se quiser"), y);
            self.left[NOTE] = ui.field(p, rect(x, y + 20.0, w, 38.0), '\0', "80, 443, 5000-5010", &self.fields[NOTE], self.focus == NOTE, Act::Field(NOTE));
            y += 70.0;
        }
        label(p, if dir { tr!("Nome na rede") } else { tr!("Nome da regra") }, y);
        let hint = self.call(how);
        self.left[NAME] = ui.field(p, rect(x, y + 20.0, w, 38.0), '\0', &hint, &self.fields[NAME], self.focus == NAME, Act::Field(NAME));
        y += 70.0;
        let (s, c) = match (&self.wrong, dir, how) {
            (s, ..) if !s.is_empty() => (s.as_str(), pal.warn),
            (_, true, _) => (tr!("Só entra quem tiver o usuário e a senha de uma conta deste computador, e só vê o que essa conta pode ver."), pal.dim),
            (_, _, 0) => (tr!("O programa continua abrindo, mas não envia nem recebe nada pela rede."), pal.dim),
            _ => (tr!("Vale para redes privadas, como a de casa. Numa rede pública continua fechado."), pal.dim),
        };
        let t = p.height(s, 12.5, 500, w);
        p.text(s, rect(x, y + 2.0, w, t + 2.0), TextStyle { wrap: true, ..style(12.5, 500, c, Align::Left) });
        let (bw, y) = ((w - 8.0) / 2.0, r.bottom() - 52.0);
        ui.button(p, rect(x, y, bw, 38.0), tr!("Cancelar"), Tone::Plain, Act::Leave);
        ui.button(p, rect(x + bw + 8.0, y, bw, 38.0), if self.busy { tr!("Guardando…") } else if dir { tr!("Compartilhar") } else { tr!("Criar") }, Tone::Accent, Act::Keep);
    }
    fn draw_task(&mut self, p: &mut Painter, ui: &mut Ui<Act>, r: Rect, how: usize, days: u8) {
        let pal = ui.pal;
        let (x, w) = (r.x + 16.0, r.w - 32.0);
        let label = |p: &Painter, s: &str, y: f32| p.text(s, rect(x + 2.0, y, w, 16.0), style(11.5, 600, pal.faint, Align::Left));
        p.text(tr!("Nova tarefa"), rect(x, r.y + 14.0, w, 24.0), style(16.0, 650, pal.text, Align::Left));
        let mut y = r.y + 50.0;
        label(p, tr!("Nome"), y);
        self.left[NAME] = ui.field(p, rect(x, y + 20.0, w, 38.0), '\0', tr!("Backup das fotos"), &self.fields[NAME], self.focus == NAME, Act::Field(NAME));
        y += 70.0;
        label(p, tr!("Programa, e o que passar a ele"), y);
        self.left[VALUE] = ui.field(p, rect(x, y + 20.0, w - 44.0, 38.0), '\0', r"C:\…\programa.exe", &self.fields[VALUE], self.focus == VALUE, Act::Field(VALUE));
        ui.icon(p, rect(x + w - 38.0, y + 20.0, 38.0, 38.0), '\u{E8E5}', false, tr!("Escolher o programa"), Act::Browse);
        y += 70.0;
        label(p, tr!("Quando"), y);
        ui.choice(p, rect(x, y + 20.0, w, 36.0), &[(tr!("Uma vez"), Act::When(0)), (tr!("Todo dia"), Act::When(1))], how);
        ui.choice(p, rect(x, y + 62.0, w, 36.0), &[(tr!("Toda semana"), Act::When(2)), (tr!("Ao entrar"), Act::When(3))], how.wrapping_sub(2));
        y += 110.0;
        if how == 2 {
            let g = (w - 6.0 * 5.0) / 7.0;
            // As iniciais, do domingo ao sábado.
            for (i, s) in tr!("D S T Q Q S S").split(' ').take(7).enumerate() {
                let (b, on) = (rect(x + i as f32 * (g + 5.0), y, g, 32.0), days >> i & 1 == 1);
                p.fill(b, 10.0, if on { pal.accent } else { pal.track });
                p.text(s, b, style(12.5, 600, if on { pal.on_accent } else { pal.dim }, Align::Center));
                ui.round(b, 10.0, Act::Weekday(i as u8));
            }
            y += 44.0;
        }
        if how != 3 {
            label(p, if how == 0 { tr!("Dia e hora") } else { tr!("Hora") }, y);
            let hint = self.sooner(how == 0);
            self.left[NOTE] = ui.field(p, rect(x, y + 20.0, w, 38.0), '\0', &hint, &self.fields[NOTE], self.focus == NOTE, Act::Field(NOTE));
            y += 70.0;
        }
        let (s, c) = if self.wrong.is_empty() { (tr!("Roda com a sua conta, enquanto você estiver dentro dela. Se o computador estava desligado na hora, roda assim que der."), pal.dim) } else { (self.wrong.as_str(), pal.warn) };
        let t = p.height(s, 12.5, 500, w);
        p.text(s, rect(x, y + 2.0, w, t + 2.0), TextStyle { wrap: true, ..style(12.5, 500, c, Align::Left) });
        let (bw, y) = ((w - 8.0) / 2.0, r.bottom() - 52.0);
        ui.button(p, rect(x, y, bw, 38.0), tr!("Cancelar"), Tone::Plain, Act::Leave);
        ui.button(p, rect(x + bw + 8.0, y, bw, 38.0), if self.busy { tr!("Criando…") } else { tr!("Criar") }, Tone::Accent, Act::Keep);
    }
    fn step(&mut self, d: &mut Desk<Self>, by: isize) -> Result<()> {
        let rows: Vec<usize> = (0..self.seen.len()).filter(|i| matches!(self.seen[*i], Seen::Row(_))).collect();
        if rows.is_empty() {
            return Ok(());
        }
        let now = rows.iter().position(|i| matches!(self.seen[*i], Seen::Row(r) if Some(&self.lines[r].id) == self.pick.as_ref()));
        let to = now.map_or(0, |n| n.saturating_add_signed(by).min(rows.len() - 1));
        let n = rows[to];
        self.act(d, Act::Pick(n))?;
        let (y, h) = (self.top(n), self.list(d.size).h - HEAD);
        let at = d.unrolled();
        // O nome do grupo aparece junto com o primeiro dele.
        let up = if to == 0 { 0.0 } else { y - HEAD };
        if up < at {
            d.jump(up.max(0.0));
        } else if y + ROW + 8.0 > at + h {
            d.jump(y + ROW + 8.0 - h);
        }
        Ok(())
    }
    fn text(&self) -> String {
        let c: Vec<&str> = self.page().cols.iter().map(|c| (c.0)()).collect();
        table::export(&c, &self.lines, &self.seen)
    }
}
impl Program for Manage {
    type Act = Act;
    const ABOUT: About = About { class: "SmoothManage", name: "Gerenciar", folder: "Smooth Manage", icon: '\u{E912}', size: (1240.0, 760.0), min: (800.0, 660.0) };
    fn new(d: &mut Desk<Self>) -> Result<Self> {
        let (tx, rx) = channel();
        let want = std::env::args().nth(1).or_else(|| d.saved("pagina").map(str::to_string)).unwrap_or_default();
        let at = (0..COUNT).find(|i| page(*i).id == want.trim_start_matches("--")).unwrap_or(0);
        let mut m = Manage { at, lines: vec![], seen: vec![], pick: None, sort: None, only: false, log: 0, most: 400, fields: Default::default(), focus: FIND, left: [0.0; 4], held: false, area: Default::default(), form: None, shields: None, day: None, since: 0, spans: vec![], wrong: String::new(), loading: true, busy: false, ask: false, turn: 0, down: 0.0, deep: 0.0, tx, rx };
        m.go(d, at);
        d.timer(LIVE, 4000);
        Ok(m)
    }
    fn draw(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let pal = ui.pal;
        let mut y = BAR + 2.0;
        let gaps = (0..COUNT).filter(|i| page(*i).gap).count() as f32 * GAP;
        // Numa janela baixa as páginas ficam mais juntas, para caberem todas.
        let item = ((ui.size.1 - y - gaps - PAD) / COUNT as f32).min(ITEM);
        for i in 0..COUNT {
            let g = page(i);
            if g.gap {
                y += GAP;
            }
            let r = rect(PAD, y, SIDE - PAD, item - 2.0);
            let on = i == self.at;
            if on {
                p.fill(r, 10.0, pal.accent.alpha(0.2));
            }
            p.icon(g.icon, rect(r.x + 8.0, r.y, 20.0, r.h), 14.0, if on { pal.accent } else { pal.dim });
            p.text((g.name)(), rect(r.x + 38.0, r.y, r.w - 44.0, r.h), style(13.0, if on { 600 } else { 500 }, if on { pal.text } else { pal.dim }, Align::Left));
            ui.round(r, 10.0, Act::Page(i));
            y += item;
        }
        let g = self.page();
        let l = self.list(ui.size);
        // Da direita para a esquerda, o que cabe ao lado da procura.
        let mut x = l.right();
        x -= 38.0;
        ui.icon(p, rect(x, BAR + 3.0, 36.0, 36.0), '\u{E712}', false, tr!("Mais"), Act::Menu);
        x -= 40.0;
        ui.icon(p, rect(x, BAR + 3.0, 36.0, 36.0), '\u{E72C}', self.loading, if g.id == "atualizacoes" { tr!("Procurar atualizações (F5)") } else { tr!("Ler de novo (F5)") }, Act::Fresh);
        if matches!(g.id, "hosts" | "variaveis" | "senhas" | "tarefas" | "firewall" | "pastas") {
            x -= 40.0;
            ui.icon(p, rect(x, BAR + 3.0, 36.0, 36.0), '\u{E710}', false, tr!("Nova (Ctrl+N)"), Act::Do(Op::NewMine));
        }
        if g.id == "aparelhos" {
            x -= 40.0;
            ui.icon(p, rect(x, BAR + 3.0, 36.0, 36.0), '\u{E9F3}', false, tr!("Procurar aparelhos novos"), Act::Do(Op::Scan));
        }
        if g.id == "atualizacoes" {
            if self.lines.iter().any(|l| l.id.starts_with("nova:") && l.on && l.dot == Dot::Warn) {
                x -= 40.0;
                ui.icon(p, rect(x, BAR + 3.0, 36.0, 36.0), '\u{E896}', self.busy, tr!("Instalar todas"), Act::Do(Op::All));
            }
        }
        if let Some(s) = self.filter() {
            let tw = p.measure(s, 12.5, 550);
            // Sem lugar para o nome, fica só o desenho com a explicação.
            if l.w > 420.0 + tw {
                x -= tw + 60.0;
                ui.switch(p, x, BAR + 9.0, self.only, Act::Only);
                p.text(s, rect(x + 52.0, BAR + 3.0, tw + 4.0, 36.0), style(12.5, 550, pal.dim, Align::Left));
                x -= 6.0;
            } else {
                x -= 40.0;
                ui.icon(p, rect(x, BAR + 3.0, 36.0, 36.0), '\u{E71C}', self.only, s, Act::Only);
            }
        }
        self.left[FIND] = ui.field(p, rect(l.x, BAR + 3.0, (x - l.x - 8.0).min(360.0), 36.0), '\u{E721}', tr!("Procurar"), &self.fields[FIND], self.focus == FIND && self.form.is_none(), Act::Find);
        ui.card(p, l);
        let mut under = l.y;
        if g.id == "eventos" {
            ui.choice(p, rect(l.x + 8.0, l.y + 8.0, l.w - 16.0, 34.0), &[(tr!("Sistema"), Act::Log(0)), (tr!("Programas"), Act::Log(1)), (tr!("Instalação"), Act::Log(2)), (tr!("Segurança"), Act::Log(3))], self.log);
            under += 44.0;
        }
        if g.id == "saude" {
            self.draw_days(p, ui, rect(l.x, l.y, l.w, CHART));
            under += CHART;
        }
        if g.id == "energia" {
            self.draw_power(p, ui, rect(l.x, l.y, l.w, CHART));
            under += CHART;
        }
        if g.id == "discos" {
            self.draw_disks(p, ui, rect(l.x, l.y, l.w, self.chart()));
            under += self.chart();
        }
        if g.id != "pc" {
            for (i, (x, w)) in self.cols(l.w).into_iter().enumerate() {
                let s = (g.cols[i].0)();
                let on = self.sort.filter(|s| s.0 == i);
                let r = rect(l.x + x, under + 2.0, w, HEAD - 4.0);
                p.text(s, r, style(12.0, 600, if on.is_some() { pal.accent } else { pal.faint }, Align::Left));
                if let Some((_, down)) = on {
                    p.icon(if down { '\u{E70D}' } else { '\u{E70E}' }, rect(r.x + p.measure(s, 12.0, 600) + 6.0, r.y, 12.0, r.h), 9.0, pal.accent);
                }
                ui.round(rect(r.x - 8.0, r.y + 2.0, r.w + 6.0, r.h - 4.0), 8.0, Act::Sort(i));
            }
            p.fill(rect(l.x + 1.0, under + HEAD - 1.0, l.w - 2.0, 1.0), 0.0, pal.line);
        }
        if self.seen.is_empty() {
            let s = if self.loading { tr!("Lendo…") } else if !self.wrong.is_empty() && self.lines.is_empty() { &self.wrong } else if self.lines.is_empty() { tr!("Nada por aqui.") } else { tr!("Nada com esse nome ou esse filtro.") };
            let w = (l.w - 60.0).min(420.0);
            let t = p.height(s, 13.5, 500, w);
            p.text(s, rect(l.cx() - w / 2.0, l.cy() - t / 2.0, w, t + 2.0), TextStyle { wrap: true, ..style(13.5, 500, pal.dim, Align::Center) });
        }
        if g.id != "pc" {
            self.draw_panel(p, ui);
        }
    }
    fn body(&mut self, size: (f32, f32)) -> Option<(Rect, f32)> {
        let l = self.list(size);
        let up = match self.page().id {
            "pc" => 1.0,
            "eventos" => HEAD + 44.0,
            _ => HEAD + self.chart(),
        };
        Some((rect(l.x + 1.0, l.y + up, l.w - 2.0, l.h - up - 1.0), self.tall()))
    }
    fn draw_body(&mut self, p: &mut Painter, ui: &mut Ui<Act>) {
        let (pal, w) = (ui.pal, ui.size.0);
        let (cols, pc) = (self.cols(w + 2.0), self.page().id == "pc");
        let mut y = 4.0;
        for (n, s) in self.seen.iter().enumerate() {
            let high = if matches!(s, Seen::Head(..)) { HEAD } else { ROW };
            let r = rect(5.0, y, w - 10.0, high);
            y += high;
            if !p.sees(r) {
                continue;
            }
            match s {
                Seen::Head(s, c) => {
                    p.text(s, rect(r.x + 11.0, r.y + 6.0, r.w - 70.0, r.h - 6.0), style(12.5, 650, pal.accent, Align::Left));
                    if !pc {
                        p.text(&c.to_string(), rect(r.x, r.y + 6.0, r.w - 12.0, r.h - 6.0), style(12.0, 500, pal.faint, Align::Right));
                    }
                }
                Seen::Row(i) => {
                    let l = &self.lines[*i];
                    if self.pick.as_ref() == Some(&l.id) {
                        p.fill(r.inset(0.0, 1.0), 9.0, pal.accent.alpha(0.2));
                    }
                    let c = match l.dot {
                        Dot::None => None,
                        Dot::Good => Some(pal.good),
                        Dot::Off => Some(pal.faint),
                        Dot::Warn => Some(pal.warn),
                        Dot::Bad => Some(pal.bad),
                    };
                    if let Some(c) = c {
                        p.circle(r.x + 15.0, r.cy(), 4.0, c);
                    }
                    for (i, (x, w)) in cols.iter().enumerate() {
                        let first = if pc { i == 1 } else { i == 0 };
                        p.text(l.cells.get(i).map(String::as_str).unwrap_or_default(), rect(x - 1.0, r.y, *w, r.h), style(13.0, if first { 550 } else { 450 }, if first { pal.text } else { pal.dim }, Align::Left));
                    }
                    ui.round(r.inset(0.0, 1.0), 9.0, Act::Pick(n));
                }
            }
        }
    }
    fn drag(&mut self, d: &mut Desk<Self>, a: Act, at: (f32, f32), end: bool) -> Result<()> {
        let n = match a {
            Act::Find => FIND,
            Act::Field(n) => n,
            _ => return Ok(()),
        };
        if self.focus != n {
            self.focus = n;
        }
        let secret = n == NOTE && self.page().id == "senhas";
        let f = &mut self.fields[n];
        let i = if self.form.as_ref().is_some_and(|f| f.list) && n == VALUE { self.area.at(at, f) } else { d.gfx.shared.char_at(&if secret { f.dots().string() } else { f.string() }, 13.0, 400, at.0 - self.left[n]) };
        if self.held {
            f.caret = i;
        } else {
            f.mark(i, i);
        }
        self.held = !end;
        d.paint();
        Ok(())
    }
    fn act(&mut self, d: &mut Desk<Self>, a: Act) -> Result<()> {
        match a {
            Act::Page(i) => self.go(d, i),
            Act::Sort(i) => {
                self.sort = match self.sort {
                    Some((c, false)) if c == i => Some((i, true)),
                    Some((c, true)) if c == i => None,
                    _ => Some((i, false)),
                };
                self.look();
            }
            Act::Pick(n) => {
                if let Some(Seen::Row(i)) = self.seen.get(n) {
                    let id = self.lines[*i].id.clone();
                    if self.pick.as_ref() != Some(&id) {
                        self.wrong.clear();
                        self.down = 0.0;
                    }
                    self.pick = Some(id);
                    self.form = None;
                    self.focus = FIND;
                }
            }
            Act::Line(i) => {
                if let Some(n) = self.seen.iter().position(|s| *s == Seen::Row(i)) {
                    return self.act(d, Act::Pick(n));
                }
            }
            Act::Find => self.focus = FIND,
            Act::Field(i) => self.focus = i,
            Act::Only => {
                self.only = !self.only;
                d.jump(0.0);
                if self.page().id == "eventos" { self.load(d, false) } else { self.look() }
            }
            Act::Day(n) => {
                self.day = if self.day == Some(n) { None } else { Some(n) };
                self.look();
                if self.day.is_some() && self.one().is_some_and(|l| self.day.is_some_and(|d| !falls(l, d))) {
                    self.pick = None;
                }
                d.jump(0.0);
            }
            Act::Log(i) => {
                (self.log, self.pick, self.most) = (i, None, 400);
                self.lines.clear();
                self.seen.clear();
                self.wrong.clear();
                d.jump(0.0);
                self.load(d, false);
            }
            Act::More => {
                self.most *= 5;
                self.load(d, false);
            }
            // Nas atualizações, ler de novo é perguntar à Microsoft.
            Act::Fresh => {
                self.ask = self.page().id == "atualizacoes";
                if self.ask {
                    d.say(tr!("Perguntando à Microsoft…"));
                }
                self.load(d, false);
            }
            Act::Copy => {
                if let Some(l) = self.one() {
                    let s = if self.page().id == "pc" { l.cells.join(": ") } else { std::iter::once(l.cells.join("\t")).chain(l.more.iter().filter(|m| !m.0.is_empty()).map(|m| format!("{}: {}", m.0, m.1))).collect::<Vec<_>>().join("\r\n") };
                    if ops::put_text(d.hwnd, &s).is_ok() {
                        d.say(tr!("Copiado"));
                    }
                }
            }
            Act::CopyAll => {
                if ops::put_text(d.hwnd, &self.text()).is_ok() {
                    d.say(tr!("Lista copiada"));
                }
            }
            Act::Export => {
                let (s, name) = (self.text(), (self.page().name)().to_string());
                d.modal(move |h| pick::save(h, &[(tr!("Texto"), "*.txt")], "txt", &name).map(|p| std::fs::write(p, format!("\u{feff}{s}"))), |_, d, r| {
                    match r {
                        Some(Ok(())) => d.say(tr!("Lista salva")),
                        Some(Err(_)) => d.say(tr!("Não deu para salvar")),
                        None => {}
                    }
                    Ok(())
                });
            }
            Act::Menu => {
                let i = |icon, text, keys, on, act| Row::Item(Item { icon, text, keys, on, red: false, act });
                let mut v = vec![i('\u{E8C8}', tr!("Copiar o escolhido"), "Ctrl+C", self.pick.is_some(), Act::Copy), i('\u{E8C8}', tr!("Copiar a lista"), "Ctrl+Shift+C", !self.seen.is_empty(), Act::CopyAll), i('\u{E74E}', tr!("Salvar a lista"), "Ctrl+S", !self.seen.is_empty(), Act::Export)];
                match self.page().id {
                    "eventos" => v.extend([Row::Line, i('\u{E81C}', tr!("Mostrar os mais antigos"), "", self.lines.len() >= self.most, Act::More)]),
                    "variaveis" => v.extend([Row::Line, i('\u{E710}', tr!("Nova variável sua"), "Ctrl+N", true, Act::Do(Op::NewMine)), i('\u{E710}', tr!("Nova variável do computador"), "", true, Act::Do(Op::NewAll))]),
                    _ => {}
                }
                let l = self.list(d.size);
                return d.menu((l.right() - 20.0, BAR + 42.0), &v);
            }
            Act::Do(op) => return self.want(d, op),
            Act::When(i) if self.page().id != "tarefas" => {
                if let Some(f) = &mut self.form {
                    f.how = i;
                    self.wrong.clear();
                }
                // O campo das portas some ao bloquear.
                if !self.order_fields().contains(&self.focus) {
                    self.focus = VALUE;
                }
            }
            Act::When(i) => {
                if let Some(f) = &mut self.form {
                    // De um dia e hora para só hora, o que estava escrito não serve mais.
                    if (f.how == 0) != (i == 0) {
                        self.fields[NOTE] = Field::default();
                    }
                    f.how = i;
                    self.focus = if i == 3 { NAME } else { NOTE };
                    self.wrong.clear();
                }
            }
            Act::Weekday(i) => {
                if let Some(f) = &mut self.form {
                    f.days ^= 1 << i;
                    self.wrong.clear();
                }
            }
            Act::Browse if self.page().id == "pastas" => d.modal(pick::dir, |me, d, v: Option<PathBuf>| {
                if let (Some(p), Some(_)) = (v, &me.form) {
                    me.fields[VALUE] = Field::new(&p.display().to_string());
                    me.focus = VALUE;
                    me.wrong.clear();
                    d.paint();
                }
                Ok(())
            }),
            Act::Browse => d.modal(|h| pick::open(h, &[(tr!("Programas"), "*.exe;*.bat;*.cmd;*.com")]), |me, d, v: Vec<std::path::PathBuf>| {
                if let (Some(p), Some(_)) = (v.first(), &me.form) {
                    me.fields[VALUE] = Field::new(&format!("\"{}\"", p.display()));
                    me.focus = VALUE;
                    me.wrong.clear();
                    d.paint();
                }
                Ok(())
            }),
            Act::Sure(op) => {
                if let Some(v) = self.order(op) {
                    self.send(d, op, v);
                }
            }
            Act::Keep if !self.busy => self.keep_form(d),
            Act::Keep => {}
            Act::Leave => {
                self.form = None;
                self.fields[NOTE].wipe();
                self.focus = FIND;
                self.wrong.clear();
            }
        }
        d.paint();
        Ok(())
    }
    fn event(&mut self, d: &mut Desk<Self>, e: Ev) -> Result<()> {
        let (ctrl, shift) = (win::held(VK_CONTROL), win::held(VK_SHIFT));
        let list = self.form.as_ref().is_some_and(|f| f.list) && self.focus == VALUE;
        let order = self.order_fields();
        match e {
            Ev::Timer(LIVE) => {
                // Só quando a janela está à vista.
                if self.page().live && !self.loading && !self.busy && self.form.is_none() && win::seen(d.hwnd) && !unsafe { windows::Win32::UI::WindowsAndMessaging::IsIconic(d.hwnd).as_bool() } {
                    self.load(d, true);
                }
                return Ok(());
            }
            Ev::Wake => {
                while let Ok(b) = self.rx.try_recv() {
                    self.back(d, b);
                }
            }
            Ev::Wheel(n, _, _) => {
                if list {
                    self.area.wheel(n);
                } else {
                    self.down = (self.down - n as f32 / 120.0 * 60.0).clamp(0.0, self.deep);
                }
            }
            Ev::Menu(x, y) => {
                let at = (x as f32 / d.k, y as f32 / d.k);
                let l = self.list(d.size);
                if self.pick.is_none() || !l.contains(at.0, at.1) {
                    return Ok(());
                }
                let mut v: Vec<Row<Act>> = self.does().into_iter().map(|(op, text, icon, on)| Row::Item(Item { icon, text, keys: "", on: on && !self.busy, red: op == Op::Delete, act: Act::Do(op) })).collect();
                if !v.is_empty() {
                    v.push(Row::Line);
                }
                v.push(Row::Item(Item { icon: '\u{E8C8}', text: tr!("Copiar"), keys: "Ctrl+C", on: true, red: false, act: Act::Copy }));
                return d.menu(at, &v);
            }
            Ev::Right(x, y) => {
                // O botão direito também escolhe.
                let (x, y) = (x as f32 / d.k, y as f32 / d.k);
                let Some((r, _)) = self.body(d.size) else { return Ok(()) };
                if r.contains(x, y) {
                    let to = y - r.y + d.unrolled();
                    if let Some(n) = (0..self.seen.len()).find(|n| to < self.top(*n) + if matches!(self.seen[*n], Seen::Head(..)) { HEAD } else { ROW }) {
                        return self.act(d, Act::Pick(n));
                    }
                }
                return Ok(());
            }
            Ev::Char(c) if !(ctrl && !win::held(VK_MENU)) && (!c.is_control() || c == '\r' && list) => {
                self.fields[self.focus].insert(&if c == '\r' { '\n' } else { c }.to_string());
                self.area.follow = list;
                self.typed(d);
            }
            Ev::Double(..) if self.form.is_none() && self.focus == FIND && matches!(self.page().id, "hosts" | "variaveis") && self.pick.is_some() && d.mouse.is_some_and(|m| self.list(d.size).contains(m.0, m.1)) => return self.want(d, Op::Edit),
            Ev::Double(..) if !list => self.fields[self.focus].mark_all(),
            Ev::Key(k) => {
                let k = VIRTUAL_KEY(k);
                match k {
                    VK_F5 => return self.act(d, Act::Fresh),
                    VK_F if ctrl => {
                        self.form = None;
                        self.focus = FIND;
                        self.fields[FIND].mark_all();
                    }
                    VK_N if ctrl && matches!(self.page().id, "hosts" | "variaveis" | "senhas" | "tarefas" | "firewall" | "pastas") => return self.want(d, Op::NewMine),
                    VK_S if ctrl && self.form.is_some() => return self.act(d, Act::Keep),
                    VK_S if ctrl => return self.act(d, Act::Export),
                    VK_C if ctrl && shift => return self.act(d, Act::CopyAll),
                    VK_C if ctrl && self.form.is_none() && self.fields[self.focus].marked().is_empty() => return self.act(d, Act::Copy),
                    VK_ESCAPE if self.form.is_some() => return self.act(d, Act::Leave),
                    VK_ESCAPE if !self.fields[FIND].is_empty() => {
                        self.fields[FIND].wipe();
                        self.look();
                    }
                    VK_ESCAPE => self.pick = None,
                    VK_TAB if ctrl => return self.act(d, Act::Page((self.at + if shift { COUNT - 1 } else { 1 }) % COUNT)),
                    VK_TAB if order.len() > 1 => {
                        let i = order.iter().position(|i| *i == self.focus).unwrap_or(0);
                        self.focus = order[(i + if shift { order.len() - 1 } else { 1 }) % order.len()];
                        if !(self.focus == VALUE && self.form.as_ref().is_some_and(|f| f.list)) {
                            self.fields[self.focus].mark_all();
                        }
                    }
                    VK_RETURN if self.form.is_some() && (!list || ctrl) => return self.act(d, Act::Keep),
                    VK_RETURN if self.pick.is_some() && self.form.is_none() => {
                        if let Some((op, ..)) = self.does().into_iter().find(|x| x.3 && x.0 == Op::Edit) {
                            return self.want(d, op);
                        }
                    }
                    VK_DELETE if self.form.is_none() && self.fields[FIND].is_empty() && self.does().iter().any(|x| x.0 == Op::Delete) => return self.want(d, Op::Delete),
                    VK_UP | VK_DOWN | VK_PRIOR | VK_NEXT if self.form.is_none() => {
                        let n = if matches!(k, VK_UP | VK_DOWN) { 1 } else { ((self.list(d.size).h - HEAD) / ROW) as isize - 1 };
                        return self.step(d, if matches!(k, VK_UP | VK_PRIOR) { -n } else { n });
                    }
                    VK_UP | VK_DOWN | VK_PRIOR | VK_NEXT if list => self.area.step(&mut self.fields[VALUE], k, shift),
                    VK_V if ctrl => {
                        let t = ops::text().unwrap_or_default().replace("\r\n", "\n");
                        let t: String = t.chars().filter(|c| !c.is_control() || list && *c == '\n').take(20_000).collect();
                        self.fields[self.focus].insert(&t);
                        self.area.follow = list;
                        self.typed(d);
                    }
                    // A senha não sai daqui pela área de transferência.
                    VK_C | VK_X if ctrl && self.focus == NOTE && self.page().id == "senhas" => return Ok(()),
                    VK_C | VK_X if ctrl => {
                        let t = self.fields[self.focus].marked();
                        if !t.is_empty() && ops::put_text(d.hwnd, &t).is_ok() && k == VK_X {
                            self.fields[self.focus].insert("");
                            self.typed(d);
                        }
                    }
                    _ => match self.fields[self.focus].key(k, ctrl, shift) {
                        Did::Nothing => return Ok(()),
                        _ => {
                            self.area.follow = list;
                            self.typed(d);
                        }
                    },
                }
            }
            _ => return Ok(()),
        }
        d.paint();
        Ok(())
    }
    fn keep(&self) -> Vec<(&'static str, String)> {
        vec![("pagina", self.page().id.into())]
    }
}
impl Manage {
    fn typed(&mut self, d: &mut Desk<Self>) {
        if self.focus == FIND && self.form.is_none() {
            self.look();
            d.jump(0.0);
        } else {
            self.wrong.clear();
        }
    }
    fn want(&mut self, d: &mut Desk<Self>, op: Op) -> Result<()> {
        if self.busy {
            return Ok(());
        }
        let id = self.pick.clone().unwrap_or_default();
        let cell = |i: usize| self.one().and_then(|l| l.cells.get(i)).cloned().unwrap_or_default();
        match (self.page().id, op) {
            ("hosts", Op::NewMine) => self.open(String::new(), tr!("Novo nome"), ["", "", ""], false),
            ("hosts", Op::Edit) => {
                let (n, ip, note) = (cell(0), cell(1), cell(3));
                self.open(id, tr!("Editar o nome"), [&n, &ip, &note], false);
            }
            ("senhas", Op::NewMine) => self.open(String::new(), tr!("Nova senha guardada"), ["", "", ""], false),
            ("firewall", Op::NewMine) => self.open(String::new(), tr!("Nova regra"), ["", "", ""], false),
            ("pastas", Op::NewMine) => self.open(String::new(), tr!("Compartilhar uma pasta"), ["", "", ""], false),
            ("tarefas", Op::NewMine) => self.open(String::new(), tr!("Nova tarefa"), ["", "", ""], false),
            ("variaveis", Op::NewMine) => self.open("u:".into(), tr!("Nova variável sua"), ["", "", ""], false),
            ("variaveis", Op::NewAll) => self.open("s:".into(), tr!("Nova variável do computador"), ["", "", ""], false),
            ("variaveis", Op::Edit) => {
                let v = cell(1);
                self.open(id, tr!("Editar a variável"), ["", &v, ""], true);
            }
            (_, Op::Show) => {
                if let Some(p) = self.file() {
                    if p.is_dir() { ops::open_in("Files", &p) } else { ops::reveal(&p) }
                } else if self.page().id == "discos" {
                    ops::open_in("Files", Path::new(&id));
                }
            }
            (_, Op::Analyse) => ops::open_in("Disk", Path::new(&id)),
            (_, Op::Care) => ops::open_in("Drives", Path::new(&id)),
            (_, Op::Web) => {
                if let Some(u) = self.link() {
                    ops::browse(u);
                }
            }
            (_, Op::Save) => {
                let name: String = cell(0).chars().filter(|c| ops::allowed(*c)).collect();
                d.modal(move |h| pick::save(h, &[(tr!("Certificado"), "*.cer")], "cer", &name).map(|p| people::bytes(&id).is_some_and(|b| std::fs::write(p, b).is_ok())), |_, d, r| {
                    match r {
                        Some(true) => d.say(tr!("Cópia salva")),
                        Some(false) => d.say(tr!("Não deu para salvar")),
                        None => {}
                    }
                    Ok(())
                });
            }
            // Já é assim.
            ("servicos", Op::Auto | Op::Late | Op::Manual | Op::Never) if cell(2) == [tr!("Automático"), tr!("Automático, mais tarde"), tr!("Manual"), tr!("Desativado")][op as usize - Op::Auto as usize] => {}
            _ => match self.warn(op) {
                Some((t, s, yes)) => return d.ask(t, s, vec![Reply { text: yes, tone: if matches!(op, Op::On | Op::Install | Op::All) { Tone::Accent } else { Tone::Red }, act: Some(Act::Sure(op)) }, Reply { text: tr!("Cancelar"), tone: Tone::Plain, act: None }]),
                None => {
                    if let Some(v) = self.order(op) {
                        self.send(d, op, v);
                    }
                }
            },
        }
        d.paint();
        Ok(())
    }
    fn back(&mut self, d: &mut Desk<Self>, b: Back) {
        match b {
            Back::Lines(at, turn, r) if at == self.at && turn == self.turn => {
                self.loading = false;
                match r {
                    Ok(v) => self.lines = v,
                    Err(e) => {
                        let shut = e.code() == windows::Win32::Foundation::E_ACCESSDENIED;
                        self.wrong = if shut { tr!("Só o administrador pode ler isto.").into() } else { e.message() };
                        self.lines.clear();
                    }
                }
                self.look();
                if self.one().is_none() {
                    self.pick = None;
                }
                let bad = self.lines.iter().filter(|l| matches!(l.dot, Dot::Warn | Dot::Bad)).count();
                d.sub = format!("{}, {}", (self.page().name)(), if self.lines.len() == 1 { tr!("1 item").to_string() } else { tr!("{} itens", self.lines.len()) });
                if bad > 0 && matches!(self.page().id, "aparelhos" | "servicos" | "discos" | "variaveis" | "saude") {
                    d.sub += &format!(", {}", if bad == 1 { tr!("1 com problema").to_string() } else { tr!("{} com problema", bad) });
                }
            }
            Back::Lines(..) => {}
            Back::Shields(s) => self.shields = Some(s),
            Back::Power(s) => {
                self.since = s.first().map_or(0, |s| rely::day(s.from));
                self.spans = s;
            }
            Back::Since(t) => self.since = rely::day(t),
            Back::Done(op, r) => {
                self.busy = false;
                self.wrong.clear();
                let later = r.as_ref().is_err_and(|e| e.code() == parts::LATER);
                match if later { Ok(()) } else { r } {
                    Ok(()) => {
                        d.say(match op {
                            _ if later => tr!("Feito. Falta reiniciar"),
                            Op::Scan => tr!("Procura feita"),
                            Op::Delete if self.page().id == "pastas" => tr!("Não está mais na rede"),
                            Op::Delete => tr!("Apagado"),
                            Op::Edit => tr!("Guardado"),
                            _ => tr!("Feito"),
                        });
                        if op == Op::Edit {
                            self.form = None;
                            self.fields[NOTE].wipe();
                            self.focus = FIND;
                        }
                        self.load(d, true);
                    }
                    // A pessoa mudou de ideia quando o Windows pediu a permissão.
                    Err(e) if acts::refused(&e) => d.say(tr!("Nada mudou")),
                    Err(e) => self.wrong = tr!("Não deu certo: {}", e.message()),
                }
            }
        }
    }
}

fn main() {
    let v: Vec<String> = std::env::args().skip(1).collect();
    if v.first().is_some_and(|s| s == acts::DO) {
        std::process::exit(acts::serve(&v[1..]));
    }
    shell::run::<Manage>();
}
