//! A window drawn by the CPU, for PCs where OpenGL 2.0 isn't available.
//! egui turns the UI into textured triangles; this fills them into a plain pixel buffer.
use crate::app::App;
use eframe::egui::{self, epaint, Color32};
use std::collections::HashMap;
use std::num::NonZeroU32;
use std::rc::Rc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

/// Asks for a redraw at the given time; sent by egui, also from the mouse thread.
struct Repaint(Instant);

struct Win {
    window: Rc<Window>,
    surface: softbuffer::Surface<Rc<Window>, Rc<Window>>,
    input: egui_winit::State,
    app: App,
    canvas: Canvas,
    /// what the canvas holds, to skip painting the same picture again
    seen: Option<u64>,
}

struct Handler {
    ctx: egui::Context,
    win: Option<Win>,
    next: Option<Instant>,
    error: Option<String>,
}

const CANT_OPEN: &str = "the window couldn't be opened, even without the graphics card";

pub fn run() -> Result<(), String> {
    let el = EventLoop::<Repaint>::with_user_event().build().map_err(|e| format!("{CANT_OPEN}: {e}"))?;
    let ctx = egui::Context::default();
    let proxy = std::sync::Mutex::new(el.create_proxy());
    ctx.set_request_repaint_callback(move |i| {
        if let (Some(t), Ok(p)) = (Instant::now().checked_add(i.delay), proxy.lock()) {
            let _ = p.send_event(Repaint(t));
        }
    });
    let mut h = Handler { ctx, win: None, next: None, error: None };
    let ran = el.run_app(&mut h).map_err(|e| e.to_string());
    if let Some(w) = &mut h.win {
        w.window.set_visible(false);
        w.app.finish();
    }
    ran?;
    h.error.map_or(Ok(()), Err)
}

impl Handler {
    fn open(&self, el: &ActiveEventLoop) -> Result<Win, String> {
        let [mut w, mut h] = crate::SIZE;
        let [mut mw, mut mh] = crate::MIN_SIZE;
        if let Some(m) = el.primary_monitor().or_else(|| el.available_monitors().next()) {
            // keep the bottom bar on small screens; room for the title bar and the taskbar
            let s = m.size().to_logical::<f32>(m.scale_factor());
            (w, h) = (w.min(s.width - 16.0).max(200.0), h.min(s.height - 90.0).max(200.0));
            (mw, mh) = (mw.min(w), mh.min(h));
        }
        let attrs = Window::default_attributes()
            .with_title(crate::TITLE)
            .with_inner_size(LogicalSize::new(w, h))
            .with_min_inner_size(LogicalSize::new(mw, mh));
        let window = Rc::new(el.create_window(attrs).map_err(|e| e.to_string())?);
        let sb = softbuffer::Context::new(window.clone()).map_err(|e| e.to_string())?;
        let surface = softbuffer::Surface::new(&sb, window.clone()).map_err(|e| e.to_string())?;
        let input = egui_winit::State::new(
            self.ctx.clone(), egui::ViewportId::ROOT, el, Some(window.scale_factor() as f32), None, Some(2048),
        );
        Ok(Win { window, surface, input, app: App::new(&self.ctx), canvas: Canvas::default(), seen: None })
    }
}

fn fingerprint(w: u32, h: u32, ppp: f32, prims: &[egui::ClippedPrimitive]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut f = std::collections::hash_map::DefaultHasher::new();
    (w, h, ppp.to_bits()).hash(&mut f);
    for p in prims {
        let r = p.clip_rect;
        [r.min.x, r.min.y, r.max.x, r.max.y].map(f32::to_bits).hash(&mut f);
        if let epaint::Primitive::Mesh(m) = &p.primitive {
            (m.indices.len(), m.texture_id).hash(&mut f);
            m.indices.hash(&mut f);
            for v in &m.vertices {
                ([v.pos.x, v.pos.y, v.uv.x, v.uv.y].map(f32::to_bits), v.color).hash(&mut f);
            }
        }
    }
    f.finish()
}

impl Win {
    fn draw(&mut self, ctx: &egui::Context) -> Result<(), String> {
        let size = self.window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else {
            return Ok(()); // minimized
        };
        let raw = self.input.take_egui_input(&self.window);
        let app = &mut self.app;
        let out = ctx.run(raw, |ctx| app.show(ctx));
        self.input.handle_platform_output(&self.window, out.platform_output);
        let meshes = ctx.tessellate(out.shapes, out.pixels_per_point);
        let seen = fingerprint(size.width, size.height, out.pixels_per_point, &meshes);
        if self.seen != Some(seen) || !out.textures_delta.set.is_empty() || !out.textures_delta.free.is_empty() {
            self.canvas.paint(size.width as usize, size.height as usize, out.pixels_per_point, &meshes, &out.textures_delta);
            self.seen = Some(seen);
        }
        self.surface.resize(w, h).map_err(|e| e.to_string())?;
        let mut buf = self.surface.buffer_mut().map_err(|e| e.to_string())?;
        for (d, s) in buf.iter_mut().zip(&self.canvas.px) {
            *d = u32::from_be_bytes([0, s[0], s[1], s[2]]);
        }
        buf.present().map_err(|e| e.to_string())
    }
}

impl ApplicationHandler<Repaint> for Handler {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.win.is_none() {
            match self.open(el) {
                Ok(w) => {
                    w.window.request_redraw();
                    self.win = Some(w);
                }
                Err(e) => {
                    self.error = Some(format!("{CANT_OPEN}: {e}"));
                    el.exit();
                }
            }
        }
    }

    fn user_event(&mut self, _: &ActiveEventLoop, Repaint(t): Repaint) {
        self.next = Some(self.next.map_or(t, |n| n.min(t)));
    }

    fn new_events(&mut self, _: &ActiveEventLoop, _: StartCause) {}

    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, ev: WindowEvent) {
        let Some(w) = &mut self.win else { return };
        match ev {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::RedrawRequested => {
                if let Err(e) = w.draw(&self.ctx) {
                    self.error = Some(format!("the window stopped drawing: {e}"));
                    el.exit();
                }
            }
            ev => {
                if w.input.on_window_event(&w.window, &ev).repaint {
                    w.window.request_redraw();
                }
            }
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        if self.next.is_some_and(|t| t <= Instant::now() + Duration::from_millis(1)) {
            self.next = None;
            if let Some(w) = &self.win {
                w.window.request_redraw();
            }
        }
        el.set_control_flow(self.next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }
}

#[derive(Default)]
struct Texture {
    w: usize,
    h: usize,
    px: Vec<Color32>,
}

#[derive(Default)]
pub struct Canvas {
    w: usize,
    h: usize,
    pub px: Vec<Color32>,
    textures: HashMap<egui::TextureId, Texture>,
}

impl Canvas {
    pub fn paint(&mut self, w: usize, h: usize, ppp: f32, prims: &[egui::ClippedPrimitive], tex: &egui::TexturesDelta) {
        for (id, d) in &tex.set {
            self.update_texture(*id, d);
        }
        (self.w, self.h) = (w, h);
        self.px.clear();
        self.px.resize(w * h, Color32::BLACK);
        for p in prims {
            let epaint::Primitive::Mesh(m) = &p.primitive else { continue };
            let r = p.clip_rect;
            let edge = |v: f32, max: usize| (v * ppp).round().clamp(0.0, max as f32) as i32;
            let clip = [edge(r.min.x, w), edge(r.min.y, h), edge(r.max.x, w), edge(r.max.y, h)];
            if let Some(t) = self.textures.get(&m.texture_id) {
                for i in m.indices.chunks_exact(3) {
                    let v = [i[0], i[1], i[2]].map(|i| m.vertices[i as usize]);
                    triangle(&mut self.px, w, clip, v, ppp, t);
                }
            }
        }
        for id in &tex.free {
            self.textures.remove(id);
        }
    }

    fn update_texture(&mut self, id: egui::TextureId, d: &epaint::ImageDelta) {
        let [w, h] = d.image.size();
        let px: Vec<Color32> = match &d.image {
            egui::ImageData::Color(c) => c.pixels.clone(),
            egui::ImageData::Font(f) => f.srgba_pixels(None).collect(),
        };
        match d.pos {
            None => {
                self.textures.insert(id, Texture { w, h, px });
            }
            Some([x, y]) => {
                if let Some(t) = self.textures.get_mut(&id) {
                    for row in 0..h {
                        let at = (y + row) * t.w + x;
                        t.px[at..at + w].copy_from_slice(&px[row * w..(row + 1) * w]);
                    }
                }
            }
        }
    }
}

/// Multiply two 0-255 values as if they were 0.0-1.0.
fn mul(a: u32, b: u32) -> u32 {
    (a * b + 127) / 255
}

/// Fill one triangle. Pixels exactly on an edge two triangles share belong to only one of them.
fn triangle(out: &mut [Color32], stride: usize, clip: [i32; 4], mut v: [epaint::Vertex; 3], ppp: f32, t: &Texture) {
    // whole 1/256 pixels keep the edge tests exact
    let fix = |p: egui::Pos2| ((p.x * ppp * 256.0).round() as i64, (p.y * ppp * 256.0).round() as i64);
    let side = |a: (i64, i64), b: (i64, i64), p: (i64, i64)| (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0);
    let mut area = side(fix(v[0].pos), fix(v[1].pos), fix(v[2].pos));
    if area == 0 {
        return;
    }
    if area < 0 {
        v.swap(1, 2);
        area = -area;
    }
    let [a, b, c] = v.map(|v| fix(v.pos));
    let lo = |f: fn(&(i64, i64)) -> i64| [a, b, c].iter().map(f).min().unwrap().div_euclid(256) as i32;
    let hi = |f: fn(&(i64, i64)) -> i64| [a, b, c].iter().map(f).max().unwrap().div_euclid(256) as i32 + 1;
    let (x0, x1) = (lo(|p| p.0).max(clip[0]), hi(|p| p.0).min(clip[2]));
    let (y0, y1) = (lo(|p| p.1).max(clip[1]), hi(|p| p.1).min(clip[3]));
    // top and left edges own their pixels, the others don't
    let bias = |a: (i64, i64), b: (i64, i64)| if b.1 < a.1 || (b.1 == a.1 && b.0 > a.0) { 0 } else { -1 };
    let edges = [(b, c, bias(b, c)), (c, a, bias(c, a)), (a, b, bias(a, b))];
    let flat = v[0].color == v[1].color && v[1].color == v[2].color;
    let one_texel = v[0].uv == v[1].uv && v[1].uv == v[2].uv;
    let texel = |u: f32, w: f32| {
        let x = ((u * t.w as f32) as usize).min(t.w - 1);
        let y = ((w * t.h as f32) as usize).min(t.h - 1);
        t.px[y * t.w + x]
    };
    let first = texel(v[0].uv.x, v[0].uv.y);
    let shade = |col: [u32; 4], tx: Color32| {
        let tx = tx.to_array();
        [0, 1, 2, 3].map(|i| mul(col[i], tx[i] as u32))
    };
    let blend = |d: &mut Color32, src: [u32; 4]| {
        if src != [0; 4] {
            let old = d.to_array();
            let new = [0, 1, 2].map(|i| (src[i] + mul(old[i] as u32, 255 - src[3])).min(255) as u8);
            *d = Color32::from_rgb(new[0], new[1], new[2]);
        }
    };
    let flat_col = v[0].color.to_array().map(u32::from);
    for y in y0..y1 {
        // each edge value changes by the same step from pixel to pixel, so the part of the row
        // that is inside can be worked out instead of testing every pixel
        let p = (x0 as i64 * 256 + 128, y as i64 * 256 + 128);
        let e0 = edges.map(|(a, b, _)| side(a, b, p));
        let step = edges.map(|(a, b, _)| -(b.1 - a.1) * 256);
        let (mut from, mut to) = (0i64, (x1 - x0) as i64);
        for i in 0..3 {
            let e = e0[i] + edges[i].2; // inside while e + step * n >= 0
            match step[i] {
                0 if e < 0 => to = 0,
                0 => {}
                s if s > 0 => from = from.max((-e).div_euclid(s) + ((-e).rem_euclid(s) != 0) as i64),
                s => to = to.min(if e < 0 { 0 } else { e / -s + 1 }),
            }
        }
        if from >= to {
            continue;
        }
        let at = y as usize * stride + x0 as usize;
        let row = &mut out[at + from as usize..at + to as usize];
        if flat && one_texel {
            let src = shade(flat_col, first);
            if src[3] == 255 {
                row.fill(Color32::from_rgb(src[0] as u8, src[1] as u8, src[2] as u8));
            } else {
                row.iter_mut().for_each(|d| blend(d, src));
            }
            continue;
        }
        for (n, d) in row.iter_mut().enumerate() {
            let n = from + n as i64;
            let k = [0, 1, 2].map(|i| (e0[i] + step[i] * n) as f32 / area as f32);
            let mix = |f: &dyn Fn(&epaint::Vertex) -> f32| k[0] * f(&v[0]) + k[1] * f(&v[1]) + k[2] * f(&v[2]);
            let col = if flat { flat_col } else { [0, 1, 2, 3].map(|i| mix(&|v| v.color.to_array()[i] as f32).round() as u32) };
            let tx = if one_texel { first } else { texel(mix(&|v| v.uv.x), mix(&|v| v.uv.y)) };
            blend(d, shade(col, tx));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tex() -> Texture {
        Texture { w: 1, h: 1, px: vec![Color32::WHITE] }
    }

    fn vert(x: f32, y: f32, color: Color32) -> epaint::Vertex {
        epaint::Vertex { pos: egui::pos2(x, y), uv: egui::Pos2::ZERO, color }
    }

    #[test]
    fn two_triangles_fill_a_rect_once() {
        // half-transparent, so a pixel drawn twice or not at all shows up
        let c = Color32::from_rgba_premultiplied(100, 100, 100, 100);
        let p = [vert(1.0, 1.0, c), vert(9.0, 1.0, c), vert(9.0, 7.0, c), vert(1.0, 7.0, c)];
        for order in [[0, 1, 2, 0, 2, 3], [0, 2, 1, 3, 2, 0]] {
            let mut px = vec![Color32::BLACK; 100];
            for i in order.chunks(3) {
                triangle(&mut px, 10, [0, 0, 10, 10], [p[i[0]], p[i[1]], p[i[2]]], 1.0, &tex());
            }
            for (i, got) in px.iter().enumerate() {
                let inside = (1..9).contains(&(i % 10)) && (1..7).contains(&(i / 10));
                assert_eq!(got.r(), if inside { 100 } else { 0 }, "pixel {} {}", i % 10, i / 10);
            }
        }
    }

    #[test]
    fn rows_match_a_pixel_by_pixel_test() {
        let mut r = 12345u64;
        let mut rnd = |n: u64| {
            r = r.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (r >> 33) % n
        };
        for _ in 0..3000 {
            let v = [0; 3].map(|_| vert(rnd(2400) as f32 / 100.0 - 2.0, rnd(2400) as f32 / 100.0 - 2.0, Color32::WHITE));
            let clip = [rnd(5) as i32, rnd(5) as i32, 15 + rnd(6) as i32, 15 + rnd(6) as i32];
            let mut px = vec![Color32::BLACK; 400];
            triangle(&mut px, 20, clip, v, 1.0, &tex());
            let q = v.map(|v| ((v.pos.x * 256.0).round() as i64, (v.pos.y * 256.0).round() as i64));
            let side = |a: (i64, i64), b: (i64, i64), p: (i64, i64)| (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0);
            let q = if side(q[0], q[1], q[2]) < 0 { [q[0], q[2], q[1]] } else { q };
            for y in 0..20i64 {
                for x in 0..20i64 {
                    let p = (x * 256 + 128, y * 256 + 128);
                    let inside = side(q[0], q[1], q[2]) != 0 && [(0, 1), (1, 2), (2, 0)].iter().all(|(a, b)| {
                        let (a, b) = (q[*a], q[*b]);
                        side(a, b, p) > 0 || (side(a, b, p) == 0 && (b.1 < a.1 || (b.1 == a.1 && b.0 > a.0)))
                    });
                    let clipped = x < clip[0] as i64 || y < clip[1] as i64 || x >= clip[2] as i64 || y >= clip[3] as i64;
                    assert_eq!(px[(y * 20 + x) as usize] == Color32::WHITE, inside && !clipped, "{q:?} {clip:?} {x} {y}");
                }
            }
        }
    }

    #[test]
    fn clip_and_offscreen_are_safe() {
        let w = Color32::WHITE;
        let mut px = vec![Color32::BLACK; 100];
        triangle(&mut px, 10, [2, 2, 5, 5], [vert(-50.0, -50.0, w), vert(200.0, -50.0, w), vert(-50.0, 200.0, w)], 1.0, &tex());
        assert_eq!(px.iter().filter(|p| **p == w).count(), 9);
    }
}
