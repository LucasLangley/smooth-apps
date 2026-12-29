//! Uma equipe inventada, para os testes e as fotos: nenhum agente de verdade é chamado.
use crate::store::*;

pub fn book() -> Book {
    let a = |id, name: &str, role: &str, brain, model: &str, leave| Agent { id, name: name.into(), role: role.into(), brain, model: model.into(), leave, folder: "C:\\Projetos\\padaria".into(), text: "Prefira mudanças pequenas. Antes de mudar uma tela, diga em uma linha o que vai mudar.".into(), ..Agent::default() };
    let r = |id, name: &str, who: &[u32], direct, last: &str, unread| Room { id, name: name.into(), who: who.to_vec(), direct, last: last.into(), at: now() - 60, unread, space: if id == 11 || id == 15 { "Compras" } else { "Loja" }.into(), ..Room::default() };
    Book {
        led: false,
        next: 900,
        agents: vec![a(1, "Nina", "cuida do site", Brain::Claude, "opus", Leave::Ask), a(2, "Téo", "revisa o código", Brain::Codex, "", Leave::Read), a(3, "Lia", "escreve os textos", Brain::Claude, "sonnet", Leave::Edit), a(4, "Rui", "pesquisa preços", Brain::Claude, "haiku", Leave::Read)],
        rooms: vec![r(10, "site-da-padaria", &[1, 2, 3], false, "Nina: Troquei o carrinho…", 0), r(11, "lançamento", &[3, 4], false, "Lia: Três ideias de título", 2), r(12, "", &[1], true, "Pode deixar.", 0), r(13, "", &[2], true, "Li tudo, está certo.", 0), r(14, "", &[3], true, "", 0), r(15, "", &[4], true, "Separei cinco fornecedores.", 1)],
        lanes: vec![],
        spaces: vec!["Loja".into(), "Compras".into()],
        routines: vec![
            Routine { id: 20, name: "Bom dia, padaria".into(), room: 10, text: "@Nina veja se o site abriu bem durante a noite e conte em três linhas.".into(), days: 0b0111110, at: vec![540, 1080], every: 0, on: true, last: now() - 60, quiet: true, calm: now() - 40 },
            Routine { id: 21, name: "Preço da farinha".into(), room: 15, text: "Veja se o preço da farinha mudou.".into(), days: 127, at: vec![540], every: 360, on: false, last: now(), ..Routine::default() },
        ],
    }
}
/// O que a Nina aprendeu.
pub fn mind(dir: &std::path::Path) {
    let d = crate::mind::dir(dir, 1);
    let _ = std::fs::create_dir_all(d.join("habilidades"));
    let n = [("regra", "Nunca publicar o site na sexta depois das 17h.", true), ("preferência", "Textos curtos nos botões, com no máximo três palavras.", true), ("decisão", "O carrinho guarda os itens por sete dias, mesmo sem a pessoa entrar na conta.", true), ("aprendizado", "Depois de trocar uma foto do cardápio, a página inicial só mostra a nova quando a cópia guardada é apagada. O comando é npm run limpar.", false), ("fato", "O forno novo chega em 12 de janeiro, e a página de encomendas abre no mesmo dia.", false)];
    let s: String = n.iter().enumerate().map(|(i, (k, t, c))| format!("{{\"id\":{},\"tipo\":\"{k}\",\"texto\":\"{t}\",\"quando\":{},\"certo\":{c}}}\n", i + 1, now() - 86_400 * i as i64)).collect();
    let _ = std::fs::write(d.join("notas.jsonl"), s);
    let _ = std::fs::write(d.join("habilidades").join("publicar-o-site.txt"), "Quando pedirem para colocar uma mudança no ar\n\n1. Rode os testes.\n2. Publique a versão de teste.\n");
}
pub fn talk() -> Vec<Msg> {
    let t = now();
    let m = |id, from, ago: i64, text: &str| Msg { id, from, at: t - ago * 60, text: text.into(), ..Msg::default() };
    let s = |kind, text: &str| Step { kind, text: text.into(), bad: false };
    vec![
        m(1, ME, 64 * 24, "Bom dia, equipe. Hoje a prioridade é o carrinho."),
        Msg { secs: 4, ..m(2, 3, 64 * 24 - 1, "Bom dia! Já deixo os textos dos botões prontos.") },
        Msg { files: vec!["Pedidos com erro.xlsx".into(), "Regras de frete.pdf".into()], ..m(3, ME, 31, "@Nina o total do carrinho fica errado quando a pessoa tira um item. Dá uma olhada?") },
        Msg { secs: 48, steps: vec![s(Kind::Read, "src/carrinho.js"), s(Kind::Read, "src/total.js"), s(Kind::Edit, "src/carrinho.js"), s(Kind::Run, "npm test")], ..m(4, 1, 30, "Achei: o total só era refeito ao **somar** um item, nunca ao tirar. Agora a conta sai sempre da lista:\n\n```js\nconst total = itens.reduce((s, i) => s + i.preco * i.qtd, 0);\n```\n\n- `src/carrinho.js` mudou em 3 linhas\n- os 24 testes passaram\n\n@Téo pode revisar antes de eu fechar?") },
        Msg { secs: 21, steps: vec![s(Kind::Read, "src/carrinho.js")], ..m(5, 2, 29, "Revisei. Está certo, e o desconto continua valendo. Só falta um teste para o carrinho vazio.") },
        m(6, ME, 28, "Boa. Faz esse teste no tópico?"),
        Msg { thread: 5, ..m(7, ME, 27, "Nina, é o caso de tirar o último item.") },
        Msg { thread: 5, secs: 19, steps: vec![s(Kind::Edit, "testes/carrinho.test.js")], ..m(8, 1, 26, "Feito: com o carrinho vazio o total dá `0` e o botão de pagar some.") },
        m(10, ME, 14, "@Téo faz uma imagem para a capa do site, com um pão saindo do forno"),
        m(12, ME, 20, "@Nina como foi a noite do site? Mostra numa tabela"),
        Msg { secs: 52, steps: vec![s(Kind::Run, "npm run resumo")], ..m(13, 1, 19, "Noite tranquila. Só o carrinho merece uma olhada:\n\n| Área | 27/12 | Pedidos | Situação |\n|---|---|---|---|\n| `carrinho` | 24 chamadas, todas certas; média de 1,5 s e máximo de 2,7 s | 41 | **olhar** |\n| Outras páginas | cardápio 8, encomendas 2, contato 1; todas certas | 11 | ok |\n| Entrar na conta | 34 cadastros (14 Google, 10 Apple, 5 por e-mail, 5 sem conta); 1 código por e-mail recusado | 34 | ok |\n| Banco | 104 MB de 500 MB | 1.284 | ok |\n\nOs cadastros dos últimos dias:\n\n```grafico\ntipo: colunas\ntítulo: Cadastros por dia\nséries: Google; Apple; E-mail\nseg: 14; 10; 5\nter: 9; 12; 4\nqua: 17; 11; 6\nqui: 21; 13; 3\nsex: 26; 15; 7\n```\n\n```grafico\ntipo: linha\ntítulo: Vendas da semana\nunidade: R$\nseg: 820\nter: 640\nqua: 910\nqui: 1180\nsex: 1540\nsáb: 2210\ndom: 1890\n```\n\n```grafico\ntipo: barras\ntítulo: O que mais saiu\nPão francês: 312\nBolo de cenoura: 96\nSonho de creme: 74\nTorta de frango: 41\n```") },
        Msg {
            secs: 96,
            pics: (1..18).map(|n| format!("tela-{n}.png")).collect(),
            chats: vec![Chat { with: 4, room: 15, msg: 90, sent: "Rui, qual fornecedor de farinha saiu mais em conta este mês? Preciso do nome e do preço para a página.".into(), said: "O **Moinho Azul**, a R$ 4,10 o quilo.\n\n- entrega às terças\n- pedido mínimo de 25 kg".into() }, Chat { with: 3, room: 14, msg: 91, sent: "Lia, escreve uma frase para a capa?".into(), said: String::new() }],
            ..m(15, 1, 12, "Passei por todas as telas do site. O preço da farinha é o que o Rui achou.")
        },
        Msg { secs: 38, pics: vec!["capa.png".into()], steps: vec![s(Kind::Pic, "um pão saindo do forno, luz quente")], ..m(11, 2, 13, "Pronta. Deixei espaço à esquerda para o título.") },
        m(9, ME, 1, "@Nina publica a versão de teste para eu ver no celular"),
    ]
}
pub fn talks() -> Vec<crate::t3::Talk> {
    let t = |n: i64, title: &str, project: &str, brain| crate::t3::Talk { id: format!("t{n}"), title: title.into(), project: project.into(), folder: format!("C:\\Projetos\\{project}"), brain, model: String::new(), session: "s".into(), at: now() - n * 9000 };
    vec![t(1, "Trocar a cor dos botões", "padaria", Brain::Claude), t(2, "Página de encomendas", "padaria", Brain::Codex), t(9, "Relatório do mês", "financeiro", Brain::Claude), t(30, "Lista de fornecedores", "financeiro", Brain::Codex)]
}
/// Uma imagem de mentira: um pão num fundo quente.
pub fn pictures(dir: &std::path::Path) {
    let (w, h) = (960u32, 640u32);
    let mut i = smooth_base::pic::Image::new(w, h, [0, 0, 0, 255]);
    for y in 0..h {
        for x in 0..w {
            let (u, v) = (x as f32 / w as f32, y as f32 / h as f32);
            let glow = (1.0 - ((u - 0.66).powi(2) * 3.0 + (v - 0.55).powi(2) * 4.0)).max(0.0);
            let mut c = [40.0 + 40.0 * glow, 60.0 + 95.0 * glow, 110.0 + 130.0 * glow];
            let d = ((u - 0.66) / 0.24).powi(2) + ((v - 0.58) / 0.2).powi(2);
            if d < 1.0 {
                let cut = ((u * 26.0 + v * 9.0).sin() > 0.93) as u8 as f32;
                let l = 1.0 - d * 0.45 + cut * 0.25;
                c = [60.0 * l, 125.0 * l, 205.0 * l];
            }
            let at = ((y * w + x) * 4) as usize;
            (0..3).for_each(|k| i.px[at + k] = c[k].min(255.0) as u8);
        }
    }
    let _ = std::fs::create_dir_all(dir.join("imagens"));
    let _ = i.save(&dir.join("imagens").join("capa.png"));
    // As telas do site, cada uma de uma cor e de um formato.
    for n in 1..18u32 {
        let (w, h) = [(720, 450), (450, 720), (600, 600)][n as usize % 3];
        let mut s = i.crop(0, 0, 640, 640).and_then(|i| i.resize(w, h).ok()).unwrap_or(smooth_base::pic::Image::new(w, h, [90, 90, 90, 255]));
        s.px.chunks_exact_mut(4).for_each(|c| (0..3).for_each(|k| c[k] = (c[k] as u32 * (110 + (n * (37 + 29 * k as u32)) % 140) / 200).min(255) as u8));
        let _ = s.save(&dir.join("imagens").join(format!("tela-{n}.png")));
    }
}
