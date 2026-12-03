// SPDX-License-Identifier: MIT

//! Degrau C2: um DMA-BUF real como fonte de um `<img>`, com CSS completo.
//!
//! O binário `c2_embedder_image` faz o trabalho; este teste valida a evidência:
//! os pixels compostos mudam quando o buffer muda, o resto da página não muda,
//! e nenhum relayout acontece na janela do update de recurso.
//!
//! O harness liga `DiagnosticsLoggingOption::RelayoutEvent` nas opções do
//! `Servo`, então cada relayout do motor imprime `**** Reflow(...)`. O marcador
//! `C2 PHASE=UPDATE` delimita a janela em que o embedder só mandou um
//! `ImageUpdate` de recurso — qualquer Reflow dentro dessa janela falha o teste.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(180);

#[test]
fn c2_dmabuf_is_an_img_with_full_css_and_updates_without_reflow() {
    if !Path::new("/dev/dri/renderD128").exists() {
        let required = std::env::var("VIEWPORT_REQUIRE_GPU").is_ok_and(|value| value == "1");
        assert!(
            !required,
            "VIEWPORT_REQUIRE_GPU=1 but there is no /dev/dri/renderD128"
        );
        eprintln!("no /dev/dri/renderD128; skipping");
        return;
    }

    let output = run_c2();
    println!("{output}");

    let metrics = metrics(&output);
    let (load_reflows, update_reflows, close_reflows) = reflows(&output);

    assert!(
        load_reflows > 0,
        "loading the page produced no relayout, so the relayout counter proves nothing"
    );
    assert_eq!(
        update_reflows, 0,
        "a resource-only update caused a relayout; C2 requires zero"
    );

    assert!(
        metric(&metrics, "img_changed")
            .parse::<usize>()
            .unwrap_or(0)
            >= 500,
        "fewer than 500 pixels inside the <img> changed after the DMA-BUF was redrawn"
    );
    assert_eq!(
        metric(&metrics, "static_changed"),
        "0",
        "the static region of the page moved during the update"
    );
    assert!(
        metric(&metrics, "img_painted")
            .parse::<usize>()
            .unwrap_or(0)
            >= 2000,
        "the <img> region is mostly empty: the DMA-BUF was not composited"
    );
    assert_eq!(
        metric(&metrics, "corner_is_page_background"),
        "true",
        "the corner of the <img> box is not the page background: transform/clip-path not applied"
    );
    assert_eq!(
        metric(&metrics, "composited_differs_from_source"),
        "true",
        "the composited pixel equals the source pixel: filter/blend was not applied"
    );
    assert_eq!(
        metric(&metrics, "natural_width"),
        "320",
        "intrinsic size did not reach layout"
    );
    assert_eq!(
        metric(&metrics, "invalid_update_refused"),
        "true",
        "an update for an unknown embedder image id was accepted"
    );
    assert_eq!(
        metric(&metrics, "invalid_delete_refused"),
        "true",
        "a delete for an unknown embedder image id was accepted"
    );
    assert_eq!(metric(&metrics, "natural_width_after_update"), "320");
    assert_eq!(
        metric(&metrics, "cors_anonymous"),
        "320",
        "the external <img> did not resolve under crossorigin=anonymous"
    );
    assert_eq!(
        metric(&metrics, "cors_mode"),
        "anonymous",
        "the crossorigin attribute was not applied to the external <img>"
    );
    assert!(
        metric(&metrics, "css_transform").contains("matrix"),
        "the CSS transform was not computed on the <img>: {}",
        metric(&metrics, "css_transform")
    );
    let filter = metric(&metrics, "css_filter");
    assert!(
        filter.contains("hue-rotate") && filter.contains("drop-shadow"),
        "the CSS filter was not computed on the <img>: {filter}"
    );
    assert_eq!(
        metric(&metrics, "css_mix_blend_mode"),
        "difference",
        "the CSS mix-blend-mode was not computed on the <img>"
    );
    assert!(
        metric(&metrics, "css_clip_path").contains("inset"),
        "the CSS clip-path was not computed on the <img>: {}",
        metric(&metrics, "css_clip_path")
    );
    let opacity = metric(&metrics, "css_opacity")
        .parse::<f64>()
        .expect("css_opacity is not a number");
    assert!(
        (opacity - 0.85).abs() < 0.01,
        "the CSS opacity was not computed on the <img>: {opacity}"
    );
    assert_eq!(
        metric(&metrics, "src_stable"),
        "true",
        "the DOM changed during the update"
    );

    assert!(
        output.contains("C2 RESULT ok=1"),
        "the harness did not reach its final success line"
    );
    // Uma referência: depois de apagar o recurso o motor pode refazer o layout,
    // e é justamente por isso que essa fase fica fora da janela medida.
    assert!(
        close_reflows <= load_reflows + 32,
        "unexpected relayout storm after deletion"
    );
}

/// Executa o binário e devolve tudo o que ele imprimiu, sem deixar de matá-lo
/// se ele travar.
fn run_c2() -> String {
    let binary = env!("CARGO_BIN_EXE_c2_embedder_image");
    let mut child = Command::new(binary)
        .env("RUST_LOG", "warn")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn the C2 harness");

    let stdout = child.stdout.take().expect("stdout was piped");
    let stderr = child.stderr.take().expect("stderr was piped");
    let stdout_reader = std::thread::spawn(move || read_to_string(stdout));
    let stderr_reader = std::thread::spawn(move || read_to_string(stderr));

    let status = wait_with_timeout(&mut child);
    let output = format!(
        "{}\n[stderr]\n{}",
        stdout_reader.join().expect("stdout reader panicked"),
        stderr_reader.join().expect("stderr reader panicked")
    );
    assert!(
        status.success(),
        "C2 harness failed with {status}:\n{output}"
    );
    output
}

fn wait_with_timeout(child: &mut Child) -> ExitStatus {
    let started = Instant::now();
    loop {
        match child.try_wait().expect("could not poll the C2 harness") {
            Some(status) => return status,
            None if started.elapsed() > TIMEOUT => {
                let _ = child.kill();
                panic!("C2 harness did not finish within {TIMEOUT:?}");
            }
            None => std::thread::sleep(Duration::from_millis(100)),
        }
    }
}

fn read_to_string(reader: impl Read) -> String {
    BufReader::new(reader)
        .lines()
        .map_while(Result::ok)
        .collect::<Vec<_>>()
        .join("\n")
}

fn metrics(output: &str) -> HashMap<String, String> {
    output
        .lines()
        .filter_map(|line| line.strip_prefix("C2 METRIC "))
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key.to_owned(), value.trim().to_owned()))
        .collect()
}

fn metric<'a>(metrics: &'a HashMap<String, String>, key: &str) -> &'a str {
    metrics
        .get(key)
        .map(String::as_str)
        .unwrap_or_else(|| panic!("C2 METRIC {key} is missing"))
}

/// Conta relayouts em cada fase: antes do update, durante o update e ao fechar.
fn reflows(output: &str) -> (usize, usize, usize) {
    let mut phase = 0;
    let mut counts = (0, 0, 0);
    for line in output.lines() {
        match line {
            "C2 PHASE=UPDATE" => phase = 1,
            "C2 PHASE=CLOSE" => phase = 2,
            _ => {}
        }
        if line.starts_with("**** Reflow(") {
            match phase {
                0 => counts.0 += 1,
                1 => counts.1 += 1,
                _ => counts.2 += 1,
            }
        }
    }
    counts
}
