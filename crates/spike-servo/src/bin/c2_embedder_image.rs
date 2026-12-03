// SPDX-License-Identifier: MIT

//! Degrau C2: um DMA-BUF de verdade, produzido fora do motor, usado como
//! `<img>` dentro do Servo.
//!
//! O buffer é alocado e desenhado por um "aplicativo" num EGL display
//! separado. O Servo recebe apenas o fd e os inteiros que descrevem o buffer,
//! e compõe esse conteúdo com CSS de verdade: `transform`, `filter`
//! (hue-rotate + drop-shadow), `mix-blend-mode`, `clip-path` e `opacity`.
//! Depois mudamos o conteúdo do buffer e mandamos apenas um update de recurso,
//! sem tocar no DOM.
//!
//! Saída para o teste ler:
//! - `C2 PHASE=LOAD|UPDATE|CLOSE`, que delimitam a janela onde o teste conta
//!   relayouts (`SERVO_DIAGNOSTICS=relayout-event` imprime `**** Reflow(...)`).
//! - `C2 METRIC ...`, com as contagens de pixels e as medidas da composição.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use anyhow::{anyhow, Context as _, Result};
use dpi::PhysicalSize;
use glow::HasContext as _;
use image::RgbaImage;
use servo::{
    ConsoleLogLevel, DeviceIntPoint, DeviceIntRect, EmbedderImageBuffer, EventLoopWaker, JSValue,
    LoadStatus, RenderingContext as _, Servo, ServoBuilder, ServoUrl, WebView, WebViewBuilder,
    WebViewDelegate,
};
use spike_compositor::dmabuf::{Dmabuf, Framebuffer, Gpu};
use spike_servo::rendering_context::DmabufRenderingContext;
use url::Url;

const RENDER_NODE: &str = "/dev/dri/renderD128";
const WIDTH: u32 = 960;
const HEIGHT: u32 = 600;
const SOURCE_WIDTH: u32 = 320;
const SOURCE_HEIGHT: u32 = 240;

/// Onde o `<img>` fica na página, em px CSS a partir do canto superior esquerdo.
const IMG_LEFT: u32 = 200;
const IMG_TOP: u32 = 120;
const IMG_WIDTH: u32 = 320;
const IMG_HEIGHT: u32 = 240;

/// Uma região da página que não pode mudar de lugar: se ela mexe, houve reflow.
const PROBE_LEFT: u32 = 24;
const PROBE_TOP: u32 = 24;
const PROBE_WIDTH: u32 = 200;
const PROBE_HEIGHT: u32 = 28;

/// A tolerância das comparações de pixel, para ruído de antialiasing.
const TOLERANCE: u8 = 8;

/// Onde o bloco amarelo do padrão fica dentro do buffer (originado embaixo,
/// porque é GL quem o desenha).
const BLOCK_LEFT: i32 = 20;
const BLOCK_RIGHT: i32 = 180;

struct Wake(Sender<()>);

impl EventLoopWaker for Wake {
    fn clone_box(&self) -> Box<dyn EventLoopWaker> {
        Box::new(Self(self.0.clone()))
    }

    fn wake(&self) {
        let _ = self.0.send(());
    }
}

#[derive(Default)]
struct Delegate {
    frame_ready: Cell<bool>,
    crashed: Cell<bool>,
}

impl WebViewDelegate for Delegate {
    fn notify_new_frame_ready(&self, _webview: WebView) {
        self.frame_ready.set(true);
    }

    fn show_console_message(&self, _webview: WebView, level: ConsoleLogLevel, message: String) {
        tracing::info!(?level, "page: {message}");
    }

    fn notify_crashed(&self, _webview: WebView, reason: String, backtrace: Option<String>) {
        tracing::error!("Servo crashed: {reason}; {backtrace:?}");
        self.crashed.set(true);
    }
}

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn")),
        )
        .init();
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();

    let evidence = evidence_dir()?;
    println!("C2 PHASE=LOAD");

    // O "aplicativo": um GPU e um contexto EGL que nada têm a ver com o Servo.
    let producer = Gpu::open(RENDER_NODE).context("open producer GPU")?;
    producer.make_current()?;
    let source = producer
        .allocate(SOURCE_WIDTH, SOURCE_HEIGHT)
        .context("allocate producer DMA-BUF")?;
    let source_texture = producer
        .import(&source)
        .context("import producer DMA-BUF")?;
    let source_framebuffer = producer
        .framebuffer(&source_texture)
        .context("producer framebuffer")?;
    draw_pattern(&producer, &source_framebuffer, BLOCK_LEFT)?;

    let (wake_sender, wake_receiver) = mpsc::channel();
    let mut opts = servo::Opts::default();
    // `SERVO_DIAGNOSTICS` is only parsed by `DiagnosticsLogging::new`; the
    // harness passes explicit options so the relayout instrumentation is on
    // in the dev build used for this evidence.
    opts.debug
        .toggle_option(servo::DiagnosticsLoggingOption::RelayoutEvent, true);
    let servo = ServoBuilder::default()
        .opts(opts)
        .event_loop_waker(Box::new(Wake(wake_sender)))
        .build();
    let context = Rc::new(DmabufRenderingContext::new(
        RENDER_NODE,
        PhysicalSize::new(WIDTH, HEIGHT),
    )?);
    let delegate = Rc::new(Delegate::default());
    let webview = WebViewBuilder::new(&servo, context.clone())
        .delegate(delegate.clone())
        .build();
    webview.focus();
    webview.show();

    // The initial about:blank navigation is processed by the constellation
    // asynchronously. Loading before it exists is silently dropped.
    let ready_deadline = Instant::now() + Duration::from_secs(10);
    while webview.url().is_none() {
        servo.spin_event_loop();
        while wake_receiver.try_recv().is_ok() {}
        anyhow::ensure!(
            Instant::now() < ready_deadline,
            "the initial about:blank browsing context never became ready"
        );
    }

    // Register the embedder image asynchronously, then pump the loop until
    // the registration completes (the image key arrives from the Paint thread).
    let registration = webview.register_embedder_image_async(embedder_buffer(&source)?);
    let image_url = loop {
        servo.spin_event_loop();
        while wake_receiver.try_recv().is_ok() {}
        if let Ok(Some(url)) = registration.try_recv() {
            break url;
        }
    };
    // image_url is ServoUrl (not Option) because we break out of the loop with it
    println!("C2 METRIC url={}", image_url.as_str());
    // Um ID que não existe tem de ser recusado, sem pânico nem frame.
    let bogus_url = ServoUrl::parse("viewport-embedder://00000000deadbeef")
        .map_err(|_| anyhow!("could not build the bogus embedder URL"))?;
    println!(
        "C2 METRIC invalid_update_refused={}",
        !webview.update_embedder_image(&bogus_url)
    );
    println!(
        "C2 METRIC invalid_delete_refused={}",
        !webview.delete_embedder_image(&bogus_url)
    );
    let page = write_page(&image_url)?;
    let page_url = Url::from_file_path(&page).map_err(|_| anyhow!("{page:?} is not a path"))?;
    webview.load(page_url.clone());

    wait_until_loaded(
        &servo,
        &webview,
        &context,
        &delegate,
        &wake_receiver,
        page_url.as_str(),
    )?;
    // The first capture only needs the frame that is already on screen; if the
    // page finished without a pending repaint, paint it explicitly.
    webview.paint();
    context.present();
    spin_for(&servo, &webview, &context, &delegate, &wake_receiver, 0.2);

    let natural_before = eval_number(&servo, &webview, &wake_receiver, NATURAL_WIDTH_PROBE)?;
    let cors_width = eval_number(&servo, &webview, &wake_receiver, CORS_WIDTH_PROBE)?;
    let cors_mode = eval_string(&servo, &webview, &wake_receiver, CORS_MODE_PROBE)?;
    let source_attribute_before = eval_string(&servo, &webview, &wake_receiver, SRC_PROBE)?;
    let css_transform = eval_string(
        &servo,
        &webview,
        &wake_receiver,
        "getComputedStyle(document.getElementById('embedder')).transform",
    )?;
    let css_filter = eval_string(
        &servo,
        &webview,
        &wake_receiver,
        "getComputedStyle(document.getElementById('embedder')).filter",
    )?;
    let css_mix_blend_mode = eval_string(
        &servo,
        &webview,
        &wake_receiver,
        "getComputedStyle(document.getElementById('embedder')).mixBlendMode",
    )?;
    let css_clip_path = eval_string(
        &servo,
        &webview,
        &wake_receiver,
        "getComputedStyle(document.getElementById('embedder')).clipPath",
    )?;
    let css_opacity = eval_string(
        &servo,
        &webview,
        &wake_receiver,
        "getComputedStyle(document.getElementById('embedder')).opacity",
    )?;
    let frame_before = capture(&context)?;
    frame_before
        .save(evidence.join("c2-css-composition.png"))
        .context("save the composed frame")?;

    // Conteúdo novo no MESMO buffer, e depois só um update de recurso.
    draw_pattern(&producer, &source_framebuffer, BLOCK_RIGHT)?;
    println!("C2 PHASE=UPDATE");
    assert!(
        webview.update_embedder_image(&image_url),
        "the engine refused a resource-only update"
    );
    let frames_update = paint_for(&servo, &webview, &context, &delegate, &wake_receiver, 1.0)?;
    let frame_after = capture(&context)?;
    frame_after
        .save(evidence.join("c2-after-update.png"))
        .context("save the frame after the update")?;

    let natural_after = eval_number(&servo, &webview, &wake_receiver, NATURAL_WIDTH_PROBE)?;
    let source_attribute_after = eval_string(&servo, &webview, &wake_receiver, SRC_PROBE)?;

    println!(
        "C2 METRIC img_changed={}",
        changed_pixels(&frame_before, &frame_after, img_rect())
    );
    println!(
        "C2 METRIC static_changed={}",
        changed_pixels(&frame_before, &frame_after, probe_rect())
    );
    println!(
        "C2 METRIC img_painted={}",
        non_background_pixels(&frame_after, img_rect())
    );

    let corner = pixel(
        &frame_after,
        (IMG_LEFT + 2) as usize,
        css_row(IMG_TOP, IMG_HEIGHT) + 2,
    );
    println!(
        "C2 METRIC corner_is_page_background={}",
        near(corner, [255, 255, 255, 255], 12)
    );

    let centre = pixel(
        &frame_after,
        (IMG_LEFT + IMG_WIDTH / 2) as usize,
        css_row(IMG_TOP, IMG_HEIGHT) + (IMG_HEIGHT / 2) as usize,
    );
    println!("C2 METRIC centre_pixel={}", describe(centre));
    println!(
        "C2 METRIC composited_differs_from_source={}",
        !near(centre, [0, 0, 255, 255], TOLERANCE)
            && !near(centre, [255, 255, 255, 255], TOLERANCE)
    );
    println!("C2 METRIC natural_width={natural_before}");
    println!("C2 METRIC natural_width_after_update={natural_after}");
    println!("C2 METRIC cors_anonymous={cors_width}");
    println!("C2 METRIC cors_mode={cors_mode}");
    println!("C2 METRIC css_transform={css_transform}");
    println!("C2 METRIC css_filter={css_filter}");
    println!("C2 METRIC css_mix_blend_mode={css_mix_blend_mode}");
    println!("C2 METRIC css_clip_path={css_clip_path}");
    println!("C2 METRIC css_opacity={css_opacity}");
    println!(
        "C2 METRIC src_stable={}",
        source_attribute_before == source_attribute_after
    );
    println!("C2 METRIC update_frames={frames_update}");

    // Ciclo de vida: o DOM larga a referência, depois o embedder apaga o recurso.
    println!("C2 PHASE=CLOSE");
    eval_void(
        &servo,
        &webview,
        &wake_receiver,
        "document.getElementById('embedder').remove()",
    )?;
    spin_for(&servo, &webview, &context, &delegate, &wake_receiver, 0.3);
    assert!(
        webview.delete_embedder_image(&image_url),
        "delete was refused"
    );
    assert!(
        !webview.update_embedder_image(&image_url),
        "an update succeeded for a deleted image"
    );
    spin_for(&servo, &webview, &context, &delegate, &wake_receiver, 0.3);
    assert!(
        !delegate.crashed.get(),
        "Servo crashed once the embedder image was deleted"
    );

    let (rss_mib, peak_rss_mib) = memory_mib()?;
    println!(
        "C2 RESULT ok=1 rss_mib={rss_mib:.1} peak_rss_mib={peak_rss_mib:.1} evidence={}",
        evidence.display()
    );
    Ok(())
}

/// Desenha o conteúdo do buffer: fundo azul com um bloco amarelo em `block_x`.
fn draw_pattern(gpu: &Gpu, framebuffer: &Framebuffer, block_x: i32) -> Result<()> {
    gpu.make_current()
        .context("make producer context current")?;
    framebuffer.bind();
    // SAFETY: o contexto do produtor está corrente e o framebuffer está completo
    // (foi verificado quando foi criado).
    unsafe {
        let gl = gpu.gl();
        gl.disable(glow::SCISSOR_TEST);
        gl.clear_color(0.0, 0.0, 1.0, 1.0);
        gl.clear(glow::COLOR_BUFFER_BIT);
        gl.enable(glow::SCISSOR_TEST);
        gl.scissor(block_x, 60, 120, 120);
        gl.clear_color(1.0, 1.0, 0.0, 1.0);
        gl.clear(glow::COLOR_BUFFER_BIT);
        gl.disable(glow::SCISSOR_TEST);
        // O buffer é lido por outro contexto: sem sincronização explícita o
        // driver não tem garantia de que o desenho acabou.
        gl.finish();
    }
    Ok(())
}

fn embedder_buffer(buffer: &Dmabuf) -> Result<EmbedderImageBuffer> {
    Ok(EmbedderImageBuffer {
        fd: buffer
            .fd
            .try_clone()
            .context("duplicate DMA-BUF fd for the engine")?,
        width: buffer.width,
        height: buffer.height,
        stride: buffer.stride,
        offset: buffer.offset,
        drm_format: buffer.drm_format(),
        modifier: u64::from(buffer.modifier),
    })
}

fn write_page(url: &ServoUrl) -> Result<PathBuf> {
    let path = std::env::temp_dir().join(format!("viewport-c2-{}.html", std::process::id()));
    std::fs::write(
        &path,
        format!(
            r#"<!doctype html>
<html>
<head>
<meta charset="utf-8">
<title>C2 embedder DMA-BUF</title>
<style>
  html, body {{ margin: 0; width: {WIDTH}px; height: {HEIGHT}px; background: #ffffff; }}
  #probe {{ position: absolute; left: {PROBE_LEFT}px; top: {PROBE_TOP}px;
            font: 16px monospace; color: #101010; }}
  #frame {{ position: absolute; left: {IMG_LEFT}px; top: {IMG_TOP}px;
            width: {IMG_WIDTH}px; height: {IMG_HEIGHT}px; }}
  #embedder {{ display: block; width: {IMG_WIDTH}px; height: {IMG_HEIGHT}px;
    transform: rotate(18deg) scale(0.9);
    filter: hue-rotate(120deg) drop-shadow(0 0 18px rgb(0, 200, 0));
    mix-blend-mode: difference;
    clip-path: inset(12px);
    opacity: 0.85;
  }}
</style>
</head>
<body>
  <div id="probe">PROBE-DO-NOT-MOVE</div>
  <div id="frame"><img id="embedder" src="{url}" alt="DMA-BUF do embedder"></div>
  <img id="embedder-cors" crossorigin="anonymous" src="{url}" alt="" style="display: none">
</body>
</html>"#
        ),
    )
    .context("write the C2 page")?;
    Ok(path)
}

const NATURAL_WIDTH_PROBE: &str = "document.getElementById('embedder').naturalWidth";
const CORS_WIDTH_PROBE: &str = "document.getElementById('embedder-cors').naturalWidth";
const CORS_MODE_PROBE: &str = "document.getElementById('embedder-cors').crossOrigin";
const SRC_PROBE: &str = "document.getElementById('embedder').getAttribute('src')";

fn capture(context: &DmabufRenderingContext) -> Result<RgbaImage> {
    context
        .read_to_image(DeviceIntRect::new(
            DeviceIntPoint::new(0, 0),
            DeviceIntPoint::new(WIDTH as i32, HEIGHT as i32),
        ))
        .context("read the Servo frame out of the DMA-BUF render target")
}

fn spin_once(
    servo: &Servo,
    webview: &WebView,
    context: &DmabufRenderingContext,
    delegate: &Delegate,
    wake_receiver: &Receiver<()>,
) {
    servo.spin_event_loop();
    if delegate.frame_ready.replace(false) {
        webview.paint();
        context.present();
    }
    while wake_receiver.try_recv().is_ok() {}
}

fn paint_for(
    servo: &Servo,
    webview: &WebView,
    context: &DmabufRenderingContext,
    delegate: &Delegate,
    wake_receiver: &Receiver<()>,
    seconds: f64,
) -> Result<u64> {
    let started = Instant::now();
    let mut painted = 0_u64;
    while started.elapsed() < Duration::from_secs_f64(seconds) {
        servo.spin_event_loop();
        if delegate.frame_ready.replace(false) {
            webview.paint();
            context.present();
            painted += 1;
        }
        while wake_receiver.try_recv().is_ok() {}
        let _ = wake_receiver.recv_timeout(Duration::from_millis(2));
    }
    anyhow::ensure!(painted > 0, "no frame was painted in {seconds}s");
    Ok(painted)
}

/// Pump the loop for a while without requiring a new frame. Used for lifecycle
/// phases where the point is that the engine survives, not that it repaints.
fn spin_for(
    servo: &Servo,
    webview: &WebView,
    context: &DmabufRenderingContext,
    delegate: &Delegate,
    wake_receiver: &Receiver<()>,
    seconds: f64,
) {
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs_f64(seconds) {
        spin_once(servo, webview, context, delegate, wake_receiver);
        let _ = wake_receiver.recv_timeout(Duration::from_millis(2));
    }
}

fn wait_until_loaded(
    servo: &Servo,
    webview: &WebView,
    context: &DmabufRenderingContext,
    delegate: &Delegate,
    wake_receiver: &Receiver<()>,
    expected_url: &str,
) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let at_expected_url = webview
            .url()
            .is_some_and(|url| url.as_str() == expected_url);
        if at_expected_url && webview.load_status() == LoadStatus::Complete {
            return Ok(());
        }
        anyhow::ensure!(
            Instant::now() < deadline,
            "the page never finished loading (status={:?}, url={:?})",
            webview.load_status(),
            webview.url()
        );
        spin_once(servo, webview, context, delegate, wake_receiver);
    }
}

fn eval(
    servo: &Servo,
    webview: &WebView,
    wake_receiver: &Receiver<()>,
    script: &str,
) -> Result<JSValue> {
    let answer: Rc<RefCell<Option<JSValue>>> = Rc::new(RefCell::new(None));
    let sender = answer.clone();
    webview.evaluate_javascript(script, move |result| {
        *sender.borrow_mut() = Some(result.unwrap_or(JSValue::Null));
    });

    let deadline = Instant::now() + Duration::from_secs(10);
    while answer.borrow().is_none() {
        anyhow::ensure!(Instant::now() < deadline, "javascript evaluation timed out");
        servo.spin_event_loop();
        while wake_receiver.try_recv().is_ok() {}
    }
    let value = answer.borrow_mut().take().unwrap_or(JSValue::Null);
    Ok(value)
}

fn eval_number(
    servo: &Servo,
    webview: &WebView,
    wake_receiver: &Receiver<()>,
    script: &str,
) -> Result<f64> {
    match eval(servo, webview, wake_receiver, script)? {
        JSValue::Number(value) => Ok(value),
        other => Err(anyhow!("expected a number from {script}, got {other:?}")),
    }
}

fn eval_string(
    servo: &Servo,
    webview: &WebView,
    wake_receiver: &Receiver<()>,
    script: &str,
) -> Result<String> {
    match eval(servo, webview, wake_receiver, script)? {
        JSValue::String(value) => Ok(value),
        other => Err(anyhow!("expected a string from {script}, got {other:?}")),
    }
}

fn eval_void(
    servo: &Servo,
    webview: &WebView,
    wake_receiver: &Receiver<()>,
    script: &str,
) -> Result<()> {
    eval(servo, webview, wake_receiver, script)?;
    Ok(())
}

/// (x, y, w, h) numa imagem cuja origem é o canto superior esquerdo.
fn img_rect() -> (usize, usize, usize, usize) {
    (
        IMG_LEFT as usize,
        css_row(IMG_TOP, IMG_HEIGHT),
        IMG_WIDTH as usize,
        IMG_HEIGHT as usize,
    )
}

fn probe_rect() -> (usize, usize, usize, usize) {
    (
        PROBE_LEFT as usize,
        css_row(PROBE_TOP, PROBE_HEIGHT),
        PROBE_WIDTH as usize,
        PROBE_HEIGHT as usize,
    )
}

/// Uma linha CSS vira linha da imagem. `read_to_image` já entrega as linhas
/// de cima para baixo; a origem GL do DMA-BUF foi corrigida no readback.
fn css_row(top: u32, _height: u32) -> usize {
    top as usize
}

fn pixel(image: &RgbaImage, x: usize, y: usize) -> [u8; 4] {
    image.get_pixel(x as u32, y as u32).0
}

fn near(pixel: [u8; 4], expected: [u8; 4], tolerance: u8) -> bool {
    pixel
        .iter()
        .zip(expected)
        .all(|(actual, expected)| actual.abs_diff(expected) <= tolerance)
}

fn describe(pixel: [u8; 4]) -> String {
    let [r, g, b, a] = pixel;
    format!("rgba({r},{g},{b},{a})")
}

fn changed_pixels(
    before: &RgbaImage,
    after: &RgbaImage,
    rect: (usize, usize, usize, usize),
) -> usize {
    let (x, y, width, height) = rect;
    (0..height)
        .flat_map(|row| (0..width).map(move |column| (x + column, y + row)))
        .filter(|&(x, y)| !near(pixel(after, x, y), pixel(before, x, y), TOLERANCE))
        .count()
}

fn non_background_pixels(image: &RgbaImage, rect: (usize, usize, usize, usize)) -> usize {
    let (x, y, width, height) = rect;
    (0..height)
        .flat_map(|row| (0..width).map(move |column| (x + column, y + row)))
        .filter(|&(x, y)| {
            let [r, g, b, _] = pixel(image, x, y);
            r.max(g).max(b) < 240
        })
        .count()
}

fn evidence_dir() -> Result<PathBuf> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../evidence");
    std::fs::create_dir_all(&path).context("create the evidence directory")?;
    path.canonicalize().context("locate the evidence directory")
}

fn memory_mib() -> Result<(f64, f64)> {
    let status = std::fs::read_to_string("/proc/self/status").context("read /proc/self/status")?;
    let value = |name: &str| {
        status
            .lines()
            .find_map(|line| line.strip_prefix(name))
            .and_then(|line| line.split_whitespace().next())
            .and_then(|value| value.parse::<f64>().ok())
            .with_context(|| format!("read {name} from /proc/self/status"))
    };
    Ok((value("VmRSS:")? / 1024.0, value("VmHWM:")? / 1024.0))
}
