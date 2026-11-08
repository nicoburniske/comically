mod config;
mod error;
mod progress;
mod splash;
mod utils;

use crate::{comic::OutputFormat, pipeline::process_files, Event};
use blit::{Id, Input, Key};
use blit_tui::{
    color::Color,
    layout::{flex, Align, Sizing},
    text::{HorizontalAlign, Span, TextAttributes, TextOptions, VerticalAlign},
    widget::Text,
    Ui,
};
pub use config::PreviewEvent;
use config::{ConfigState, MangaFile};
use error::ErrorInfo;
use progress::ProgressState;
use splash::SplashScreen;
use std::{path::PathBuf, sync::mpsc, time::Duration};
use utils::panel;

pub fn run(input_dir: Option<PathBuf>, output_dir: Option<PathBuf>) -> anyhow::Result<()> {
    let input_dir =
        input_dir.unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    let output_dir = output_dir.unwrap_or_else(|| input_dir.join("comically"));
    let (tx, rx) = mpsc::channel();
    let initial = (|| -> anyhow::Result<Vec<MangaFile>> {
        std::fs::create_dir_all(&output_dir)?;
        let mut files = Vec::new();
        for entry in std::fs::read_dir(&input_dir)? {
            let path = entry?.path();
            if path.is_file()
                && path
                    .extension()
                    .and_then(|extension| extension.to_str())
                    .is_some_and(|extension| {
                        ["cbz", "cbr", "zip", "rar"]
                            .iter()
                            .any(|supported| extension.eq_ignore_ascii_case(supported))
                    })
            {
                files.push(MangaFile {
                    name: path
                        .file_stem()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                    archive_path: path,
                });
            }
        }
        anyhow::ensure!(
            !files.is_empty(),
            "no comic archives in {} (supports .cbz .cbr .zip .rar)",
            input_dir.display()
        );
        files.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(files)
    })();
    let (state, splash) = match initial {
        Ok(files) => (
            AppState::Config(ConfigState::new(files, tx.clone())),
            Some(SplashScreen::new()?),
        ),
        Err(error) => (AppState::Error(ErrorInfo::unknown_error(error)), None),
    };
    let mut app = App {
        state,
        splash,
        output_dir,
        tx,
        rx,
    };
    blit_tui::run(|ui| app.show(ui))?;
    Ok(())
}

struct App {
    state: AppState,
    splash: Option<SplashScreen>,
    output_dir: PathBuf,
    tx: mpsc::Sender<Event>,
    rx: mpsc::Receiver<Event>,
}

#[expect(
    clippy::large_enum_variant,
    reason = "one app owns its active screen inline"
)]
enum AppState {
    Config(ConfigState),
    Processing(ProgressState),
    Error(ErrorInfo),
}

impl App {
    fn show(&mut self, mut ui: Ui<'_>) {
        while let Ok(event) = self.rx.try_recv() {
            match (event, &mut self.state) {
                (Event::Progress(event), AppState::Processing(state)) => state.handle_event(event),
                (Event::Preview(event), AppState::Config(state)) => {
                    state.handle_preview(event, ui.context_mut())
                }
                _ => {}
            }
        }
        let key = match ui.input() {
            Input::Text(character) => Some((Key::Character(character), false)),
            Input::Key(key) if key.pressed => {
                if key.modifiers.control() && matches!(key.key, Key::Character('c' | 'd')) {
                    ui.context_mut().quit();
                    return;
                }
                Some((key.key, key.modifiers.shift()))
            }
            _ => None,
        };
        if matches!(key, Some((Key::Character('q'), _))) {
            ui.context_mut().quit();
            return;
        }
        let ticking = self.splash.is_some()
            || match &self.state {
                AppState::Config(state) => state.preview.loading,
                AppState::Processing(state) => !state.is_complete(),
                AppState::Error(_) => false,
            };
        if ticking {
            ui.timer_loop(Id::new("updates"), Duration::from_millis(100));
        }
        if let Some(splash) = &self.splash {
            if matches!(key, Some((Key::Escape, _))) {
                ui.context_mut().quit();
                return;
            }
            if !splash.is_complete() && !matches!(key, Some((Key::Character(' '), _))) {
                splash.show(ui);
                return;
            }
            self.splash = None;
        }
        let mut start = false;
        if let Some((key, fine)) = key {
            match &mut self.state {
                AppState::Config(state) => start = state.handle_key(key, fine),
                AppState::Processing(state) => state.handle_key(key),
                AppState::Error(_) if key == Key::Escape => {
                    ui.context_mut().quit();
                    return;
                }
                AppState::Error(_) => {}
            }
        }
        let mut root = ui.layout(flex::column().align(Align::Stretch));
        root.child()
            .item(flex::item().height(Sizing::fixed(3)))
            .build(|mut ui: Ui<'_>| {
                ui.insert(panel(""));
                ui.insert(
                    Text::rich(&[
                        Span::new("CO"),
                        Span::new("MI").color(Color::BLUE),
                        Span::new("CA").color(Color::CYAN),
                        Span::new("LL").color(Color::YELLOW),
                        Span::new("Y").color(Color::MAGENTA),
                    ])
                    .attributes(TextAttributes::BOLD | TextAttributes::ITALIC)
                    .options(
                        TextOptions::new()
                            .horizontal_align(HorizontalAlign::Center)
                            .vertical_align(VerticalAlign::Center),
                    ),
                );
            });
        root.child()
            .item(flex::item().grow())
            .id(Id::new("screen"))
            .build(|ui: Ui<'_>| match &mut self.state {
                AppState::Config(state) => start |= state.show(ui),
                AppState::Processing(state) => state.show(ui),
                AppState::Error(error) => error.show(ui),
            });
        let footer = match &self.state {
            AppState::Config(_) => "↑/↓/j/k: navigate  space: toggle  enter: start  ←/→: adjust  shift: fine  h: help  q: quit",
            AppState::Processing(_) => "↑/↓/j/k: scroll  q: quit",
            AppState::Error(_) => "esc/q: quit",
        };
        root.child()
            .item(flex::item().height(Sizing::fixed(3)))
            .insert(
                Text::new(footer).options(
                    TextOptions::new()
                        .horizontal_align(HorizontalAlign::Center)
                        .vertical_align(VerticalAlign::Center),
                ),
            );
        if start {
            if let AppState::Config(state) = &self.state {
                if state.config.output_format == OutputFormat::Mobi
                    && !crate::mobi_converter::is_kindlegen_available()
                {
                    self.state = AppState::Error(ErrorInfo::error(
                        "KindleGen not installed",
                        "install Kindle Previewer 3 and make sure KindleGen is in your PATH",
                        Some(
                            "https://www.amazon.com/Kindle-Previewer/b?ie=UTF8&node=21381691011"
                                .into(),
                        ),
                    ));
                    root.request_frame();
                    return;
                }
                let files = state
                    .files
                    .iter()
                    .filter(|(_, checked)| *checked)
                    .map(|(file, _)| file.archive_path.clone())
                    .collect();
                let config = state.config.clone();
                let _ = config.save();
                self.state = AppState::Processing(ProgressState::new(config.output_format));
                let output = self.output_dir.clone();
                let tx = self.tx.clone();
                rayon::spawn(move || process_files(files, config, output, tx));
                root.request_frame();
            }
        }
    }
}

#[cfg(test)]
mod tests;
