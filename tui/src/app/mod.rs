mod config;
mod error;
mod progress;
mod splash;
mod utils;

use crate::settings;
use blit::{Id, Input, Key};
use blit_tui::{
    color::Color,
    layout::{flex, Align, Sizing},
    text::{HorizontalAlign, Span, TextAttributes, TextOptions, VerticalAlign},
    widget::Text,
    Ui,
};
use comically_core::{process_files, ProgressEvent};
use config::{ConfigState, MangaFile, PreviewEvent};
use error::ErrorInfo;
use progress::ProgressState;
use splash::SplashScreen;
use std::{num::NonZeroUsize, path::PathBuf, sync::mpsc, time::Duration};
use utils::panel;

pub enum Event {
    Progress(ProgressEvent),
    Preview(PreviewEvent),
}

pub fn run(
    input_dir: Option<PathBuf>,
    output_dir: Option<PathBuf>,
    jobs: NonZeroUsize,
) -> anyhow::Result<()> {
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
        jobs,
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
    jobs: NonZeroUsize,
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
        let ticking = match &self.state {
            AppState::Config(state) => state.preview.loading,
            AppState::Processing(state) => !state.is_complete(),
            AppState::Error(_) => false,
        };
        if ticking {
            ui.timer_loop(Id::new("updates"), Duration::from_millis(100));
        }
        let mut ui = ui.layout(flex::column().align(Align::Stretch));
        if let Some(splash) = &mut self.splash {
            if matches!(key, Some((Key::Escape, _))) {
                ui.context_mut().quit();
                return;
            }
            if !matches!(key, Some((Key::Character(' '), _))) && !ui.child().build(splash) {
                return;
            }
            self.splash = None;
        }
        let mut start = false;
        if let Some((key, fine)) = key {
            match &mut self.state {
                AppState::Config(state) => {
                    start = state.handle_key(key, fine);
                }
                AppState::Processing(state) => state.handle_key(key),
                AppState::Error(_) if key == Key::Escape => {
                    ui.context_mut().quit();
                    return;
                }
                AppState::Error(_) => {}
            }
        }
        ui.child()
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
        ui.child()
            .item(flex::item().grow())
            .id(Id::new("screen"))
            .build(|ui: Ui<'_>| match &mut self.state {
                AppState::Config(state) => {
                    start |= state.show(ui);
                }
                AppState::Processing(state) => state.show(ui),
                AppState::Error(error) => error.show(ui),
            });
        let footer = match &self.state {
            AppState::Config(_) => "↑/↓/j/k: navigate  space: toggle  enter: start  ←/→: adjust  shift: fine  h: help  q: quit",
            AppState::Processing(_) => "↑/↓/j/k: scroll  q: quit",
            AppState::Error(_) => "esc/q: quit",
        };
        ui.child()
            .item(flex::item().height(Sizing::fixed(1)))
            .insert(
                Text::new(footer)
                    .options(TextOptions::new().horizontal_align(HorizontalAlign::Center)),
            );
        if start {
            if let AppState::Config(state) = &self.state {
                let files = state
                    .files
                    .iter()
                    .filter(|(_, checked)| *checked)
                    .map(|(file, _)| file.archive_path.clone())
                    .collect::<Vec<_>>();
                let config = state.config.clone();
                let _ = settings::save(&config);
                self.state = AppState::Processing(ProgressState::new(&files));
                let output = self.output_dir.clone();
                let jobs = self.jobs;
                let tx = self.tx.clone();
                std::thread::spawn(move || {
                    process_files(files, config, output, jobs, |event| {
                        let _ = tx.send(Event::Progress(event));
                    });
                });
                ui.request_frame();
            }
        }
    }
}
