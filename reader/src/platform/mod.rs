#[cfg(all(target_os = "linux", target_arch = "arm"))]
mod kindle;
#[cfg(not(all(target_os = "linux", target_arch = "arm")))]
mod sim;

use std::{
    collections::HashMap,
    fmt::Write,
    fs,
    path::{Path, PathBuf},
    ptr::NonNull,
    time::{SystemTime, UNIX_EPOCH},
};

use blit_cpu::{PixelBuffer, Renderer, RendererConfig, Scanline};

#[cfg(all(target_os = "linux", target_arch = "arm"))]
pub use self::kindle::run;
#[cfg(not(all(target_os = "linux", target_arch = "arm")))]
pub use self::sim::run;
use crate::{
    comic::DecodeWorker,
    font::FontdueText,
    pixel::{Gray8, GrayPage},
};

pub type Platform = Renderer<DirectBuffer, Scanline>;

/// direct stride aware 8bpp buffer over a caller owned pixel allocation or mmap'd framebuffer
pub struct DirectBuffer {
    ptr: NonNull<Gray8>,
    width: usize,
    height: usize,
    stride: usize,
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

pub struct Context {
    pub renderer: Platform,
    pub worker: &'static DecodeWorker,
    pub settings: Settings,
    pub brightness: u8,
    pub auto_brightness: Option<bool>,
    pub warmth: u8,
    pub battery: Option<(u8, bool)>,
    pub full_flash: bool,
    pub should_quit: bool,
}

impl blit::Context for Context {
    type Scalar = f32;
    type Platform = Platform;

    fn platform(&self) -> &Platform {
        &self.renderer
    }

    fn platform_mut(&mut self) -> &mut Platform {
        &mut self.renderer
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub rtl: bool,
    pub view: LibraryView,
    pub flash_interval: Option<u32>,
    pub dither: bool,
    pub contrast: Contrast,
    pub auto_crop: bool,
    pub rotate_spreads: bool,
    pub panel_zoom_ms: Option<u32>,
    pub dark_mode: bool,
    pub dir: PathBuf,
    pub cache_dir: Option<PathBuf>,
    pub last_book: Option<PathBuf>,
    pub in_reader: bool,
    pub progress: HashMap<PathBuf, BookProgress>,
}

impl Settings {
    pub fn load(start_dir: PathBuf, state_file: Option<&Path>) -> Self {
        let mut s = Self {
            rtl: true,
            view: LibraryView::Grid,
            flash_interval: Some(6),
            dither: true,
            contrast: Contrast::Off,
            auto_crop: false,
            rotate_spreads: false,
            panel_zoom_ms: Some(450),
            dark_mode: false,
            dir: start_dir,
            cache_dir: state_file.and_then(|p| p.parent()).map(|p| p.join("thumbs")),
            last_book: None,
            in_reader: false,
            progress: HashMap::new(),
        };
        if let Some(dir) = &s.cache_dir {
            let _ = fs::create_dir_all(dir);
        }
        let Some(raw) = state_file.and_then(|p| fs::read_to_string(p).ok()) else {
            return s;
        };

        for line in raw.lines().map(str::trim).filter(|l| !l.is_empty()) {
            let Some((k, v)) = line.split_once('=') else {
                let p = PathBuf::from(line);
                if p.is_dir() {
                    s.dir = p;
                }
                continue;
            };
            match k {
                "dir" => {
                    let p = PathBuf::from(v);
                    if p.is_dir() {
                        s.dir = p;
                    }
                }
                "view" => s.view = if v == "list" { LibraryView::List } else { LibraryView::Grid },
                "rtl" => s.rtl = v != "0",
                "flash" => s.flash_interval = if v == "off" { None } else { v.parse().ok() },
                "dither" => s.dither = v != "0",
                "contrast" => {
                    s.contrast = match v {
                        "auto" => Contrast::Auto,
                        "high" | "1" => Contrast::High,
                        _ => Contrast::Off,
                    }
                }
                "auto_crop" => s.auto_crop = v == "1",
                "rotate_spreads" => s.rotate_spreads = v == "1",
                "panel_zoom" => {
                    s.panel_zoom_ms = match v {
                        "off" => None,
                        n => n.parse::<u32>().ok().map(|ms| ms.clamp(150, 2000)).or(s.panel_zoom_ms),
                    }
                }
                "dark" => s.dark_mode = v == "1",
                "last_book" => {
                    let p = PathBuf::from(v);
                    if p.exists() {
                        s.last_book = Some(p);
                    }
                }
                "in_reader" => s.in_reader = v == "1",
                "book" => {
                    if let Some((path, fields)) = v.split_once('\t') {
                        let (mut page, mut total, mut last_read) = (None, None, 0u64);
                        for (fk, fv) in fields.split('\t').filter_map(|f| f.split_once('=')) {
                            match fk {
                                "page" => page = fv.parse().ok(),
                                "total" => total = fv.parse().ok(),
                                "read" => last_read = fv.parse().unwrap_or(0),
                                _ => {}
                            }
                        }
                        if let (Some(page), Some(total)) = (page, total) {
                            s.progress.insert(PathBuf::from(path), BookProgress { page, total, last_read });
                        }
                    } else if let Some((counts, path)) = v.split_once('|')
                        && let Some((page, total)) = counts.split_once('/')
                        && let (Ok(page), Ok(total)) = (page.parse(), total.parse())
                    {
                        s.progress.insert(PathBuf::from(path), BookProgress { page, total, last_read: 0 });
                    }
                }
                _ => {}
            }
        }
        s
    }

    pub fn save(&self, state_file: Option<&Path>) {
        if let Some(state_file) = state_file {
            let view = match self.view {
                LibraryView::List => "list",
                LibraryView::Grid => "grid",
            };
            let rtl = u8::from(self.rtl);
            let dither = u8::from(self.dither);
            let contrast = match self.contrast {
                Contrast::Off => "off",
                Contrast::Auto => "auto",
                Contrast::High => "high",
            };
            let auto_crop = u8::from(self.auto_crop);
            let rotate_spreads = u8::from(self.rotate_spreads);
            let dark = u8::from(self.dark_mode);
            let flash = match self.flash_interval {
                Some(n) => n.to_string(),
                None => "off".into(),
            };
            let panel_zoom = match self.panel_zoom_ms {
                Some(n) => n.to_string(),
                None => "off".into(),
            };
            let mut out = format!(
                "dir={}\nview={view}\nrtl={rtl}\nflash={flash}\ndither={dither}\ncontrast={contrast}\nauto_crop={auto_crop}\nrotate_spreads={rotate_spreads}\npanel_zoom={panel_zoom}\ndark={dark}\n",
                self.dir.to_string_lossy()
            );
            if let Some(book) = &self.last_book {
                out.push_str(&format!("last_book={}\n", book.to_string_lossy()));
            }
            if self.in_reader {
                out.push_str("in_reader=1\n");
            }
            for (path, prog) in &self.progress {
                let _ = write!(
                    out,
                    "book={}\tpage={}\ttotal={}",
                    path.to_string_lossy(),
                    prog.page,
                    prog.total,
                );
                if prog.last_read > 0 {
                    let _ = write!(out, "\tread={}", prog.last_read);
                }
                out.push('\n');
            }
            let _ = fs::write(state_file, out);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BookProgress {
    pub page: usize,
    pub total: usize,
    pub last_read: u64,
}

impl BookProgress {
    pub fn is_read(self) -> bool {
        self.total > 0 && self.page + 1 >= self.total
    }
}

pub fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// safety: ptr must stay valid and writable for at least height * stride bytes while used
unsafe fn new_renderer(
    ptr: NonNull<u8>,
    width: usize,
    height: usize,
    stride: usize,
    font_path: Option<&Path>,
) -> Result<Platform, String> {
    let text = FontdueText::load(font_path)?;
    let config = RendererConfig {
        damage_tile_size: 32,
        glyph_cache_capacity: 2 * 1024 * 1024,
    };
    let buf = DirectBuffer {
        ptr: ptr.cast(),
        width,
        height,
        stride,
    };
    Ok(Renderer::new(buf, Box::new(text), config).strategy(Scanline::default()))
}

fn blit_cover(buf: &mut DirectBuffer, cover: &GrayPage) {
    for y in 0..buf.height() {
        buf.line_mut(y).fill(Gray8(255));
    }
    let ox = buf.width().saturating_sub(cover.width as usize) / 2;
    let oy = buf.height().saturating_sub(cover.height as usize) / 2;
    let cw = (cover.width as usize).min(buf.width().saturating_sub(ox));
    let ch = (cover.height as usize).min(buf.height().saturating_sub(oy));
    for y in 0..ch {
        let src = &cover.pixels[y * cover.width as usize..y * cover.width as usize + cw];
        let dst = &mut buf.line_mut(oy + y)[ox..ox + cw];
        for (d, &s) in dst.iter_mut().zip(src) {
            *d = Gray8(s);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LibraryView {
    List,
    Grid,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Contrast {
    Off,
    Auto,
    High,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn book_progress_parses_legacy_and_forward_compat_fields() {
        let dir = std::env::temp_dir().join(format!("comically-state-test-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let state_file = dir.join("state");
        fs::write(
            &state_file,
            "book=12/100|/tmp/legacy.cbz\n\
             book=/tmp/new=name.cbz\tpage=45\ttotal=200\tread=1700000000\tfuture=yes\n\
             book=/tmp/noread.cbz\tpage=10\ttotal=50\n",
        )
        .unwrap();

        let loaded = Settings::load(dir.clone(), Some(&state_file));
        assert_eq!(
            loaded.progress.get(&PathBuf::from("/tmp/legacy.cbz")),
            Some(&BookProgress {
                page: 12,
                total: 100,
                last_read: 0,
            })
        );
        assert_eq!(
            loaded.progress.get(&PathBuf::from("/tmp/new=name.cbz")),
            Some(&BookProgress {
                page: 45,
                total: 200,
                last_read: 1_700_000_000,
            })
        );
        assert_eq!(
            loaded.progress.get(&PathBuf::from("/tmp/noread.cbz")),
            Some(&BookProgress {
                page: 10,
                total: 50,
                last_read: 0,
            })
        );

        let saved_file = dir.join("state2");
        loaded.save(Some(&saved_file));
        let reloaded = Settings::load(dir.clone(), Some(&saved_file));
        assert_eq!(reloaded.progress, loaded.progress);

        let _ = fs::remove_dir_all(&dir);
    }
}
