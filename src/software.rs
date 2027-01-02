//! Single-window egui integration for machines without a usable GL driver.
use crate::Launcher;
use anyhow::Result;
use eframe::{
    egui::{
        self,
        epaint::{ImageDelta, Primitive, Vertex},
        Color32, Pos2, TextureId, ViewportId,
    },
    App,
};
use egui_winit::winit::{
    application::ApplicationHandler,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    window::{Window, WindowId},
};
use std::{
    collections::HashMap,
    num::NonZeroU32,
    path::PathBuf,
    rc::Rc,
    time::{Duration, Instant},
};

const FRAME: Duration = Duration::from_millis(33);

pub fn run(viewport: egui::ViewportBuilder, home: PathBuf, applying: Option<String>) -> Result<()> {
    let events = EventLoop::<Instant>::with_user_event().build()?;
    let proxy = events.create_proxy();
    let ctx = egui::Context::default();
    ctx.set_request_repaint_callback(move |request| {
        if let Some(at) = Instant::now().checked_add(request.delay) {
            let _ = proxy.send_event(at);
        }
    });
    let mut driver = Driver {
        ctx,
        viewport,
        home,
        applying,
        view: None,
        error: None,
        next: None,
        earliest: Instant::now(),
        occluded: false,
    };
    events.run_app(&mut driver)?;
    driver.error.map_or(Ok(()), Err)
}

struct Driver {
    ctx: egui::Context,
    viewport: egui::ViewportBuilder,
    home: PathBuf,
    applying: Option<String>,
    view: Option<View>,
    error: Option<anyhow::Error>,
    next: Option<Instant>,
    earliest: Instant,
    occluded: bool,
}

struct View {
    window: Rc<Window>,
    surface: softbuffer::Surface<Rc<Window>, Rc<Window>>,
    input: egui_winit::State,
    app: Launcher,
    painter: Painter,
}

// Native handles in SoftBufferError are thread-local.
fn surface_error(error: softbuffer::SoftBufferError) -> anyhow::Error {
    anyhow::anyhow!("{error}")
}

impl Driver {
    fn open(&mut self, events: &ActiveEventLoop) -> Result<View> {
        let viewport = self.viewport.clone();
        #[cfg(windows)]
        let viewport = crate::window::fit_work_area(viewport);
        #[cfg(target_os = "linux")]
        let viewport = if let Some(monitor) = events
            .primary_monitor()
            .or_else(|| events.available_monitors().next())
        {
            let screen = monitor.size().to_logical::<f32>(monitor.scale_factor());
            let screen = egui::vec2(screen.width, screen.height);
            let size = viewport.inner_size.unwrap_or(screen).min(screen);
            viewport
                .with_inner_size(size)
                .with_position(((screen - size) * 0.5).to_pos2())
        } else {
            viewport
        };
        let window = Rc::new(egui_winit::create_window(&self.ctx, events, &viewport)?);
        let display = softbuffer::Context::new(window.clone()).map_err(surface_error)?;
        let surface = softbuffer::Surface::new(&display, window.clone()).map_err(surface_error)?;
        let input = egui_winit::State::new(
            self.ctx.clone(),
            ViewportId::ROOT,
            &*window,
            Some(window.scale_factor() as f32),
            window.theme(),
            None,
        );
        let app = Launcher::new(&self.ctx, self.home.clone(), self.applying.take())?;
        window.request_redraw();
        Ok(View {
            window,
            surface,
            input,
            app,
            painter: Painter::default(),
        })
    }

    fn schedule(&mut self, at: Instant) {
        self.next = Some(self.next.map_or(at, |next| next.min(at)));
    }

    fn redraw(&mut self, events: &ActiveEventLoop, close: bool) {
        let Some(view) = &mut self.view else { return };
        let now = Instant::now();
        let size = view.window.inner_size();
        let hidden = self.occluded
            || size.width == 0
            || size.height == 0
            || view.window.is_minimized() == Some(true);
        self.next = None;
        if !close {
            if hidden && !view.app.busy && !view.app.quit_after_pause {
                return;
            }
            if now < self.earliest {
                self.schedule(self.earliest);
                return;
            }
        }
        self.earliest = now
            + if hidden {
                Duration::from_millis(250)
            } else {
                FRAME
            };
        match view.frame(&self.ctx, close, hidden) {
            Ok(true) => events.exit(),
            Ok(false) => {}
            Err(error) => {
                self.error = Some(error);
                events.exit();
            }
        }
    }
}

impl ApplicationHandler<Instant> for Driver {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.view.is_none() {
            match self.open(events) {
                Ok(view) => self.view = Some(view),
                Err(error) => {
                    self.error = Some(error);
                    events.exit();
                }
            }
        }
    }

    fn user_event(&mut self, _: &ActiveEventLoop, at: Instant) {
        self.schedule(at);
    }

    fn window_event(&mut self, events: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(view) = &mut self.view else { return };
        let response = view.input.on_window_event(&view.window, &event);
        if let WindowEvent::Occluded(hidden) = event {
            self.occluded = hidden;
        }
        match event {
            WindowEvent::CloseRequested => self.redraw(events, true),
            WindowEvent::RedrawRequested => self.redraw(events, false),
            WindowEvent::Destroyed => events.exit(),
            _ if response.repaint => self.schedule(Instant::now()),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        events.set_control_flow(ControlFlow::Wait);
        if let (Some(at), Some(view)) = (self.next, &self.view) {
            let at = at.max(self.earliest);
            if at > Instant::now() {
                events.set_control_flow(ControlFlow::WaitUntil(at));
            } else {
                self.next = None;
                // Windows does not deliver paint events to a minimized window.
                if view.window.is_minimized() == Some(true) {
                    self.redraw(events, false);
                    if let Some(at) = self.next {
                        events.set_control_flow(ControlFlow::WaitUntil(at));
                    }
                } else {
                    view.window.request_redraw();
                }
            }
        }
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        if let Some(view) = &mut self.view {
            view.app.on_exit(None);
        }
    }
}

impl View {
    fn frame(&mut self, ctx: &egui::Context, close: bool, hidden: bool) -> Result<bool> {
        let window = &self.window;
        let mut input = self.input.take_egui_input(window);
        let info = input.viewports.entry(ViewportId::ROOT).or_default();
        egui_winit::update_viewport_info(info, ctx, window, false);
        if close {
            info.events.push(egui::ViewportEvent::Close);
        }
        let closing = info.close_requested();
        input.focused = window.has_focus();
        input.predicted_dt = FRAME.as_secs_f32();
        self.app.raw_input_hook(ctx, &mut input);
        let mut output = ctx.run(input, |ctx| self.app.frame(ctx));
        self.input
            .handle_platform_output(window, output.platform_output);
        let root = output.viewport_output.remove(&ViewportId::ROOT).unwrap();
        if closing && !root.commands.contains(&egui::ViewportCommand::CancelClose) {
            return Ok(true);
        }
        // An in-app close button goes through the same cancellable path as Alt+F4.
        let info = self
            .input
            .egui_input_mut()
            .viewports
            .entry(ViewportId::ROOT)
            .or_default();
        let mut actions = Default::default();
        egui_winit::process_viewport_commands(ctx, info, root.commands, window, &mut actions);
        if info.close_requested() {
            window.request_redraw();
        }
        for action in actions {
            use egui_winit::ActionRequested;
            let event = match action {
                ActionRequested::Copy => egui::Event::Copy,
                ActionRequested::Cut => egui::Event::Cut,
                ActionRequested::Paste => {
                    egui::Event::Paste(self.input.clipboard_text().unwrap_or_default())
                }
                ActionRequested::Screenshot(_) => continue,
            };
            self.input.egui_input_mut().events.push(event);
            window.request_redraw();
        }
        for (id, delta) in output.textures_delta.set {
            self.painter.set(id, delta);
        }
        let size = window.inner_size();
        if let (false, Some(w), Some(h)) = (
            hidden,
            NonZeroU32::new(size.width),
            NonZeroU32::new(size.height),
        ) {
            self.surface.resize(w, h).map_err(surface_error)?;
            let mut buffer = self.surface.buffer_mut().map_err(surface_error)?;
            let scale = output.pixels_per_point;
            let primitives = ctx.tessellate(output.shapes, scale);
            self.painter
                .paint(&mut buffer, size.width as usize, &primitives, scale);
            window.pre_present_notify();
            buffer.present().map_err(surface_error)?;
        }
        for id in output.textures_delta.free {
            self.painter.textures.remove(&id);
        }
        Ok(false)
    }
}

// Textures and vertex colours are premultiplied sRGBA, packed as AARRGGBB.
// The destination is opaque and softbuffer reserves its high byte.
fn packed(color: Color32) -> u32 {
    u32::from_le_bytes([color.b(), color.g(), color.r(), color.a()])
}

// Interpolate two pairs of channels in parallel with eight fractional bits.
#[inline]
fn mix(a: u32, b: u32, t: u32) -> u32 {
    const MASK: u32 = 0x00ff00ff;
    let pair =
        |a: u32, b: u32| (((a & MASK) * (256 - t) + (b & MASK) * t + 0x00800080) >> 8) & MASK;
    pair(a, b) | (pair(a >> 8, b >> 8) << 8)
}

#[inline]
fn tint(texel: u32, color: u32) -> u32 {
    if color == u32::MAX {
        return texel;
    }
    let channel =
        |shift: u32| ((((texel >> shift) & 255) * ((color >> shift) & 255) + 127) / 255) << shift;
    channel(0) | channel(8) | channel(16) | channel(24)
}

#[inline]
fn over(dst: &mut u32, src: u32) {
    let alpha = src >> 24;
    if alpha == 255 {
        *dst = src & 0xffffff;
    } else if src != 0 {
        // Saturate additive colours too (egui allows RGB > alpha).
        let [b, g, r, _] = mix(*dst, 0, alpha + (alpha >> 7)).to_le_bytes();
        let [sb, sg, sr, _] = src.to_le_bytes();
        *dst = u32::from_le_bytes([
            b.saturating_add(sb),
            g.saturating_add(sg),
            r.saturating_add(sr),
            0,
        ]);
    }
}

struct Texture {
    size: [usize; 2],
    pixels: Vec<u32>,
}

#[derive(Clone, Copy)]
struct Sample {
    lo: usize,
    hi: usize,
    weight: u32,
}

// Normalized UVs address texel centres at (i + 0.5) / size. Clamp at the edges.
fn sample(uv: f32, size: usize) -> Sample {
    let x = (uv * size as f32 - 0.5).clamp(0., (size - 1) as f32);
    let lo = x as usize;
    Sample {
        lo,
        hi: (lo + 1).min(size - 1),
        weight: ((x - lo as f32) * 256. + 0.5) as u32,
    }
}

impl Texture {
    #[inline]
    fn linear(&self, x: Sample, y: Sample) -> u32 {
        let row = |v| {
            let i: usize = v * self.size[0];
            mix(self.pixels[i + x.lo], self.pixels[i + x.hi], x.weight)
        };
        mix(row(y.lo), row(y.hi), y.weight)
    }

    fn at(&self, uv: Pos2) -> u32 {
        self.linear(sample(uv.x, self.size[0]), sample(uv.y, self.size[1]))
    }
}

#[derive(Default)]
struct Painter {
    textures: HashMap<TextureId, Texture>,
    columns: Vec<Sample>,
}

impl Painter {
    fn set(&mut self, id: TextureId, delta: ImageDelta) {
        let size = delta.image.size();
        let pixels: Vec<_> = match delta.image {
            egui::ImageData::Color(image) => image.pixels.iter().copied().map(packed).collect(),
            egui::ImageData::Font(font) => font.srgba_pixels(None).map(packed).collect(),
        };
        if let Some([x, y]) = delta.pos {
            let texture = self
                .textures
                .get_mut(&id)
                .expect("partial update before full texture");
            for (row, src) in pixels.chunks_exact(size[0]).enumerate() {
                let start = (y + row) * texture.size[0] + x;
                texture.pixels[start..start + src.len()].copy_from_slice(src);
            }
        } else {
            self.textures.insert(id, Texture { size, pixels });
        }
    }

    fn paint(
        &mut self,
        pixels: &mut [u32],
        width: usize,
        jobs: &[egui::ClippedPrimitive],
        scale: f32,
    ) {
        pixels.fill(0);
        let height = pixels.len() / width;
        for job in jobs {
            let Primitive::Mesh(mesh) = &job.primitive else {
                continue;
            };
            let Some(texture) = self.textures.get(&mesh.texture_id) else {
                continue;
            };
            let clip = job.clip_rect;
            let mut target = Target {
                pixels,
                width,
                texture,
                left: ((clip.min.x * scale).round() as usize).min(width),
                right: ((clip.max.x * scale).round() as usize).min(width),
                top: ((clip.min.y * scale).round() as usize).min(height),
                bottom: ((clip.max.y * scale).round() as usize).min(height),
            };
            if target.left >= target.right || target.top >= target.bottom {
                continue;
            }
            let vertex = |i: u32| {
                let mut v = mesh.vertices[i as usize];
                v.pos = v.pos * scale;
                v
            };
            let mut indices = mesh.indices.as_slice();
            while let [i, j, k, rest @ ..] = indices {
                let [a, b, c] = [*i, *j, *k].map(vertex);
                indices = rest;
                // Mesh::add_rect_with_uv, glyphs and the launcher's vertical gradients.
                if let [l, m, n, tail @ ..] = rest {
                    if ((l == k && m == j) || (l == j && m == k))
                        && target.rect([a, b, c, vertex(*n)], &mut self.columns)
                    {
                        indices = tail;
                        continue;
                    }
                }
                target.triangle([a, b, c]);
            }
        }
    }
}

struct Target<'a> {
    pixels: &'a mut [u32],
    width: usize,
    texture: &'a Texture,
    left: usize,
    right: usize,
    top: usize,
    bottom: usize,
}

// Half-open scanlines sampled at pixel centres. Shared edges belong to one
// triangle even if the two have different winding.
fn start(x: f32) -> usize {
    (x - 0.5).ceil() as usize
}

fn fraction(x: usize, a: f32, b: f32) -> f32 {
    ((x as f32 + 0.5 - a) / (b - a)).clamp(0., 1.)
}

fn color_at(a: Color32, b: Color32, t: f32) -> u32 {
    mix(packed(a), packed(b), (t * 256. + 0.5) as u32)
}

fn solid(row: &mut [u32], color: u32) {
    if color >> 24 == 255 {
        row.fill(color & 0xffffff);
    } else {
        for pixel in row {
            over(pixel, color);
        }
    }
}

impl Target<'_> {
    fn rect(&mut self, [a, b, c, d]: [Vertex; 4], columns: &mut Vec<Sample>) -> bool {
        if a.pos.y != b.pos.y
            || c.pos.y != d.pos.y
            || a.pos.x != c.pos.x
            || b.pos.x != d.pos.x
            || a.pos.x >= d.pos.x
            || a.pos.y >= d.pos.y
            || a.uv.y != b.uv.y
            || c.uv.y != d.uv.y
            || a.uv.x != c.uv.x
            || b.uv.x != d.uv.x
            || a.color != b.color
            || c.color != d.color
        {
            return false;
        }
        let left = start(a.pos.x).max(self.left);
        let right = start(d.pos.x).min(self.right);
        if left >= right {
            return true;
        }
        let texture = self.texture;
        let constant = (a.uv == d.uv).then(|| texture.at(a.uv));
        if constant.is_none() {
            columns.clear();
            columns.extend((left..right).map(|x| {
                let t = fraction(x, a.pos.x, d.pos.x);
                sample(a.uv.x + t * (d.uv.x - a.uv.x), texture.size[0])
            }));
        }
        for y in start(a.pos.y).max(self.top)..start(d.pos.y).min(self.bottom) {
            let offset = y * self.width;
            let row = &mut self.pixels[offset + left..offset + right];
            let t = fraction(y, a.pos.y, d.pos.y);
            let color = color_at(a.color, d.color, t);
            if let Some(texel) = constant {
                solid(row, tint(texel, color));
            } else {
                let v = sample(a.uv.y + t * (d.uv.y - a.uv.y), texture.size[1]);
                for (pixel, &u) in row.iter_mut().zip(columns.iter()) {
                    over(pixel, tint(texture.linear(u, v), color));
                }
            }
        }
        true
    }

    fn triangle(&mut self, mut vertices: [Vertex; 3]) {
        vertices.sort_unstable_by(|a, b| a.pos.y.total_cmp(&b.pos.y));
        let [a, b, c] = vertices;
        let texture = self.texture;
        let constant = (a.uv == b.uv && b.uv == c.uv).then(|| texture.at(a.uv));
        let flat = a.color == b.color && b.color == c.color;
        for y in start(a.pos.y).max(self.top)..start(c.pos.y).min(self.bottom) {
            let edge = |p: Vertex, q: Vertex| {
                let t = fraction(y, p.pos.y, q.pos.y);
                (
                    p.pos.x + t * (q.pos.x - p.pos.x),
                    p.uv.lerp(q.uv, t),
                    color_at(p.color, q.color, t),
                )
            };
            let mut l = edge(a, c);
            let mut r = if y < start(b.pos.y) {
                edge(a, b)
            } else {
                edge(b, c)
            };
            if l.0 > r.0 {
                std::mem::swap(&mut l, &mut r);
            }
            let left = start(l.0).max(self.left);
            let right = start(r.0).min(self.right);
            if left >= right {
                continue;
            }
            let offset = y * self.width;
            let row = &mut self.pixels[offset + left..offset + right];
            if let Some(texel) = constant.filter(|_| flat) {
                solid(row, tint(texel, l.2));
                continue;
            }
            for (x, pixel) in row.iter_mut().enumerate() {
                let t = fraction(left + x, l.0, r.0);
                let texel = constant.unwrap_or_else(|| texture.at(l.1.lerp(r.1, t)));
                let color = mix(l.2, r.2, (t * 256. + 0.5) as u32);
                over(pixel, tint(texel, color));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, ColorImage, Mesh, Rect, TextureOptions};

    fn paint(painter: &mut Painter, mesh: Mesh, clip_rect: Rect, pixels: &mut [u32], width: usize) {
        let job = egui::ClippedPrimitive {
            clip_rect,
            primitive: Primitive::Mesh(mesh),
        };
        painter.paint(pixels, width, &[job], 1.);
    }

    fn white() -> Painter {
        let mut painter = Painter::default();
        painter.set(
            TextureId::default(),
            ImageDelta::full(
                ColorImage::new([1, 1], Color32::WHITE),
                TextureOptions::LINEAR,
            ),
        );
        painter
    }

    #[test]
    fn clipped_solid_and_premultiplied_triangles_share_one_edge() {
        let mut mesh = Mesh::default();
        let rect = Rect::from_min_max(Pos2::ZERO, pos2(4., 4.));
        mesh.add_colored_rect(rect, Color32::BLUE);
        mesh.add_colored_rect(rect, Color32::from_rgba_premultiplied(128, 0, 0, 128));
        // Reverse the order so the second layer uses the general triangle path.
        mesh.indices[6..].rotate_left(3);
        let mut pixels = [0; 16];
        let clip = Rect::from_min_max(pos2(1., 1.), pos2(3., 3.));
        paint(&mut white(), mesh, clip, &mut pixels, 4);
        let blend = 0x80007f;
        assert_eq!(
            pixels,
            [0, 0, 0, 0, 0, blend, blend, 0, 0, blend, blend, 0, 0, 0, 0, 0]
        );
    }

    #[test]
    fn triangle_interpolates_vertex_colors() {
        let mut mesh = Mesh::default();
        mesh.colored_vertex(Pos2::ZERO, Color32::BLACK);
        mesh.colored_vertex(pos2(2., 0.), Color32::RED);
        mesh.colored_vertex(pos2(0., 2.), Color32::BLUE);
        mesh.add_triangle(0, 1, 2);
        let mut pixels = [0; 4];
        paint(&mut white(), mesh, Rect::EVERYTHING, &mut pixels, 2);
        assert_eq!(pixels, [0x3f0040, 0, 0, 0]);
    }

    #[test]
    fn bilinear_texture_and_partial_update() {
        let mut painter = Painter::default();
        let id = TextureId::Managed(1);
        let mut mesh = Mesh::with_texture(id);
        mesh.add_rect_with_uv(
            Rect::from_min_max(Pos2::ZERO, pos2(3., 3.)),
            Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
            Color32::WHITE,
        );
        let mut pixels = [0; 9];
        painter.set(
            id,
            ImageDelta::full(
                ColorImage::new([2, 2], Color32::RED),
                TextureOptions::LINEAR,
            ),
        );
        paint(&mut painter, mesh.clone(), Rect::EVERYTHING, &mut pixels, 3);
        assert_eq!(pixels, [0xff0000; 9]);
        painter.set(
            id,
            ImageDelta::partial(
                [1, 1],
                ColorImage::new([1, 1], Color32::BLUE),
                TextureOptions::LINEAR,
            ),
        );
        paint(&mut painter, mesh, Rect::EVERYTHING, &mut pixels, 3);
        assert_eq!(pixels[0], 0xff0000);
        assert_eq!(pixels[4], 0xc00040);
        assert_eq!(pixels[8], 0x0000ff);
    }
}
