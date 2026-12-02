# Origem dos arquivos de referência

- Projeto: **Viewport**, de Sean Behan e contribuidores (`codebam/viewport`).
- Repositório: https://github.com/codebam/viewport
- Commit completo: `9114461f313ff38d9525b8f4e839f9e704497c6b` (atalho `9114461f`).
- Licença dos dois arquivos e do crate `viewport-web`: **MIT**. O texto integral e o aviso de copyright estão em `LICENSE`; cada arquivo também traz `SPDX-License-Identifier: MIT`.
- Recuperados sem alterações com `git show <commit>:<caminho>`:

| Arquivo local | Caminho no commit |
| --- | --- |
| `dmabuf.rs` | `crates/viewport-web/src/dmabuf.rs` |
| `servo-spike-main.rs` | `crates/viewport-shell-servo/src/main.rs` |

A adaptação usada nos testes fica em `crates/spike-compositor/src/dmabuf.rs`; estes originais permanecem como referência e atribuição. O manifesto do projeto nesse commit fixa Servo em `0a5c50e52a65a13017290bc843afafe3758fd0ac`.
