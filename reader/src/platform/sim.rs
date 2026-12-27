use super::{Context, Settings, blit_cover, new_renderer};
use crate::Cli;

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

    use super::Context;
    use crate::{Cli, app::App};

    struct SimApp {
        panel_w: u32,
        panel_h: u32,
        app: App,
        tree: Tree<Context>,
        cx: Context,
        hw_brightness: u8,
        hw_auto: Option<bool>,
        hw_warmth: u8,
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
                |ui: Ui<'_, Context>| self.app.build(ui),
            );
            self.tree.layout(&mut self.cx);

            while self.tree.next_wake().is_some_and(|wake| wake <= self.start.elapsed()) && !self.cx.should_quit {
                self.cx.renderer.reset_frame();
                self.tree.build(
                    &mut self.cx,
                    self.start.elapsed(),
                    Input::None,
                    |ui: Ui<'_, Context>| self.app.build(ui),
                );
                self.tree.layout(&mut self.cx);
            }

            if self.cx.brightness != self.hw_brightness {
                self.hw_brightness = self.cx.brightness;
                eprintln!("sim: brightness = {}/24", self.hw_brightness);
            }
            if self.cx.auto_brightness != self.hw_auto {
                self.hw_auto = self.cx.auto_brightness;
                if let Some(enabled) = self.hw_auto {
                    eprintln!("sim: auto_brightness = {enabled}");
                }
            }
            if self.cx.warmth != self.hw_warmth {
                self.hw_warmth = self.cx.warmth;
                eprintln!("sim: warmth = {}/24", self.hw_warmth);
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

            let src = self.cx.renderer.buffer_mut();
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
                let srow = blit_cpu::PixelBuffer::line_mut(src, py);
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
                                super::blit_cover(self.cx.renderer.buffer_mut(), &cover);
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
        let (w, h) = (cli.width as usize, cli.height as usize);
        let pixels: &'static mut [u8] = vec![255u8; w * h].leak();
        // safety: leaked slice stays valid for the lifetime of the simulator process
        let renderer = unsafe {
            super::new_renderer(std::ptr::NonNull::from(pixels).cast(), w, h, w, cli.font_path.as_deref())?
        };
        let cx = Context {
            renderer,
            worker,
            settings,
            brightness: 12,
            auto_brightness: Some(false),
            warmth: 6,
            battery: Some((84, true)),
            full_flash: false,
            should_quit: false,
        };
        let mut app = App::new(initial_dir);
        app.resume_if_needed(&cx.settings, cx.worker);

        let mut tree = Tree::new(LogicalSize::new(cli.width as f32, cli.height as f32));
        tree.set_slop(Slop::new().touch(24.0).mouse(4.0));
        let mut sim = SimApp {
            panel_w: cli.width,
            panel_h: cli.height,
            app,
            tree,
            hw_brightness: cx.brightness,
            hw_auto: cx.auto_brightness,
            hw_warmth: cx.warmth,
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
