use euclid::Angle;
use gleam::gl;
use std::error::Error;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use webrender::api::units::*;
use webrender::api::*;
use webrender::render_api::*;
use webrender::{DebugFlags, WebRenderOptions};
use winit::event::{Event, WindowEvent};
use winit::event_loop::ControlFlow;
use winit::platform::run_return::EventLoopExtRunReturn;
use winit::platform::unix::EventLoopExtUnix;

const WINDOW_WIDTH: u32 = 1000;
const WINDOW_HEIGHT: u32 = 720;
const TEXTURE_WIDTH: i32 = 500;
const TEXTURE_HEIGHT: i32 = 340;
const EXTERNAL_IMAGE_ID: ExternalImageId = ExternalImageId(1);

struct Config {
    screenshot: PathBuf,
    stay_open: bool,
}

fn parse_args() -> Result<Config, String> {
    let mut screenshot = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("evidence/degrau-a.png");
    let mut stay_open = false;
    let mut args = std::env::args().skip(1);

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--stay" => stay_open = true,
            "--screenshot" => {
                let value = args
                    .next()
                    .ok_or_else(|| "--screenshot exige um caminho".to_owned())?;
                screenshot = PathBuf::from(value);
            }
            other => return Err(format!("argumento desconhecido: {other}")),
        }
    }

    Ok(Config {
        screenshot,
        stay_open,
    })
}

struct Notifier {
    proxy: winit::event_loop::EventLoopProxy<()>,
}

impl RenderNotifier for Notifier {
    fn clone(&self) -> Box<dyn RenderNotifier> {
        Box::new(Self {
            proxy: self.proxy.clone(),
        })
    }

    fn wake_up(&self, _composite_needed: bool) {
        let _ = self.proxy.send_event(());
    }

    fn new_frame_ready(
        &self,
        _document_id: DocumentId,
        _scrolled: bool,
        composite_needed: bool,
        _frame_publish_id: FramePublishId,
    ) {
        self.wake_up(composite_needed);
    }
}

struct DummyExternalImage {
    texture_id: gl::GLuint,
    locks: Arc<AtomicUsize>,
    unlocks: Arc<AtomicUsize>,
}

impl DummyExternalImage {
    fn new(
        gl: &dyn gl::Gl,
        locks: Arc<AtomicUsize>,
        unlocks: Arc<AtomicUsize>,
    ) -> Result<Self, String> {
        let pixels = dummy_window_pixels();
        let texture_id = gl.gen_textures(1)[0];
        gl.bind_texture(gl::TEXTURE_2D, texture_id);
        gl.tex_parameter_i(
            gl::TEXTURE_2D,
            gl::TEXTURE_MIN_FILTER,
            gl::LINEAR as gl::GLint,
        );
        gl.tex_parameter_i(
            gl::TEXTURE_2D,
            gl::TEXTURE_MAG_FILTER,
            gl::LINEAR as gl::GLint,
        );
        gl.tex_parameter_i(
            gl::TEXTURE_2D,
            gl::TEXTURE_WRAP_S,
            gl::CLAMP_TO_EDGE as gl::GLint,
        );
        gl.tex_parameter_i(
            gl::TEXTURE_2D,
            gl::TEXTURE_WRAP_T,
            gl::CLAMP_TO_EDGE as gl::GLint,
        );
        gl.tex_image_2d(
            gl::TEXTURE_2D,
            0,
            gl::RGBA8 as gl::GLint,
            TEXTURE_WIDTH,
            TEXTURE_HEIGHT,
            0,
            gl::RGBA,
            gl::UNSIGNED_BYTE,
            Some(&pixels),
        );
        gl.bind_texture(gl::TEXTURE_2D, 0);

        let error = gl.get_error();
        if error != gl::NO_ERROR {
            return Err(format!("falha GL ao criar textura externa: 0x{error:04x}"));
        }

        Ok(Self {
            texture_id,
            locks,
            unlocks,
        })
    }
}

impl ExternalImageHandler for DummyExternalImage {
    fn lock(&mut self, key: ExternalImageId, channel_index: u8) -> ExternalImage<'_> {
        self.locks.fetch_add(1, Ordering::SeqCst);
        tracing::debug!(?key, channel_index, "imagem externa bloqueada");
        ExternalImage {
            uv: TexelRect::new(0.0, 0.0, 1.0, 1.0),
            source: ExternalImageSource::NativeTexture(self.texture_id),
        }
    }

    fn unlock(&mut self, key: ExternalImageId, channel_index: u8) {
        self.unlocks.fetch_add(1, Ordering::SeqCst);
        tracing::debug!(?key, channel_index, "imagem externa desbloqueada");
    }
}

fn put_pixel(pixels: &mut [u8], x: i32, y: i32, rgba: [u8; 4]) {
    let index = ((y * TEXTURE_WIDTH + x) * 4) as usize;
    pixels[index..index + 4].copy_from_slice(&rgba);
}

/// Uma janela fictícia com cantos transparentes e formas assimétricas. As cores e o
/// marcador no canto superior esquerdo tornam a rotação fácil de verificar visualmente.
fn dummy_window_pixels() -> Vec<u8> {
    let mut pixels = vec![0; (TEXTURE_WIDTH * TEXTURE_HEIGHT * 4) as usize];
    let radius = 24.0;

    for y in 0..TEXTURE_HEIGHT {
        for x in 0..TEXTURE_WIDTH {
            let corner_x = if x < 24 {
                24.0 - x as f32
            } else if x >= TEXTURE_WIDTH - 24 {
                x as f32 - (TEXTURE_WIDTH - 25) as f32
            } else {
                0.0
            };
            let corner_y = if y < 24 {
                24.0 - y as f32
            } else if y >= TEXTURE_HEIGHT - 24 {
                y as f32 - (TEXTURE_HEIGHT - 25) as f32
            } else {
                0.0
            };
            if corner_x > 0.0 && corner_y > 0.0 && corner_x.hypot(corner_y) > radius {
                continue;
            }

            let mut color = if y < 54 {
                [38, 45, 82, 255]
            } else {
                [246, 248, 255, 255]
            };

            if (20..44).contains(&y) {
                if (24..48).contains(&x) {
                    color = [255, 95, 109, 255];
                } else if (58..82).contains(&x) {
                    color = [255, 195, 85, 255];
                } else if (92..116).contains(&x) {
                    color = [74, 222, 128, 255];
                }
            }

            if (84..190).contains(&y) && (30..220).contains(&x) {
                color = [56, 189, 248, 255];
            }
            if (84..190).contains(&y) && (240..470).contains(&x) {
                color = if ((x / 24) + (y / 24)) % 2 == 0 {
                    [167, 139, 250, 255]
                } else {
                    [240, 171, 252, 255]
                };
            }
            if (216..302).contains(&y) && (30..470).contains(&x) {
                color = [255, 255, 255, 255];
            }
            if (232..246).contains(&y) && (54..380).contains(&x) {
                color = [45, 212, 191, 255];
            }
            if (264..278).contains(&y) && (54..320).contains(&x) {
                color = [251, 146, 60, 255];
            }

            put_pixel(&mut pixels, x, y, color);
        }
    }

    pixels
}

fn push_background(builder: &mut DisplayListBuilder, pipeline_id: PipelineId) {
    let root = SpaceAndClipInfo::root_scroll(pipeline_id);
    let viewport =
        LayoutRect::from_size(LayoutSize::new(WINDOW_WIDTH as f32, WINDOW_HEIGHT as f32));

    builder.push_rect(
        &CommonItemProperties::new(viewport, root),
        viewport,
        ColorF::new(0.035, 0.055, 0.12, 1.0),
    );

    let backdrop_rects = [
        (
            LayoutRect::from_origin_and_size(
                LayoutPoint::new(190.0, 130.0),
                LayoutSize::new(590.0, 120.0),
            ),
            ColorF::new(0.96, 0.24, 0.48, 1.0),
        ),
        (
            LayoutRect::from_origin_and_size(
                LayoutPoint::new(250.0, 250.0),
                LayoutSize::new(590.0, 130.0),
            ),
            ColorF::new(0.98, 0.75, 0.16, 1.0),
        ),
        (
            LayoutRect::from_origin_and_size(
                LayoutPoint::new(160.0, 380.0),
                LayoutSize::new(650.0, 180.0),
            ),
            ColorF::new(0.08, 0.75, 0.82, 1.0),
        ),
    ];

    for (bounds, color) in backdrop_rects {
        builder.push_rect(&CommonItemProperties::new(viewport, root), bounds, color);
    }
}

fn build_display_list(
    api: &mut RenderApi,
    builder: &mut DisplayListBuilder,
    txn: &mut Transaction,
    pipeline_id: PipelineId,
) {
    push_background(builder, pipeline_id);

    let image_key = api.generate_image_key();
    txn.add_image(
        image_key,
        ImageDescriptor::new(
            TEXTURE_WIDTH,
            TEXTURE_HEIGHT,
            ImageFormat::RGBA8,
            ImageDescriptorFlags::empty(),
        ),
        ImageData::External(ExternalImageData {
            id: EXTERNAL_IMAGE_ID,
            channel_index: 0,
            image_type: ExternalImageType::TextureHandle(ImageBufferKind::Texture2D),
            normalized_uvs: true,
        }),
        None,
    );

    let image_bounds = LayoutRect::from_origin_and_size(
        LayoutPoint::new(260.0, 180.0),
        LayoutSize::new(TEXTURE_WIDTH as f32, TEXTURE_HEIGHT as f32),
    );
    let center = image_bounds.center();
    let transform_origin = LayoutVector3D::new(center.x, center.y, 0.0);
    let rotation = LayoutTransform::rotation(0.0, 0.0, 1.0, Angle::degrees(15.0));
    let transform = rotation
        .pre_translate(-transform_origin)
        .then_translate(transform_origin);

    let rotated_space = builder.push_reference_frame(
        LayoutPoint::zero(),
        SpatialId::root_scroll_node(pipeline_id),
        TransformStyle::Flat,
        PropertyBinding::Value(transform),
        ReferenceFrameKind::Transform {
            is_2d_scale_translation: false,
            should_snap: false,
            paired_with_perspective: false,
        },
        SpatialTreeItemKey::new(0, 1),
    );

    let filters = [FilterOp::DropShadow(Shadow {
        offset: LayoutVector2D::new(24.0, 30.0),
        color: ColorF::new(0.0, 0.0, 0.0, 0.8),
        blur_radius: 22.0,
    })];
    builder.push_stacking_context(
        LayoutPoint::zero(),
        rotated_space,
        PrimitiveFlags::IS_BACKFACE_VISIBLE,
        None,
        TransformStyle::Flat,
        MixBlendMode::Multiply,
        &filters,
        &[],
        &[],
        RasterSpace::Screen,
        StackingContextFlags::empty(),
    );

    builder.push_image(
        &CommonItemProperties::new(
            LayoutRect::from_size(LayoutSize::new(WINDOW_WIDTH as f32, WINDOW_HEIGHT as f32)),
            SpaceAndClipInfo {
                spatial_id: rotated_space,
                clip_chain_id: ClipChainId::INVALID,
            },
        ),
        image_bounds,
        ImageRendering::Auto,
        AlphaType::PremultipliedAlpha,
        image_key,
        ColorF::WHITE,
    );

    builder.pop_stacking_context();
    builder.pop_reference_frame();
}

fn save_screenshot(gl: &dyn gl::Gl, path: &Path, width: u32, height: u32) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }

    gl.finish();
    gl.pixel_store_i(gl::PACK_ALIGNMENT, 1);
    let bottom_up = gl.read_pixels(
        0,
        0,
        width as i32,
        height as i32,
        gl::RGBA,
        gl::UNSIGNED_BYTE,
    );
    let row_bytes = width as usize * 4;
    let expected_len = row_bytes * height as usize;
    if bottom_up.len() != expected_len {
        return Err(format!(
            "captura GL com tamanho inesperado: {} != {expected_len}",
            bottom_up.len()
        ));
    }

    let mut top_down = vec![0; expected_len];
    for y in 0..height as usize {
        let source = (height as usize - 1 - y) * row_bytes;
        let destination = y * row_bytes;
        top_down[destination..destination + row_bytes]
            .copy_from_slice(&bottom_up[source..source + row_bytes]);
    }

    image::save_buffer(path, &top_down, width, height, image::ColorType::Rgba8)
        .map_err(|error| format!("não foi possível salvar {}: {error}", path.display()))?;
    Ok(())
}

fn run() -> Result<(), String> {
    let config = parse_args()?;
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .try_init();

    // winit 0.26 não reconhece eventos de wl_surface do compositor atual; X11 é a via
    // aninhada estável para este spike e não altera o caminho de composição do WebRender.
    let mut event_loop = winit::event_loop::EventLoop::new_x11()
        .map_err(|error| format!("X11 indisponível para a janela do spike: {error}"))?;
    let window_builder = winit::window::WindowBuilder::new()
        .with_title("Degrau A — imagem externa + 15° + sombra + blend")
        .with_inner_size(winit::dpi::LogicalSize::new(
            WINDOW_WIDTH as f64,
            WINDOW_HEIGHT as f64,
        ))
        .with_resizable(false);
    let windowed_context = glutin::ContextBuilder::new()
        .with_gl(glutin::GlRequest::GlThenGles {
            opengl_version: (3, 2),
            opengles_version: (3, 0),
        })
        .with_vsync(true)
        .build_windowed(window_builder, &event_loop)
        .map_err(|error| format!("não foi possível criar janela GL: {error}"))?;

    // SAFETY: o contexto pertence a esta thread e permanece vivo durante todo o uso do GL.
    let windowed_context = unsafe { windowed_context.make_current() }
        .map_err(|(_context, error)| format!("não foi possível ativar contexto GL: {error}"))?;
    let gl = match windowed_context.get_api() {
        glutin::Api::OpenGl => {
            // SAFETY: os ponteiros são resolvidos no contexto GL atual e válido.
            unsafe {
                gl::GlFns::load_with(|symbol| windowed_context.get_proc_address(symbol) as *const _)
            }
        }
        glutin::Api::OpenGlEs => {
            // SAFETY: os ponteiros são resolvidos no contexto GLES atual e válido.
            unsafe {
                gl::GlesFns::load_with(|symbol| {
                    windowed_context.get_proc_address(symbol) as *const _
                })
            }
        }
        other => return Err(format!("API GL não suportada: {other:?}")),
    };

    tracing::info!(version = %gl.get_string(gl::VERSION), "contexto OpenGL criado");
    let device_size = DeviceIntSize::new(WINDOW_WIDTH as i32, WINDOW_HEIGHT as i32);
    let options = WebRenderOptions {
        clear_color: ColorF::new(0.035, 0.055, 0.12, 1.0),
        debug_flags: DebugFlags::ECHO_DRIVER_MESSAGES,
        panic_on_gl_error: true,
        ..WebRenderOptions::default()
    };
    let notifier = Box::new(Notifier {
        proxy: event_loop.create_proxy(),
    });
    let (mut renderer, sender) =
        webrender::create_webrender_instance(gl.clone(), notifier, options, None)
            .map_err(|error| format!("não foi possível iniciar WebRender: {error:?}"))?;
    let mut api = sender.create_api();
    let document_id = api.add_document(device_size);

    let locks = Arc::new(AtomicUsize::new(0));
    let unlocks = Arc::new(AtomicUsize::new(0));
    let external_image = DummyExternalImage::new(&*gl, locks.clone(), unlocks.clone())?;
    renderer.set_external_image_handler(Box::new(external_image));

    let pipeline_id = PipelineId(0, 0);
    let mut builder = DisplayListBuilder::new(pipeline_id);
    builder.begin();
    let mut txn = Transaction::new();
    build_display_list(&mut api, &mut builder, &mut txn, pipeline_id);
    txn.set_display_list(Epoch(0), builder.end());
    txn.set_root_pipeline(pipeline_id);
    txn.generate_frame(0, RenderReasons::empty());
    api.send_transaction(document_id, txn);

    let mut rendered_frames = 0_u32;
    let mut captured = false;
    let mut runtime_error = None;
    let screenshot = config.screenshot.clone();
    let stay_open = config.stay_open;

    event_loop.run_return(|event, _target, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => *control_flow = ControlFlow::Exit,
            Event::MainEventsCleared | Event::UserEvent(()) => {
                windowed_context.window().request_redraw();
            }
            Event::RedrawRequested(_) => {
                renderer.update();
                match renderer.render(device_size, 0) {
                    Ok(_) => {
                        rendered_frames += 1;
                        let _ = renderer.flush_pipeline_info();

                        let lock_count = locks.load(Ordering::SeqCst);
                        if rendered_frames >= 2 && !captured && lock_count > 0 {
                            let unlock_count = unlocks.load(Ordering::SeqCst);
                            if lock_count != unlock_count {
                                runtime_error = Some(format!(
                                    "handler externo inconsistente: locks={lock_count}, unlocks={unlock_count}"
                                ));
                                *control_flow = ControlFlow::Exit;
                                return;
                            }

                            match save_screenshot(
                                &*gl,
                                &screenshot,
                                WINDOW_WIDTH,
                                WINDOW_HEIGHT,
                            ) {
                                Ok(()) => {
                                    tracing::info!(
                                        path = %screenshot.display(),
                                        lock_count,
                                        unlock_count,
                                        rotation_degrees = 15,
                                        blend = "multiply",
                                        filter = "drop-shadow",
                                        "GO-A: quadro capturado"
                                    );
                                    println!(
                                        "GO-A | screenshot={} | external_locks={} | external_unlocks={}",
                                        screenshot.display(),
                                        lock_count,
                                        unlock_count
                                    );
                                    captured = true;
                                }
                                Err(error) => {
                                    runtime_error = Some(error);
                                    *control_flow = ControlFlow::Exit;
                                    return;
                                }
                            }
                        }

                        if let Err(error) = windowed_context.swap_buffers() {
                            runtime_error = Some(format!("falha ao apresentar quadro: {error}"));
                            *control_flow = ControlFlow::Exit;
                        } else if captured && !stay_open {
                            *control_flow = ControlFlow::Exit;
                        }
                    }
                    Err(errors) => {
                        runtime_error = Some(format!("WebRender falhou ao renderizar: {errors:?}"));
                        *control_flow = ControlFlow::Exit;
                    }
                }
            }
            _ => {}
        }
    });

    renderer.deinit();
    if let Some(error) = runtime_error {
        Err(error)
    } else if captured {
        Ok(())
    } else {
        Err("janela encerrada antes da captura".to_owned())
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    run().map_err(|error| error.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dummy_texture_has_expected_shape_and_transparent_corners() {
        let pixels = dummy_window_pixels();
        assert_eq!(pixels.len(), (TEXTURE_WIDTH * TEXTURE_HEIGHT * 4) as usize);
        assert_eq!(pixels[3], 0, "canto externo deve ser transparente");

        let center = ((TEXTURE_HEIGHT / 2 * TEXTURE_WIDTH + TEXTURE_WIDTH / 2) * 4) as usize;
        assert_ne!(pixels[center + 3], 0, "centro deve conter a janela dummy");
    }
}
