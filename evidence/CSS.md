# CSS da shell — fatos na revisão pinada

## Necessários para a tese

A revisão `0a5c50e…` tem conversão explícita para WebRender de:

- `transform`/`rotate`: `components/layout/display_list/stacking_context.rs:1224-1282`;
- `filter`: blur, brightness, contrast, grayscale, hue-rotate, invert, opacity, saturate, sepia e **drop-shadow**, em `components/layout/display_list/conversions.rs:30-50`;
- `mix-blend-mode`: normal, multiply, screen, overlay, darken, lighten, color-dodge, color-burn, hard-light, soft-light, difference, exclusion, hue, saturation, color, luminosity e plus-lighter, em `conversions.rs:54-75`;
- `preserve-3d`: `conversions.rs:79-86`.

`filter: url(...)` não tem caminho de renderização nessa conversão (ramo estaticamente impossível em `conversions.rs:48-49`). Portanto filtros SVG por URL não devem ser requisito da primeira shell.

## Grid: não presumir ausência

Ao contrário da premissa “sem grid”, esta revisão contém layout Taffy e tipos específicos de grid (`components/layout/taffy/mod.rs:188-220`; `taffy/layout.rs`), e o workspace habilita a feature `grid` do Taffy 0.13. Isso não garante paridade total com Chromium; a execução da página terá uma sonda prática. A shell de demonstração usa **flex + posicionamento absoluto**, de modo que sua prova não depende de grid nem mascara eventuais lacunas.

## Contorno adotado

- Estrutura principal com flex e blocos absolutos, não grid.
- Sombras e blend pelas propriedades CSS nativas, não filtros SVG por URL.
- Animação apenas de transform/filter, evitando depender de APIs DOM modernas desnecessárias.
- Nenhum React, WebGL ou canvas é necessário para a prova da shell; isso separa compatibilidade da plataforma web da questão de incorporação nativa.
