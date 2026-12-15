#[cfg(all(target_os = "linux", target_arch = "arm"))]
mod kindle;
#[cfg(not(all(target_os = "linux", target_arch = "arm")))]
mod sim;

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
};

use blit::Paint;
use blit_gui::{path::FramePath, rectangle::FrameRectangle, text::FrameText};

#[cfg(all(target_os = "linux", target_arch = "arm"))]
pub use self::kindle::run;
#[cfg(not(all(target_os = "linux", target_arch = "arm")))]
pub use self::sim::run;
use crate::pixel::GrayPage;

/// single platform context trait implemented directly by kindle, sim, or test contexts
pub trait Context:
    blit::Context<Scalar = f32>
    + blit::HasFrameStore
    + blit_widget::Context
    + blit_gui::Context
    + Paint<FrameRectangle>
    + Paint<FrameText>
    + Paint<FramePath>
    + Paint<GrayPage>
{
    fn brightness(&self) -> u8;
    fn set_brightness(&mut self, value: u8);
    fn auto_brightness(&self) -> Option<bool>;
    fn set_auto_brightness(&mut self, enabled: bool);
    fn warmth(&self) -> u8;
    fn set_warmth(&mut self, value: u8);
    fn battery(&self) -> Option<(u8, bool)>;
    fn settings(&mut self) -> &mut Settings;
    fn request_full_flash(&mut self) {}
    fn quit(&mut self);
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
        if let Some(raw) = state_file.and_then(|p| fs::read_to_string(p).ok()) {
            for line in raw.lines() {
                let line = line.trim();
                if let Some(path) = line.strip_prefix("dir=") {
                    let p = PathBuf::from(path);
                    if p.is_dir() {
                        s.dir = p;
                    }
                } else if let Some(v) = line.strip_prefix("view=") {
                    s.view = if v == "list" { LibraryView::List } else { LibraryView::Grid };
                } else if let Some(v) = line.strip_prefix("rtl=") {
                    s.rtl = v != "0";
                } else if let Some(v) = line.strip_prefix("flash=") {
                    s.flash_interval = match v {
                        "off" => None,
                        n => n.parse().ok(),
                    };
                } else if let Some(v) = line.strip_prefix("dither=") {
                    s.dither = v != "0";
                } else if let Some(v) = line.strip_prefix("contrast=") {
                    s.contrast = match v {
                        "auto" => Contrast::Auto,
                        "high" | "1" => Contrast::High,
                        _ => Contrast::Off,
                    };
                } else if let Some(v) = line.strip_prefix("auto_crop=") {
                    s.auto_crop = v == "1";
                } else if let Some(v) = line.strip_prefix("rotate_spreads=") {
                    s.rotate_spreads = v == "1";
                } else if let Some(v) = line.strip_prefix("panel_zoom=") {
                    match v {
                        "off" => s.panel_zoom_ms = None,
                        n => {
                            if let Ok(ms) = n.parse::<u32>() {
                                s.panel_zoom_ms = Some(ms.clamp(150, 2000));
                            }
                        }
                    }
                } else if let Some(v) = line.strip_prefix("dark=") {
                    s.dark_mode = v == "1";
                } else if let Some(path) = line.strip_prefix("last_book=") {
                    let p = PathBuf::from(path);
                    if p.exists() {
                        s.last_book = Some(p);
                    }
                } else if let Some(v) = line.strip_prefix("in_reader=") {
                    s.in_reader = v == "1";
                } else if let Some(rest) = line.strip_prefix("book=")
                    && let Some((counts, path)) = rest.split_once('|')
                    && let Some((page, total)) = counts.split_once('/')
                    && let (Ok(page), Ok(total)) = (page.parse(), total.parse())
                {
                    s.progress.insert(PathBuf::from(path), BookProgress { page, total });
                } else if !line.is_empty() && !line.contains('=') {
                    let p = PathBuf::from(line);
                    if p.is_dir() {
                        s.dir = p;
                    }
                }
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
                out.push_str(&format!(
                    "book={}/{}|{}\n",
                    prog.page,
                    prog.total,
                    path.to_string_lossy()
                ));
            }
            let _ = fs::write(state_file, out);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BookProgress {
    pub page: usize,
    pub total: usize,
}

impl BookProgress {
    pub fn is_read(self) -> bool {
        self.total > 0 && self.page + 1 >= self.total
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
