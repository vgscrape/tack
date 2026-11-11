//! OpenGL through one shared context for every window, and an egui per window. Also renders
//! offscreen, for `tack --snap`.
use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{FontDefinitions, Pos2, Rect, ViewportId, vec2};
use egui_glow::glow::{self, HasContext as _};
use egui_winit::winit;
use glutin::config::{Config, GlConfig as _};
use glutin::context::{NotCurrentGlContext as _, PossiblyCurrentContext, PossiblyCurrentGlContext as _};
use glutin::display::{GetGlDisplay as _, GlDisplay as _};
use glutin::prelude::GlSurface as _;
use glutin::surface::{Surface, SwapInterval, WindowSurface};
use winit::event_loop::ActiveEventLoop;
use winit::raw_window_handle::HasWindowHandle as _;
use winit::window::{Window, WindowAttributes};

pub struct Gl {
    config: Config,
    context: PossiblyCurrentContext,
    /// The first window's surface: what the context is current on when no note is (offscreen work).
    anchor: Surface<WindowSurface>,
    pub glow: Arc<glow::Context>,
}

impl Gl {
    /// WGL picks its pixel format through a window, so the context is born with `attrs`'s window.
    pub fn new(el: &ActiveEventLoop, attrs: WindowAttributes) -> (Gl, Window) {
        let template = glutin::config::ConfigTemplateBuilder::new().with_alpha_size(8).with_transparency(true).with_depth_size(0).with_stencil_size(0);
        let (window, config) = glutin_winit::DisplayBuilder::new()
            .with_preference(glutin_winit::ApiPreference::PreferEgl)
            .with_window_attributes(Some(attrs))
            .build(el, template, |configs| configs.max_by_key(|c| (c.alpha_size(), std::cmp::Reverse(c.num_samples()))).expect("an OpenGL config"))
            .expect("an OpenGL display");
        let window = window.expect("the first window");
        let display = config.display();
        let raw = window.window_handle().expect("a window handle").as_raw();
        let not_current = unsafe { display.create_context(&config, &glutin::context::ContextAttributesBuilder::new().build(Some(raw))) }.expect("an OpenGL context");
        let surface = make_surface(&config, &window);
        let context = not_current.make_current(&surface).expect("the context made current");
        let glow = Arc::new(unsafe { glow::Context::from_loader_function_cstr(|s| display.get_proc_address(s)) });
        (Gl { config, context, anchor: surface, glow }, window)
    }

    /// A window for this context. Not `glutin_winit::finalize_window`: it drops transparency
    /// whenever the config says it can't do it, and WGL always says so, though DWM composites
    /// the alpha fine.
    pub fn window(&self, el: &ActiveEventLoop, attrs: WindowAttributes) -> Window {
        el.create_window(attrs).expect("a window")
    }
}

fn make_surface(config: &Config, window: &Window) -> Surface<WindowSurface> {
    let size = window.inner_size();
    let attrs = glutin::surface::SurfaceAttributesBuilder::<WindowSurface>::new().build(
        window.window_handle().expect("a window handle").as_raw(),
        NonZeroU32::new(size.width.max(1)).expect("non-zero"),
        NonZeroU32::new(size.height.max(1)).expect("non-zero"),
    );
    unsafe { config.display().create_window_surface(config, &attrs) }.expect("a window surface")
}

pub struct Gui {
    pub window: Window,
    surface: Surface<WindowSurface>,
    pub ctx: egui::Context,
    pub state: egui_winit::State,
    painter: egui_glow::Painter,
    shapes: Vec<egui::epaint::ClippedShape>,
    textures: egui::TexturesDelta,
    ppp: f32,
    /// When egui next wants a frame, if it asked for one.
    pub repaint_at: Option<Instant>,
    shown: bool,
}

pub fn new_context(fonts: &FontDefinitions) -> egui::Context {
    let ctx = egui::Context::default();
    ctx.set_fonts(fonts.clone());
    // Ctrl+= and Ctrl+- size a note's text; they mustn't zoom the whole window.
    ctx.options_mut(|o| o.zoom_with_keyboard = false);
    ctx
}

impl Gui {
    pub fn new(el: &ActiveEventLoop, gl: &Gl, window: Window, fonts: &FontDefinitions) -> Gui {
        let surface = make_surface(&gl.config, &window);
        gl.context.make_current(&surface).expect("the context made current");
        // No vsync: a dozen notes each waiting a refresh per swap would stall the event loop.
        let _ = surface.set_swap_interval(&gl.context, SwapInterval::DontWait);
        let painter = egui_glow::Painter::new(gl.glow.clone(), "", None, true).expect("an egui painter");
        let ctx = new_context(fonts);
        let state = egui_winit::State::new(ctx.clone(), ViewportId::ROOT, el, Some(window.scale_factor() as f32), el.system_theme(), Some(painter.max_texture_side()));
        Gui { window, surface, ctx, state, painter, shapes: Vec::new(), textures: Default::default(), ppp: 1.0, repaint_at: Some(Instant::now()), shown: false }
    }

    /// Returns whether egui wants a repaint because of the event.
    pub fn on_event(&mut self, event: &winit::event::WindowEvent) -> bool {
        self.state.on_window_event(&self.window, event).repaint
    }

    pub fn run(&mut self, run_ui: impl FnMut(&mut egui::Ui)) {
        let raw = self.state.take_egui_input(&self.window);
        let out = self.ctx.run_ui(raw, run_ui);
        self.state.handle_platform_output(&self.window, out.platform_output);
        self.shapes = out.shapes;
        self.ppp = out.pixels_per_point;
        self.textures.append(out.textures_delta);
        let delay = out.viewport_output.get(&ViewportId::ROOT).map_or(Duration::MAX, |v| v.repaint_delay);
        self.repaint_at = Instant::now().checked_add(delay);
    }

    /// Paints the last frame. `spin` turns everything about a pivot (points), for the reminder shake.
    pub fn paint(&mut self, gl: &Gl, spin: Option<(Pos2, f32)>) {
        gl.context.make_current(&self.surface).expect("the context made current");
        let mut prims = self.ctx.tessellate(std::mem::take(&mut self.shapes), self.ppp);
        if let Some((pivot, angle)) = spin.filter(|s| s.1 != 0.0) {
            let (s, c) = angle.sin_cos();
            for p in &mut prims {
                p.clip_rect = Rect::EVERYTHING;
                if let egui::epaint::Primitive::Mesh(m) = &mut p.primitive {
                    for v in &mut m.vertices {
                        let d = v.pos - pivot;
                        v.pos = pivot + vec2(d.x * c - d.y * s, d.x * s + d.y * c);
                    }
                }
            }
        }
        let size = self.window.inner_size();
        unsafe {
            gl.glow.bind_framebuffer(glow::FRAMEBUFFER, None);
            gl.glow.viewport(0, 0, size.width as i32, size.height as i32);
            gl.glow.clear_color(0.0, 0.0, 0.0, 0.0);
            gl.glow.clear(glow::COLOR_BUFFER_BIT);
        }
        self.painter.paint_and_update_textures([size.width, size.height], self.ppp, &prims, &mut self.textures);
        self.surface.swap_buffers(&gl.context).expect("buffers swapped");
        // Shown only once there's a painted frame, so a new note never flashes empty.
        if !self.shown {
            self.window.set_visible(true);
            self.shown = true;
        }
    }

    pub fn resize(&mut self, gl: &Gl, w: u32, h: u32) {
        self.surface.resize(&gl.context, NonZeroU32::new(w.max(1)).expect("non-zero"), NonZeroU32::new(h.max(1)).expect("non-zero"));
    }

    pub fn destroy(&mut self, gl: &Gl) {
        gl.context.make_current(&self.surface).expect("the context made current");
        self.painter.destroy();
    }
}

/// Renders frames of `run_ui` on a `size` screen into an offscreen buffer and returns the last
/// one as straight RGBA rows, top row first. Several frames, because egui settles text sizes and
/// the font atlas over its first frames.
pub fn render_offscreen(gl: &Gl, fonts: &FontDefinitions, size: [u32; 2], mut run_ui: impl FnMut(&mut egui::Ui)) -> Vec<u8> {
    let ctx = new_context(fonts);
    let mut textures = egui::TexturesDelta::default();
    let mut last = None;
    for frame in 0..3 {
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(size[0] as f32, size[1] as f32))),
            time: Some(f64::from(frame) * 0.5),
            focused: true,
            ..Default::default()
        };
        let out = ctx.run_ui(raw, &mut run_ui);
        textures.append(out.textures_delta);
        last = Some((out.shapes, out.pixels_per_point));
    }
    let (shapes, ppp) = last.expect("three frames ran");
    let prims = ctx.tessellate(shapes, ppp);
    gl.context.make_current(&gl.anchor).expect("the context made current");
    let g = &gl.glow;
    let mut painter = egui_glow::Painter::new(gl.glow.clone(), "", None, true).expect("an egui painter");
    let mut pixels = vec![0u8; (size[0] * size[1] * 4) as usize];
    unsafe {
        let tex = g.create_texture().expect("a texture");
        g.bind_texture(glow::TEXTURE_2D, Some(tex));
        g.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, size[0] as i32, size[1] as i32, 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(None));
        let fbo = g.create_framebuffer().expect("a framebuffer");
        g.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
        g.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(tex), 0);
        assert_eq!(g.check_framebuffer_status(glow::FRAMEBUFFER), glow::FRAMEBUFFER_COMPLETE, "offscreen framebuffer");
        g.viewport(0, 0, size[0] as i32, size[1] as i32);
        g.clear_color(0.0, 0.0, 0.0, 0.0);
        g.clear(glow::COLOR_BUFFER_BIT);
        painter.paint_and_update_textures(size, ppp, &prims, &mut textures);
        g.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
        g.read_pixels(0, 0, size[0] as i32, size[1] as i32, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelPackData::Slice(Some(&mut pixels)));
        g.bind_framebuffer(glow::FRAMEBUFFER, None);
        g.delete_framebuffer(fbo);
        g.delete_texture(tex);
    }
    painter.destroy();
    // GL rows run bottom-up; the blend leaves colour premultiplied by alpha.
    let row = (size[0] * 4) as usize;
    let mut out = Vec::with_capacity(pixels.len());
    for r in pixels.chunks_exact(row).rev() {
        for px in r.chunks_exact(4) {
            let a = px[3];
            let un = |c: u8| if a == 0 { 0 } else { ((u32::from(c) * 255 + u32::from(a) / 2) / u32::from(a)).min(255) as u8 };
            out.extend_from_slice(&[un(px[0]), un(px[1]), un(px[2]), a]);
        }
    }
    out
}

pub fn write_png(path: &std::path::Path, size: [u32; 2], rgba: &[u8]) -> std::io::Result<()> {
    let file = std::io::BufWriter::new(std::fs::File::create(path)?);
    let mut enc = png::Encoder::new(file, size[0], size[1]);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut w = enc.write_header().map_err(std::io::Error::other)?;
    w.write_image_data(rgba).map_err(std::io::Error::other)
}
