# APIs confirmadas no Servo pinado

Fonte consultada diretamente no commit `0a5c50e52a65a13017290bc843afafe3758fd0ac` de https://github.com/servo/servo (o mesmo commit do `viewport-shell-servo` em `9114461f`). Nomes abaixo não foram inferidos de documentação de outra versão. A documentação atual do Servo também foi consultada via Context7 como referência secundária; ela não tem a versão 0.5.0 indexada, portanto a fonte pinada abaixo é a autoridade para assinaturas e limites.

## API pública de embedder

- `components/servo/lib.rs:78-80,111-120`: exporta `RenderingContext`, `Servo`, `ServoBuilder`, `WebView`, `WebViewBuilder` e `WebViewDelegate`.
- `components/servo/webview.rs:1032`: `WebViewBuilder::new(servo: &Servo, rendering_context: Rc<dyn RenderingContext>)`.
- `components/servo/webview.rs:1059`: `.delegate(Rc<dyn WebViewDelegate>)`; em 1065, `.url(Url)`; em 1103, `.build() -> WebView`.
- `components/servo/webview.rs:741-743`: `WebView::paint` chama o renderer interno; não recebe uma display list do embedder.
- `components/servo/webview_delegate.rs:918`: existe a trait pública `WebViewDelegate`; `notify_new_frame_ready` avisa quando chamar `paint`.

## Destino de pintura em DMA-BUF: existe

`components/shared/paint/rendering_context.rs:35-88` define a trait pública:

- `prepare_for_rendering(&self)` (linha 38): o comentário manda explicitamente ligar o framebuffer;
- `read_to_image`, `size`, `resize`, `present`, `make_current`;
- `gleam_gl_api() -> Rc<dyn gleam::gl::Gl>` e `glow_gl_api() -> Arc<glow::Context>`;
- hooks Surfman opcionais para WebGL.

`components/paint/painter.rs:412-433` confirma a ordem real: `make_current`, `prepare_for_rendering`, `renderer.update`, limpeza e `renderer.render`. Portanto o FBO sobre o DMA-BUF é um caminho suportado, sem patch.

`components/paint/paint.rs:225-256` também chama `RenderingContext::connection()` e `create_adapter()` ao registrar o pintor. Embora o método da trait tenha retorno padrão `None`, isso faz o registro falhar na revisão pinada. O spike implementa o método com uma conexão Surfman auxiliar para o suporte a WebGL; essa exigência não oferece acesso à display list nem muda o destino DMA-BUF da pintura principal.

## Inserir uma janela nativa como item da cena: não exposto

A API acima controla **onde a página inteira é pintada**, não o conteúdo da display list. Na revisão pinada:

1. `WebView`/`WebViewBuilder` não oferecem registro de imagem externa nem inserção de item/spatial node.
2. `components/paint/painter.rs:164-182,266` cria e instala internamente `WebRenderExternalImageHandlers`; o embedder não recebe esse objeto nem o `webrender::Renderer`.
3. `components/shared/paint/lib.rs:580-586` só tem os tipos internos de handler `WebGl`, `Media` e `WebGpu`; não há `Embedder`/`ExternalClient`.
4. `components/layout/display_list/mod.rs:832-840` mostra que o layout é quem emite `push_image` com uma `ImageKey` já resolvida. Não há elemento customizado pelo embedder.
5. `components/canvas/canvas_data.rs:44-47,346-353` mostra canvas 2D enviando `image_descriptor_and_serializable_data`; os backends `vello_backend.rs:602-613` e `vello_cpu_backend.rs:496-504` produzem `SerializableImageData::Raw`, não uma textura externa controlada pelo embedder.
6. WebGL tem imagem externa, mas `components/webgl/webgl_thread.rs:985-1000` liga `ExternalImageId` ao próprio `WebGLContextId`; `components/paint/webrender_external_images.rs:42-55` obtém a textura da swap chain Surfman desse contexto. Não é uma porta para substituir o backing por um buffer Wayland.
7. `<iframe>` (`components/layout/display_list/mod.rs:780-799`) referencia outro pipeline Servo, não um cliente Wayland.

### Consequência para o go/no-go

O atalho cobre a pintura da shell e a importação zero-copy, mas não cobre a tese “cliente Wayland como elemento CSS” sem alterar o motor. Fazer um `<canvas>` comum, um buraco ou uma textura pintada pela própria página não satisfaz o critério. Uma contribuição upstream pequena e delimitada precisaria expor, no mínimo, um quarto handler de imagem externa e uma associação entre uma `ImageKey`/elemento e um buffer do embedder; isso deve ser um spike separado com revisão de escopo, não um fork escondido.
