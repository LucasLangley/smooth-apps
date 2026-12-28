# Smooth Apps

[English](README.en.md)

Mais de cinquenta programas do Windows 11 refeitos em Rust, com o vidro e as molas do [Smooth](https://github.com/fursonek/smooth): cada movimento tem peso, pode ser interrompido no meio e continua de onde estava.

Eles falam português e inglês, conforme a língua do Windows.

![Smooth Files](docs/img/files.png)

| | |
|---|---|
| **Smooth Files**: arquivos, com abas, busca, duas pastas lado a lado, zip, 7z e rar | **Smooth Photos**: imagens, com zoom no ponteiro |
| **Smooth Tasks**: processos, serviços e desempenho | **Smooth Calc**: padrão, científica, programador e medidas |
| **Smooth Notes**: bloco de notas com abas | **Smooth Clock**: relógio, alarme, timer e cronômetro |
| **Smooth Snip**: captura, risca, lê o texto e grava a tela | **Smooth Play**: música e vídeo |
| **Smooth Voice**: grava o microfone ou o computador | **Smooth Paint**: desenho e edição de imagem |
| **Smooth Terminal**: PowerShell, CMD, Git Bash e WSL | **Smooth Settings**: os ajustes do Windows, da tela às permissões dos programas |
| **Smooth PDF**: lê, procura, marca e imprime | **Smooth Find**: acha qualquer arquivo enquanto se digita |
| **Smooth Disk**: o que ocupa espaço, em blocos | **Smooth Emoji**: emojis e símbolos |
| **Smooth Zones**: janelas arrumadas em zonas | **Smooth Send**: troca arquivos com o celular pelo Wi-Fi |
| **Smooth Desk**: a área de trabalho, em todas as telas | **Smooth Clip**: corta e junta vídeos |
| **Smooth Pass**: cofre de senhas, só no seu computador | **Smooth Mail**: e-mail de qualquer provedor com IMAP |
| **Smooth Calendar**: agenda, avisos e feriados | **Smooth Update**: busca e instala versões novas |
| **Smooth Write**: editor de documentos, em RTF e Word | **Smooth People**: contatos, só no seu computador |
| **Smooth Compare**: o que mudou entre dois arquivos ou pastas | **Smooth Remap**: troca teclas, cria atalhos e textos rápidos |
| **Smooth Mixer**: volume de cada programa | **Smooth Saver**: proteção de tela com seis cenas |
| **Smooth Resize**: tamanho e formato de muitas imagens | **Smooth Net**: testa a internet e mostra a rede |
| **Smooth Camera**: fotos e vídeos com a câmera | **Smooth Scan**: digitaliza papéis e fotos, com texto pesquisável |
| **Smooth Weather**: o tempo agora e nos próximos dias | **Smooth Speak**: lê textos em voz alta |
| **Smooth Sticky**: notas adesivas na tela | **Smooth Todo**: lista de tarefas que entende "sexta 14h" |
| **Smooth Board**: quadro branco sem fim | **Smooth Games**: Paciência, FreeCell, Spider e Campo minado |
| **Smooth Color**: conta-gotas para a tela toda | **Smooth Fonts**: fontes e mapa de caracteres |
| **Smooth Lens**: lupa, da tela toda ou em volta do ponteiro | **Smooth Keys**: teclado na tela, com ç e acentos |
| **Smooth Run**: o Executar, com memória e sugestões | **Smooth Store**: acha, instala e atualiza programas |
| **Smooth Backup**: cópias das pastas, com versões | **Smooth Clean**: limpeza do disco |
| **Smooth Bin**: a Lixeira, com busca e restauração | **Smooth Drives**: saúde dos discos, otimizar e verificar |
| **Smooth Manage**: serviços, eventos, aparelhos, tarefas e mais | **Smooth Registry**: editor do Registro, com desfazer |
| **Smooth Steps**: grava os passos de uma tarefa, com imagens | **Smooth Monitor**: o uso de cada peça, minuto a minuto |
| **Smooth Night**: luz noturna, por horário ou com o sol | **Smooth Guard**: as proteções do Windows e a procura de vírus |
| **Smooth Music**: o YouTube Music com a sua conta | **Smooth Crew**: equipe de agentes com o Claude Code e o Codex, com navegador, memória e rotinas |

O **Smooth Look** (prévia com a barra de espaço), o **Smooth Rename** (renomear vários de uma vez) e o **Smooth Info** (Propriedades e Abrir com) trabalham dentro dos outros.

Os atalhos e detalhes de cada um estão em [Os programas, um a um](docs/programas.md).

## Instalar

1. Baixe `smooth-apps.zip` na página de [versões](../../releases/latest) e extraia.
2. Abra o PowerShell na pasta extraída e rode:

```powershell
powershell -ExecutionPolicy Bypass -File .\instalar.ps1
```

O instalador vale só para o seu usuário e não pede administrador. Ele copia os programas para `%LOCALAPPDATA%\Programs\Smooth Apps`, cria os atalhos no menu Iniciar e faz **pastas, discos e Win+E** abrirem no Smooth Files. Para deixar as pastas com o Explorador, acrescente `-SemPastas`.

Para que as janelas de **abrir e salvar dos outros programas** também sejam o Smooth Files, acrescente `-ComJanela`; para voltar às do Windows, rode de novo com `-SemJanela`. É opcional porque o Windows passa a carregar uma biblioteca nossa, sem assinatura digital, dentro de cada programa que abre essas janelas. Continuam com a janela do Windows: programas de 32 bits, os abertos como administrador, os que usam a janela antiga e os que põem controles próprios nela. A exceção é o Edge, em que o atalho extra dele não aparece.

O Smooth Desk vem instalado e desligado: ele só toma o lugar da área de trabalho quando você o abre, e os ícones do Windows voltam quando ele sai.

Os itens "Editar no Bloco de Notas", "Editar com o Paint" e "Abrir no Terminal" do botão direito dão lugar aos do Smooth, e o `Win+R` abre os nossos quando você escreve `notepad`, `mspaint`, `regedit`, `osk`, `magnify`, `cleanmgr`, `dfrgui`, `sndvol` ou `write`. Para deixar como era, acrescente `-SemMenus`. No menu do Explorador, a troca aparece depois de sair e entrar na conta.

Fotos, músicas, textos e PDFs continuam no programa que você já usa. Para mudar, procure o Smooth Photos, o Smooth Play, o Smooth Notes, o Smooth Calendar ou o Smooth PDF em **Configurações → Aplicativos → Aplicativos padrão**: o Windows só deixa a própria pessoa fazer essa escolha.

Os programas não têm assinatura digital, então o Windows pode avisar que não conhece o autor. O que falta para isso está em [Assinatura digital](docs/assinatura.md). Também dá para usar sem instalar: cada `.exe` funciona sozinho.

**Desinstalar:** Configurações → Aplicativos → Smooth Apps, ou `instalar.ps1 -Remover`. As pastas voltam a abrir onde abriam antes.

## Telas

| | |
|---|---|
| ![Smooth Photos](docs/img/photos.png) | ![Smooth Play](docs/img/play.png) |
| ![Smooth Paint](docs/img/paint.png) | ![Smooth Snip](docs/img/snip.png) |
| ![Smooth Settings](docs/img/settings.png) | ![Smooth Terminal](docs/img/terminal.png) |
| ![Smooth Notes](docs/img/notes.png) | ![Smooth Calc](docs/img/calc.png) |
| ![Smooth Clock](docs/img/clock.png) | ![Smooth Voice](docs/img/voice.png) |
| ![Smooth Desk](docs/img/desk.png) | ![Smooth PDF](docs/img/pdf.png) |
| ![Smooth Find](docs/img/find.png) | ![Smooth Disk](docs/img/disk.png) |
| ![Smooth Emoji](docs/img/emoji.png) | ![Smooth Zones](docs/img/zones.png) |
| ![Smooth Send](docs/img/send.png) | ![Smooth Clip](docs/img/clip.png) |
| ![Smooth Pass](docs/img/pass.png) | ![Smooth Mail](docs/img/mail.png) |
| ![Smooth Calendar](docs/img/calendar.png) | ![Smooth Write](docs/img/write.png) |
| ![Smooth People](docs/img/people.png) | ![Smooth Compare](docs/img/compare.png) |
| ![Smooth Remap](docs/img/remap.png) | ![Smooth Mixer](docs/img/mixer.png) |
| ![Smooth Saver](docs/img/saver.png) | ![Smooth Resize](docs/img/resize.png) |
| ![Smooth Net](docs/img/net.png) | ![Smooth Camera](docs/img/camera.png) |
| ![Smooth Scan](docs/img/scan.png) | ![Smooth Weather](docs/img/weather.png) |
| ![Smooth Speak](docs/img/speak.png) | ![Smooth Sticky](docs/img/sticky.png) |
| ![Smooth Todo](docs/img/todo.png) | ![Smooth Board](docs/img/board.png) |
| ![Smooth Games](docs/img/games.png) | ![Smooth Color](docs/img/color.png) |
| ![Smooth Fonts](docs/img/fonts.png) | ![Smooth Lens](docs/img/lens.png) |
| ![Smooth Keys](docs/img/keys.png) | ![Smooth Run](docs/img/run.png) |
| ![Smooth Store](docs/img/store.png) | ![Smooth Backup](docs/img/backup.png) |
| ![Smooth Clean](docs/img/clean.png) | ![Smooth Drives](docs/img/drives.png) |
| ![Smooth Manage](docs/img/manage.png) | ![Smooth Registry](docs/img/registry.png) |

## O que ainda falta

Os testes automáticos passam, mas estas partes ainda foram pouco usadas no dia a dia: gravação pelo microfone, teclas de mídia, arrastar arquivos entre programas, alarme tocando com a janela fechada, troca de resolução pelas Configurações, impressão de PDF, gravação da tela com som, zonas em monitores de escalas diferentes, o Smooth Send com muitos modelos de celular, o Smooth Mail com contas de verdade, o Smooth Crew com muitos sites e muitos agentes, o Smooth Music em outras contas e sem o Premium, câmeras e scanners de muitos modelos, a VPN em servidores diferentes, a instalação de atualizações do Windows, a lupa e o teclado na tela em uso diário e o Windows Hello no Smooth Pass. O Smooth Mail não avisa quando chega mensagem, e Outlook.com e Hotmail ainda não entram. O Smooth Music usa a página do YouTube Music, e uma mudança do Google nela pode parar alguma parte até a versão seguinte. Se algo falhar, abra uma *issue*.

"Mostrar na pasta" de outros programas, como navegadores, ainda abre o Explorador.

## Compilar

Precisa do Rust 1.90 ou mais novo, com as ferramentas de C++ do Visual Studio.

```powershell
cargo test --profile fast --workspace
powershell -ExecutionPolicy Bypass -File .\empacotar.ps1
```

O segundo comando compila tudo e deixa os programas e o instalador em `dist`. Fora do `--release`, os programas só fingem mexer na área de transferência e nos ajustes do Windows.

Cada programa tem a sua pasta (`photos`, `tasks`, `calc`, `notes`, `clock`, `snip`, `play`, `voice`, `paint`, `term`, `sets`, `pdf`, `find`, `disk`, `emoji`, `zones`, `send`, `desk`, `clip`, `pass`, `mail`, `cal`, `write`, `people`, `compare`, `remap`, `mixer`, `saver`, `resize`, `net`, `camera`, `scan`, `weather`, `speak`, `sticky`, `todo`, `board`, `color`, `steps`, `monitor`, `night`, `guard`, `music`, `crew`, `fonts`, `lens`, `keys`, `run`, `store`, `backup`, `clean`, `bin`, `drives`, `manage`, `reg`, `info`, `look`, `rename` e `update`), o Smooth Files é a raiz e `base` é o que todos têm em comum. `zip` lê e cria arquivos zip, `ask` pede ao Smooth Files uma escolha de arquivo e `dialog` é a biblioteca que os outros programas carregam.

## Licença e créditos

[GPL 3](LICENSE), sem versões posteriores.

O desenho e as animações vêm do [Smooth](https://github.com/fursonek/smooth). `vendor/motion`, `vendor/shapes` e `vendor/compose` são dele, sob MIT ou Apache 2.0, com [pequenas mudanças](vendor/LEIA-ME.md). O resto foi escrito para este projeto.

Projeto independente, sem ligação com o autor do Smooth nem com a Microsoft. Windows é marca da Microsoft.
