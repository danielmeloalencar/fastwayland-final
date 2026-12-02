# AGENTS.md — leia isto primeiro (humanos e agentes de IA)

## O que é
Um **framework para construir desktops Wayland em que janelas nativas são elementos web de
verdade**: toda a plataforma web (CSS, filtros, blend, máscaras, animações, transforms) funciona
sobre a janela, sem nada engessado. Base **Rust**: **Smithay** (frontend Wayland) + **Servo /
WebRender** (plataforma web + renderer GPU que compõe a janela como item da cena). Alvo: mais
leve que Chromium. O diferencial de produto é um **SDK amigável para júnior** por cima.
**Fase atual: SPIKE** — provar o núcleo antes de qualquer compromisso de produto.

## Princípios inegociáveis
1. **Sem hole-punch.** Desenhar a janela em Rust com um buraco para o conteúdo é a gambiarra que
   rejeitamos. A janela é um elemento composto pelo motor, com CSS completo. Este é o alvo.
2. **O alvo é o modelo de capacidade**, não um truque 3D específico: "tudo da web funciona na
   janela, como no domicile". 3D é consequência, não meta.
3. **Sem fork profundo de motor como plano A.** A tese é que WebRender/Servo já compõem imagens
   externas com CSS; o trabalho é integração de embedder + patches pequenos upstream. Se um degrau
   exigir fork grande, **parar e reavaliar com evidência**, não por frustração.
4. **Leve e Rust.** Não Chromium/pesado. Memória é um valor central.
5. **Mecanismo no Rust/motor, política na web.** Não é um compositor escrito em JavaScript.
6. **Evidência antes de compromisso.** Cada degrau do spike tem go/no-go medido.

## Fase atual: SPIKE
- `SPIKE.md` é o plano: escada **A → B → C → D**, go/no-go por degrau.
- **Não** construir SDK/ROADMAP/produto completo antes do GO final do spike.
- **GO** ⇒ criar ROADMAP + contrato de produto. **NO-GO** ⇒ registrar e reavaliar o caminho
  (WPE fork / contribuição upstream) **com o usuário**, em linguagem leiga.

## Operação: o agente faz, o usuário decide
O usuário é **LEIGO e dono do produto** — não o operador. O agente é o operador técnico.
- O agente faz **SOZINHO**: clonar/buildar/rodar, ler a fonte para achar nomes/assinaturas REAIS
  de API, escrever código e testes, capturar screenshots, medir latência/RSS, escrever JOURNAL,
  corrigir erros, instalar deps de user-space, e tomar decisões técnicas dentro dos critérios de
  go/no-go do spike.
- O agente **NUNCA** pede ao usuário para: rodar cargo/build, ler Rust, achar nome de API, debugar,
  interpretar stack trace, ou escolher abordagem técnica.
- O agente só escala o que **EXIGE humano**, sempre em linguagem leiga + recomendação: sudo/root
  (pacote de sistema), hardware físico (GPU/TTY/plugar monitor), gosto subjetivo ("qual visual você
  prefere?"), decisão de produto/estratégia (pivot, nome, escopo), segredos, ou algo destrutivo/
  irreversível. Ao pedir sudo, dar **UM comando claro** com o porquê — não uma sessão de debug.
- Toda entrega ao usuário segue o template abaixo. Evidência (screenshot/número) é **produzida pelo
  agente**, nunca solicitada ao usuário.

## Relatório ao usuário (template obrigatório, linguagem leiga)
1. **O que tentei:** (1 frase, sem jargão)
2. **O que consegui provar:** (resultado + screenshot/evidência que o agente anexa)
3. **O que isso significa pro sonho:** (1-2 frases leigas)
4. **Deu certo?** (GO / NO-GO deste degrau, em linguagem clara)
5. **Preciso de você pra algo?** (só se exige humano; com recomendação e o comando exato se for sudo)
6. **Próximo passo que vou fazer sozinho:** (o que o agente fará a seguir)

## Fontes permitidas
- Este repositório; **fonte e docs upstream de Servo, WebRender e Smithay** nas versões pinadas;
  especificações wayland / wayland-protocols / freedesktop.
- **Confirmar nomes/assinaturas de API na fonte da versão pinada — nunca chutar.** Os nomes citados
  em SPIKE.md são o formato do mecanismo, não a verdade da API.
- O domicile pode ser lido como **referência conceitual** de arquitetura (MIT), mas o caminho deste
  projeto é Servo/WebRender, não copiar o fork de Chromium dele.

## Ordem de leitura (obrigatória)
1. `SPIKE.md` → plano, degrau atual, critérios de go/no-go.
2. `JOURNAL.md` → últimas entradas e evidências.
3. `AGENTS.md` → este contrato.
4. Fonte upstream relevante ao degrau em curso.

## Protocolo de sessão (leve, fase spike)
1. Pegar o **degrau atual** do SPIKE.md (A antes de B, etc.).
2. Branch `spike/<degrau>`; commits claros.
3. Fazer tudo sozinho: build, run, código, testes, screenshot, medição.
4. Registrar no JOURNAL: versões pinadas, nomes REAIS da API encontrados, dificuldades, tempo,
   **GO/NO-GO do degrau com evidência**.
5. Entregar ao usuário o **relatório leigo** (template) + recomendação.
6. **Só avançar de degrau com GO.** NO-GO ⇒ parar, reportar em linguagem leiga e recomendar caminho.
Trabalho novo descoberto vai para o SPIKE.md (ou ROADMAP pós-GO), nunca para TODOs soltos.

## Regras de engenharia
- Rust workspace; `Cargo.lock` versionado; smithay / webrender / servo **pinados**; upgrade só por
  tarefa dedicada.
- Logs com `tracing`; sem `unwrap/expect` em runtime; `unsafe` só com `// SAFETY:`.
- Tipos confirmados na fonte upstream; sem schema paralelo que duplique o que o motor já define.
- `scripts/check.sh` (fmt + clippy + build + test) verde. Bootstrap de deps é responsabilidade do agente.
- Código de spike pode ser descartável, mas **evidência é obrigatória** (screenshot/medição no JOURNAL).
- Patches pequenos em Servo/WebRender para expor hooks de embedder são aceitáveis e desejáveis
  (contribuir upstream); fork profundo não é plano A.

## Segurança de hardware
- O spike usa backend **winit (aninhado)** — baixo risco. DRM/KMS/TTY real só depois do GO, com SSH
  de outra máquina ou atalho de emergência + watchdog. Nunca testar backend real sem saída de emergência.

## Estrutura
```
crates/
  spike-webrender/    # Degrau A: ExternalImageHandler + display list + render
  spike-compositor/   # Degrau B: Smithay winit + cliente xdg-shell + import dmabuf
  spike-servo/        # Degrau C: embed libservo + janela como elemento canvas/surface
SPIKE.md  JOURNAL.md  AGENTS.md  Cargo.toml  scripts/
```