mod fb;
mod input;

use std::{
    cell::Cell,
    process::Command,
    ptr::NonNull,
    sync::mpsc,
    time::{Duration, Instant},
};

use blit::{FrameInfo, LogicalRect, LogicalSize, Paint, Tree, Ui, input::Input};
use blit_cpu::{PixelBuffer, Renderer, RendererConfig, Scanline};
use blit_executor::LocalExecutor;

use self::{
    fb::{KindleFb, Waveform},
    input::{TouchCalibration, TouchInput},
};
use super::{Context, Settings};
use crate::{
    Cli,
    app::App,
    font::FontdueText,
    pixel::{Gray8, GrayPage, paint_gray_page},
};

/// direct stride aware 8bpp buffer over mmap'd /dev/fb0
struct DirectBuffer {
    ptr: NonNull<Gray8>,
    width: usize,
    height: usize,
    stride: usize,
}

impl DirectBuffer {
    /// safety: ptr must stay valid and writable for at least height * stride bytes while used
    unsafe fn new(ptr: NonNull<u8>, width: usize, height: usize, stride: usize) -> Self {
        Self {
            ptr: ptr.cast(),
            width,
            height,
            stride,
        }
    }
}

impl PixelBuffer for DirectBuffer {
    type Pixel = Gray8;

    fn width(&self) -> usize {
        self.width
    }

    fn height(&self) -> usize {
        self.height
    }

    fn line_mut(&mut self, line: usize) -> &mut [Gray8] {
        assert!(line < self.height);
        // safety: caller guarantees ptr covers height * stride bytes and Gray8 is transparent over u8
        unsafe { std::slice::from_raw_parts_mut(self.ptr.as_ptr().add(line * self.stride), self.width) }
    }
}

#[derive(Clone, Copy, Default)]
struct BatteryCache {
    at: Option<Instant>,
    reading: Option<(u8, bool)>,
}

struct KindleContext {
    renderer: Renderer<DirectBuffer, Scanline>,
    brightness: u8,
    auto_brightness: Option<bool>,
    warmth: u8,
    battery_cache: Cell<BatteryCache>,
    settings: Settings,
    full_flash: bool,
    should_quit: bool,
}

impl blit::Context for KindleContext {
    type Scalar = f32;
}

impl blit::HasFrameStore for KindleContext {
    fn store(&self) -> &blit::FrameStore {
        self.renderer.store()
    }

    fn store_mut(&mut self) -> blit::FrameStoreMut<'_> {
        self.renderer.store_mut()
    }
}

impl blit_widget::Context for KindleContext {
    const SLOP: f32 = 24.0;
    const MOUSE_SLOP: f32 = 4.0;
}

impl blit_gui::Context for KindleContext {
    fn text(&mut self) -> &mut dyn blit_gui::text::TextSystem {
        self.renderer.text()
    }
}

impl<T> Paint<T> for KindleContext
where
    Renderer<DirectBuffer, Scanline>: Paint<T, Scalar = f32>,
{
    fn paint(&mut self, bounds: LogicalRect, command: &T) {
        self.renderer.paint(bounds, command);
    }
}

impl Paint<GrayPage> for KindleContext {
    fn paint(&mut self, bounds: LogicalRect, command: &GrayPage) {
        paint_gray_page(&mut self.renderer, bounds, command, self.settings.dark_mode);
    }
}

impl Context for KindleContext {
    fn brightness(&self) -> u8 {
        self.brightness
    }

    fn set_brightness(&mut self, value: u8) {
        let next = value.min(24);
        if next != self.brightness {
            self.brightness = next;
            lipc_set_int("com.lab126.powerd", "flIntensity", i32::from(self.brightness));
        }
    }

    fn auto_brightness(&self) -> Option<bool> {
        self.auto_brightness
    }

    fn set_auto_brightness(&mut self, enabled: bool) {
        if self.auto_brightness != Some(enabled) {
            self.auto_brightness = Some(enabled);
            lipc_set_int("com.lab126.powerd", "flAuto", i32::from(enabled));
            if let Some(b) = lipc_get_u8("com.lab126.powerd", "flIntensity") {
                self.brightness = b.min(24);
            }
        }
    }

    fn warmth(&self) -> u8 {
        self.warmth
    }

    fn set_warmth(&mut self, value: u8) {
        let next = value.min(24);
        if next != self.warmth {
            self.warmth = next;
            lipc_set_int("com.lab126.powerd", "currentAmberLevel", i32::from(self.warmth));
        }
    }

    fn battery(&self) -> Option<(u8, bool)> {
        let cached = self.battery_cache.get();
        if cached.at.is_some_and(|t| t.elapsed() < Duration::from_secs(30)) {
            return cached.reading;
        }
        let mut pct = None;
        let mut charging = false;
        if let Ok(entries) = std::fs::read_dir("/sys/class/power_supply") {
            for entry in entries.flatten() {
                let path = entry.path();
                if pct.is_none() {
                    pct = std::fs::read_to_string(path.join("capacity"))
                        .ok()
                        .and_then(|s| s.trim().parse::<u8>().ok());
                }
                if !charging {
                    let status_charging = std::fs::read_to_string(path.join("status"))
                        .ok()
                        .is_some_and(|s| s.trim().eq_ignore_ascii_case("charging"));
                    let flag_charging = std::fs::read_to_string(path.join("charging"))
                        .ok()
                        .is_some_and(|s| s.trim() == "1");
                    charging = status_charging || flag_charging;
                }
            }
        }
        let fresh = pct
            .or_else(|| lipc_get_u8("com.lab126.powerd", "battLevel"))
            .map(|p| (p, charging));
        self.battery_cache.set(BatteryCache {
            at: Some(Instant::now()),
            reading: fresh,
        });
        fresh
    }

    fn settings(&mut self) -> &mut Settings {
        &mut self.settings
    }

    fn request_full_flash(&mut self) {
        self.full_flash = true;
    }

    fn quit(&mut self) {
        self.should_quit = true;
    }
}

fn lipc_get_u8(service: &str, prop: &str) -> Option<u8> {
    let out = std::process::Command::new("lipc-get-prop")
        .args([service, prop])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    std::str::from_utf8(&out.stdout).ok()?.trim().parse().ok()
}

fn lipc_set_int(service: &str, prop: &str, value: i32) {
    let _ = std::process::Command::new("lipc-set-prop")
        .args([service, prop, &value.to_string()])
        .status();
}

pub fn run(cli: Cli) -> Result<(), String> {
    let mut fb = KindleFb::open().map_err(|e| format!("fb open failed: {e}"))?;
    let info = fb.info().clone();
    eprintln!(
        "comically: {} ({}x{}, stride {}, {}bpp, inverted={})",
        info.id, info.width, info.height, info.stride, info.bpp, info.inverted_grayscale
    );
    if info.bpp != 8 || info.inverted_grayscale {
        return Err(format!(
            "direct 8bpp non-inverted fb expected (got {}bpp, inverted={})",
            info.bpp, info.inverted_grayscale
        ));
    }

    let mut touch = TouchInput::open_auto(TouchCalibration {
        width: info.width as f32,
        height: info.height as f32,
        swap_axes: false,
        mirror_x: false,
        mirror_y: false,
    })
    .map_err(|e| format!("touch open failed: {e}"))?;

    let text = FontdueText::load(cli.font_path.as_deref())?;
    let config = RendererConfig {
        damage_tile_size: 32,
        glyph_cache_capacity: 2 * 1024 * 1024,
    };
    // safety: fb stays alive for the entire duration of run
    let direct_fb = unsafe {
        DirectBuffer::new(
            fb.ptr(),
            info.width as usize,
            info.height as usize,
            info.stride as usize,
        )
    };
    let renderer = Renderer::new(direct_fb, Box::new(text), config).strategy(Scanline::default());
    let settings = Settings::load(cli.comics_dir, cli.state_file.as_deref());
    let initial_dir = settings.dir.clone();
    let mut cx = KindleContext {
        renderer,
        brightness: lipc_get_u8("com.lab126.powerd", "flIntensity").unwrap_or(12),
        auto_brightness: lipc_get_u8("com.lab126.powerd", "flAuto").map(|v| v != 0),
        warmth: lipc_get_u8("com.lab126.powerd", "currentAmberLevel").unwrap_or(0),
        battery_cache: Cell::new(BatteryCache::default()),
        settings,
        full_flash: true,
        should_quit: false,
    };
    let mut tree = Tree::default();

    let wake_fd = unsafe { libc::eventfd(0, libc::EFD_NONBLOCK | libc::EFD_CLOEXEC) };
    if wake_fd < 0 {
        return Err(format!("eventfd failed: {}", std::io::Error::last_os_error()));
    }
    let executor = LocalExecutor::new(move || wake_eventfd(wake_fd));
    let (power_tx, power_rx) = mpsc::channel();
    std::thread::spawn(move || {
        loop {
            let Ok(out) = Command::new("lipc-wait-event")
                .args(["com.lab126.powerd", "goingToScreenSaver,outOfScreenSaver"])
                .output()
            else {
                break;
            };
            let line = String::from_utf8_lossy(&out.stdout);
            let ev = if line.contains("goingToScreenSaver") {
                Some(PowerEvent::Sleep)
            } else if line.contains("outOfScreenSaver") {
                Some(PowerEvent::Wake)
            } else {
                None
            };
            if let Some(ev) = ev {
                if power_tx.send(ev).is_err() {
                    break;
                }
                wake_eventfd(wake_fd);
            }
        }
    });
    let mut app = App::new(initial_dir, (info.width, info.height), executor.root());
    app.resume_if_needed(&cx.settings);
    let screen = LogicalSize::new(info.width as f32, info.height as f32);

    // wipe any leftover kindle or kual framebuffer content before the first frame
    {
        let buf = cx.renderer.buffer_mut();
        for y in 0..buf.height() {
            buf.line_mut(y).fill(Gray8(255));
        }
        let _ = fb.refresh((0, 0, info.width, info.height), Waveform::Gc16, true, cx.settings.dark_mode);
        cx.renderer.invalidate_all();
    }

    let start = Instant::now();
    let mut last_activity_poke = start;
    let mut pending_input = Input::None;
    let mut sleeping = false;

    loop {
        while let Ok(ev) = power_rx.try_recv() {
            match ev {
                PowerEvent::Sleep => {
                    sleeping = true;
                    cx.settings.save(cli.state_file.as_deref());
                    if let Some(cover) = app.sleep_cover(&mut cx) {
                        let buf = cx.renderer.buffer_mut();
                        for y in 0..buf.height() {
                            buf.line_mut(y).fill(Gray8(255));
                        }
                        let ox = buf.width().saturating_sub(cover.width as usize) / 2;
                        let oy = buf.height().saturating_sub(cover.height as usize) / 2;
                        let copy_w = (cover.width as usize).min(buf.width().saturating_sub(ox));
                        let copy_h = (cover.height as usize).min(buf.height().saturating_sub(oy));
                        for y in 0..copy_h {
                            let src = &cover.pixels[y * cover.width as usize..y * cover.width as usize + copy_w];
                            let dst = &mut buf.line_mut(oy + y)[ox..ox + copy_w];
                            for (d, &s) in dst.iter_mut().zip(src) {
                                *d = Gray8(s);
                            }
                        }
                        let _ = fb.refresh((0, 0, info.width, info.height), Waveform::Gc16, true, false);
                    }
                }
                PowerEvent::Wake => {
                    sleeping = false;
                    if let Some(b) = lipc_get_u8("com.lab126.powerd", "flIntensity") {
                        cx.brightness = b.min(24);
                    }
                    cx.auto_brightness = lipc_get_u8("com.lab126.powerd", "flAuto").map(|v| v != 0);
                    cx.request_full_flash();
                    last_activity_poke = Instant::now();
                    pending_input = Input::None;
                }
            }
        }

        if !sleeping {
            executor.run_ready(&mut app);
            let mut prev_dark = cx.settings.dark_mode;
            cx.renderer.reset_frame();
            tree.build(
                &mut cx,
                FrameInfo::new(screen),
                start.elapsed(),
                pending_input,
                |ui: Ui<'_, KindleContext>| app.build(ui),
            );
            tree.layout(&mut cx);

            while (tree.has_pending_redraw() || cx.settings.dark_mode != prev_dark) && !cx.should_quit {
                prev_dark = cx.settings.dark_mode;
                cx.renderer.reset_frame();
                tree.build(
                    &mut cx,
                    FrameInfo::new(screen),
                    start.elapsed(),
                    Input::None,
                    |ui: Ui<'_, KindleContext>| app.build(ui),
                );
                tree.layout(&mut cx);
            }

            let full_flash = std::mem::take(&mut cx.full_flash);
            if full_flash {
                cx.renderer.invalidate_all();
            }
            tree.paint(
                &mut cx,
                |cx, area, radius| cx.renderer.push_clip(area, radius),
                |cx| cx.renderer.pop_clip(),
            );
            cx.renderer.render(if full_flash { 0 } else { 1 });

            let mut dirty: Option<(i32, i32, i32, i32)> = None;
            for rect in cx.renderer.damage() {
                let x0 = rect.x.max(0);
                let y0 = rect.y.max(0);
                let x1 = (rect.x + rect.width).min(info.width as i32);
                let y1 = (rect.y + rect.height).min(info.height as i32);
                if x1 <= x0 || y1 <= y0 {
                    continue;
                }
                dirty = Some(match dirty {
                    Some((ax0, ay0, ax1, ay1)) => (ax0.min(x0), ay0.min(y0), ax1.max(x1), ay1.max(y1)),
                    None => (x0, y0, x1, y1),
                });
            }

            if let Some((x0, y0, x1, y1)) = dirty {
                let inverted = cx.settings.dark_mode;
                if full_flash {
                    let _ = fb.refresh((0, 0, info.width, info.height), Waveform::Gc16, true, inverted);
                } else {
                    let _ = fb.refresh(
                        (y0 as u32, x0 as u32, (x1 - x0) as u32, (y1 - y0) as u32),
                        Waveform::Auto,
                        false,
                        inverted,
                    );
                }
            }

            if cx.should_quit {
                break;
            }
        }

        loop {
            let timeout_ms = if sleeping {
                -1
            } else {
                tree.next_timer_deadline().map_or(-1, |deadline| {
                    deadline
                        .saturating_sub(start.elapsed())
                        .as_millis()
                        .clamp(1, i32::MAX as u128) as libc::c_int
                })
            };
            match touch.poll_event(wake_fd, timeout_ms) {
                Ok(Some(ev)) => {
                    if !sleeping && last_activity_poke.elapsed() >= Duration::from_secs(60) {
                        last_activity_poke = Instant::now();
                        lipc_set_int("com.lab126.powerd", "touchScreenSaverTimeout", 1);
                    }
                    pending_input = if sleeping { Input::None } else { ev };
                    break;
                }
                Ok(None) => {
                    pending_input = Input::None;
                    break;
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => {
                    unsafe { libc::close(wake_fd) };
                    return Err(format!("touch read failed: {e}"));
                }
            }
        }
    }

    // clear framebuffer and flash white before returning control to kindle wm
    let buf = cx.renderer.buffer_mut();
    for y in 0..buf.height() {
        buf.line_mut(y).fill(Gray8(255));
    }
    let _ = fb.refresh((0, 0, info.width, info.height), Waveform::Gc16, true, false);
    cx.settings.save(cli.state_file.as_deref());
    unsafe { libc::close(wake_fd) };
    Ok(())
}

enum PowerEvent {
    Sleep,
    Wake,
}

fn wake_eventfd(fd: libc::c_int) {
    let one = 1u64;
    // safety: writing 8 bytes wakes eventfd
    unsafe {
        libc::write(fd, (&one as *const u64).cast(), 8);
    }
}
