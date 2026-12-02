// SPDX-License-Identifier: MIT

mod rendering_context;

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use anyhow::{anyhow, Context as _, Result};
use dpi::PhysicalSize;
use glow::HasContext as _;
use rendering_context::DmabufRenderingContext;
use servo::{
    ConsoleLogLevel, EventLoopWaker, RenderingContext as _, ServoBuilder, WebView, WebViewBuilder,
    WebViewDelegate,
};
use spike_compositor::dmabuf::Gpu;
use url::Url;

const WIDTH: u32 = 960;
const HEIGHT: u32 = 600;

struct Wake(Sender<()>);

impl EventLoopWaker for Wake {
    fn clone_box(&self) -> Box<dyn EventLoopWaker> {
        Box::new(Self(self.0.clone()))
    }

    fn wake(&self) {
        let _ = self.0.send(());
    }
}

struct Delegate {
    frame_ready: Cell<bool>,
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
    }
}

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();
    rustls::crypto::aws_lc_rs::default_provider()
        .install_default()
        .map_err(|_| anyhow!("a TLS provider was already installed"))?;

    let screenshot = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("evidence/degrau-c-servo-dmabuf.png"));
    let seconds = std::env::args()
        .nth(2)
        .map(|value| value.parse::<f64>())
        .transpose()
        .context("seconds must be a number")?
        .unwrap_or(5.0);
    let html = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../evidence/servo-shell.html")
        .canonicalize()
        .context("locate evidence/servo-shell.html")?;
    let url = Url::from_file_path(&html)
        .map_err(|_| anyhow!("could not turn {} into a URL", html.display()))?;

    let (wake_sender, wake_receiver) = mpsc::channel();
    let servo = ServoBuilder::default()
        .event_loop_waker(Box::new(Wake(wake_sender)))
        .build();

    let context = Rc::new(DmabufRenderingContext::new(
        "/dev/dri/renderD128",
        PhysicalSize::new(WIDTH, HEIGHT),
    )?);
    let delegate = Rc::new(Delegate {
        frame_ready: Cell::new(false),
    });
    let webview = WebViewBuilder::new(&servo, context.clone())
        .url(url)
        .delegate(delegate.clone())
        .build();
    webview.focus();
    webview.show();

    let started = Instant::now();
    let mut paint_time = Duration::ZERO;
    let mut frames = 0_u64;
    while started.elapsed() < Duration::from_secs_f64(seconds) || frames == 0 {
        if frames == 0 && started.elapsed() > Duration::from_secs(30) {
            return Err(anyhow!("Servo did not produce a frame within 30 seconds"));
        }
        servo.spin_event_loop();
        if delegate.frame_ready.replace(false) {
            let paint_started = Instant::now();
            webview.paint();
            context.present();
            paint_time += paint_started.elapsed();
            frames += 1;
        }
        drain_wakes(&wake_receiver);
    }

    // SAFETY: the Servo EGL context is current after paint/present. `finish`
    // prevents the second EGL display from reading an incomplete final frame.
    unsafe { context.gpu().gl().finish() };
    let exported = context.export_dmabuf()?;
    let compositor = Gpu::open("/dev/dri/renderD128")?;
    compositor.make_current()?;
    let imported = compositor.import(&exported)?;
    let framebuffer = compositor.framebuffer(&imported)?;
    framebuffer.bind();
    let mut pixels = vec![0_u8; (WIDTH * HEIGHT * 4) as usize];
    // SAFETY: `pixels` has exactly width*height*4 writable bytes and the
    // framebuffer is complete and bound on the compositor's current context.
    unsafe {
        compositor.gl().read_pixels(
            0,
            0,
            WIDTH as i32,
            HEIGHT as i32,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            glow::PixelPackData::Slice(Some(&mut pixels)),
        );
    }
    flip_vertically(&mut pixels, WIDTH as usize, HEIGHT as usize);
    let image = image::RgbaImage::from_raw(WIDTH, HEIGHT, pixels)
        .context("construct screenshot from imported DMA-BUF")?;
    if let Some(parent) = screenshot.parent() {
        std::fs::create_dir_all(parent)?;
    }
    image.save(&screenshot).with_context(|| {
        format!("save screenshot imported on second EGL display to {screenshot:?}")
    })?;

    let elapsed = started.elapsed();
    let (rss_kib, peak_rss_kib) = memory_kib()?;
    println!(
        "METRICS frames={frames} elapsed_s={:.3} paint_fps={:.2} mean_paint_ms={:.3} rss_mib={:.1} peak_rss_mib={:.1} screenshot={}",
        elapsed.as_secs_f64(),
        frames as f64 / elapsed.as_secs_f64(),
        paint_time.as_secs_f64() * 1000.0 / frames as f64,
        rss_kib as f64 / 1024.0,
        peak_rss_kib as f64 / 1024.0,
        screenshot.display(),
    );
    Ok(())
}

fn drain_wakes(receiver: &Receiver<()>) {
    while receiver.try_recv().is_ok() {}
    let _ = receiver.recv_timeout(Duration::from_millis(2));
    while receiver.try_recv().is_ok() {}
}

fn flip_vertically(pixels: &mut [u8], width: usize, height: usize) {
    let stride = width * 4;
    for y in 0..height / 2 {
        let opposite = height - y - 1;
        for x in 0..stride {
            pixels.swap(y * stride + x, opposite * stride + x);
        }
    }
}

fn memory_kib() -> Result<(u64, u64)> {
    let status = std::fs::read_to_string("/proc/self/status")?;
    let value = |name: &str| {
        status
            .lines()
            .find_map(|line| line.strip_prefix(name))
            .and_then(|line| line.split_whitespace().next())
            .and_then(|value| value.parse::<u64>().ok())
            .with_context(|| format!("read {name} from /proc/self/status"))
    };
    Ok((value("VmRSS:")?, value("VmHWM:")?))
}
