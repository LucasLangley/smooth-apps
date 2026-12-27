# Assinatura digital

[Voltar](../README.md)

Sem assinatura, o Windows avisa que não conhece o autor dos programas. Com ela, o aviso ainda aparece no começo e some conforme mais gente baixa versões assinadas pelo mesmo certificado: [é assim com qualquer certificado](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/code-signing-options).

## Os caminhos

| | Custo | Quem aparece como autor | O que pede |
|---|---|---|---|
| [SignPath Foundation](https://signpath.org/terms) | grátis para código aberto | SignPath Foundation | pedido aprovado por eles, compilação automática a partir do GitHub, verificação em duas etapas |
| [Certum, código aberto](https://shop.certum.eu/open-source-code-signing-on-simplysign.html) | pago, por ano | "Open Source Developer" e o **nome da pessoa** | documento de identidade |
| [Artifact Signing, da Microsoft](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/code-signing-options) | cerca de US$ 10 por mês | nome da pessoa ou da empresa | hoje, pessoa física só dos Estados Unidos e do Canadá |

Conferido em dezembro de 2026.

## Com um certificado próprio

Com o certificado já no Windows, `assinar.ps1` mostra a impressão digital dele, e este comando compila e assina tudo:

```powershell
powershell -ExecutionPolicy Bypass -File .\empacotar.ps1 -Assinar <impressão digital>
```

## Pela SignPath

Já está pronto: licença GPL 3 em tudo, código público, o mesmo nome e a mesma versão de produto em todos os programas, desinstalador e descrição de cada um.

Falta, depois do pedido aprovado: a compilação no GitHub Actions ligada à conta de lá, e uma seção *Code signing policy* na página do projeto, com os textos que eles pedem.
