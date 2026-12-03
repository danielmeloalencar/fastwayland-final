# JOURNAL

## 2026-12-02 — atalho dos Degraus B/C pelo spike MIT do Viewport

### Origem e versões

- Branch de trabalho: `spike/B`.
- Origem MIT recuperada e preservada em `vendor/viewport/`; hashes dos dois arquivos conferem com os blobs extraídos de `codebam/viewport@9114461f313ff38d9525b8f4e839f9e704497c6b`. Licença e caminhos em `vendor/viewport/ORIGEM.md`.
- Servo pinado pela origem: `0a5c50e52a65a13017290bc843afafe3758fd0ac`.
- Rust usado: `rustc 1.100.1 (20ddd0171 2026-11-25)`; GPU pelo nó `/dev/dri/renderD128`.
- A adaptação está em `crates/spike-compositor/src/dmabuf.rs`. Ajustes locais: `glow 0.17` para combinar com o Servo pinado, duplicação explícita do fd para hand-off e resolução de entry points para o `gleam` do RenderingContext.

### Degrau B — GO no critério estrito do teste cross-context

Comando executado sem possibilidade de skip:

```sh
VIEWPORT_REQUIRE_GPU=1 cargo test -p spike-compositor \
  dmabuf::tests::a_buffer_rendered_on_one_context_is_readable_on_another -- --exact --nocapture
```

Resultado: **1 passed, 0 failed, 0 ignored**. Em seguida a suíte inteira do crate também rodou com `VIEWPORT_REQUIRE_GPU=1`: **4 passed**, incluindo allocate/import, FBO, fence com `poll` e leitura no segundo EGL display. Logs: `evidence/degrau-b-cross-gpu.txt` e `evidence/degrau-b-todos-testes.txt`.

O exemplo `cross_gpu` também executou de ponta a ponta e salvou `evidence/degrau-b-cross-gpu.png`: quatro quadrantes coloridos foram pintados no primeiro EGL display e o PNG foi lido no segundo, após importar somente o descritor do DMA-BUF. Log em `evidence/degrau-b-screenshot.txt`.

Isso prova o transporte zero-copy entre dois EGL displays. **Não prova, sozinho, que um cliente Wayland já é um item WebRender com CSS.**

### Degrau C — APIs confirmadas na fonte pinada

Nomes reais confirmados: `RenderingContext`, `WebView`, `WebViewBuilder`, `WebViewDelegate`, `ServoBuilder`, `WebView::paint` e `RenderingContext::prepare_for_rendering`. A trait pública aceita implementação própria e o renderer chama `make_current` → `prepare_for_rendering` → `render`. O crate `spike-servo` implementa `DmabufRenderingContext` com FBO sobre o buffer exportado.

A análise completa, com arquivo/linha, está em `evidence/API-SERVO.md`. Resultado decisivo: **a API pública não permite ao embedder inserir uma imagem externa própria na display list**. Os handlers internos são WebGL/mídia/WebGPU; canvas 2D usa dados `Raw`; o WebGL associa a textura à sua própria swap chain Surfman. Um canvas HTML comum não é prova de incorporação nativa e não será apresentado como tal.

### Decisão sobre a parte nova

**NO-GO do atalho para “cliente Wayland como elemento CSS”**: a exposição pública necessária não existe na revisão estudada. Não houve tentativa de buraco nem de chamar um `<div>` animado de janela nativa. O próximo trabalho só deve avançar como proposta pequena e delimitada de API upstream (handler de imagem do embedder + associação a uma `ImageKey`/elemento), com escopo revisto antes de modificar o motor.

### Degrau C — pintura da shell em DMA-BUF: GO apenas para este subteste

O `cargo check` e o `cargo clippy -- -D warnings` do workspace isolado passaram. O primeiro build de execução levou **5 min 49 s** depois do download dos pacotes. Foi necessário fixar `pkcs1 0.8.0-rc.4`, a versão do `Cargo.lock` oficial do Servo, porque uma resolução nova escolheu `pkcs1 0.8.0`, incompatível com `rsa 0.10.0-rc.18`.

Duas falhas de inicialização foram corrigidas no embedder: remover a segunda instalação do logger global e implementar `RenderingContext::connection`, exigida pelo Servo ao registrar o pintor mesmo sem WebGL na página. A conexão Surfman é auxiliar; o WebRender da página usa o `Gpu`/EGL próprio e o FBO sobre o DMA-BUF.

A execução final usou o binário dev (`unoptimized + debuginfo`), GPU **NVIDIA GeForce RTX 3060**, **OpenGL ES 3.2 NVIDIA 620.70.10**, página local de 960×600 e três amostras de aproximadamente 5,3 s:

| Log | Frames | FPS de pintura | Tempo médio de `paint` | RSS / pico |
| --- | ---: | ---: | ---: | ---: |
| `evidence/degrau-c-run.txt` | 609 | 114,72 | 0,795 ms | 292,3 MiB |
| `evidence/degrau-c-run-2.txt` | 609 | 114,73 | 0,824 ms | 294,3 MiB |
| `evidence/degrau-c-run-3.txt` | 609 | 114,73 | 0,815 ms | 292,8 MiB |

O screenshot `evidence/degrau-c-servo-dmabuf.png` foi produzido **lendo no segundo EGL display a textura importada pelo fd do DMA-BUF**. A página mostra `rotate`, `drop-shadow` e `mix-blend-mode` aplicados pelo Servo/WebRender. A cópia para CPU acontece somente no readback final para gravar o PNG, não no hand-off entre os contextos.

A sonda prática registrou `CSS grid declarado: true` e `display=grid colunas=120,80 segundo_x=120`, confirmando Grid nessa página. A shell usa flex/absolute por escolha de redução de risco, não porque Grid esteja ausente.

Esses números **não** são benchmark contra Chromium nem latência de arrasto: medem somente esta página animada, neste hardware e em build dev. Não houve cliente Wayland nem input de janela nativa nesta prova. Warnings de cache de shaders, ClientStorage e desconexão do profiler durante o encerramento permanecem registrados nos logs; não impediram a pintura, mas reforçam que isto é spike, não produto.

### Verificação do workspace

`scripts/check.sh` terminou verde: fmt, clippy, build e testes. Foram **4 testes de `spike-compositor`** e **1 teste de `spike-webrender`**, todos aprovados. Log em `evidence/check-workspace.txt`. O teste GPU obrigatório também foi repetido separadamente com `VIEWPORT_REQUIRE_GPU=1`, conforme acima; a suíte comum sem a variável não substitui essa evidência.

### Proposta mínima de API upstream — escopo escrito, C2 ainda bloqueado

Foi criado `docs/spec/API-PROPOSAL.md`, sempre referenciando `servo/servo@0a5c50e52a65a13017290bc843afafe3758fd0ac` para as APIs atuais. Os nomes `EmbedderImage`, `create_embedder_image` e `servo-embedder-image:` são explicitamente **propostos**, não símbolos existentes.

O desenho escolhido associa um `<img>` com URL opaca por `WebView` a uma `ExternalImageId` e uma `ImageKey`. Um handler por `RenderingContext`/painter reutiliza `WebRenderExternalImageApi::{lock,unlock}` e `SerializableImageData::External`; uma variante `Image::External` evita fingir que o recurso é um raster sem bytes. O layout existente continua emitindo `push_image`, portanto o CSS é aplicado pelo Servo/WebRender e não por um compositor paralelo.

O damage inicial é resource-only: `UpdateImage` + `DirtyRect::All` + `RenderReasons::RESOURCE_UPDATE`, sem reflow nem nova display list. O handler mantém o buffer entre `lock`/`unlock` e cuida da importação/fence no GL atual. Atomicidade entre uma mutação DOM e um commit específico fica fora do C2 e exigirá integração com `FrameDelayer`/epochs. O registro, a textura e a retenção dos buffers são separados da swap chain Surfman e de `busy_webgl_contexts_map`, que continuam exclusivos do WebGL.

O documento delimita o C2 a um DMA-BUF real produzido fora do Servo, com screenshot de `rotate + drop-shadow + mix-blend-mode`, mudança de conteúdo sem mudar DOM, destruição segura e teste GPU com `VIEWPORT_REQUIRE_GPU=1` e zero skip/ignored. Um app Wayland real, input, atomicidade DOM/commit e benchmark ficam fora. **Nenhum código do motor nem teste C2 foi iniciado; o degrau aguarda revisão do escopo pelo usuário.**

Pesquisa upstream em 2026-12-02:

- GitHub oficial: `#35733` documenta ordenação por épocas; `#23534`/`#23483` são precedentes de demultiplexação e mídia GL; `#21841` trata sincronização WebGL; `#47432` permite decoder do embedder, mas somente bytes; `#48756` discute compositor/hole-punch e não satisfaz a tese. As buscas não encontraram a associação pública completa proposta.
- Zulip web-public, via API documentada em `/llms.txt`: cinco resultados para `"external image"` sobre WebGL/WebGPU/Vello/rework interno; zero para `embedder external texture`, `"embedder image"`, `"external content"` e `Wayland "external image"`. O tópico `Updating the rendering of canvas` confirma a preocupação com IDs/épocas e espera não bloqueante.
- Igalia: o artigo oficial `Sovereign Tech Fund and Servo` (2026-11-11) confirma investimento em WebView API, embedders e múltiplos targets. O feed recente e as consultas limitadas aos blogs não encontraram esta proposta; o blog estático de Manuel Rego não ofereceu busca conclusiva.

**Conclusão:** há base técnica e precedentes parciais, mas nenhuma resposta de mantenedor. Não se registra a ideia como aceita ou bem-vinda. Nenhuma issue, PR ou postagem foi criada; isso exigirá autorização do usuário.

## 2026-12-02/03 — C2 delimitado: DMA-BUF real como `<img>` com CSS completo

### O que foi implementado

O C2 aprovado na seção 10 de `docs/spec/API-PROPOSAL.md` foi executado contra o Servo pinado em `servo/servo@0a5c50e52a65a13017290bc843afafe3758fd0ac`, num clone separado em `staging/servo-c2` (ignorado pelo git; `vendor/viewport/` não foi tocado). O patch completo, reaplicável, está em `docs/spec/patches/0001-embedder-image-c2.patch`; `scripts/c2-staging.sh` recria o checkout a partir do cache local do cargo e do patch.

O patch tem **539 inserções / 16 remoções em 12 arquivos**. O núcleo é `components/shared/paint/embedder_image.rs` (345 linhas): registro de um descritor DMA-BUF por `WebView`, geração de `ImageKey`/`ExternalImageId`, URL opaca `viewport-embedder://…`, um handler `WebRenderImageHandlerType::Embedder`, update resource-only (`ImageUpdate::UpdateImage` + `DirtyRect::All`) e delete após o último `unlock`. O resto são adaptações pequenas: `Image::External` em `image_cache.rs`, os `match` de layout/replaced/favicon, o caso do esquema no `<img>` e o hook `RenderingContext::import_embedder_image`.

No spike, `DmabufRenderingContext::import_embedder_image` importa o DMA-BUF no mesmo contexto GL do painter, devolvendo a textura nativa; nenhum readback acontece no hand-off. `crates/spike-servo/src/bin/c2_embedder_image.rs` produz o buffer num EGL display separado, registra-o, carrega uma página local com um `<img src="viewport-embedder://…">` e depois sobrescreve o conteúdo do mesmo buffer, chamando só `update_embedder_image`.

### Evidência e resultado

Comando do teste obrigatório:

```sh
VIEWPORT_REQUIRE_GPU=1 cargo test --test c2_embedder_image -- --nocapture
```

Resultado: **1 passed, 0 failed, 0 ignored, 0 measured** (`evidence/c2-test.txt`). O teste falha se `/dev/dri/renderD128` faltar com `VIEWPORT_REQUIRE_GPU=1`, então não existe skip silencioso.

Métricas da execução final (`evidence/c2-run.txt`):

| Métrica | Valor | O que prova |
| --- | ---: | --- |
| `img_changed` | 23728 | o conteúdo do `<img>` mudou depois do update |
| `static_changed` | 0 | o resto da página não se moveu |
| `img_painted` | 11849 | a região do `<img>` foi realmente composta |
| `corner_is_page_background` | true | `rotate`/`clip-path` afastaram a imagem do canto |
| `composited_differs_from_source` | true | `hue-rotate`/`mix-blend-mode` foram aplicados |
| `css_transform` | `matrix(0.855951, 0.278115, -0.278115, 0.855951, 0, 0)` | `rotate(18deg) scale(0.9)` computado |
| `css_filter` | `hue-rotate(120deg) drop-shadow(rgb(0, 200, 0) 0px 0px 18px)` | filtro computado |
| `css_mix_blend_mode` | `difference` | blend computado |
| `css_clip_path` | `inset(12px)` | clip computado |
| `css_opacity` | `0.85` | opacidade computada |
| `natural_width` / pós-update | `320` / `320` | o tamanho intrínseco veio do buffer e não mudou |
| `cors_anonymous` / `cors_mode` | `320` / `anonymous` | o mesmo `<img>` com `crossorigin=anonymous` resolve o esquema externo |
| `src_stable` | true | o DOM não mudou durante o update |
| `invalid_update_refused` / `invalid_delete_refused` | true / true | IDs desconhecidos são recusados sem pânico |
| `update_frames` | 1 | um frame de recurso, não uma reconstrução de página |

O contador de relayout separa as fases pelos marcadores `C2 PHASE=UPDATE` e `C2 PHASE=CLOSE`: houve relayout ao carregar a página (incluindo as consultas de `getComputedStyle`), **zero** entre o update de recurso e o fechamento, e o relayout normal ao remover o elemento. O teste exige `update_reflows == 0`; um único relayout nessa janela falha o C2.

As capturas `evidence/c2-css-composition.png` e `evidence/c2-after-update.png` mostram o antes/depois. O pico de RSS foi **290,5 MiB** na execução do teste (290,6 MiB na execução isolada), número de spike em build dev, não benchmark.

### Limites honestos

- CORS: `Image::External` é criada com `CorsStatus::Safe` porque o Servo não possui os bytes e a URL é uma capacidade opaca do embedder. O teste carrega o mesmo `<img>` com `crossorigin="anonymous"` e confirma `naturalWidth=320`, exercitando o caminho de CORS do `<img>`. Um teste de canvas 2D não foi adicionado porque, nesta revisão, `drawImage` só aceita `RasterImage` (`as_raster_image`), caminho que a imagem externa não usa.
- Não há app xdg-shell, input, foco, hit-test, atomicidade DOM/commit, damage parcial, Vulkan/WebGPU, benchmark ou SDK. Nada disso foi fingido.
- O patch ainda é local; nenhuma issue/PR foi aberta.

### Verificação

- `scripts/check.sh` verde: fmt, clippy, build e testes do workspace (4 testes de `spike-compositor`, 1 de `spike-webrender`). Log: `evidence/c2-check-workspace.txt`.
- `cargo clippy --all-targets -- -D warnings` do crate isolado `spike-servo` passou; warnings do Servo são de dependência e não entram no `-D warnings` do crate. Log: `evidence/c2-clippy.txt`.
- Build completo contra o staging: `evidence/c2-build.txt`.

**GO-C2.** O buffer externo real ocupa um `<img>` comum, recebe `rotate`, `drop-shadow`, `filter`, `mix-blend-mode`, `clip-path` e `opacity` do próprio Servo/WebRender, aceita conteúdo novo sem tocar no DOM e sem relayout, e pode ser destruído sem crash. O diff ficou dentro do perímetro aprovado e não houve fork profundo nem hole-punch.

## 2026-12-03 — C3 proposto, sem código e sem submissão upstream

Foi criado `docs/spec/C3-PROPOSAL.md` na branch `spike/C3-proposal`, a partir do C2 em `d69c630`.
O documento delimita o próximo degrau como **proposta para decisão do dono**, não como
implementação: cliente Wayland real em outro processo como fonte de um `<img>`, input/foco de volta
ao cliente, commits sincronizados por época e medição de latência. Nenhum código C3, nenhum patch
novo de motor e nenhuma alteração em `vendor/viewport/` foram feitos.

A análise conferiu os pontos que o C2 não cobre e que o C3 precisa resolver: o C2 guarda um único
`EmbedderImageBuffer` e não troca buffers; não há getter público da época de rendering; o
`Fragment::hit_test` não tem braço para `Fragment::Image` e o `HitTest` do paint traversal não
visita imagens; o `spike-compositor` não tem frontend Wayland; e o `Dmabuf` do Smithay pode ter
múltiplos planos, transformação e escala que o C2 não aceita. O desenho proposto usa o hit-test de
layout (que já inverso-projeta `transform`) para mapear o ponto ao buffer, um servidor Wayland
mínimo com Smithay 0.7, `ImageUpdate::UpdateImage(..., Some(epoch))` com o `FrameDelayer`, release
do `wl_buffer` só depois do `unlock` e frame callbacks só depois de `paint` + `present`.

O GO técnico do C3 exige: cliente real visível no `<img>` com CSS; atualização sem relayout; 3
buffers reciclados sem starvation; input dentro de ±1 px sob `rotate`/`scale`; foco de teclado
entrando/saindo; `image_epoch <= display_list_epoch` em todo frame; callbacks paceados pelo paint;
buffers inválidos recusados sem pânico; teste GPU com zero skip; e medição de latência com
p50/p95/máximo. O GO de produto é separado: p95 de input→pixels ≤ 3 frames a 60 Hz e commit→paint
≤ 1 frame em build release. Se o mecanismo passar e a latência não, o resultado é GO técnico com
NO-GO de produto, sem maquiar o número.

Também foi criado `docs/spec/UPSTREAM-PITCH.md`, um rascunho em inglês que referencia
`API-PROPOSAL.md`, o patch C2 e a evidência, com perguntas de desenho para mantenedores. **Ele não
foi submetido**; nenhuma issue, PR ou postagem foi criada. O C2 continua GO e o C3 aguarda
aprovação explícita do dono antes de qualquer implementação.
