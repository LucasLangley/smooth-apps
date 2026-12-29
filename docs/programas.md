# Os programas, um a um

[Voltar](../README.md)

## Smooth Files

Um gerenciador de arquivos para o Windows 11 com o vidro e as molas do [Smooth](https://github.com/fursonek/smooth).

O instalador faz pastas, discos e `Win+E` abrirem nele; a Lixeira abre no [Smooth Bin](#smooth-bin) pela área de trabalho do Smooth Desk, e o Painel de Controle e os arquivos ZIP continuam no Explorador do Windows. Copiar, mover e renomear usam o mecanismo do próprio Windows, que pergunta quando há conflito. Apagar é sempre mandar para a Lixeira; não há como apagar de vez por aqui.

| Tecla | O que faz |
|---|---|
| digitar | procura nesta pasta e nas de dentro |
| Enter, clique duplo | abre |
| Backspace, Alt+←, botão lateral do mouse | volta |
| Alt+→, Alt+↑ | avança, sobe uma pasta |
| Ctrl+C, Ctrl+X, Ctrl+V | copiar, recortar, colar |
| F2, Del | renomear, mandar para a Lixeira |
| Ctrl+Shift+N | nova pasta |
| Ctrl+A, Ctrl+clique, Shift+clique | escolher vários |
| Ctrl+Shift+C, Alt+Enter | copiar o caminho, propriedades |
| Ctrl+T, Ctrl+W, Ctrl+Tab | nova aba, fechar, próxima |
| botão do meio numa pasta | abre em outra aba |
| Ctrl+1, Ctrl+2 | grade, lista |
| Ctrl+F, Esc | ir para a busca, limpar |
| Ctrl+L, Alt+D, F4, clique no caminho | escrever o caminho; Tab completa |
| Ctrl+Z, Ctrl+Y | desfazer e refazer copiar, mover, renomear, criar e apagar |
| F3, Tab | duas pastas lado a lado, passar para a outra |
| Espaço | prévia do arquivo, pelo Smooth Look |
| F2 com vários escolhidos | renomear todos, pelo Smooth Rename |
| F5 | ler a pasta de novo |

Zip, 7z, rar, tar e cab abrem por dentro, como uma pasta; os quatro últimos são só para ler, pelo leitor do próprio Windows. O menu do botão direito compacta em zip e extrai. Zip, 7z e rar com senha pedem a senha e abrem, mesmo os que escondem até os nomes. Os zip grandes que o próprio Explorador faz, em Deflate64, abrem também, assim como os em bzip2, LZMA, xz, Zstandard e PPMd. Os divididos em pedaços (`.part1.rar`, `.7z.001`, `.zip.001`) abrem por qualquer um deles, com todos na mesma pasta. Fica de fora o rar do formato antigo, de antes de 2013, quando tem senha ou está em pedaços.

Uma imagem de disco (`.iso`) abre como um disco, com uma letra só dela; **Ejetar**, no botão direito do disco, tira.

O menu do botão direito também cria pasta, arquivo de texto e atalho, abre um programa como administrador e põe uma imagem no papel de parede.

**Mais opções do Windows**, no menu do botão direito, mostra o menu completo do Windows, com o que os outros programas acrescentam, no mesmo vidro.

Ele também é a janela de **abrir e salvar** dos programas Smooth e, com `-ComJanela` no instalador, a dos outros programas. Ela lembra a última pasta usada em cada programa.

Arrastar move dentro do mesmo disco e copia entre discos; Ctrl sempre copia e Shift sempre move.

As cores, a fonte e a velocidade vêm das configurações do Smooth, se ele estiver instalado. A vista, a ordem e o tamanho da janela ficam em `%LOCALAPPDATA%\Smooth Files\estado.txt`.

Fotos abrem no Smooth Photos, se ele estiver na mesma pasta que este programa. O resto abre no programa padrão do Windows.

## Smooth Photos

O visualizador de imagens do mesmo jeito. Ele só lê: girar vale para a tela, e nenhum arquivo é alterado. Dá para abrir uma foto pelo Smooth Files, pelo botão de abrir ou soltando o arquivo em cima do programa. Para abrir sempre nele, escolha o Smooth Photos em Programas padrão, no Windows.

| Tecla ou gesto | O que faz |
|---|---|
| roda do mouse | aproxima e afasta no ponteiro; sobre as miniaturas, passa as fotos |
| clique duplo | inteira ou tamanho real |
| arrastar | move a foto; com ela inteira na tela, passa para outra |
| ← →, Espaço, botões laterais | outra foto |
| Home, End | primeira, última |
| + −, ↑ ↓ | aproxima, afasta |
| 0, 1 | inteira, tamanho real |
| R, Shift+R | gira |
| F, F11, Enter | tela cheia |
| Esc | sai da tela cheia; fora dela, fecha |
| Ctrl+C, Ctrl+O, Ctrl+W | copia o arquivo, abre outro, fecha |

JPG, PNG, GIF, BMP, TIFF, ICO e WebP funcionam direto. HEIC, AVIF e JPEG XL dependem das extensões de imagem do Windows. Fotos acima de 40 milhões de pontos aparecem com a metade do detalhe, ou menos, quando vistas de perto. Uma foto que está só na nuvem é baixada ao ser aberta.

## Smooth Tasks

O gerenciador de tarefas do mesmo jeito. O `Ctrl+Shift+Esc` continua com o do Windows. Os processos de um mesmo programa ficam numa linha só, que abre para mostrar cada um.

| Tecla ou gesto | O que faz |
|---|---|
| digitar, Ctrl+F | procura por programa, serviço ou número do processo |
| ↑ ↓, Page Up, Page Down | escolhe uma linha |
| → ←, clique duplo, seta da linha | abre e recolhe os processos |
| Enter | mostra a janela do programa |
| Del | encerra, sempre perguntando antes |
| Ctrl+C, Alt+Enter | copia o caminho, propriedades |
| Esc | limpa a busca e a escolha |
| clicar num gráfico ou numa coluna | põe em ordem |

**Fechar** pede ao programa que feche, e ele ainda pode perguntar se quer salvar. **Encerrar** fecha na hora. As peças de que o Windows precisa para funcionar não podem ser encerradas por aqui, e os serviços só um de cada vez. Para encerrar programas do sistema, o escudo abre a janela de novo como administrador.

"Lê e grava" conta tudo o que o programa lê e grava, até o que vem da memória, por isso pode passar do que o disco mostra. A rede aparece só no total. A ordem da lista espera enquanto o mouse anda sobre ela. Minimizado, o programa para de medir. A ordem, a vista e o tamanho da janela ficam em `%LOCALAPPDATA%\Smooth Tasks\estado.txt`.

## Smooth Calc

Calculadora padrão, científica, de programador e conversor de medidas (Ctrl+1 a Ctrl+4). Aceita a conta inteira digitada, com parênteses. Ctrl+C e Ctrl+V copiam o resultado e colam uma conta.

## Smooth Notes

Bloco de notas com abas.

| Tecla | O que faz |
|---|---|
| Ctrl+T, Ctrl+W, Ctrl+Tab | nova aba, fechar, próxima |
| Ctrl+O, Ctrl+S, Ctrl+Shift+S | abrir, salvar, salvar como |
| Ctrl+F, Ctrl+H, F3 | procurar, procurar e trocar, próximo |
| Ctrl+G, F5 | ir para a linha, pôr data e hora |
| Ctrl+Z, Ctrl+Y | desfazer, refazer |
| Ctrl + e −, Ctrl+0 | tamanho da letra |

## Smooth Clock

A hora daqui e de outras cidades, alarmes, timers e cronômetro (Ctrl+1 a Ctrl+4). Com um alarme ou timer ligado, fechar a janela deixa o programa na bandeja. Ele não abre com o Windows: com o computador desligado, ou depois de reiniciar sem abrir o relógio, o alarme não toca.

## Smooth Snip

Captura a tela, risca por cima, esconde, recorta, lê o texto da imagem e copia. O `Win+Shift+S` continua com o Windows; `Smooth Snip.exe --agora` já começa capturando.

| Tecla | O que faz |
|---|---|
| Ctrl+N, Enter | nova captura |
| Ctrl+O, Ctrl+V | abre ou cola uma imagem |
| Ctrl+C, Ctrl+S | copia, salva |
| Ctrl+T | copia o texto que aparece na imagem |
| Ctrl+Z, Ctrl+Y | desfaz, refaz |

Também **grava em vídeo** a tela inteira, uma área ou uma janela, com o som do computador e o microfone se você quiser. O vídeo sai em MP4.

## Smooth Play

Música e vídeo, nos formatos que o Windows sabe tocar.

| Tecla | O que faz |
|---|---|
| Espaço | toca e pausa |
| ← →, Ctrl+← → | 5 segundos, outra faixa |
| ↑ ↓, M | volume, sem som |
| L, C | lista, letra |
| F, F11, Esc | tela cheia, sair dela |
| Ctrl+O, Ctrl+Shift+O | abre arquivos, abre uma pasta |

## Smooth Voice

Grava o microfone ou o som do computador na pasta `Músicas\Gravações`. Ctrl+R começa e guarda, Espaço pausa, F2 renomeia e Del manda para a Lixeira.

## Smooth Paint

Desenhar, escrever, recortar, girar e mudar o tamanho de imagens. As ferramentas têm uma letra cada: S seleção, B pincel, M marcador, E borracha, G balde, I conta-gotas, T texto, L linha, A seta, R retângulo, O oval. `[` e `]` mudam a grossura.

## Smooth Terminal

PowerShell, Prompt de comando, Git Bash e WSL, os que estiverem instalados, em abas.

| Tecla | O que faz |
|---|---|
| Ctrl+Shift+T, Ctrl+Shift+W, Ctrl+Tab | nova aba, fechar, próxima |
| Ctrl+Shift+F | procurar |
| Ctrl+C | copia o que está marcado; sem nada marcado, interrompe o programa |
| Ctrl+V | cola, e pergunta antes se for mais de uma linha |
| Ctrl+Shift+K | limpa |
| Ctrl+clique num endereço | abre no navegador |

## Smooth Settings

Os ajustes do Windows em treze páginas. Digitar já procura. O que não é feito aqui tem um atalho para a tela certa do Windows ou para o programa do Smooth que cuida daquilo.

| Página | O que dá para mudar |
|---|---|
| Tela | resolução, frequência, escala, orientação, HDR, perfil de cor e brilho de cada monitor; lado e tela principal, arrastando no desenho; placa de vídeo por programa |
| Som | saída, entrada e volume; o som de cada aviso do Windows, um por um ou o conjunto todo |
| Rede e Bluetooth | ligar e desligar, endereço automático ou fixo, DNS (Cloudflare, Google, Quad9, AdGuard ou outro), proxy e VPN |
| Aparência | temas (os do Windows e os que você guardar), claro ou escuro, cor de destaque, efeitos, papel de parede, a imagem da tela de bloqueio e os ícones da área de trabalho, como a Lixeira |
| Programas, Inicialização | desinstalar, também os da Microsoft Store; o que abre com o Windows, seja só para você, para todos ou da Microsoft Store |
| Energia | tempos, plano, o que fazem os botões e a tampa, e as opções avançadas do plano (disco, USB, processador, placas) |
| Mouse e teclado | velocidade, rolagem, tamanho, cor e desenhos do ponteiro (os do Windows, os de um pacote que você baixou, um por um ou todos da cor que você quiser), repetição, correção ao digitar e reprodução automática |
| Avisos | quem pode avisar, por quanto tempo, e se cada um mostra o quadro, fica na lista ou toca um som |
| Privacidade | quem pode usar câmera, microfone, localização, contatos, pastas e mais, com a última vez que cada programa usou |
| Data e região | fuso, hora pela internet ou à mão, país, formatos e teclados |
| Acessibilidade | teclas de aderência, filtragem e alternância, os atalhos que as ligam, cursor de texto, alto contraste, nitidez das letras (ClearType) e barras de rolagem |
| Sistema | nome do computador, discos, a limpeza automática (temporários, Lixeira e Downloads), quanto do disco serve de memória, reiniciar nas opções avançadas, encaixe das janelas, arquivos, a pausa das atualizações, o horário em que o Windows não reinicia sozinho e pontos de restauração |

Mudar resolução, orientação ou o uso de várias telas pede confirmação e volta sozinho em 15 segundos. O brilho só aparece em monitores que aceitam ajuste pelo cabo. DNS, endereço fixo, nome do computador, a hora, o horário sem reinício, a pausa das atualizações, criar um ponto de restauração e o que abre para todos os usuários pedem a permissão do Windows. As VPNs são as mesmas que o Windows mostra: IKEv2, SSTP e L2TP com chave, com usuário e senha, que o Windows guarda cifrada se você quiser. As que usam certificado ou cartão continuam na tela do Windows. Os programas que não vieram da Microsoft Store têm uma permissão só, para todos juntos: é assim que o Windows faz. Desinstalar um programa comum abre o desinstalador dele. Dos pacotes de ponteiros só se copiam os desenhos: nada que venha neles é executado. Guardar um tema copia junto o papel de parede e os ponteiros, para ele continuar igual se os originais sumirem; de um tema de fora só se usam arquivos deste computador, nunca da rede.

## Smooth PDF

Lê PDF, procura, copia o texto, marca com cor e imprime. As marcas são gravadas no próprio PDF e aparecem em outros leitores. PDF com senha abre, mas não recebe marcas.

| Tecla | O que faz |
|---|---|
| Ctrl+F, F3, Shift+F3 | procurar, próximo, anterior |
| Ctrl+G | ir para uma página |
| Ctrl+roda, Ctrl++, Ctrl+- | aproximar e afastar |
| Ctrl+0, Ctrl+1 | ajustar à janela, tamanho real |
| Ctrl+C, Ctrl+A | copiar o texto, marcar tudo |
| Ctrl+S, Ctrl+Shift+S | salvar, salvar uma cópia |
| Ctrl+P | imprimir |

## Smooth Find

Lê os nomes de todos os arquivos dos discos e acha enquanto você digita. A lista fica só na memória deste programa.

| Tecla | O que faz |
|---|---|
| ↑, ↓, Enter | escolher, abrir |
| Ctrl+Enter | mostrar na pasta |
| Ctrl+C, Ctrl+Shift+C | copiar o arquivo, copiar o caminho |
| Alt+Enter | propriedades |

## Smooth Disk

Mostra em blocos o que ocupa espaço num disco ou numa pasta. Clicar entra, Backspace sobe, F5 lê de novo. O que você separar vai para a Lixeira só quando mandar.

## Smooth Emoji

Emojis e símbolos, com busca em português. Escolher escreve onde você estava escrevendo; Ctrl+C só copia. O `Win+.` continua com o Windows, a não ser no [Smooth ajustado](https://github.com/LucasLangley/smooth), em que abre este.

## Smooth Zones

Segure Shift ao arrastar uma janela e solte numa zona. Também guarda arrumações inteiras. Só funciona com ele aberto; ele pode ficar perto do relógio e abrir junto com o Windows.

| Tecla | O que faz |
|---|---|
| Ctrl+Alt+Win+1 a 9 | manda a janela da frente para a zona |
| Ctrl+Alt+Win+setas | passa para a zona ao lado |
| Ctrl+Alt+Win+F1 a F9 | aplica uma arrumação guardada |

## Smooth Send

Troca arquivos e textos com o celular pelo Wi-Fi, sem nuvem e sem instalar nada nele: o celular lê o código da tela e abre uma página que mora no seu computador. Cada aparelho precisa ser aceito por você. O que chega vai para `Downloads\Recebidos do celular`.

Os dados andam **sem criptografia** dentro da rede; use só em Wi-Fi de confiança. Na primeira vez o Windows pode perguntar se o programa pode usar a rede.

## Smooth Desk

A área de trabalho com o vidro do Smooth, sobre o seu papel de parede. Os ícones do Windows ficam só escondidos: nada sai do lugar, e eles voltam quando o programa fecha, até se ele travar. Na primeira vez cada ícone fica onde você já tinha posto. Cobre só a tela principal.

Para sair: botão direito num espaço vazio, **Voltar para a área do Windows**. Para abrir sempre: **Exibir → Abrir junto com o Windows**.

| Tecla | O que faz |
|---|---|
| setas, letras | escolher |
| Enter, F2, Del | abrir, renomear, mandar para a Lixeira |
| Ctrl+C, Ctrl+X, Ctrl+V | copiar, recortar, colar |
| Ctrl+Z, Ctrl+Y | desfazer, refazer |
| Ctrl+Shift+N, F5 | nova pasta, atualizar |
| Espaço | prévia do arquivo |

Cobre todas as telas, cada uma com a sua grade e a sua escala. Tirar uma tela traz os ícones dela para a principal, e eles voltam quando ela volta.

## Smooth Clip

Corta, junta e põe música em vídeos e fotos, e exporta em MP4 ou só o som. Os arquivos originais nunca mudam. No Smooth Files, o botão direito num vídeo já abre aqui.

## Smooth Pass

Um cofre de senhas que fica só neste computador, cifrado com a sua senha mestra. Guarda também cartões, anotações e códigos de duas etapas, sorteia senhas, mostra as repetidas e as fracas, e traz o CSV que navegadores exportam. Pode abrir com o Windows Hello.

**Quem esquece a senha mestra perde o cofre:** não há como recuperar. Guarde uma cópia em outro lugar por **Ajustes → Cópia do cofre**.

## Smooth Crew

Uma equipe de agentes que usa o Claude Code e o Codex já instalados no seu computador, com as suas contas. Não tem servidor: o programa abre quem vai responder, e fecha quando a resposta termina.

- **Agentes e canais**: cada agente tem nome, instruções, pasta, modelo e o que pode fazer. Num canal, `@nome` chama um deles, e um pode passar o trabalho ao outro.
- **Anexos**: o clipe ao lado do campo escolhe arquivos, e dá para arrastar ou colar na conversa, até 12 por mensagem e 100 MB cada. Os agentes leem imagens, PDF, textos e documentos do Word, do Excel e do PowerPoint sem pedir permissão. O programa guarda uma cópia, e apagar a mensagem apaga a cópia; o seu arquivo fica como está.
- **Permissões**: antes de mudar um arquivo, rodar um comando ou mexer num site, ele mostra o que vai fazer e espera. Dá para deixar um agente só ler, mudar a pasta dele sozinho ou ter **acesso total**. Com acesso total ele não pergunta nada: roda comandos, mexe em qualquer arquivo seu, usa os conectores e publica em sites. Um erro dele, ou um texto mal-intencionado numa página ou num e-mail, pode apagar arquivos ou gastar dinheiro sem você ver, então escolha só para quem precisa trabalhar sozinho.
- **Agente principal**: cuida da equipe por conversa. Peça "põe todos no Opus e com acesso total", "cria um agente para responder e-mails" ou "desliga as rotinas do fim de semana", e ele muda, inclusive a si mesmo. Só obedece a quem escreve na conversa: rotinas, páginas, e-mails e colegas não mudam a equipe por ele. Para apagar alguém, a confirmação aparece para você.
- **Navegador próprio**: cada agente tem o seu, separado do que você usa, longe da tela e só aberto enquanto trabalha. O globo no alto da conversa traz o navegador dele para dentro da janela do Smooth Crew, no lugar da conversa e na página em que ele está, sem recarregar nada: ele para, espera, e segue dali quando você toca em "Devolver o controle". Quando ele mesmo topa com um captcha, um login ou um código, chama você com um aviso, e a página abre num navegador comum; "O captcha não passa?" faz o mesmo quando foi você que assumiu. Ele reconhece também botões que o site fez de um texto ou de um ícone. Quando ele manda várias imagens, elas dividem um quadro, e o "+N" abre o resto. Quando ele fala com um colega, a conversa mostra "Fulano conversou com Beltrano", e um clique abre o que os dois disseram. Ele também envia fotos, vídeos e documentos para os sites: só da pasta dele, dos seus anexos e das imagens que fez, ou de qualquer lugar com acesso total. Usa o Microsoft Edge ou, na falta dele, o Google Chrome.
- **Memória e habilidades**: cada agente guarda sozinho o que serve para outro dia, e isso vale em todas as conversas dele. O livro no alto da conversa mostra tudo o que ele guardou, e você apaga o que quiser. Uma habilidade é o passo a passo de um trabalho que se repete.
- **Espaços**: separam assuntos, como trabalho e pessoal. O botão no alto da lista escolhe qual aparece, e o menu de cada conversa a leva para outro.
- **Rotinas**: um pedido que se repete numa ou mais horas do dia, ou de tempos em tempos. Com "Só falar quando houver novidade", ela não aparece na conversa quando não há nada a contar. Só rodam com o programa aberto, e ele pode abrir escondido com o Windows. Para uma rotina mexer em sites sem ninguém olhando, escolha "Usar sozinho" no navegador do agente.
- **Conectores (MCP)**: com "Usar as suas regras e conectores" ligado, o agente usa os que você já tem no Claude Code ou no Codex. Cada ferramenta pede licença, e "Permitir sempre esta ferramenta" libera só ela, só para aquele agente. Para voltar atrás, edite o agente e clique em "Rever".
- **Falar com a equipe pelo Claude Code ou pelo Codex**: em qualquer conversa deles, peça "pergunte à Nina como está o site". Eles veem a lista de agentes, mandam a mensagem e trazem a resposta, e tudo aparece também na conversa do agente, com o nome de quem escreveu. Para o agente, eles não são você: um pedido deles para comprar, publicar ou apagar fica esperando a sua confirmação na conversa. O Smooth Crew precisa estar aberto, mesmo escondido. Para ligar, rode uma vez cada linha:

  ```powershell
  claude mcp add --scope user smooth-crew '--' "$env:LOCALAPPDATA\Programs\Smooth Apps\Smooth Crew.exe" --mcp claude
  ```

  ```powershell
  codex mcp add smooth-crew '--' "$env:LOCALAPPDATA\Programs\Smooth Apps\Smooth Crew.exe" --mcp codex
  ```

  Para desligar: `claude mcp remove --scope user smooth-crew` e `codex mcp remove smooth-crew`.
- **Imagens** que o Codex cria e as fotos das páginas aparecem na conversa.
- **T3 Code**: traz uma conversa de lá e continua com a mesma memória, e abre a pasta do agente lá. Só lê os dados do T3 Code, nunca escreve neles.
- As conversas ficam só no seu computador, em `%LOCALAPPDATA%\Smooth Crew`. O que você pede vai para a Anthropic ou a OpenAI, como nos programas delas.

| Tecla | O que faz |
|---|---|
| Ctrl+N, Ctrl+Shift+N, Ctrl+Shift+R | novo agente, novo canal, nova rotina |
| Ctrl+Tab | próxima conversa |
| Enter, Shift+Enter | mandar, pular a linha |
| Esc | fechar o que estiver aberto |

Claude Code, Codex e T3 Code são marcas de seus donos. Este programa não é feito nem aprovado por eles.

## Smooth Mail

E-mail de provedores com IMAP e senha: Gmail, iCloud e Yahoo pedem uma **senha de app**, criada na página de segurança da conta. Outlook.com e Hotmail ainda não entram, porque só aceitam o login da Microsoft.

A senha fica cifrada pelo Windows. Imagens de fora só carregam quando você manda, e um link que diz ir a um lugar e vai a outro pergunta antes. Não há aviso de mensagem nova: a contagem aparece no título.

## Smooth Calendar

Dia, semana e mês, com repetições, avisos, cores, feriados nacionais e busca.

| Tecla ou gesto | O que faz |
|---|---|
| arrastar num espaço vazio | novo evento, na semana e no dia |
| arrastar um evento, ou a borda de baixo | muda a hora, muda o fim |
| Ctrl+N, Del, Ctrl+Z | novo, apagar, desfazer |
| setas, Page Up, Page Down, Home | dia, período, hoje |
| Ctrl+F, F5 | buscar, atualizar as agendas assinadas |

A sua agenda é um arquivo `.ics` comum em `%LOCALAPPDATA%\Smooth Calendar`, que outros programas leem. **Assinar uma agenda** mostra aqui, só para ver, a do Google ou a do Outlook, pelo endereço secreto dela; esse endereço fica cifrado.

Com avisos marcados, fechar a janela deixa o programa perto do relógio. Para os avisos chegarem sempre, ligue **Abrir junto com o Windows** no menu.

## Smooth Write

Um editor de documentos no lugar do WordPad, que a Microsoft tirou do Windows. Abre e salva `.docx`, `.rtf` e `.txt`, e lê páginas `.html`.

Tem títulos, fontes e tamanhos, cores e marca-texto, alinhamento, espaço entre linhas, recuo, listas, links e imagens. A folha fica no centro, e pode ser escura no tema escuro. Procura e troca, conta palavras, imprime e cria PDF.

Tabelas, cabeçalhos, notas e comentários do Word não cabem aqui. Quando um arquivo tem algo assim, um aviso embaixo diz o quê, e antes de salvar por cima ele pergunta e oferece uma cópia. Um `.doc` antigo ou um arquivo com senha não abre.

O que ainda não foi salvo fica num rascunho no seu computador, e volta se o programa ou a energia cair. Depois de montar o arquivo, ele lê o resultado de volta e só grava se o texto for o mesmo.

| Tecla | O que faz |
| --- | --- |
| `Ctrl+N`, `Ctrl+O` | documento novo, abrir |
| `Ctrl+S`, `Ctrl+Shift+S` | salvar, salvar como |
| `Ctrl+P` | imprimir |
| `Ctrl+B`, `Ctrl+I`, `Ctrl+U` | negrito, itálico, sublinhado |
| `Ctrl+L`, `Ctrl+E`, `Ctrl+R`, `Ctrl+J` | à esquerda, no centro, à direita, dos dois lados |
| `Ctrl+K` | link; `Ctrl+clique` abre |
| `Ctrl+F`, `Ctrl+H`, `F3` | procurar, trocar, próximo |
| `Tab`, `Shift+Tab` | mais ou menos recuo na lista |
| `Ctrl+Espaço` | tira o formato |
| `Ctrl+Shift+V` | colar só o texto |
| `Ctrl+Enter` | outra página |
| `Ctrl+Z`, `Ctrl+Y` | desfazer, refazer |

## Smooth People

Os contatos, num arquivo só seu, no seu computador.

- Telefones, e-mails, endereços, sites, aniversário, notas, grupos e foto, que dá para recortar ali mesmo.
- A busca acha por nome, telefone, e-mail, empresa ou grupo, com ou sem acento.
- **Prováveis repetidos** mostra os que parecem ser a mesma pessoa e como vão ficar juntos, antes de juntar.
- **Aniversários** lista os próximos doze meses.
- Traz e leva arquivos `.vcf` e `.csv`, os que o celular, o Gmail e o Outlook exportam. Antes de trazer, mostra quem já está na agenda.

Nada é mandado para a internet, e também não há sincronização com o celular: para passar de um para o outro, exporte e importe o arquivo. Quem você apaga fica 30 dias na lixeira.

| Tecla | O que faz |
| --- | --- |
| `Ctrl+N` | contato novo |
| `Ctrl+E` | muda o contato |
| `Ctrl+D` | favorito |
| `Ctrl+F` | busca |
| `Ctrl+B` | aniversários |
| `Ctrl+J` | repetidos |
| `Ctrl+O` e `Ctrl+S` | traz de um arquivo e exporta |
| `Ctrl+Z` | desfaz |

## Smooth Compare

O que mudou entre dois arquivos ou duas pastas. No Smooth Files, escolha os dois e use **Comparar** no botão direito.

- **Textos** lado a lado, com as palavras que mudaram marcadas e um mapa das diferenças. Cada trecho vai de um lado ao outro pelas setas, com desfazer, e só é gravado quando você guarda, na mesma codificação de antes.
- **Pastas**, por tamanho e data ou lendo o conteúdo. Dá para copiar o que falta de um lado para o outro; o arquivo substituído vai para a Lixeira.
- **Imagens** lado a lado ou uma sobre a outra, com um divisor que se arrasta.
- **Outros arquivos**: diz se são iguais e onde está a primeira diferença.

Diferença só de fim de linha é ignorada, e espaços e maiúsculas também podem ser: está no menu. Se um arquivo mudou fora dali depois de aberto, ele avisa antes de gravar.

| Tecla | O que faz |
| --- | --- |
| `F8`, `Shift+F8` | próxima diferença, anterior |
| `Alt+→`, `Alt+←` | leva o trecho, ou copia os itens escolhidos |
| `Ctrl+S` | guarda |
| `Ctrl+Z`, `Ctrl+Y` | desfaz, refaz |
| `F5` | compara de novo |
| `Esc` | volta |

## Smooth Remap

Teclas, atalhos e textos rápidos.

- **Trocar teclas**: uma tecla faz o papel de outra ou de um atalho, ou deixa de fazer qualquer coisa. Vale em todos os programas, só em alguns ou em todos menos alguns.
- **Atalhos**: abrem um programa, uma pasta ou um site, ou escrevem um texto, de qualquer lugar.
- **Textos rápidos**: uma abreviação, como `;fim`, vira um texto inteiro. Entram a data, a hora e o que você copiou.
- **Janela à frente**: depois de ligado, `Win+Ctrl+T` prende a janela da frente por cima das outras, e solta.
- **Manter acordado**: o computador não dorme por um tempo, ou até você desligar.

Para trocar teclas e textos, o programa precisa escutar o teclado, e só escuta se você criou alguma troca ou texto. As últimas letras ficam na memória por instantes, para reconhecer a abreviação; nada é gravado nem enviado. Em campos de senha, e quando não dá para saber se o campo é de senha, nada é anotado.

As trocas valem enquanto o programa está aberto, perto do relógio. Ele não recebe teclas de programas abertos como administrador. Se o teclado ficar estranho, `Ctrl+Alt+Pause`, ou os dois `Shift` por três segundos, param tudo.

| Tecla | O que faz |
| --- | --- |
| `Ctrl+1` a `Ctrl+5` | troca de página |
| `Ctrl+N` | cria um item |
| `Espaço` | liga ou desliga o item |
| `Enter` | muda o item |
| `Ctrl+Z` | desfaz |

## Smooth Mixer

O volume de cada programa, no lugar do misturador do Windows.

- Cada programa que faz som tem a sua barra, com o som passando na hora, e o botão que o deixa mudo.
- Em cima ficam a saída e o microfone, com o volume geral de cada um. Um clique troca o aparelho em uso.
- **Ouvir só este** cala os outros programas, e **Ligar o som de todos** desfaz.

O Windows guarda o volume de cada programa, então ele vale também da próxima vez que o programa abrir.

## Smooth Saver

Proteção de tela com seis cenas: aurora, relógio, fotos de uma pasta, estrelas, bolhas e tela preta.

- A prévia mostra a cena como ela vai ficar antes de você ligar.
- **Ver agora** abre a cena na tela toda. Qualquer tecla ou movimento do mouse fecha.
- A espera e o pedido de senha na volta são os ajustes do próprio Windows.

Ela vem desligada. Instalar não troca a sua proteção de tela; quem liga é você, na janela do programa.

## Smooth Resize

Muda o tamanho e o formato de muitas imagens de uma vez. O original fica como está.

- Pelo lado maior, por porcentagem ou para caber numa caixa, com ou sem corte.
- Grava em JPG ou PNG, ou no formato de cada uma, com a qualidade que você escolher.
- As cópias vão para a pasta "Redimensionadas" ou ficam ao lado das originais, e nunca por cima de outro arquivo.
- A lista mostra o tamanho de antes e o de depois, e quanto cada arquivo passou a ocupar.

A cópia não leva o lugar da foto nem os dados da câmera. De um GIF animado fica só o primeiro quadro. No Smooth Files, está no botão direito das imagens.

| Tecla | O que faz |
| --- | --- |
| `Ctrl+O` ou `Ctrl+V` | acrescenta imagens |
| `Ctrl+Tab` | troca o jeito de medir |
| `Enter` | começa |
| `Esc` | para; parado, fecha |

## Smooth Net

A internet e a rede de casa, no lugar dos comandos `ping`, `tracert`, `nslookup` e `arp`.

- **Resposta**: pergunta a um endereço uma vez por segundo e mostra quanto demora, quanto se perde e o que isso quer dizer.
- **Caminho**: cada aparelho entre você e o endereço, com o tempo de cada um.
- **Nomes**: os endereços, o e-mail e quem cuida de um nome. Com um endereço, procura o nome.
- **Aparelhos**: quem está ligado ao mesmo roteador. Só procura em rede particular, e só nos 254 endereços vizinhos.
- **Consumo**: quanto está chegando e saindo agora, e os endereços deste computador. Um clique copia.

Nada é perguntado sozinho: cada busca começa quando você pede. O botão **Internet** pergunta ao 1.1.1.1, um endereço público da Cloudflare.

| Tecla | O que faz |
| --- | --- |
| `Enter` ou `F5` | começa |
| `Esc` | para; parado, fecha |
| `Ctrl+Tab` | troca de página |
| `Ctrl+C` | copia a lista |

## Smooth Camera

Tira fotos e grava vídeos com a câmera do computador. As fotos saem em JPEG, na maior resolução que a câmera tem, em `Imagens\Câmera`; os vídeos, em MP4 com o som do microfone, em `Vídeos\Câmera`. Nenhum arquivo é gravado por cima de outro.

A imagem ao vivo aparece como num espelho, mas o que é salvo sai como a câmera viu. Para salvar espelhado, use **Mais → Salvar como no espelho**. Há linhas de guia, espera de 3, 5 ou 10 segundos, zoom com a roda do mouse e, se a câmera tiver, brilho e contraste.

A câmera só fica ligada com a janela à vista: minimizar ou fechar desliga, e um vídeo em andamento é salvo antes. A última foto ou vídeo fica no canto, para abrir, mostrar na pasta, copiar ou mandar para a Lixeira.

| Tecla | O que faz |
|---|---|
| Espaço, Enter | disparar; começar e terminar o vídeo |
| F, V | foto, vídeo |
| P, S | pausar o vídeo, ligar ou desligar o som |
| T, Esc | espera antes de disparar, cancelar a contagem |
| M, G | espelho, linhas de guia |
| +, -, 0 | aproximar, afastar, tirar o zoom |
| C, R, A | câmera, resolução, brilho e contraste |
| O, L | abrir a última, o que fazer com ela |
| Ctrl+C, Del | copiar a última, mandar para a Lixeira |
| F10 | mais opções |

## Smooth Scan

Passa papéis e fotos para o computador com o scanner ou a multifuncional.

- Escolha a origem (vidro, alimentador, um ou dois lados), a cor, a resolução e o tamanho; ele lembra das escolhas. Na prévia, marque com o mouse só a parte que quer.
- Cada página entra numa fileira: arraste para mudar a ordem, gire, corte, endireite, ajuste brilho e contraste ou deixe o papel branco.
- No fim, salve tudo num PDF, num PDF em que dá para procurar texto, ou em imagens JPG e PNG numeradas. Também copia o texto da página.
- Sem scanner, use uma foto do papel: ela passa pelos mesmos ajustes.

Quem lê o texto é o próprio Windows, sem mandar nada para fora.

| Tecla | O que faz |
| --- | --- |
| `Enter` | digitaliza; no corte, aplica |
| `P` | prévia |
| `Ctrl+O` | usa uma foto |
| `Ctrl+S` / `Ctrl+Shift+S` | salva em PDF / em PDF com texto |
| `←` `→` | trocam de página; com `Ctrl`, mudam a página de lugar |
| `E` / `R` | gira para a esquerda / direita |
| `C` / `A` / `B` | corta / ajusta / deixa o papel branco |
| `Ctrl+C` / `Ctrl+T` | copia a página / o texto dela |
| `Del` `Ctrl+Z` `Ctrl+Y` | apaga, desfaz, refaz |

## Smooth Weather

A previsão do tempo das cidades que você escolher: o tempo de agora, as próximas 24 horas num gráfico e os próximos 10 dias.

- Clique num dia para ver as horas dele. Os cartões trazem vento, umidade, chuva, sol, índice UV, pressão, visibilidade e qualidade do ar.
- As medidas podem ser em °C ou °F, e em km/h, m/s ou mph.
- A previsão se renova a cada 30 minutos, e a última fica guardada para quando faltar internet.

O programa não usa a sua localização: só a cidade que você procura ou escolhe vai para o serviço. Dados da [Open-Meteo.com](https://open-meteo.com) (CC BY 4.0).

| Tecla | O que faz |
| --- | --- |
| Escrever | procura uma cidade |
| `Enter` | acrescenta a cidade escolhida |
| `↑` `↓` | escolhem a cidade ou o resultado |
| `←` `→` | dia anterior ou próximo |
| `Esc` | limpa a busca, depois volta às 24 horas |
| `F5` | atualiza |
| `Del` | tira a cidade da lista; `Ctrl+Z` traz de volta |

## Smooth Speak

Lê textos em voz alta com as vozes do Windows, sem internet. Escreva, cole, ou abra um arquivo `.txt` ou `.md`.

- A frase e a palavra que estão sendo lidas ficam marcadas. Clique numa frase para pular até ela.
- A voz é escolhida pela língua do texto, ou por você. Velocidade, tom e volume ficam guardados.
- A leitura pode ser salva em M4A ou WAV, para ouvir depois.
- O último texto fica guardado neste computador e volta na próxima vez.

Com `--copiado`, o programa abre lendo o texto copiado.

| Tecla | O que faz |
| --- | --- |
| `Ctrl+Enter` ou `F5` | lê ou pausa |
| `Espaço` | pausa ou continua, durante a leitura |
| `Esc` | para |
| `Alt+←` `Alt+→` | frase anterior ou próxima |
| `Ctrl+O` | abre um texto |
| `Ctrl+S` | salva em áudio |

## Smooth Sticky

Notas coloridas que ficam na tela, cada uma na sua janela. A lista mostra todas, com procura, e abre, cria, muda a cor e apaga. Escreva `[ ] ` para uma caixa de marcar e `- ` para um item de lista.

Tudo é salvo sozinho, e cada nota volta para onde estava. O que se apaga vai para "Apagadas" e pode ser restaurado. Com "Abrir com o Windows", as notas que estavam abertas voltam sozinhas. As notas ficam em `%LOCALAPPDATA%\Smooth Sticky`, um arquivo de texto para cada uma.

| Tecla | Na nota | Na lista |
|---|---|---|
| Ctrl+N | nota nova | nota nova |
| Ctrl+L / Ctrl+Enter | caixa ou item / marcar | |
| Ctrl+1 a 6 | cor | |
| Ctrl+T | sempre à frente | |
| Ctrl+H | abrir a lista | |
| Ctrl+D / Del | apagar (Ctrl+D) | apagar (Del) |
| Ctrl+F | | procurar |
| Ctrl+Z | desfazer | desfazer |
| Ctrl+W | fechar | fechar |

## Smooth Todo

Tarefas em Meu dia, Importantes, Com data, Todas e nas suas próprias listas. Escreva "pagar luz amanhã", "reunião sexta 14h" ou "todo dia 5": o programa mostra a data que entendeu antes de você aceitar.

Cada tarefa pode ter estrela, data, hora, repetição, passos e anotações. Com hora, ela avisa, mesmo com a janela fechada. Arraste para mudar a ordem ou levar para outra lista. As feitas ficam numa seção que recolhe. Tudo fica em `%LOCALAPPDATA%\Smooth Todo\tarefas.json`, com uma cópia do dia anterior.

| Tecla | O que faz |
|---|---|
| Ctrl+N / Ctrl+Shift+N | tarefa nova / lista nova |
| Ctrl+F | procurar |
| Setas, Enter | escolher, abrir ou fechar os detalhes |
| Espaço | marcar como feita |
| Ctrl+I / Ctrl+T / Ctrl+D | estrela / Meu dia / data |
| Ctrl+cima, Ctrl+baixo | mudar a ordem |
| F2 / Del | mudar o nome / apagar |
| Ctrl+1 a 4, Ctrl+Tab | trocar de lista |
| Ctrl+Z / Ctrl+Y | desfazer / refazer |

## Smooth Board

Quadro branco sem fim. Caneta, marca-texto, linhas, setas, formas, textos e notas coloridas, com a roda do mouse para andar e `Ctrl` com a roda para aproximar.

Tudo é guardado sozinho, em quantos quadros você quiser; o nome no alto mostra a lista. Os arquivos ficam em `%LOCALAPPDATA%\Smooth Board\Quadros`, em texto simples, e quadro apagado vai para a Lixeira.

Com algo escolhido, a cor, o tamanho e a bolinha do canto mudam a peça. O quadro sai como imagem, inteiro ou só o que estiver escolhido.

| Tecla | O que faz |
| --- | --- |
| `V` `H` `P` `M` `E` | escolher, mover o quadro, caneta, marca-texto, borracha |
| `L` `A` `R` `O` `T` `N` | linha, seta, retângulo, círculo, texto, nota |
| `1` `2` `3`, `F` | tamanho, forma cheia |
| espaço e arrastar | move o quadro |
| `Shift` ao desenhar | forma regular, linha em ângulo certo |
| `Ctrl+C` `Ctrl+V` `Ctrl+D` `Del` | copia, cola, duplica, apaga |
| `Ctrl+Z` `Ctrl+Y` | desfaz, refaz |
| `Ctrl+0` `Ctrl+1` | tamanho real, ver tudo |
| `Ctrl+S` `Ctrl+Shift+C` | salva como imagem, copia como imagem |

## Smooth Games

Paciência, FreeCell, Spider e Campo minado, sem anúncios e sem internet.

- **Paciência**: virando uma carta ou três. Arraste, ou só clique, e a carta vai para onde couber. Tem dica, desfazer sem limite, e termina sozinha quando não há mais nada escondido. A partida continua de onde parou.
- **FreeCell**: as regras de sempre, com quatro lugares livres. Leva várias cartas de uma vez quando há espaço para isso.
- **Spider**: com um, dois ou quatro naipes. As sequências do rei ao ás saem sozinhas da mesa.
- **Campo minado**: fácil, médio e difícil. O primeiro clique nunca acerta uma mina. O botão direito põe a bandeira; clicar num número com as bandeiras certas abre o que falta em volta.

| Tecla | O que faz |
| --- | --- |
| `F2` ou `Ctrl+N` | jogo novo |
| `Ctrl+Tab` | troca de jogo |
| `Espaço` | vira o monte ou distribui; no Campo minado, põe a bandeira |
| `H` | dica |
| `Ctrl+Z` | desfaz |
| Setas e `Enter` | andam e abrem, no Campo minado |

## Smooth Color

Um conta-gotas para a tela toda, com uma lupa que mostra ponto por ponto. A cor sai em HEX, RGB, HSL e outros formatos, prontos para copiar, com os tons do claro ao escuro e a resposta para "dá para ler?" sobre branco e preto. As cores usadas ficam guardadas. `Smooth Color.exe --agora` já abre escolhendo.

| Tecla | O que faz |
|---|---|
| Enter | pegar da tela |
| setas, durante a escolha | andar um ponto |
| Ctrl+C, Ctrl+V | copiar, colar uma cor |
| Esc | cancelar, fechar |

## Smooth Steps

Grava os passos de uma tarefa, para ensinar alguém a fazer igual. A cada clique ele fotografa a janela, marca o lugar e escreve a frase: "Clique no botão “Salvar”, na janela “Ajustes”". Depois é só acertar o que quiser e salvar:

- **Página da web**: um arquivo só, que abre em qualquer navegador sem internet.
- **PDF**: em folhas A4, com texto que se procura e se copia.
- **Passos**: um arquivo `.passos`, para abrir e mudar depois.
- **Imagens**: numeradas, numa pasta.

O que você digita não é guardado: ele só anota que algo foi digitado, e os atalhos como Ctrl+C. Mas a imagem mostra o que está na tela. Para esconder um pedaço, use **Tampar** e arraste por cima: a cor cobre a imagem de verdade, não dá para tirar depois no arquivo salvo.

Enquanto grava, fica na tela só uma pílula com a contagem, a pausa e o fim, e ela não sai nas imagens. A gravação para sozinha em 300 passos. Os cliques em programas abertos como administrador não são vistos, porque o Windows não deixa. `Smooth Steps.exe --agora` já abre gravando.

| Tecla | O que faz |
|---|---|
| Setas, Enter | trocar de passo, escrever a frase |
| Enter, na frase | confirmar e ir para a do próximo |
| Shift+Enter | outra linha |
| Ctrl+Cima, Ctrl+Baixo, Del | mudar de lugar, apagar o passo |
| Ctrl+C | copiar a imagem |
| Ctrl+Z, Ctrl+Y | desfazer, refazer |
| Ctrl+S, Ctrl+O | salvar, abrir |

## Smooth Fonts

Mostra as fontes instaladas, cada uma na própria letra, com o texto e o tamanho que você escolher. Procura por nome e separa com serifa, sem serifa, de largura fixa e as suas. A página de cada família tem os estilos, vários tamanhos e os dados do arquivo.

O mapa de caracteres mostra tudo o que a fonte tem, por bloco, e acha por código (`U+00E7`, `e7`) ou pelo próprio caractere. Dá para juntar vários e copiar de uma vez.

Abra ou solte um arquivo .ttf, .otf ou .ttc para ver antes de instalar. A instalação é só para você, sem administrador, e só as que você instalou podem ser tiradas: o arquivo vai para a Lixeira.

| Tecla | O que faz |
|---|---|
| setas, Page Up, Page Down | andar na lista, nos estilos e no mapa |
| Enter | abrir a família; no mapa, juntar o caractere |
| Tab | trocar entre a procura e o texto de exemplo |
| Ctrl+M | mapa de caracteres |
| Ctrl+C | copiar o nome; no mapa, o caractere |
| Ctrl+O, Ctrl+F, F5 | abrir arquivo, procurar, ler de novo |
| Ctrl+roda, Ctrl+mais, Ctrl+menos | tamanho da letra |
| Esc, Alt+seta para a esquerda | voltar |

## Smooth Lens

A lupa do Windows, para a tela inteira ou só em volta do ponteiro. Aumenta aos poucos, pode seguir também o lugar onde você escreve e troca as cores (invertidas, cinza ou cinza invertido). Para quem tem daltonismo, três filtros separam as cores que se confundem: vermelho, verde ou azul. Com o Smooth ajustado, `Win +` e `Win −` funcionam com ela.

| Tecla, de qualquer lugar | O que faz |
|---|---|
| Ctrl+Alt++, Ctrl+Alt+- | aumentar, diminuir |
| Ctrl+Alt+0 | voltar ao normal |
| Ctrl+Alt+L | tela inteira ou lente |
| Ctrl+Alt+I | trocar as cores |

## Smooth Keys

Um teclado na tela, sempre na frente, que escreve na janela em que você está sem tirar o foco dela. As teclas seguem o layout do Windows, com ç, acentos e AltGr, e mudam com Shift e Caps Lock. O ponto azul marca os acentos que esperam a próxima letra. As teclas acompanham o tamanho da janela.

O teclado de verdade acende na tela enquanto a janela está aberta. Nada é guardado, e o olho na barra desliga isso. Em janelas abertas como administrador o Windows não deixa escrever.

| Gesto | O que faz |
|---|---|
| um toque em Shift, Ctrl, Alt ou Win | prende para a próxima tecla |
| dois toques | trava; o terceiro solta |
| três toques em Win | abre o Iniciar |
| segurar uma tecla | repete |
| F1-F12 | mostra ou esconde a linha de cima |

## Smooth Run

O Executar do Windows, com memória e sugestões. Escreva um programa, uma pasta, uma página ou um comando: ele completa com o que você já abriu, os programas instalados e os arquivos. Nomes antigos continuam valendo, e `notepad`, `regedit`, `ncpa.cpl` ou `devmgmt.msc` abrem o Smooth que faz o mesmo. Para o console original do Windows, escreva `mmc devmgmt.msc`. Com o Smooth ajustado, `Win+R` abre ele.

| Tecla | O que faz |
|---|---|
| Enter, Ctrl+Shift+Enter | abrir, abrir como administrador |
| setas, Tab | escolher uma sugestão, completar |
| Del numa sugestão | esquecer |
| Esc | sair da lista, fechar |

## Smooth Store

Acha, instala, atualiza e tira programas. Quem faz o trabalho é o winget, que já vem no Windows 11: os programas saem do catálogo público dele e são baixados de quem os publica.

- **Procurar**: escreva o nome. Sem nada escrito, aparece uma lista curta para começar.
- **Atualizações**: o que tem versão nova, um por um ou tudo de uma vez. Ao atualizar, você aceita as licenças de quem publica.
- **Instalados**: o que o winget reconhece neste computador. O que veio de outro lugar pode não aparecer aqui; esses se tiram pelo Smooth Settings.
- Escolher um programa mostra quem publica, a licença, a página e as novidades, como o próprio fornecedor escreveu.

É um de cada vez, em fila. Alguns instaladores pedem a permissão do administrador. Se algo falha, o motivo aparece embaixo do nome.

| Tecla | O que faz |
| --- | --- |
| `↑` `↓` | escolhem na lista |
| `Enter` | instala ou atualiza o escolhido |
| `Ctrl+Tab` | troca de aba |
| `F5` | olha de novo o que há no computador |

## Smooth Backup

Guarda cópias das suas pastas em outro disco, num pendrive ou numa pasta da rede, e lembra das versões antigas.

- **Início**: escolha as pastas e o destino e clique em "Copiar agora". Só o que mudou é copiado, e o arquivo antigo só sai do lugar quando o novo está inteiro.
- **Restaurar**: escolha uma data e veja as pastas como estavam naquele dia, ou procure um arquivo em todas as datas. O que já está no lugar nunca é apagado: fica com outro nome ou vai para a Lixeira.
- **Ajustes**: quando copiar sozinho (ao ligar o disco, de hora em hora ou uma vez por dia), por quanto tempo guardar as versões antigas o que deixar de fora, e se cada cópia deve ser lida de volta para conferir.

Se mais da metade de uma pasta sumir de uma vez, o programa para e pergunta antes de mexer na cópia dela. As cópias são arquivos comuns: dá para abrir a pasta sem o programa.

Um disco externo que volta com outra letra é reconhecido. A cópia não é cifrada: quem tiver o disco pode ler o que está nele.

Para copiar sozinho, o programa precisa estar aberto; ele pode ficar escondido perto do relógio, e avisa depois de sete dias sem cópia. Arquivos que estão só na nuvem não são baixados. Os cifrados pelo Windows (EFS) ficam legíveis na cópia.

| Tecla | O que faz |
| --- | --- |
| `F5` | copia agora |
| `Ctrl+1` a `Ctrl+3` | Início, Restaurar, Ajustes |
| `Ctrl+F` | procura nas cópias |
| `Enter` | abre a pasta ou restaura o arquivo |
| `Espaço` | prévia |
| `Backspace` | volta uma pasta |
| `Alt+←` `Alt+→` | data de antes, data de depois |

## Smooth Clean

Mostra o que sobrou no disco e apaga só o que você marcar: temporários velhos, relatórios de erro, arquivos de internet do Windows, efeitos da placa de vídeo, miniaturas e a Lixeira. Como administrador, também os temporários e registros do Windows, atualizações já baixadas e as peças que elas trocaram.

O que ele apaga sai de vez, por isso pergunta antes, dizendo o quê. Arquivos em uso ficam, os recentes também, e ele nunca segue um atalho para fora da pasta que está limpando. Navegadores e as suas pastas não entram.

| Tecla | O que faz |
|---|---|
| setas, Espaço | andar, marcar |
| Enter | limpar |
| F5, Esc | medir de novo, parar ou fechar |

## Smooth Bin

O que está na Lixeira, de todos os discos: o nome, a pasta de onde saiu, quando foi apagado e o tamanho. A busca vale para o nome e a pasta, sem ligar para acentos, e a mesma ordem escolhida de novo inverte.

**Restaurar** devolve à pasta de origem, que é feita de novo se não existir mais. Nada é substituído: se já houver um arquivo com aquele nome, o que volta vira "nome (2)". **Apagar de vez** e **Esvaziar** perguntam antes, com a quantidade e o tamanho, e apagam só o que a pergunta contou.

Ele abre pelo ícone da Lixeira no Smooth Desk, pelo Smooth Clean, pelo Smooth Run e pela pesquisa do Smooth ajustado. A Lixeira aberta pelo Explorador continua sendo a do Windows.

| Tecla | O que faz |
|---|---|
| setas, Shift+setas | andar, escolher uma faixa |
| clique com Ctrl, com Shift, Ctrl+A | somar, escolher uma faixa, escolher tudo |
| Enter ou duplo clique | restaurar |
| Del | apagar de vez |
| F5, Esc | ler de novo; limpar a busca, a escolha ou fechar |

## Smooth Drives

Os discos do computador: modelo, tipo, temperatura, saúde e quanto já foi gravado, quando o disco conta. Em cada unidade dá para **otimizar**, **verificar**, mudar o nome e a letra. Discos externos também são ejetados por aqui.

Quem otimiza e verifica é a ferramenta do próprio Windows, com o andamento na tela. Formatar abre a janela do Windows.

| Tecla | O que faz |
|---|---|
| setas, Enter | escolher uma unidade, abrir |
| O, V | otimizar, verificar |
| F2 | mudar o nome |
| F5, Esc | atualizar, parar ou fechar |

## Smooth Manage

O Gerenciamento do Computador num lugar só: informações do sistema, discos, eventos, confiabilidade, energia, atualizações, recursos do Windows, serviços, tarefas agendadas, drivers, aparelhos, impressoras, conexões, firewall, pastas da rede, hosts, contas, senhas guardadas, certificados e variáveis de ambiente.

Tudo tem busca, ordem por coluna e um botão para salvar a lista. Ele liga, desliga e reinicia serviços, desativa aparelhos, cancela impressões e edita o arquivo hosts e as variáveis. Liga e desliga partes do Windows, como o Hyper-V e a Área Restrita. Mostra para onde o Windows guardou senhas, apaga e guarda novas para outros computadores da rede, mas nunca mostra uma senha. A página Confiabilidade junta, dia a dia, o que travou, falhou, foi instalado ou atualizado nos últimos 30 dias, com a causa em palavras simples. O que precisa de administrador é pedido na hora, uma ação por vez. Abra direto numa página com `Smooth Manage.exe --servicos`, `--eventos`, `--saude`, `--pc` e assim por diante. Em Tarefas agendadas dá para criar uma: um programa que abre uma vez, todo dia, em alguns dias da semana ou quando você entra na conta. As que não são do Windows também se apagam ali. Em Firewall dá para tirar a internet de um programa, ou deixar um programa ou uma porta receber conexões, sempre só em redes privadas. Em Compartilhadas dá para pôr uma pasta na rede, para ver ou também para mudar, e tirar de novo; só entra quem tem o usuário e a senha de uma conta do computador. A página Atualizações mostra o que o Windows tem para instalar, com o tamanho e o que é, e o que já instalou; dá para instalar uma ou todas, ou esconder a que deu problema. A página Discos desenha as partições de cada disco do tamanho que elas têm, com o espaço sem uso; ela não cria nem apaga partições, o que continua em `mmc diskmgmt.msc`. A página Energia conta quando o computador ligou, dormiu, acordou e desligou nos últimos 30 dias, por quanto tempo e por quê, a saúde da bateria e o que pode acordá-lo, com um botão para tirar essa licença de um aparelho.

| Tecla | O que faz |
|---|---|
| Ctrl+Tab, Ctrl+Shift+Tab | próxima página, anterior |
| Ctrl+F, Esc | procurar, limpar |
| setas, Enter | andar na lista, abrir |
| Ctrl+N, Del | criar, apagar (tarefas, regras do firewall, pastas da rede, hosts, variáveis e senhas guardadas) |
| Ctrl+C, Ctrl+Shift+C | copiar a linha, copiar tudo |
| Ctrl+S, F5 | salvar a lista, atualizar (nas Atualizações, perguntar à Microsoft) |

## Smooth Night

A luz noturna. Deixa a tela mais quente, com menos azul, o tempo todo, num horário ou do pôr ao nascer do sol. No horário e com o sol a cor entra e sai aos poucos, em meia hora. A folha ao lado da força mostra como o branco vai ficar.

O horário do sol é calculado no computador, sem internet, para uma das cidades que você escolheu no Smooth Weather.

`Win+Ctrl+Alt+N` liga e desliga, enquanto o programa está aberto. Com a luz ligada, fechar a janela só a esconde perto do relógio; para fechar de vez, use **Sair** no menu do ícone. Desligada, fechar encerra o programa.

- A cor vale para todas as telas de uma vez.
- Com uma lupa aberta (a do Windows ou o Smooth Lens), a cor sai, porque o Windows só aceita um filtro de cada vez. Ela volta sozinha em até 20 segundos depois que a lupa fecha.
- Deixe a luz noturna do Windows desligada: as duas se somam.

## Smooth Guard

A janela da Segurança do Windows. Diz se o computador está protegido e, se não estiver, o que falta: antivírus, firewall, pedido de permissão, integridade da memória, inicialização segura, chip de segurança e disco cifrado.

O antivírus continua sendo o do Windows. O Smooth Guard pede a ele para procurar vírus (rápido, no computador todo ou numa pasta), para a procura quando você quiser e baixa a lista nova. No Smooth Files, há **Procurar vírus** no botão direito; também dá para soltar um arquivo na janela. O Windows não informa quanto falta, por isso aparece só o tempo.

Em **O que já foi encontrado** estão as ameaças que o antivírus achou, o que ele fez com cada uma e o arquivo. Restaurar ou apagar da quarentena abre a tela do Windows.

Ele liga o firewall, e mais nada: não há aqui como desligar proteção nenhuma, e as outras se ligam na tela do Windows, que o botão abre. Com outro antivírus instalado, a procura fica com ele.

| Tecla | O que faz |
|---|---|
| Enter | verificação rápida |
| Ctrl+O | verificar uma pasta |
| F5 | ler tudo de novo |
| Esc | parar a verificação, ou fechar |

## Smooth Music

O YouTube Music com as telas do Smooth: busca, as suas playlists, curtidas, álbuns e artistas, a fila e um tocador embaixo, com o fundo na cor da capa. As teclas de música do teclado funcionam, e a música aparece na barra do Smooth.

Quem toca é a página oficial do YouTube Music, com a sua conta, escondida e sem carregar as imagens dela; só o vídeo aparece, quando você o liga. Por isso o que você ouve entra no seu histórico, e sem o Premium os anúncios tocam como na página. Precisa do WebView2, que já vem no Windows 11.

- Para entrar, use **Entrar com o Google**: a senha é digitada na janela do próprio Google, e o programa não a vê. A entrada fica em `%LOCALAPPDATA%\Smooth Music`. **Sair da conta**, no menu de três pontos, apaga ela dali.
- Clique com o botão direito numa música para tocar a seguir, pôr na fila, começar uma rádio, curtir ou abrir o álbum e o artista.
- Clique na capa, embaixo, para ver a música em tela grande. Ao lado ficam **A seguir**, com a fila, e **Letra**.
- Em cima da capa, escolha entre **Só música** e **Vídeo**. Com o vídeo, F11 ou dois cliques nele abrem a tela cheia. A troca entre a música e o clipe dela é do YouTube Music e só existe para quem tem o Premium; sem ele, dá para ver os vídeos que você mesmo tocar. O vídeo usa mais memória, e em **Só música** a imagem dele vem na menor qualidade.
- A **Letra** acompanha a música, verso a verso, e um clique no verso leva até ele. Ela vem do [LRCLIB](https://lrclib.net), que recebe só o nome da música, o artista e a duração. Quando não há letra com tempo lá, aparece a do YouTube Music, parada. A barra do Smooth também mostra o verso, se a letra estiver ligada nela.
- Na barra do Smooth, a partir da 0.6.112, o botão de som da pílula muda o volume daqui.
- Enquanto você digita aparecem só sugestões; a busca é feita com Enter.
- Fechar a janela para a música.

O Google pode mudar a página sem avisar, e aí alguma parte pode parar até uma versão nova. Não há músicas baixadas. O programa não é do Google nem do YouTube.

| Tecla | O que faz |
|---|---|
| Espaço | toca e pausa |
| Ctrl+←, Ctrl+→ | anterior, próxima |
| ←, → | 5 segundos para trás, para a frente |
| M | sem som |
| L | letra |
| F, F11 | tela cheia, com o vídeo |
| Ctrl+F | busca |
| Alt+←, Esc | volta |
| F5 | atualiza a página |

## Smooth Monitor

No lugar do Monitor de Recursos e do Monitor de Desempenho. Mostra o uso do processador (o total ou cada núcleo), da memória, de cada disco, de cada placa de rede e de cada placa de vídeo, com um gráfico do último minuto, dos últimos 10 minutos ou da última hora. Passe o ponteiro no gráfico para ver quanto era em cada instante, e clique num número para copiá-lo. Fechado, ele não mede nada: o gráfico começa quando você abre.

Em **Contadores** dá para acompanhar até oito das centenas de medidas do Windows, como a fila de um disco ou as falhas de um programa, com o menor valor, a média e o maior. O botão de gravar salva tudo numa planilha `.csv`, uma linha por segundo. Para saber qual programa está usando o quê, há um botão que abre o Smooth Tasks.

O botão **Painel por cima de tudo** deixa os números sempre à vista, no lugar do painel de desempenho da Game Bar: processador, placa de vídeo (com a temperatura, quando a placa a informa), memória, disco, rede e hora, os que você marcar. Ele fica numa tira ou em pé, com gráficos do último minuto. Arraste para mudar de lugar: perto da borda da tela, encosta sozinho. Com **O clique passa por ele**, o painel não atrapalha o que está embaixo; para voltar a pegá-lo, desmarque no mesmo botão do Monitor. Também dá para abri-lo com o Windows. Ele não mostra os quadros por segundo e não aparece por cima de jogos em tela cheia exclusiva; em janela sem borda, aparece.

`Smooth Monitor.exe --painel` abre só o painel e, se ele já estiver aberto, fecha.

`Smooth Monitor.exe --memoria` já abre na memória; valem também `--processador`, `--disco`, `--video` e `--contadores`.

| Tecla | O que faz |
|---|---|
| Setas para cima e para baixo | trocar de peça |
| Setas para os lados | trocar o tempo do gráfico |
| Espaço | pausar, continuar |
| Ctrl+N | escolher um contador |
| Ctrl+S, Ctrl+C | gravar numa planilha, copiar os números |

## Smooth Registry

Editor do Registro do Windows. À esquerda ficam os favoritos e a árvore de chaves; à direita, os valores com nome, tipo e dado.
O caminho no alto aceita colar `HKCU\...`, `Computador\HKEY_...` ou o formato do PowerShell.
Cria, muda o nome, edita e apaga chaves e valores. Números em decimal ou hexadecimal, listas em várias linhas e bytes com o texto ao lado.
Tudo o que ele muda se desfaz, até apagar uma chave inteira. Antes de apagar, guarda também uma cópia `.reg`. Se a chave for grande demais para isso, ele avisa antes.
Procura em nomes de chave, nomes de valor e dados, e mostra os achados aos poucos.
Exporta e importa `.reg`. Antes de importar, mostra o que será criado, mudado e apagado. `Smooth Registry.exe arquivo.reg` faz o mesmo, e `Smooth Registry.exe HKCU\Software` abre naquela chave.
Quando o Windows não deixa mudar algo, explica e oferece reabrir como administrador.

| Tecla | O que faz |
|---|---|
| Setas, Enter | andar, abrir e fechar chaves; Enter num valor edita |
| Tab | passar da árvore para os valores, a busca e o caminho |
| Letras | ir para o nome que começa assim |
| Ctrl+L ou F4 | escrever o caminho |
| Alt+Esquerda, Alt+Direita, Alt+Cima | voltar, avançar, subir uma chave |
| Ctrl+N, Ctrl+Shift+N | novo valor, nova chave |
| F2, Del | mudar o nome, apagar |
| Ctrl+B | editar em bytes |
| Ctrl+Z, Ctrl+Y | desfazer, refazer |
| Ctrl+C, Ctrl+Shift+C | copiar o dado (na árvore, o caminho), copiar o caminho |
| Ctrl+F, F3, Shift+F3 | procurar, próximo, anterior |
| Ctrl+D, Ctrl+1 a 9 | favoritar, abrir um favorito |
| Ctrl+O, Ctrl+E | importar, exportar |
| F5, Esc | atualizar; parar ou fechar |

## Smooth Info

As Propriedades de arquivos, pastas e discos: tamanho contado enquanto você olha, datas, detalhes, quem assinou o programa, quem pode mexer e os códigos MD5, SHA-1 e SHA-256 para comparar com os de quem publicou. Quando um arquivo não quer sair, diz qual programa está com ele aberto. Também é a janela de "Abrir com". Ele trabalha dentro do Smooth Files: Alt+Enter.

## Smooth Look e Smooth Rename

O Look mostra fotos, vídeos, sons, textos, PDFs e o que há dentro de um zip sem abrir o arquivo: Espaço no Smooth Files e no Smooth Desk, Ctrl+Espaço no Smooth Find. O Rename troca trechos, numera e muda maiúsculas de vários nomes de uma vez, mostra como fica antes, e muda todos ou nenhum.

## Smooth Update

Busca a versão nova no GitHub, confere o arquivo, troca os programas e volta atrás se algo falhar. As conversas do Claude Code e do Codex ligadas ao Smooth Crew não precisam fechar: seguem com a versão de antes até acabarem. O Smooth Files avisa uma vez por dia quando há uma.
