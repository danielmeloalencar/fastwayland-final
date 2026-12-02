# SPIKE — janela nativa como elemento web real (Servo/WebRender + Smithay)

## Tese
WebRender compõe imagens externas com CSS completo (transform/filtro/blend/clip) — mecanismo
já existente (ExternalImageHandler). Servo envia canvas ao WebRender como imagem externa.
Hipótese: alimentar o buffer de um cliente Wayland como imagem externa (via canvas/surface do
embedder) dá "janela = elemento com CSS completo" com pouco/nenhum fork profundo de motor.

## Go/No-Go final (fim da semana)
GO se: UMA janela nativa real aparece como elemento composto pelo WebRender, com rotate +
drop-shadow + mix-blend-mode aplicados por CSS, SEM buraco, com input roteado ao cliente,
e a latência de arrasto for aceitável (≤ ~3 frames). Medir RSS vs Chromium.
NO-GO / pivot se: import de buffer/GL-sharing intratável, ou Servo não expõe backing de
canvas/surface sem fork grande, ou a plataforma web do Servo não roda nem a shell simples.

## Escada (cada degrau tem seu próprio go/no-go)

### Degrau A — WebRender puro prova o núcleo (horas, ~dia 1)
- Rodar os examples do crate `webrender` / ferramenta `wrench`.
- Display list com UMA imagem externa (textura dummy) + spatial node com rotação
  (PropertyBinding<LayoutTransform>) + filtro (drop-shadow) + mix-blend-mode.
- Renderizar numa janela winit/GL.
- GO-A: a imagem aparece rotacionada/filtrada/composta pelo WebRender. Prova que o renderer
  faz o que o sonho precisa. Se falhar aqui, o caminho inteiro cai — saber em horas.
- Verificar na fonte (versão pinada): webrender_api::{ExternalImageHandler, ExternalImageData,
  ExternalImageId, ExternalImageSource, DisplayListBuilder, PropertyBinding, LayoutTransform,
  ImageRendering, AlphaType}. Confirmar nomes/assinaturas na versão real.

### Degrau B — buffer Wayland real como imagem externa (~dias 2-3)
- Smithay backend winit: aceitar 1 cliente xdg-shell, pegar buffer (dmabuf via linux-dmabuf
  ou wl_shm).
- Importar dmabuf como textura GL (EGL_EXT_image_dma_buf_import / EGLImage) ou upload wl_shm.
- Implementar ExternalImageHandler.lock/unlock fornecendo essa textura ao WebRender.
- Contexto GL: compartilhar entre Smithay GlesRenderer e WebRender (mesmo contexto ou texturas
  compartilhadas via EGLImage). ESTE é o ponto fiddly — resolver cedo.
- Damage: cliente commitou → atualizar imagem externa → re-render.
- GO-B: janela de um app real (ex.: gnome-text-editor) renderizada como item WebRender com
  transform, sem buraco.

### Degrau C — authoring web via Servo (~dias 3-5)
- Embedar libservo; criar WebView com uma página HTML simples (sem React ainda — evitar ruído
  de compat de DOM).
- Fazer a janela nativa aparecer como elemento: caminho preferido = <canvas> cujo backing é o
  buffer do cliente (reusa o pipeline canvas→imagem externa do Servo). CSS aplica no canvas.
- VERIFICAR na fonte do Servo (commit pinado): components/canvas, components/gfx, API de
  embedder (libservo, WebView/Window). O embedder controla o backing do canvas? Se sim, é
  integração; se não, avaliar patch pequeno upstream vs elemento custom.
- Input: hit-test do Servo no canvas → traduzir ponteiro/teclado em eventos Wayland ao cliente
  via seat do Smithay. Foco idem.
- GO-C: CSS de verdade (rotate/filter/blend/animation) aplicado à janela nativa via página web.

### Degrau D — medir e decidir (~dia 6-7)
- Latência de arrasto (frames), RSS vs Chromium, gaps da plataforma web (tentar um componente
  React simples; anotar APIs DOM faltantes).
- Registrar tudo no JOURNAL. Decisão GO/NO-GO com evidência.

## O que JÁ existe vs o que é trabalho
- JÁ existe: WebRender external image + transform/filtro/blend; Servo canvas→external image;
  Smithay frontend/buffers/input.
- Trabalho de embedder (sem fork): ponte buffer→imagem externa; sharing de contexto GL;
  roteamento de input canvas→cliente; driver de damage/frames.
- POSSÍVEL patch pequeno upstream: expor controle de backing de canvas/surface no Servo.
- RISCO (não é fork): maturidade da plataforma web do Servo para a shell e para <webview>.

## Riscos honestos
- Build/toolchain do Servo é pesado; pode comer tempo. Por isso Degrau A usa WebRender puro.
- Sharing de contexto GL Smithay↔WebRender↔Servo é o ponto técnico mais chato.
- Servo pode não rodar React plenamente; testar HTML puro primeiro.
- Latência: passe extra de composição; medir, não assumir.
- WebRender é GL; conferir compat com GlesRenderer do Smithay.

## Regra
Sem fork profundo de motor como plano A. Se um degrau exigir fork grande, parar e reavaliar
(WPE fork ou contribuição upstream) com evidência, não por frustração.


## Operação: o agente faz, o usuário decide
O usuário é LEIGO e dono do produto — não o operador. O agente é o operador técnico.
- O agente faz SOZINHO: clonar/buildar/rodar, ler a fonte para achar nomes/assinaturas REAIS de
  API, escrever código e testes, capturar screenshots, medir latência/RSS, escrever JOURNAL/STATUS,
  corrigir erros, instalar deps de user-space, e tomar decisões técnicas dentro dos critérios de
  go/no-go do spike.
- O agente NUNCA pede ao usuário para: rodar cargo/build, ler Rust, achar nome de API, debugar,
  interpretar stack trace, ou escolher abordagem técnica.
- O agente só escala o que EXIGE humano, sempre em linguagem leiga + recomendação: sudo/root
  (pacote de sistema), hardware físico (GPU/TTY/plugar monitor), gosto subjetivo ("qual visual
  você prefere?"), decisão de produto/estratégia (pivot, nome, escopo), segredos, ou algo
  destrutivo/irreversível. Ao pedir sudo, dar UM comando claro com o porquê — não uma sessão de debug.
- Toda entrega ao usuário segue o template de relatório leigo. Evidência (screenshot/número) é
  produzida pelo agente, nunca solicitada ao usuário.

## Relatório ao usuário (template obrigatório, linguagem leiga)
1. O que tentei: (1 frase, sem jargão)
2. O que consegui provar: (resultado + screenshot/evidência que o agente anexa)
3. O que isso significa pro sonho: (1-2 frases leigas)
4. Deu certo? (GO / NO-GO deste degrau, em linguagem clara)
5. Preciso de você pra algo? (só se exige humano; com recomendação e o comando exato se for sudo)
6. Próximo passo que vou fazer sozinho: (o que o agente fará a seguir)