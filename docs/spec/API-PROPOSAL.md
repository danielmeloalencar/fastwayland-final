# Proposta mínima: imagens externas do embedder como `<img>` no Servo

**Status:** rascunho para revisão local de escopo; ainda não submetido ao Servo.  
**Data da pesquisa:** 2026-12-02.  
**Revisão de referência:** `servo/servo@0a5c50e52a65a13017290bc843afafe3758fd0ac`.  
**Decisão pendente:** autorizar ou não o spike C2 descrito na seção 10. **Nenhuma alteração no motor foi iniciada.**

> Os nomes Rust e o esquema de URL abaixo são **propostos**, não APIs existentes. As assinaturas atuais citadas como evidência foram conferidas diretamente na revisão fixada.

## 1. Objetivo

Permitir que um embedder apresente um buffer GPU próprio como o conteúdo de um `<img>`, preservando layout e composição do Servo/WebRender: `transform`, `filter`, `mix-blend-mode`, clipping, máscaras, opacity e animações CSS.

O embedder continua dono do buffer, de sua importação para GL e de sua sincronização. O Servo passa a oferecer somente o elo que falta hoje:

1. instalar um handler de imagem externa do embedder no painter;
2. associar uma URL opaca a uma `ExternalImageId` e uma `ImageKey`;
3. fazer o `<img>` resolver essa URL para a `ImageKey`;
4. invalidar o recurso quando o embedder anunciar um novo quadro.

O resultado deve ser um item de imagem na cena, **não** um canvas desenhado pela página, uma sobreposição fora do WebRender ou hole-punch.

## 2. Por que a API atual não basta

- O embedder controla o destino da página inteira por `RenderingContext`, inclusive um FBO próprio ([`rendering_context.rs:30-88`][src-rendering-context]; ordem de pintura em [`painter.rs:407-435`][src-paint-order]). Isso não permite inserir um item na cena.
- O Servo já tem a ponte `WebRenderExternalImageApi::{lock, unlock}` e dados `SerializableImageData::External` ([`lib.rs:569-586`][src-external-api]; [`painter.rs:1044-1059`][src-external-data]), mas instala internamente somente WebGL, mídia e WebGPU ([`painter.rs:154-182`][src-handler-install]).
- A associação atual de WebGL liga a imagem ao `WebGLContextId` e à swap chain Surfman daquele canvas ([`webgl_thread.rs:961-1000`][src-webgl-update]; [`webrender_external_images.rs:42-78`][src-webgl-swap-chain]). Não é uma porta para um buffer arbitrário do embedder.
- O layout já emite `push_image` com uma `ImageKey` resolvida ([`display_list/mod.rs:807-840`][src-push-image]). A parte ausente é resolver uma imagem do embedder até essa chave; não é necessário expor `DisplayListBuilder` nem `webrender::Renderer`.

Análise anterior, com os demais limites: [`evidence/API-SERVO.md`](../../evidence/API-SERVO.md).

## 3. Escolha: `<img>` com URL-capacidade reservada

Exemplo de authoring pretendido:

```html
<img
  id="terminal"
  src="servo-embedder-image:9b7f6c0f2e2a4f4c9b7a6a6e8a4c82f1"
  width="640"
  height="480"
  alt="Terminal nativo"
/>
<style>
  #terminal {
    transform: rotate(-4deg);
    filter: drop-shadow(0 18px 22px #0008);
    mix-blend-mode: screen;
    object-fit: contain;
  }
</style>
```

A URL é criada pelo embedder, contém um identificador opaco de 128 bits e tem escopo de uma `WebView`. Ela não passa pela rede e não pode ser adivinhada ou enumerada por outra página.

### Por que não as alternativas

| Alternativa | Decisão | Motivo |
| --- | --- | --- |
| `<img>` reservado | **Escolhida** | Reutiliza tamanho intrínseco, replaced layout, `object-fit`, display list e CSS já existentes. |
| `<canvas>` comum | Rejeitada como prova | Canvas 2D produz dados `Raw`; WebGL/WebGPU pertencem a contextos da página. Um canvas animado não comprova conteúdo nativo. |
| Novo elemento HTML | Rejeitada no spike | Exigiria nova semântica DOM, layout e discussão de padronização, sem reduzir o trabalho de GPU. |
| Item/spatial node direto no WebRender | Rejeitada | Vazaria o renderer para o embedder e contornaria layout/CSS em vez de integrá-los. |
| Compositor nativo/hole-punch | Rejeitada | Fere o princípio central do projeto e não comprova filtros/blend pelo WebRender. |

No recorte inicial, o esquema especial é aceito somente em `<img src>`. `background-image`, `border-image`, `content`, SVG e `image-set` ficam fora do C2, embora uma variante explícita de imagem possa permitir esses usos depois.

## 4. Contrato público proposto

O esboço mostra a forma e o escopo, não uma promessa de nomes finais:

```rust
// Acréscimo com default à trait pública já existente.
trait RenderingContext {
    fn embedder_external_image_handler(
        &self,
    ) -> Option<Box<dyn WebRenderExternalImageApi>> {
        None
    }

    // ...métodos atuais inalterados...
}

struct EmbedderImageDescriptor {
    size: DeviceIntSize,
    has_alpha: bool,
    // C2: TextureHandle(ImageBufferKind::Texture2D), RGBA8,
    // alfa pré-multiplicado, channel_index = 0 e UVs não normalizados.
}

struct EmbedderImage {
    // URL opaca, ExternalImageId, ImageKey e WebViewId ficam encapsulados.
}

impl EmbedderImage {
    fn url(&self) -> ServoUrl;
}

impl WebView {
    fn create_embedder_image(
        &self,
        descriptor: EmbedderImageDescriptor,
    ) -> Result<EmbedderImage, EmbedderImageError>;

    // Chamado depois que um novo buffer completo está disponível no handler.
    fn notify_embedder_image_updated(
        &self,
        image: &EmbedderImage,
    ) -> Result<(), EmbedderImageError>;

    // Mudança de dimensões é uma operação separada para poder provocar reflow.
    fn resize_embedder_image(
        &self,
        image: &EmbedderImage,
        size: DeviceIntSize,
    ) -> Result<(), EmbedderImageError>;
}
```

Também seria necessário reexportar `WebRenderExternalImageApi` e os tipos WebRender estritamente necessários por `libservo`, como já ocorre com `RenderingContext` e unidades em [`components/servo/lib.rs:77-115`][src-servo-exports]. A trait é reutilizada, não duplicada:

```rust
fn lock(&mut self, id: u64) -> (ExternalImageSource<'_>, Size2D<i32>);
fn unlock(&mut self, id: u64);
```

### Por que o handler fica no `RenderingContext`

- `Painter::new` já recebe esse objeto e instala os demais handlers ali ([`painter.rs:154-182`][src-handler-install]).
- Cada painter tem seu contexto GL; um handler global no `ServoBuilder` poderia devolver uma textura incompatível com outro painter.
- O método novo tem default `None`, preservando embedders existentes.
- O objeto é transferido para o painter e usado com o `RenderingContext` atual; buffers não são enviados como ponteiros GL através de IPC.

O enum interno `WebRenderImageHandlerType` ganharia `Embedder`, além dos três valores atuais ([`lib.rs:580-586`][src-external-api]). O gerenciador de IDs existente garantiria que o ID não colida com WebGL/mídia/WebGPU ([`lib.rs:588-618`][src-id-manager]).

## 5. Associação `URL → ImageKey → elemento DOM`

Cada registro possui este ciclo:

1. **Criar:** o embedder tem um primeiro buffer válido e chama `create_embedder_image`.
2. **Alocar:** o Servo gera uma `ExternalImageId` marcada como `Embedder` e uma `ImageKey` para o painter da `WebView`.
3. **Registrar:** envia `ImageUpdate::AddImage` com `SerializableImageData::External`, reutilizando [`CrossProcessPaintApi::add_image` e `update_images`][src-image-updates].
4. **Publicar:** replica para os image caches da `WebView` um registro `{URL, ImageKey, dimensões, CorsStatus::Unsafe}`. Em multiprocesso, a replicação passa pela Constellation; não se compartilha um `Arc` ou handle GL entre processos.
5. **Resolver:** o image cache reconhece o esquema antes de qualquer fetch e entrega uma variante explícita `Image::External`. Ela carrega metadados e `ImageKey`; não finge ser um `RasterImage` sem bytes.
6. **Construir:** `<img>` usa os metadados para tamanho natural e o layout transforma `Image::External` em `ImageFragment`. Os `match` atuais de raster/vector ganham o terceiro caso, inclusive em [`replaced.rs:501-540`][src-replaced-image]. A emissão final continua sendo o `push_image` atual.
7. **Atualizar:** novos buffers mantêm a mesma URL e `ImageKey`; somente o recurso é invalidado.
8. **Destruir:** a última referência do embedder/cache inicia retirada em duas fases: primeiro a URL deixa de resolver; depois, quando não houver lock nem transação pendente, apagam-se `ImageKey`, ID e texturas. IDs desconhecidos produzem imagem quebrada/transparente e erro recuperável, nunca `unwrap` ou `panic`.

A variante `Image::External` é preferível a um `RasterImage` artificial porque `Image` hoje distingue apenas `Raster` e `Vector`, com metadados e CORS centralizados ([`image_cache.rs:43-83`][src-image-enum]). O impacto são extensões pequenas de `match`, não um novo pipeline de layout.

## 6. Damage e apresentação

`notify_embedder_image_updated` significa: **“o handler já pode oferecer um novo buffer completo; invalide esta imagem na próxima composição.”**

No C2:

- enviar `ImageUpdate::UpdateImage` para a mesma `ImageKey`, com `DirtyRect::All`, reutilizando [`painter.rs:1062-1119`][src-update-images];
- gerar frame com `RenderReasons::RESOURCE_UPDATE`, flag existente no WebRender 0.70 ([`webrender_api/src/lib.rs:607-620`][src-render-reasons]), sem reconstruir layout ou display list;
- acordar o event loop e deixar `notify_new_frame_ready` seguir o caminho normal de repaint ([`render_notifier.rs:24-44`][src-frame-ready]; [`painter.rs:1461-1487`][src-repaint]);
- coalescer commits até a próxima oportunidade de pintura: o último buffer completo vence, evitando fila ilimitada;
- mudança somente de conteúdo não provoca reflow. `resize_embedder_image` atualiza descritor/metadados, invalida layout e segue uma nova época;
- CSS que já anima a cena continua usando os frames gerados pelo Servo; o handler não cria um segundo compositor.

Uma retícula de damage do cliente Wayland é otimização futura. No C2 toda a imagem é invalidada, o que é correto e suficiente para medir o mecanismo.

## 7. Sincronização e vida útil

Há três garantias diferentes, que não devem ser confundidas:

1. **Integridade da textura:** entre `lock(id)` e `unlock(id)`, o embedder não destrói, recicla nem escreve na textura exportada. O contrato WebRender existente já estabelece isso ([`lib.rs:661-665,709-710`][src-lock-contract]).
2. **Ordem GPU:** o handler importa o DMA-BUF no contexto do painter e aplica o fence de sincronização apropriado. `lock` retorna o último buffer completo e não espera CPU indefinidamente; se o produtor estiver atrasado, repete-se o quadro anterior. Não se usa readback para a apresentação.
3. **Ordem recurso/display list:** atualizações independentes do cliente usam a fila do painter. Quando, no futuro, uma mudança DOM precisar ser atômica com um commit específico, a atualização deverá carregar a época correspondente e participar do `FrameDelayer`, que já guarda imagens até suas épocas chegarem ([`painter.rs:1523-1586`][src-frame-delayer]).

**Limite explícito do C2:** ele não promete atomicidade entre uma mutação DOM arbitrária e um commit Wayland específico. Essa integração de épocas é necessária antes de prometer esse comportamento, mas não é necessária para provar buffer externo + CSS + damage. Essa separação evita transformar o spike no redesign completo do event loop discutido em `#35733`.

## 8. Separação explícita da swap chain Surfman

A imagem do embedder **não** entra em `paint.swap_chains` nem em `busy_webgl_contexts_map`, cujos papéis pertencem ao WebGL ([`paint.rs:108-127`][src-paint-swap-chains]).

| WebGL atual | Embedder proposto |
| --- | --- |
| ID derivado de `WebGLContextId`. | ID opaco emitido pelo gerenciador com tipo `Embedder`. |
| `lock` retira surface da swap chain e chama `create_texture`. | `lock` seleciona/importa o buffer externo mantido pelo handler. |
| `unlock` devolve surface à swap chain e libera o contexto WebGL. | `unlock` libera somente a retenção daquele buffer; não há swap nem `present` Surfman. |
| `RenderingContext::{create_texture,destroy_texture}` ligam surface Surfman a GL. | O handler faz EGLImage/DMA-BUF → textura compatível com o GL atual. |
| Buffer produzido pelo canvas da página. | Buffer produzido pelo cliente/hospedeiro, fora da página. |

A conexão Surfman auxiliar exigida pelo `RenderingContext` continua existindo para WebGL, mas não é dona, transportadora nem swap chain das imagens do embedder. O destino final da página também permanece independente: pode ser janela, FBO ou DMA-BUF.

## 9. Segurança e semântica web

- O recurso é **opaque origin / `CorsStatus::Unsafe`** por padrão. `drawImage`, `toDataURL`, `getImageData`, `createImageBitmap` e qualquer readback devem falhar ou manter o canvas origin-tainted; nunca copiar pixels nativos para JavaScript como atalho.
- Somente documentos explicitamente autorizados pelo embedder recebem as URLs. Uma navegação para origem não autorizada não herda os registros da shell.
- O esquema é reservado, não registrável por `ProtocolRegistry`, não faz DNS/HTTP, não carrega cookies e não aceita credenciais.
- IDs não são índices previsíveis e não são globais entre `WebView`s.
- `<img>` mantém `alt`, dimensões naturais, estados de carga/erro e layout replaced; não se cria um elemento visual sem acessibilidade.
- A screenshot da página autorizada pode conter a imagem composta, assim como qualquer screenshot da shell; isso não libera acesso de pixel à página.
- A API inicial aceita somente `NativeTexture`; `RawBuffer`, Vulkan, fences como fd e dmabuf na API pública ficam fora do contrato do motor.

## 10. Escopo do C2, somente após aprovação

### Implementação permitida

- branch/worktree separado para o patch pequeno no Servo fixado; `vendor/viewport/` permanece original;
- handler `Embedder` por painter;
- registro por `WebView`, URL opaca e `Image::External` para `<img>`;
- update resource-only, resize básico e destruição segura;
- adaptador no spike que importa um **DMA-BUF real produzido fora do Servo** como textura do painter, sem readback no hand-off;
- testes de registro, ID inválido, resolução da URL, CORS e destruição, além do teste GPU obrigatório.

O produtor pode reutilizar a infraestrutura já comprovada de `spike-compositor`, mas **C2 não fingirá que esse produtor é um cliente Wayland**. Um app xdg-shell real e input são etapas posteriores.

### Evidência e GO-C2

Todos os itens são obrigatórios:

1. a página contém um `<img>` cuja fonte é o DMA-BUF externo;
2. uma captura mostra `rotate + drop-shadow + mix-blend-mode` aplicados pelo Servo/WebRender;
3. um segundo conteúdo aparece depois de `notify_embedder_image_updated`, sem mudar o DOM nem reconstruir a display list;
4. não há hole-punch, textura pintada pela própria página ou readback no caminho de apresentação;
5. o teste GPU roda com `VIEWPORT_REQUIRE_GPU=1` e termina com **0 skipped/ignored**; skip é falha de evidência;
6. `scripts/check.sh`, fmt e clippy do crate isolado passam; logs e screenshot vão para `evidence/`;
7. um teste destrói a imagem depois de pintar e não há crash nem acesso após `unlock`.

**GO-C2:** todos os pontos acima passam e o diff permanece limitado aos pontos desta proposta.  
**NO-GO:** exigir readback por frame, buraco, handler global incompatível com painters, alteração grande de layout/event loop ou fork profundo. Nesse caso, parar e reavaliar com o usuário.

### Fora do C2

- app Wayland real e GO-B integral;
- input, foco e hit-test até o cliente;
- atomicidade DOM/commit por época;
- damage parcial, zero-copy em todos os drivers, Vulkan/WebGPU e múltiplos canais;
- benchmark contra Chromium, latência de arrasto e meta de RSS;
- SDK, React, ROADMAP ou contrato de produto.

## 11. Pesquisa upstream: precedente não é aprovação

### GitHub oficial

Consultas na API oficial por `embedder external image`, `embedder image`, `ExternalImageHandler` + CSS, `external texture` + WebRender, `ExternalImageId` + Wayland, `native window` + WebRender e termos relacionados não encontraram uma API equivalente associando imagem arbitrária do embedder a um elemento DOM. A consulta pontual ao `main` também não encontrou `Embedder`/`ExternalClient` nos tipos atuais de handler.

| Referência | O que comprova | O que não comprova |
| --- | --- | --- |
| [`#35733 — Updating the rendering of canvas`](https://github.com/servo/servo/issues/35733) | Race entre update e display list; solução com epochs e espera não bloqueante no compositor. | Não propõe imagens arbitrárias do embedder nem `<img>` nativo. |
| [`#23534 — Allow multiple webrender external and output image handlers`](https://github.com/servo/servo/pull/23534) | Precedente de demultiplexação; foi fechado e incorporado ao trabalho de mídia. | Não oferece a associação pública URL/elemento proposta aqui. |
| [`#23483 — Media player rendering with GL textures`](https://github.com/servo/servo/pull/23483) | Texturas GL externas compostas por WebRender e lock/unlock. | É um caminho específico de mídia, não backing genérico do embedder. |
| [`#21841 — Synchronize WebGL contexts with page rendering`](https://github.com/servo/servo/pull/21841) | Necessidade histórica de impedir modificação durante a leitura do WebRender. | Não resolve damage independente nem associação a `<img>`. |
| [`#48756 — Provide compositor to webrender`](https://github.com/servo/servo/issues/48756) | Discussão aberta sobre compositores nativos e possíveis holes para mídia/WebGL/WebGPU. | Não satisfaz o projeto: hole-punch é explicitamente fora da tese. |
| [`#47432 — image decoding framework by embedder`](https://github.com/servo/servo/pull/47432) | Precedente recente de factory do embedder entregue pelo `ServoBuilder` ao image cache. | Trata de decodificação de bytes, não de texturas GPU nem itens externos. |

### Zulip público

A leitura usou o endpoint público documentado em [`servo.zulipchat.com/llms.txt`](https://servo.zulipchat.com/llms.txt), sem login, com `channels=web-public`:

- `"external image"`: 5 mensagens, sobre WebGL/WebGPU, Vello e rework interno por painter;
- `embedder external texture`, `"embedder image"`, `"external content"` e `Wayland "external image"`: 0 mensagens;
- `"native surface"`: 1 mensagem antiga sobre swap chain de múltiplos top-level contexts, sem relação com CSS;
- `native window CSS`: 2 mensagens, sobre scrollbars e transparência de janela, sem relação com buffer externo;
- tópico [`Updating the rendering of canvas`](https://servo.zulipchat.com/#narrow/channel/263398-general/topic/Updating.20the.20rendering.20of.20canvas/with/506090011): 4 mensagens confirmam o desenho de aguardar atualizações por ID/época sem bloquear o compositor.

Essas buscas não cobrem mensagens privadas nem provam inexistência absoluta. Nenhuma mensagem encontrada avaliou ou acolheu esta proposta.

### Igalia

- O artigo oficial [`Sovereign Tech Fund and Servo`](https://www.igalia.com/2026/11/11/Sovereign-Tech-Fund-and-Servo.html), de 2026-11-11, destaca investimento em WebView API, APIs para embedders e re-arquitetura do rendering para múltiplos targets. É contexto favorável à área, **não** apoio a este desenho.
- O feed oficial foi inspecionado: 10 artigos recentes, 4 com menção a Servo; nenhum descreve imagens externas do embedder como elemento DOM.
- A API WordPress na raiz de `blogs.igalia.com` retornou `[]` para `Servo external image` e `Servo WebRender`. O blog individual de Manuel Rego é estático: a tentativa com `?s=` devolveu o arquivo geral, não um resultado de busca, e por isso não foi contada como evidência negativa. Essas consultas não auditam todos os blogs pessoais nem conversas internas.

### Conclusão da pesquisa

**Existe base técnica e há precedentes parciais; não foi encontrada a API completa proposta. Não há resposta de mantenedor e, portanto, não se pode afirmar que a ideia seja bem-vinda ou aceita.** O próximo contato upstream deve ser uma issue de desenho curta baseada neste documento, antes de um PR grande. Não abrir issue/PR nem postar no Zulip sem autorização do usuário.

## 12. Perguntas para a revisão upstream, sem bloquear o desenho local

1. O ponto preferido é `RenderingContext` ou um registrar por painter no `WebViewBuilder`?
2. `<img>` com URL-capacidade é aceitável, ou os mantenedores preferem um registro programático que devolva `ImageKey` a um elemento canvas já existente?
3. A variante `Image::External` deve ser pública em `net_traits` ou encapsulada atrás de outro tipo de cache?
4. Qual notificação garante retirada somente após o último `unlock` em todos os backends WebRender?
5. O escopo resource-only é aceito como primeiro patch, deixando épocas DOM/commit para follow-up?

Essas são perguntas para os mantenedores, não decisões a delegar ao usuário leigo.

## 13. Recomendação local

Aprovar somente o C2 delimitado acima. Ele testa a menor hipótese ainda não comprovada — **um buffer externo real pode ocupar um `<img>` e receber CSS completo** — sem fingir GO-B/GO-C integral, sem modificar os originais MIT e sem iniciar um fork profundo. Se a implementação ultrapassar esse perímetro, o spike para e volta para revisão.

[src-rendering-context]: https://github.com/servo/servo/blob/0a5c50e52a65a13017290bc843afafe3758fd0ac/components/shared/paint/rendering_context.rs#L30-L88
[src-paint-order]: https://github.com/servo/servo/blob/0a5c50e52a65a13017290bc843afafe3758fd0ac/components/paint/painter.rs#L407-L435
[src-external-api]: https://github.com/servo/servo/blob/0a5c50e52a65a13017290bc843afafe3758fd0ac/components/shared/paint/lib.rs#L569-L586
[src-external-data]: https://github.com/servo/servo/blob/0a5c50e52a65a13017290bc843afafe3758fd0ac/components/paint/painter.rs#L1044-L1059
[src-handler-install]: https://github.com/servo/servo/blob/0a5c50e52a65a13017290bc843afafe3758fd0ac/components/paint/painter.rs#L154-L182
[src-webgl-update]: https://github.com/servo/servo/blob/0a5c50e52a65a13017290bc843afafe3758fd0ac/components/webgl/webgl_thread.rs#L961-L1000
[src-webgl-swap-chain]: https://github.com/servo/servo/blob/0a5c50e52a65a13017290bc843afafe3758fd0ac/components/paint/webrender_external_images.rs#L42-L78
[src-push-image]: https://github.com/servo/servo/blob/0a5c50e52a65a13017290bc843afafe3758fd0ac/components/layout/display_list/mod.rs#L807-L840
[src-servo-exports]: https://github.com/servo/servo/blob/0a5c50e52a65a13017290bc843afafe3758fd0ac/components/servo/lib.rs#L77-L115
[src-id-manager]: https://github.com/servo/servo/blob/0a5c50e52a65a13017290bc843afafe3758fd0ac/components/shared/paint/lib.rs#L588-L618
[src-image-updates]: https://github.com/servo/servo/blob/0a5c50e52a65a13017290bc843afafe3758fd0ac/components/shared/paint/lib.rs#L415-L455
[src-replaced-image]: https://github.com/servo/servo/blob/0a5c50e52a65a13017290bc843afafe3758fd0ac/components/layout/replaced.rs#L501-L540
[src-image-enum]: https://github.com/servo/servo/blob/0a5c50e52a65a13017290bc843afafe3758fd0ac/components/shared/net/image_cache.rs#L43-L83
[src-update-images]: https://github.com/servo/servo/blob/0a5c50e52a65a13017290bc843afafe3758fd0ac/components/paint/painter.rs#L1062-L1119
[src-render-reasons]: https://github.com/servo/webrender/blob/e1c924ebad9ffdfe8c8c606aba77eb3f888c396a/webrender_api/src/lib.rs#L607-L620
[src-frame-ready]: https://github.com/servo/servo/blob/0a5c50e52a65a13017290bc843afafe3758fd0ac/components/paint/render_notifier.rs#L24-L44
[src-repaint]: https://github.com/servo/servo/blob/0a5c50e52a65a13017290bc843afafe3758fd0ac/components/paint/painter.rs#L1461-L1487
[src-lock-contract]: https://github.com/servo/servo/blob/0a5c50e52a65a13017290bc843afafe3758fd0ac/components/shared/paint/lib.rs#L661-L710
[src-frame-delayer]: https://github.com/servo/servo/blob/0a5c50e52a65a13017290bc843afafe3758fd0ac/components/paint/painter.rs#L1523-L1586
[src-paint-swap-chains]: https://github.com/servo/servo/blob/0a5c50e52a65a13017290bc843afafe3758fd0ac/components/paint/paint.rs#L108-L127
