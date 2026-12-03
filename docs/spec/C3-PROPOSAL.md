# Proposta C3 — cliente Wayland real como `<img>`, input/foco, épocas e latência

**Status:** proposta para decisão do dono do produto. **Nenhum código C3 foi escrito.**  
**Data:** 2026-12-03.  
**Base do C2:** branch `spike/C2`, commit `d69c630`.  
**Servo de referência:** `servo/servo@0a5c50e52a65a13017290bc843afafe3758fd0ac`.  
**Smithay de referência:** `0.7.0`, conforme `Cargo.lock` do Servo fixado.  
**Não autoriza:** iniciar C3, abrir issue/PR, submeter o patch C2 ou tocar em `vendor/viewport/`.

> Este documento delimita o próximo degrau. Nomes Rust marcados como **propostos** ainda não
> existem na API pública do Servo. Os nomes citados como fato foram conferidos na fonte fixada e
> no patch C2 local.

## 1. Pergunta do C3

O C2 provou que um DMA-BUF real, produzido fora do Servo, pode ocupar um `<img>` comum e receber
`rotate`, `filter`, `mix-blend-mode`, `clip-path` e `opacity` do próprio Servo/WebRender, sem
readback e sem buraco.

O C3 pergunta uma coisa mais difícil:

> Um **cliente Wayland vivo**, em outro processo, pode ser a fonte desse `<img>`, receber
> ponteiro/teclado/foco de volta, e ter seus commits sincronizados com o frame do DOM de forma
> **medível**?

Esse é o elo que separa “um buffer externo com CSS” de “uma janela nativa como elemento web de
verdade”. O C3 não é produto, não é SDK e não é o GO final; ele produz a evidência que o GO final
exige.

## 2. Ponto de partida verificado

| Fato conferido | Consequência para o C3 |
| --- | --- |
| O C2 mantém **um** `EmbedderImageBuffer` por URL; `update_embedder_image` invalida o mesmo buffer. | Cliente real alterna 2–3 buffers. O C3 precisa substituir o buffer, não só invalidar. |
| `ImageUpdate::UpdateImage(..., Option<Epoch>)` já aceita época. | A atualização pode ser marcada sem inventar outro tipo de mensagem. |
| `FrameDelayer::add_delay(pipeline_id, canvas_epoch, image_keys)` e `PaintApi::update_epoch` existem. | O C3 pode reutilizar o mecanismo de espera por imagem que o canvas já usa. |
| Não há getter público da época de rendering atual. `current_rendering_epoch` é estado interno do `Document`, avançado em “update the rendering”. | O C3 precisa expor a época ao embedder, ou notificá-lo quando ela muda. |
| `Fragment::hit_test` cobre `LayoutRoot`, `Box`, `Float` e `Text`; `Fragment::Image` cai em `_ => false`. | Hoje o layout não identifica um `<img>` atingido. |
| O `HitTest` do paint traversal não implementa `visit_image`; o default é no-op. | Além do braço no `Fragment`, é preciso visitar imagens na travessia. |
| `ImageFragment` carrega `image_key`, `url`, `natural_width`, `natural_height`, `clip` e `style`; `base.rect()` já é o retângulo de `object-fit`. | O layout tem a informação necessária para mapear o ponto ao conteúdo da imagem. |
| `layout_api::HitTestResultItem` expõe `node`, `point_in_target` e `cursor`; `point_in_target` já é inverso-projetado pela transformação CSS. | O ponto local é confiável; falta o tamanho do alvo e a identidade da imagem. |
| O C2 aceita um plano só (`fd`, `stride`, `offset`), sem `buffer_transform`, `buffer_scale` nem Y-invert. | O C3 deve negociar um subconjunto estrito ou recusar o buffer. |
| O `spike-compositor` tem alocação/importação DMA-BUF, mas **não** tem frontend Wayland. | O C3 precisa de um servidor Wayland mínimo com Smithay. |
| Smithay 0.7 expõe `CompositorHandler::commit`, `DmabufHandler`, `SeatState`, `PointerHandle::motion`, `KeyboardHandle::set_focus`, `SurfaceAttributes::frame_callbacks` e `get_dmabuf`. | O C3 consegue implementar commit, input, foco e frame callbacks sem fork. |

## 3. Escopo funcional do C3

### 3.1 Produtor: um cliente Wayland real e determinístico

O C3 adiciona um binário de teste, proposto como `spike-c3-client`, em processo separado:

- conecta em `WAYLAND_DISPLAY=wayland-c3-<pid>`;
- cria um `xdg_toplevel` e um `wl_surface`;
- usa `zwp_linux_dmabuf_v1` com 2–3 buffers;
- desenha um padrão verificável (cor, cruz, contador de commits e posição do ponteiro);
- trata `wl_pointer` (enter/motion/button/leave) e `wl_keyboard` (enter/key/leave);
- pinta a resposta ao input no próximo buffer, para que a latência seja medida de ponta a ponta;
- registra cada evento recebido com timestamp e coordenada, em CSV;
- encerra de forma limpa quando o socket cair.

Esse cliente é “real” no sentido que importa ao mecanismo: é outro processo, fala os protocolos
Wayland reais, tem superfície, buffer e seat próprios. Ele **não** é um app de terceiros.

Como contraprova de que o caminho não foi ajustado ao nosso cliente, o C3 também tenta rodar
`/usr/bin/weston-simple-dmabuf-egl` no mesmo servidor. Esse binário já existe na máquina, usa
linux-dmabuf/xdg-shell e não tem input. Ele é uma **compatibilidade desejada**, não o critério
funcional principal: se ele não subir por falta de algum protocolo, isso é registrado, mas não
derruba o C3 se o cliente controlado passar.

### 3.2 Servidor Wayland mínimo, sem segundo compositor de imagem

O C3 adiciona um crate proposto `crates/spike-wayland` com um `Display<State>` Smithay em processo:

- `CompositorState` e `XdgShellState` (somente `xdg_toplevel`; sem popup, subsuperfície, drag ou
  fullscreen);
- `DmabufState` com feedback explícito dos formatos aceitos;
- `SeatState` com ponteiro e teclado;
- `BufferHandler` + `DmabufHandler` para validar a importação;
- `ListeningSocket` em `wayland-c3-<pid>`.

O servidor **não** desenha a janela do cliente com um renderer Smithay. Ele só aceita a superfície,
extrai o DMA-BUF e entrega o descritor ao Servo. O compositor de imagem continua sendo o
Servo/WebRender, como manda o princípio “mecanismo no Rust/motor, política na web”. Isso evita um
segundo caminho de composição e evita que o C3 “prove” a tese usando outro compositor.

No `CompositorHandler::commit`:

1. lê `SurfaceAttributes` em `cached_state.current()`;
2. se houver `BufferAssignment::NewBuffer(wl_buffer)`, obtém `get_dmabuf(&wl_buffer)`;
3. valida formato, plano único, tamanho, `stride`/`offset`, `buffer_transform == Normal`,
   `buffer_scale == 1` e ausência de Y-invert;
4. drena os `frame_callbacks` pendentes para uma fila associada à superfície;
5. guarda o buffer pendente e acorda o loop do Servo;
6. não chama `wl_buffer.release` ainda.

O `release` acontece somente quando o handle importado é destruído pelo `unlock` do WebRender. Isso
garante que o cliente não reescreva um buffer que ainda está na cena. Um cliente com 2–3 buffers
não deve travar; um cliente com um buffer só pode ficar limitado a um frame por vez, o que é
correto e será medido.

### 3.3 Ponte buffer/época para o C2

O C2 já tem o registro por URL, `Image::External`, o handler por painter e a atualização
resource-only. O C3 acrescenta a substituição de buffer e a época:

```rust
// Forma proposta; nomes ainda não existem na API pública.
impl WebView {
    /// Época atual do documento, lida no momento do commit do cliente.
    pub fn current_rendering_epoch(&self) -> servo_base::Epoch;

    /// Substitui o buffer de uma imagem já registrada e agenda a atualização
    /// para a época informada. Retorna false para URL desconhecida ou buffer recusado.
    pub fn set_embedder_image_buffer(
        &self,
        url: &ServoUrl,
        buffer: EmbedderImageBuffer,
        epoch: servo_base::Epoch,
    ) -> bool;
}
```

Semântica proposta:

- `set_embedder_image_buffer` troca o `EmbedderImageBuffer` e o `ImageDescriptor` da entrada.
  A entrada antiga continua viva por `Arc` até o último `unlock`; o fd antigo não é fechado no meio
  de um frame.
- A atualização é enviada com `ImageUpdate::UpdateImage(..., Some(epoch))`.
- Antes do update, o painter chama `delay_new_frame_for_canvas(pipeline, epoch, [image_key])`.
  Assim, a geração do frame espera a imagem marcada com aquela época, como o canvas já faz.
- O embedder só aplica a atualização quando a display list corrente tem época `>= epoch`.
  **Contrato do C3:** nenhum frame apresenta uma imagem marcada com época `E` sob uma display list
  anterior a `E`.
- A época não promete atomicidade entre uma mutação DOM arbitrária e um commit Wayland. Ela promete
  **ordem**: o cliente nunca aparece “no futuro” em relação ao DOM que o posiciona. Essa distinção
  é deliberada e mantém o patch pequeno.

Mudança de tamanho do buffer fica **fora** do C3. O cliente de teste usa tamanho fixo; um buffer de
tamanho diferente é recusado com log e mantém o último frame válido. Redimensionamento exige
reflow e um teste próprio, que não é necessário para provar o mecanismo.

### 3.4 Input e foco do `<img>` até o cliente

O caminho proposto usa o hit-test que o Servo já faz para eventos DOM:

1. o embedder entrega o evento de ponteiro ao Servo como hoje (`WebView::notify_input_event`);
2. o `Document` faz o hit-test e, se o alvo for um `<img>` cuja URL é uma imagem externa,
   acrescenta ao resultado do evento:
   - a URL opaca;
   - `point_in_image`, normalizado em `[0,1]` (calculado com `point_in_target` e o tamanho do
     retângulo de `object-fit`);
   - o tamanho do alvo em CSS px;
3. o embedder recebe esse resultado no callback de evento tratado e, se o evento não foi
   `preventDefault`, encaminha ao cliente:
   - `client_x = point_in_image.x * buffer_width`;
   - `client_y = point_in_image.y * buffer_height`;
4. o ponteiro do Smithay é movido com esse ponto já em coordenadas da superfície do cliente e
   `focus = Some((wl_surface, (0,0)))`. O Smithay subtrai a origem; com origem zero, o cliente
   recebe exatamente o ponto mapeado. Isso funciona sob `rotate`/`scale` porque o ponto local já
   veio inverso-projetado pelo layout, e não porque o compositor refez a matriz.
5. no `button` down sobre a imagem, o teclado do Smithay recebe foco da superfície do cliente.
   Clique fora da imagem remove o foco do cliente e devolve o teclado ao DOM.
6. enquanto um botão estiver pressionado, o cliente tem grab implícito: o ponteiro continua indo
   para ele mesmo fora do retângulo, usando o último mapeamento conhecido. Isso evita perder o
   arrasto e é o comportamento esperado de um cliente real.
7. hover sem botão pressionado pode continuar passando pelo Servo a cada movimento. O custo é
   medido; se necessário, o C3 coalesce movimentos e só mantém o último ponto pendente.

Limitações declaradas do C3:

- o DOM ainda vê o evento que acerta o `<img>`; a página pode chamar `preventDefault` para vencer
  o cliente. Isso é uma política aceitável no spike, mas precisa ser revista antes de produto.
- não há seleção de texto, IME, toque, DnD ou cursor temático no C3.
- a página de teste usa `draggable="false"` no `<img>` e não registra handlers que bloqueiem o
  evento.

### 3.5 Frame callbacks, release e pacing

O C3 liga o ciclo do cliente ao paint do Servo, não ao commit:

- os `frame_callbacks` são drenados no commit para uma fila;
- depois de `WebView::paint()` + `RenderingContext::present()`, o servidor chama `done(time)` em
  cada callback pendente;
- o `wl_buffer.release` é emitido quando o handle de textura é destruído no `unlock`;
- se não houve paint, os callbacks não são disparados; o cliente fica limitado naturalmente.

Isso evita o erro clássico de responder ao commit e deixar o cliente produzir frames que o Servo
ainda não consegue mostrar. A taxa de callbacks e a taxa de paint entram na medição.

## 4. Mudanças de motor propostas (patch pequeno)

| # | Arquivo/área | Mudança | Por que é necessária |
| --- | --- | --- | --- |
| 1 | `components/shared/paint/embedder_image.rs` | `set_embedder_image_buffer` com troca de buffer/descritor e época; update com `Some(epoch)` | O C2 só invalida o mesmo buffer; cliente real troca buffers. |
| 2 | `components/servo/webview.rs` | getter público de época e método público de substituição de buffer | Sem isso o embedder não consegue marcar o commit. |
| 3 | `components/paint/painter.rs` / `paint.rs` | enfileirar update por época e chamar `delay_new_frame_for_canvas` | Reutiliza o mecanismo de espera do canvas. |
| 4 | `components/layout/display_list/hit_test.rs` | `visit_image` no `HitTest` e braço `Fragment::Image` | Hoje imagem não é atingível pelo hit-test de layout. |
| 5 | `components/shared/layout/lib.rs` | `HitTestResultItem` com tamanho do alvo e URL externa opcional | Permite normalizar o ponto e identificar a imagem sem uma segunda travessia. |
| 6 | `components/script/dom/document/document_event_handler.rs` + `shared/embedder/input_events.rs` | resultado do evento com `EmbedderImageHit { url, point_in_image, target_size }` | Entrega o alvo e o ponto ao embedder sem inventar uma API de hit-test síncrona. |

O C2 permanece a base. Nenhuma dessas mudanças exige `DisplayListBuilder` público, `webrender::Renderer`
exposto ao embedder, fork do WebRender, hole-punch ou readback por frame.

### 4.1 Por que não usar o hit-test do WebRender como identidade

O `HitTestResultItem` do WebRender 0.70 devolve `pipeline`, `tag`, `animation_id` e
`point_in_viewport`, mas **não** devolve um retângulo local nem o ponto no espaço do item. O
`point_in_viewport` é do viewport do pipeline, não da imagem. Usar isso como coordenada do cliente
funcionaria só sem transformação, e falharia justamente no `rotate` que o C2 já demonstra. Por isso
o C3 usa o hit-test de layout, que já inverso-projeta a transformação e já tem o retângulo de
`object-fit`.

## 5. Critérios de GO/NO-GO do C3

### GO técnico — todos obrigatórios

1. Um cliente Wayland em **outro processo** tem seu DMA-BUF exibido dentro de um `<img>` comum.
2. O screenshot mostra o conteúdo do cliente com `rotate`, `drop-shadow` e `mix-blend-mode`
   aplicados pelo Servo/WebRender, sem buraco e sem textura desenhada pela página.
3. O cliente atualiza o conteúdo e o frame seguinte muda **sem mutação de DOM e sem relayout**.
4. Pelo menos 3 buffers do cliente são reciclados sem travar; o `release` só chega depois do
   `unlock` do WebRender; o número de fds abertos fica estável em 1.000 commits.
5. Ponteiro: movimento e botão chegam ao cliente com coordenada dentro de ±1 px do esperado nos
   cantos e no centro, inclusive sob `rotate`/`scale` e com `object-fit: contain`.
6. Teclado/foco: clique na imagem dá foco ao cliente; teclas vão para ele; clique fora devolve o
   foco ao DOM; grab implícito mantém o arrasto fora da imagem.
7. Épocas: o log de frames mostra `image_epoch <= display_list_epoch` em todos os frames pintados;
   um update atrasado não aparece em display list antiga.
8. Frame callbacks: a taxa acompanha o paint, não o commit; não há crescimento ilimitado de
   callbacks pendentes e o cliente não gira em busy-loop.
9. Buffers inválidos (formato não anunciado, dois planos, tamanho absurdo, stride inválido,
   transform não-normal, escala diferente de 1) são recusados sem pânico, sem write fora do
   buffer e sem derrubar o frame anterior.
10. O teste GPU roda com `VIEWPORT_REQUIRE_GPU=1` e termina com **0 skipped/0 ignored**; `scripts/check.sh`
    e o clippy isolado do `spike-servo` passam; logs e screenshots vão para `evidence/`.
11. A medição de latência foi executada e registrada com p50/p95/máximo, taxa de eventos, taxa de
    frames e contagem de eventos coalescidos/perdidos.

### GO de produto — separado do GO técnico

O C3 só autoriza avançar para produto se, além do GO técnico:

- p95 de `input → pixels no frame do Servo` for **≤ 3 frames a 60 Hz (~50 ms)** em build release,
  ou o desvio for explicado e aceito explicitamente pelo dono;
- p95 de `commit do cliente → paint` for **≤ 1 frame** no mesmo cenário;
- não houver crescimento de memória/fds no teste de 60 s.

Se o mecanismo funcionar mas a latência não passar, o resultado é **GO técnico com NO-GO de
produto**: o C3 para, reporta os números e não avança para SDK/React. Não se maquia o número com
readback, `glFinish` escondido ou diminuindo a resolução sem declarar.

### NO-GO do C3

- exigir readback de pixels no caminho de apresentação;
- exigir hole-punch ou um compositor paralelo para “resolver” o input;
- exigir fork profundo de Servo/WebRender ou mudança de arquitetura do event loop;
- não conseguir liberar buffers sem travar o cliente;
- não conseguir ordem de época sem redesenhar o sistema de rendering;
- o hit-test não conseguir mapear o ponto sob as transformações CSS que o C2 já suporta;
- o cliente real só funcionar com um formato multi-plano/YUV que o C2 não aceita, sem fallback
  documentado.

## 6. Fora do C3

- SDK, React, ROADMAP, contrato de produto ou API “amigável para júnior”;
- benchmark completo contra Chromium, meta de RSS ou comparação de FPS;
- Vulkan, WebGPU, múltiplos drivers, multi-GPU, DRM/KMS/TTY real;
- multi-plano, YUV/NV12, modifiers exóticos, sync explícito por syncobj;
- redimensionamento do cliente, `buffer_scale != 1`, `buffer_transform != Normal`, Y-invert;
- `wl_shm`, subsuperfícies, popups, fullscreen, maximize, drag-and-drop, clipboard, IME, toque,
  cursor temático;
- damage parcial; todo update continua `DirtyRect::All`;
- múltiplas janelas/clientes no mesmo `<img>`;
- submissão upstream do C2 ou do C3.

## 7. Riscos e mitigação

| Risco | Probabilidade | Mitigação no C3 |
| --- | --- | --- |
| O C2 não foi desenhado para trocar buffers. | Alta | `set_embedder_image_buffer` com `Arc` e teste de 3 buffers; sem liberar o buffer antigo antes do `unlock`. |
| Ordem GPU entre processos (cliente escreve, Servo amostra). | Média/alta | O produtor do teste faz `glFinish`/fence antes do commit; o consumidor não faz readback. Se houver corrupção, o C3 para e reporta; sync explícito fica para um passo próprio. |
| Input sob transformação CSS. | Média | Hit-test de layout com ponto inverso-projetado; teste nos cantos/centro com `rotate`/`scale`. |
| Latência do round-trip de hit-test no hover. | Média | Coalescer movimentos, manter só o último ponto, medir p95; após botão down, grab implícito sem round-trip. |
| Starvation de frames por falta de `release`. | Média | Release no `unlock`; cliente com 2–3 buffers; contador de frames pendentes e timeout no teste. |
| Formato/modifier do cliente não bate com o EGL do Servo. | Média | Anunciar somente o que o import do C2 aceita; recusar o resto; usar `weston-simple-dmabuf-egl` como contraprova. |
| Frame callbacks cedo demais ou tarde demais. | Média | Disparar depois de `paint` + `present`; medir taxa; não disparar no commit. |
| Escopo crescer para “compositor completo”. | Alta | Lista de exclusões da seção 6; qualquer necessidade nova volta para o dono antes de código. |
| Vazamento de fd/memória. | Média | Contagem de fds, `Drop` do handle, teste de 1.000 commits e encerramento do cliente. |

## 8. Plano de execução, somente após aprovação

1. Criar branch `spike/C3` e worktree separado; `vendor/viewport/` intocado.
2. Implementar o servidor Wayland mínimo e o cliente controlado, sem Servo, e provar commit +
   dmabuf + seat isoladamente.
3. Aplicar o patch pequeno de motor (buffer/época/hit-test) no staging do C2; gerar
   `docs/spec/patches/0002-c3-...patch`.
4. Ligar o buffer do cliente ao `<img>` e capturar o primeiro screenshot com CSS.
5. Ligar input/foco e o mapeamento de coordenadas; rodar os testes de canto/centro/grab.
6. Ligar épocas e frame callbacks; instrumentar `(display_list_epoch, image_epoch)`.
7. Rodar a medição de latência, a compatibilidade com `weston-simple-dmabuf-egl`, `check.sh`,
   clippy e o teste GPU obrigatório.
8. Registrar tudo no `JOURNAL.md` e entregar o relatório leigo com GO/NO-GO e recomendação.

Tempo estimado do agente: **2 a 4 dias** de trabalho, com risco concentrado em sync de GPU e
latência de input. Nenhuma etapa autoriza SDK, React ou submissão upstream.

## 9. Decisão pedida ao dono

**Recomendação:** aprovar o C3 **como proposta e como escopo delimitado**, mantendo a regra de que
qualquer expansão volta para revisão. O C3 é o teste honesto que falta: cliente real, input real,
época real e número de latência real — sem fingir que o C2 já era o produto.

Se aprovado, o próximo passo é implementar o C3 sozinho, dentro deste perímetro, e voltar com
evidência e GO/NO-GO. Se rejeitado, o caminho alternativo é registrar o NO-GO e reavaliar com o
dono entre WPE fork e contribuição upstream, sem iniciar código.

## 10. Referências verificadas

- C2: `docs/spec/API-PROPOSAL.md`, `docs/spec/patches/0001-embedder-image-c2.patch`,
  `JOURNAL.md` (GO-C2), `evidence/c2-*.txt` e `evidence/c2-*.png`.
- Servo fixado: `components/shared/paint/embedder_image.rs`,
  `components/shared/paint/lib.rs` (`ImageUpdate`), `components/paint/painter.rs` (`FrameDelayer`),
  `components/script/dom/document/document.rs` (`current_rendering_epoch`),
  `components/layout/fragment_tree/fragment.rs` (`ImageFragment`),
  `components/layout/display_list/hit_test.rs`,
  `components/layout/display_list/paint_traversal.rs`,
  `components/shared/layout/lib.rs` (`HitTestResultItem`).
- Smithay 0.7.0: `CompositorHandler::commit`, `DmabufHandler::dmabuf_imported`,
  `DmabufState`/`DmabufFeedbackBuilder`, `SeatState`, `PointerHandle::motion`,
  `KeyboardHandle::set_focus`, `SurfaceAttributes::frame_callbacks`, `get_dmabuf`.
