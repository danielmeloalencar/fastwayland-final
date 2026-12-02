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
