use blit::{LogicalRect, Paint};
use blit_cpu::{Renderer, RendererConfig, Scanline, VecBuffer};

use super::{Context, Settings};
use crate::{
    Cli,
    comic::DecodeWorker,
    font::FontdueText,
    pixel::{Gray8, GrayPage, paint_gray_page},
};

struct SimContext {
    renderer: Renderer<VecBuffer<Gray8>, Scanline>,
    worker: &'static DecodeWorker,
    brightness: u8,
    auto_brightness: bool,
    warmth: u8,
    settings: Settings,
    should_quit: bool,
}

impl SimContext {
    fn new(
        width: u32,
        height: u32,
        font_path: Option<&std::path::Path>,
        settings: Settings,
        worker: &'static DecodeWorker,
    ) -> Result<Self, String> {
        let text = FontdueText::load(font_path)?;
        let config = RendererConfig {
            damage_tile_size: 32,
            glyph_cache_capacity: 2 * 1024 * 1024,
        };
        let renderer = Renderer::new(
            VecBuffer::<Gray8>::new(width as usize, height as usize),
            Box::new(text),
            config,
        )
        .strategy(Scanline::default());
        Ok(Self {
            renderer,
            worker,
            brightness: 12,
            auto_brightness: false,
            warmth: 6,
            settings,
            should_quit: false,
        })
    }
}

impl blit::Context for SimContext {
    type Scalar = f32;
}

impl blit::HasFrameStore for SimContext {
    fn store(&self) -> &blit::FrameStore {
        self.renderer.store()
    }

    fn store_mut(&mut self) -> blit::FrameStoreMut<'_> {
        self.renderer.store_mut()
    }
}

impl blit_gui::Context for SimContext {
    fn text(&mut self) -> &mut dyn blit_gui::text::TextSystem {
        self.renderer.text()
    }
}

impl<T> Paint<T> for SimContext
where
    Renderer<VecBuffer<Gray8>, Scanline>: Paint<T, Scalar = f32>,
{
    fn paint(&mut self, bounds: LogicalRect, command: &T) {
        self.renderer.paint(bounds, command);
    }
}

impl Paint<GrayPage> for SimContext {
    fn paint(&mut self, bounds: LogicalRect, command: &GrayPage) {
        paint_gray_page(&mut self.renderer, bounds, command, false);
    }
}

impl Context for SimContext {
    fn brightness(&self) -> u8 {
        self.brightness
    }

    fn set_brightness(&mut self, value: u8) {
        self.brightness = value.min(24);
        eprintln!("sim: brightness = {}/24", self.brightness);
    }

    fn auto_brightness(&self) -> Option<bool> {
        Some(self.auto_brightness)
    }

    fn set_auto_brightness(&mut self, enabled: bool) {
        self.auto_brightness = enabled;
        eprintln!("sim: auto_brightness = {}", self.auto_brightness);
    }

    fn warmth(&self) -> u8 {
        self.warmth
    }

    fn set_warmth(&mut self, value: u8) {
        self.warmth = value.min(24);
        eprintln!("sim: warmth = {}/24", self.warmth);
    }

    fn battery(&self) -> Option<(u8, bool)> {
        Some((84, true))
    }

    fn settings(&mut self) -> &mut Settings {
        &mut self.settings
    }

    fn worker(&self) -> &DecodeWorker {
        self.worker
    }

    fn quit(&mut self) {
        self.should_quit = true;
    }
}

pub fn run(cli: Cli) -> Result<(), String> {
    window::run(cli)
}

mod window {
    use std::{
        num::NonZeroU32,
        sync::Arc,
        time::Instant,
    };

    use blit::{
        LogicalSize, Point, Slop, Tree, Ui,
        input::{Input, TouchPhase},
    };
    use softbuffer::{Context as SbContext, Surface};
    use winit::{
        application::ApplicationHandler,
        dpi::LogicalSize as WinLogicalSize,
        event::{ElementState, MouseButton, WindowEvent},
        event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
        keyboard::{Key, NamedKey},
        window::{Window, WindowAttributes, WindowId},
    };

    use super::SimContext;
    use crate::{Cli, app::App};

    struct SimApp {
        panel_w: u32,
        panel_h: u32,
        app: App,
        tree: Tree<SimContext>,
        cx: SimContext,
        window: Option<Arc<Window>>,
        surface: Option<Surface<Arc<Window>, Arc<Window>>>,
        win_w: u32,
        win_h: u32,
        cursor_px: Point<f32>,
        dragging: bool,
        pending_move: Option<Point<f32>>,
        start: Instant,
        first_frame: bool,
    }

    impl SimApp {
        fn map_cursor(&self, x: f64, y: f64) -> Point<f32> {
            let sx = self.panel_w as f32 / self.win_w.max(1) as f32;
            let sy = self.panel_h as f32 / self.win_h.max(1) as f32;
            Point::new(
                (x as f32 * sx).clamp(0.0, self.panel_w as f32),
                (y as f32 * sy).clamp(0.0, self.panel_h as f32),
            )
        }

        fn step_and_present(&mut self, input: Input<f32>) {
            self.cx.renderer.reset_frame();
            self.tree.build(
                &mut self.cx,
                self.start.elapsed(),
                input,
                |ui: Ui<'_, SimContext>| self.app.build(ui),
            );
            self.tree.layout(&mut self.cx);

            while self.tree.next_wake().is_some_and(|wake| wake <= self.start.elapsed()) && !self.cx.should_quit {
                self.cx.renderer.reset_frame();
                self.tree.build(
                    &mut self.cx,
                    self.start.elapsed(),
                    Input::None,
                    |ui: Ui<'_, SimContext>| self.app.build(ui),
                );
                self.tree.layout(&mut self.cx);
            }

            self.tree.paint(
                &mut self.cx,
                |cx, area, radius| cx.renderer.push_clip(area, radius),
                |cx| cx.renderer.pop_clip(),
            );
            self.cx.renderer.render(if self.first_frame { 0 } else { 1 });
            self.first_frame = false;
            self.present();
        }

        fn present(&mut self) {
            let Some(surface) = &mut self.surface else {
                return;
            };
            let Ok(mut buffer) = surface.buffer_mut() else {
                return;
            };

            let src = self.cx.renderer.buffer().pixels();
            let bright = 0.65 + 0.35 * (f32::from(self.cx.brightness) / 24.0);
            let warm = f32::from(self.cx.warmth) / 24.0;
            let g_scale = 1.0 - 0.10 * warm;
            let b_scale = 1.0 - 0.28 * warm;
            let mut lut = [0u32; 256];
            for (i, slot) in lut.iter_mut().enumerate() {
                let luma = i as f32 * bright;
                let r = (luma as u32).min(255);
                let g = ((luma * g_scale) as u32).min(255);
                let b = ((luma * b_scale) as u32).min(255);
                *slot = (r << 16) | (g << 8) | b;
            }
            let pw = self.panel_w as usize;
            let ph = self.panel_h as usize;
            let ww = self.win_w as usize;
            let wh = self.win_h as usize;

            for wy in 0..wh {
                let py = (wy * ph) / wh.max(1);
                let srow = &src[py * pw..(py + 1) * pw];
                let drow = &mut buffer[wy * ww..(wy + 1) * ww];
                for (wx, dst) in drow.iter_mut().enumerate() {
                    let px = (wx * pw) / ww.max(1);
                    *dst = lut[usize::from(srow[px].0)];
                }
            }
            let _ = buffer.present();
        }
    }

    impl ApplicationHandler<()> for SimApp {
        fn user_event(&mut self, _event_loop: &ActiveEventLoop, _event: ()) {
            if self.app.drain_decoded(self.cx.worker) {
                self.step_and_present(Input::None);
            }
        }

        fn resumed(&mut self, event_loop: &ActiveEventLoop) {
            if self.window.is_some() {
                return;
            }
            let attrs = WindowAttributes::default()
                .with_title(format!("comically simulator ({}x{})", self.panel_w, self.panel_h))
                .with_inner_size(WinLogicalSize::new(self.panel_w / 2, self.panel_h / 2));
            let window = Arc::new(event_loop.create_window(attrs).expect("create sim window"));
            let context = SbContext::new(window.clone()).expect("softbuffer context");
            let mut surface = Surface::new(&context, window.clone()).expect("softbuffer surface");
            let size = window.inner_size();
            self.win_w = size.width.max(1);
            self.win_h = size.height.max(1);
            let _ = surface.resize(
                NonZeroU32::new(self.win_w).unwrap(),
                NonZeroU32::new(self.win_h).unwrap(),
            );
            self.window = Some(window);
            self.surface = Some(surface);
            self.step_and_present(Input::None);
        }

        fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
            if let Some(pos) = self.pending_move.take() {
                self.step_and_present(Input::Touch {
                    id: 0,
                    position: pos,
                    phase: TouchPhase::Move,
                });
                if self.cx.should_quit {
                    event_loop.exit();
                    return;
                }
            }
            if let Some(deadline) = self.tree.next_wake()
                && self.start.elapsed() >= deadline
            {
                self.step_and_present(Input::None);
                if self.cx.should_quit {
                    event_loop.exit();
                    return;
                }
            }
            if let Some(deadline) = self.tree.next_wake() {
                event_loop.set_control_flow(ControlFlow::WaitUntil(self.start + deadline));
            } else {
                event_loop.set_control_flow(ControlFlow::Wait);
            }
        }

        fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
            match event {
                WindowEvent::CloseRequested => event_loop.exit(),
                WindowEvent::Focused(false) => {
                    self.pending_move = None;
                    if self.dragging {
                        self.dragging = false;
                        self.step_and_present(Input::Touch {
                            id: 0,
                            position: self.cursor_px,
                            phase: TouchPhase::Cancel,
                        });
                    }
                }
                WindowEvent::Resized(size) => {
                    if size.width > 0 && size.height > 0 {
                        self.win_w = size.width;
                        self.win_h = size.height;
                        if let Some(surface) = &mut self.surface {
                            let _ = surface.resize(
                                NonZeroU32::new(self.win_w).unwrap(),
                                NonZeroU32::new(self.win_h).unwrap(),
                            );
                        }
                        self.step_and_present(Input::None);
                    }
                }
                WindowEvent::RedrawRequested => self.step_and_present(Input::None),
                WindowEvent::CursorMoved { position, .. } => {
                    self.cursor_px = self.map_cursor(position.x, position.y);
                    if self.dragging {
                        self.pending_move = Some(self.cursor_px);
                    }
                }
                WindowEvent::MouseInput {
                    state,
                    button: MouseButton::Left,
                    ..
                } => {
                    self.pending_move = None;
                    let phase = match state {
                        ElementState::Pressed => {
                            self.dragging = true;
                            TouchPhase::Down
                        }
                        ElementState::Released => {
                            self.dragging = false;
                            TouchPhase::Up
                        }
                    };
                    self.step_and_present(Input::Touch {
                        id: 0,
                        position: self.cursor_px,
                        phase,
                    });
                }
                WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                    match &event.logical_key {
                        Key::Named(NamedKey::Escape) => event_loop.exit(),
                        Key::Character(c) if c.eq_ignore_ascii_case("s") => {
                            if let Some(cover) = self.app.sleep_cover(&mut self.cx) {
                                use blit_cpu::PixelBuffer;
                                let buf = self.cx.renderer.buffer_mut();
                                for y in 0..buf.height() {
                                    buf.line_mut(y).fill(super::Gray8(255));
                                }
                                let ox = buf.width().saturating_sub(cover.width as usize) / 2;
                                let oy = buf.height().saturating_sub(cover.height as usize) / 2;
                                let cw = (cover.width as usize).min(buf.width().saturating_sub(ox));
                                let ch = (cover.height as usize).min(buf.height().saturating_sub(oy));
                                for y in 0..ch {
                                    let src = &cover.pixels[y * cover.width as usize..y * cover.width as usize + cw];
                                    let dst = &mut buf.line_mut(oy + y)[ox..ox + cw];
                                    for (d, &s) in dst.iter_mut().zip(src) {
                                        *d = super::Gray8(s);
                                    }
                                }
                                self.present();
                            }
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
            if self.cx.should_quit {
                event_loop.exit();
            }
        }
    }

    pub fn run(cli: Cli) -> Result<(), String> {
        let settings = super::Settings::load(cli.comics_dir, cli.state_file.as_deref());
        let initial_dir = settings.dir.clone();
        let event_loop = EventLoop::<()>::with_user_event().build().map_err(|e| e.to_string())?;
        event_loop.set_control_flow(ControlFlow::Wait);
        let proxy = event_loop.create_proxy();
        let worker = crate::comic::DecodeWorker::spawn((cli.width, cli.height), move || {
            let _ = proxy.send_event(());
        });
        let cx = SimContext::new(cli.width, cli.height, cli.font_path.as_deref(), settings, worker)?;
        let mut app = App::new(initial_dir);
        app.resume_if_needed(&cx.settings, cx.worker);

        let mut tree = Tree::new(LogicalSize::new(cli.width as f32, cli.height as f32));
        tree.set_slop(Slop::new().touch(24.0).mouse(4.0));
        let mut sim = SimApp {
            panel_w: cli.width,
            panel_h: cli.height,
            app,
            tree,
            cx,
            window: None,
            surface: None,
            win_w: cli.width / 2,
            win_h: cli.height / 2,
            cursor_px: Point::new(0.0, 0.0),
            dragging: false,
            pending_move: None,
            start: Instant::now(),
            first_frame: true,
        };

        let result = event_loop.run_app(&mut sim).map_err(|e| e.to_string());
        sim.cx.settings.save(cli.state_file.as_deref());
        result
    }
}
