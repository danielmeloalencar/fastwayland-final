// SPDX-License-Identifier: MIT

use anyhow::{Context as _, Result};
use glow::HasContext as _;
use spike_compositor::dmabuf::Gpu;

fn main() -> Result<()> {
    let (width, height) = (640, 360);
    let painter = Gpu::open("/dev/dri/renderD128")?;
    let compositor = Gpu::open("/dev/dri/renderD128")?;
    let buffer = painter.allocate(width, height)?;

    painter.make_current()?;
    let target = painter.import(&buffer)?;
    let framebuffer = painter.framebuffer(&target)?;
    framebuffer.bind();
    // SAFETY: the painter context and complete framebuffer are current; all
    // coordinates stay within the allocated target and no pointers are passed.
    unsafe {
        let gl = painter.gl();
        gl.viewport(0, 0, width as i32, height as i32);
        gl.enable(glow::SCISSOR_TEST);
        for (x, y, w, h, color) in [
            (0, 0, 320, 180, [0.98, 0.35, 0.25, 1.0]),
            (320, 0, 320, 180, [0.30, 0.85, 0.78, 1.0]),
            (0, 180, 320, 180, [0.45, 0.37, 0.85, 1.0]),
            (320, 180, 320, 180, [0.98, 0.78, 0.25, 1.0]),
        ] {
            gl.scissor(x, y, w, h);
            gl.clear_color(color[0], color[1], color[2], color[3]);
            gl.clear(glow::COLOR_BUFFER_BIT);
        }
        gl.disable(glow::SCISSOR_TEST);
        gl.finish();
    }

    compositor.make_current()?;
    let imported = compositor.import(&buffer)?;
    let readback = compositor.framebuffer(&imported)?;
    readback.bind();
    let mut pixels = vec![0_u8; (width * height * 4) as usize];
    // SAFETY: `pixels` has exactly width*height*4 writable bytes and the
    // imported framebuffer is bound on the second, independent EGL display.
    unsafe {
        compositor.gl().read_pixels(
            0,
            0,
            width as i32,
            height as i32,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            glow::PixelPackData::Slice(Some(&mut pixels)),
        );
    }
    let stride = width as usize * 4;
    for y in 0..height as usize / 2 {
        let opposite = height as usize - y - 1;
        for x in 0..stride {
            pixels.swap(y * stride + x, opposite * stride + x);
        }
    }
    let image = image::RgbaImage::from_raw(width, height, pixels).context("image buffer")?;
    let path = std::env::args_os()
        .nth(1)
        .unwrap_or_else(|| "evidence/degrau-b-cross-gpu.png".into());
    image.save(&path).context("save PNG")?;
    println!(
        "painter e compositor: EGL displays independentes; buffer {}x{} importado pelo fd; PNG={}",
        width,
        height,
        std::path::Path::new(&path).display()
    );
    Ok(())
}
