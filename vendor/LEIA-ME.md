# Partes do Smooth

`motion`, `shapes` e `compose` vêm do [Smooth 0.6.0](https://github.com/fursonek/smooth), sob MIT ou Apache 2.0. As licenças estão em cada pasta.

Mudanças feitas aqui em dezembro de 2026:

- `motion/src/lib.rs`: `kick`, o impulso de quem solta uma foto em movimento.
- `compose/src/gfx.rs`: `crisp`, para pontos ampliados sem borrão.
- `compose/src/painter.rs`: `Type` e `Para`, para textos longos em que se pergunta onde fica cada letra.
- `compose/src/parts.rs`: `glide`, que leva uma parte até o lugar em vez de colocá-la lá.
- Os `Cargo.toml` seguem este repositório.

`shapes` não mudou.
