# Degrau A — imagem externa no WebRender

Demonstração sem fork do motor: uma textura RGBA criada pelo embedder é entregue ao
WebRender por `ExternalImageHandler` e colocada numa display list com rotação de 15°,
`drop-shadow` e `mix-blend-mode: multiply`.

```sh
cargo run -p spike-webrender
```

A janela aninhada usa X11 por compatibilidade do winit 0.26 com o compositor Wayland atual.
O framebuffer é capturado pelo próprio programa em `evidence/degrau-a.png`, e o processo termina.
Para deixar a janela aberta após a captura:

```sh
cargo run -p spike-webrender -- --stay
```

O caminho da evidência pode ser alterado com `--screenshot CAMINHO.png`.
