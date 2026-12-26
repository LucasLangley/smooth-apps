# Os programas, um a um

[Voltar](../README.md)

## Smooth Files

Um gerenciador de arquivos para o Windows 11 com o vidro e as molas do [Smooth](https://github.com/fursonek/smooth).

O instalador faz pastas, discos e `Win+E` abrirem nele; a Lixeira, o Painel de Controle e os arquivos ZIP continuam no Explorador do Windows. Copiar, mover e renomear usam o mecanismo do próprio Windows, que pergunta quando há conflito. Apagar é sempre mandar para a Lixeira; não há como apagar de vez por aqui.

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
| F5 | ler a pasta de novo |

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

Os ajustes do Windows que mais se usam: tela, som, rede, aparência, programas instalados, inicialização, energia, mouse, teclado e privacidade. Digitar já procura. O que não é feito aqui tem um atalho para a tela certa do Windows.

Mudar a tela pede confirmação e volta sozinho em 15 segundos. O brilho só aparece em monitores que aceitam ajuste pelo cabo. Desinstalar abre o desinstalador do próprio programa. O que abre com o Windows para todos os usuários só um administrador muda, na tela do Windows.
