// SPDX-License-Identifier: MIT

use std::cell::{Cell, RefCell};
use std::num::NonZeroU32;
use std::rc::Rc;
use std::sync::Arc;

use anyhow::{Context as _, Result};
use dpi::PhysicalSize;
use euclid::default::Size2D;
use gleam::gl::{self, Gl};
use glow::HasContext as _;
use servo::{DeviceIntRect, EmbedderImageBuffer, EmbedderImageHandle, RenderingContext, RgbaImage};
use spike_compositor::dmabuf::{Dmabuf, Framebuffer, Gpu, Texture};
use surfman::Connection;

struct RenderTarget {
    framebuffer: Framebuffer,
    // The framebuffer refers to this texture; keep it alive for exactly as long.
    _texture: Texture,
    buffer: Dmabuf,
}

impl RenderTarget {
    fn new(gpu: &Gpu, size: PhysicalSize<u32>) -> Result<Self> {
        let buffer = gpu.allocate(size.width, size.height)?;
        let texture = gpu.import(&buffer).context("import Servo render target")?;
        let framebuffer = gpu
            .framebuffer(&texture)
            .context("create Servo framebuffer")?;
        Ok(Self {
            framebuffer,
            _texture: texture,
            buffer,
        })
    }
}

/// Servo's public embedder hook, backed by an exported DMA-BUF.
///
/// Field order is deliberate: GL target resources are dropped before `gpu`
/// releases their EGL context.
pub struct DmabufRenderingContext {
    gleam: Rc<dyn Gl>,
    target: RefCell<RenderTarget>,
    gpu: Gpu,
    size: Cell<PhysicalSize<u32>>,
    webgl_connection: Connection,
}

impl DmabufRenderingContext {
    pub fn new(path: &str, size: PhysicalSize<u32>) -> Result<Self> {
        anyhow::ensure!(size.width > 0 && size.height > 0, "size must be non-zero");
        let gpu = Gpu::open(path)?;
        gpu.make_current()?;
        let target = RenderTarget::new(&gpu, size)?;
        // SAFETY: `Gpu` has made this thread's EGL context current and resolves
        // entry points from that same display. Gleam only loads function pointers.
        let gleam: Rc<dyn Gl> = unsafe { gl::GlesFns::load_with(|name| gpu.proc_address(name)) };
        let webgl_connection = Connection::new()
            .map_err(|error| anyhow::anyhow!("connect Servo WebGL support: {error:?}"))?;
        Ok(Self {
            gleam,
            target: RefCell::new(target),
            gpu,
            size: Cell::new(size),
            webgl_connection,
        })
    }

    /// A separate descriptor suitable for import by the compositor's GPU.
    pub fn export_dmabuf(&self) -> Result<Dmabuf> {
        self.target
            .borrow()
            .buffer
            .try_clone()
            .context("duplicate Servo DMA-BUF fd")
    }

    pub fn gpu(&self) -> &Gpu {
        &self.gpu
    }
}

impl RenderingContext for DmabufRenderingContext {
    fn prepare_for_rendering(&self) {
        self.target.borrow().framebuffer.bind();
    }

    fn read_to_image(&self, source_rectangle: DeviceIntRect) -> Option<RgbaImage> {
        self.target.borrow().framebuffer.bind();
        self.gleam.bind_vertex_array(0);
        let mut pixels = self.gleam.read_pixels(
            source_rectangle.min.x,
            source_rectangle.min.y,
            source_rectangle.width(),
            source_rectangle.height(),
            gl::RGBA,
            gl::UNSIGNED_BYTE,
        );
        if self.gleam.get_error() != gl::NO_ERROR {
            return None;
        }

        let rectangle = source_rectangle.to_usize();
        let original = pixels.clone();
        let stride = rectangle.width() * 4;
        for y in 0..rectangle.height() {
            let destination = y * stride;
            let source = (rectangle.height() - y - 1) * stride;
            pixels[destination..destination + stride]
                .copy_from_slice(&original[source..source + stride]);
        }
        RgbaImage::from_raw(rectangle.width() as u32, rectangle.height() as u32, pixels)
    }

    fn size(&self) -> PhysicalSize<u32> {
        self.size.get()
    }

    fn resize(&self, size: PhysicalSize<u32>) {
        if size == self.size.get() {
            return;
        }
        if size.width == 0 || size.height == 0 {
            tracing::warn!("ignoring zero-sized DMA-BUF resize");
            return;
        }
        match RenderTarget::new(&self.gpu, size) {
            Ok(target) => {
                self.target.replace(target);
                self.size.set(size);
            }
            Err(error) => tracing::error!("could not resize DMA-BUF target: {error:#}"),
        }
    }

    fn present(&self) {
        // SAFETY: this context is current on the calling thread during Servo's
        // paint/present flow. Flushing has no pointer arguments or borrowed data.
        unsafe { self.gpu.gl().flush() };
    }

    fn make_current(&self) -> std::result::Result<(), surfman::Error> {
        self.gpu.make_current().map_err(|error| {
            tracing::error!("could not make DMA-BUF EGL context current: {error:#}");
            surfman::Error::Failed
        })
    }

    fn gleam_gl_api(&self) -> Rc<dyn Gl> {
        self.gleam.clone()
    }

    fn glow_gl_api(&self) -> Arc<glow::Context> {
        self.gpu.gl().clone()
    }

    fn connection(&self) -> Option<Connection> {
        Some(self.webgl_connection.clone())
    }

    /// Imports an embedder-owned DMA-BUF as a texture in Servo's own GL context.
    ///
    /// WebRender locks an external image in the middle of a frame, so the GL
    /// state it owns is saved and put back: this only borrows the context to
    /// make one texture, it does not take over the frame.
    fn import_embedder_image(&self, buffer: &EmbedderImageBuffer) -> Option<EmbedderImageHandle> {
        let dmabuf = Dmabuf::from_parts(
            buffer.fd.try_clone().ok()?,
            buffer.width,
            buffer.height,
            buffer.drm_format,
            buffer.modifier,
            buffer.stride,
            buffer.offset,
        )
        .ok()?;
        self.gpu.make_current().ok()?;

        // SAFETY: this context is current, and this only reads a binding.
        let previous = unsafe { self.gpu.gl().get_parameter_i32(glow::TEXTURE_BINDING_2D) };
        let texture = self.gpu.import(&dmabuf).ok()?;
        // SAFETY: the context is current and `previous` is the binding read above.
        unsafe {
            let previous = NonZeroU32::new(previous.max(0) as u32).map(glow::NativeTexture);
            self.gpu.gl().bind_texture(glow::TEXTURE_2D, previous);
        }

        Some(EmbedderImageHandle {
            texture_id: texture.id(),
            size: Size2D::new(buffer.width as i32, buffer.height as i32),
            opaque: Box::new(texture),
        })
    }
}
