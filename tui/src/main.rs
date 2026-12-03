mod config;
mod error;
mod progress;
mod settings;
mod splash;
mod utils;

use blit::{
    input::{Input, Key},
    Scope,
};
use blit_tui::{
    color::Color,
    interact,
    layout::{flex, Align, Sizing},
    text::{
        HorizontalAlign, RichText, Span, SpanStyle, Text, TextAttributes, TextOptions,
        VerticalAlign,
    },
    widgets::block::{Block, Border, BorderSides},
    Session, TuiContext, Ui, WakeHandle,
};
use clap::Parser;
use comically_core::{process_file, ProgressEvent};
use config::{ConfigState, PreviewEvent};
use error::ErrorInfo;
use progress::{ComicState, ProgressState, Status};
use splash::SplashScreen;
use std::{num::NonZeroUsize, path::PathBuf, sync::mpsc};

#[derive(Parser, Debug)]
#[command(
    name = "comically",
    about = "comically fast manga & comic optimizer for e-readers",
    version
)]
struct Args {
    /// Optional directory to scan for manga files (defaults to current directory)
    directory: Option<PathBuf>,

    /// Optional output directory (defaults to input {directory}/comically)
    #[arg(short, long)]
    output: Option<PathBuf>,

    /// maximum number of comics processed at once
    #[arg(short, long, default_value = "2")]
    jobs: NonZeroUsize,
}

fn main() -> anyhow::Result<()> {
    let args = Args::parse();

    run(args.directory, args.output, args.jobs)
}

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
    std::fs::create_dir_all(&output_dir)?;
    let (tx, rx) = mpsc::channel();
    let mut context = TuiContext::default();
    let mut session = Session::new()?;
    let wake = session.wake_handle();
    let mut app = App {
        config: ConfigState::new(&input_dir, tx.clone(), wake.clone())?,
        progress: ProgressState::new(),
        view: View::Prepare,
        error: None,
        splash: Some(SplashScreen::new()?),
        input_dir,
        output_dir,
        jobs,
        tx,
        rx,
        wake,
    };
    while session.pump(&mut context, |ui| app.show(ui))? {}
    Ok(())
}

struct App {
    config: ConfigState,
    progress: ProgressState,
    view: View,
    error: Option<ErrorInfo>,
    splash: Option<SplashScreen>,
    input_dir: PathBuf,
    output_dir: PathBuf,
    jobs: NonZeroUsize,
    tx: mpsc::Sender<Event>,
    rx: mpsc::Receiver<Event>,
    wake: WakeHandle,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum View {
    Prepare,
    Progress,
}

impl App {
    fn show(&mut self, mut ui: Ui<'_>) {
        while let Ok(event) = self.rx.try_recv() {
            match event {
                Event::Progress(event) => self.progress.handle_event(event),
                Event::Preview(event) => self.config.handle_preview(event, ui.context_mut()),
            }
        }
        let mut key = match ui.input() {
            Input::Text(text) => text
                .chars()
                .next()
                .map(|character| (Key::Character(character), false)),
            Input::Key(key) if key.pressed => {
                if key.modifiers.control() && matches!(key.key, Key::Character('c' | 'd')) {
                    ui.context_mut().quit = true;
                    return;
                }
                Some((key.key, key.modifiers.shift()))
            }
            _ => None,
        };
        if matches!(key, Some((Key::Character('q'), _))) {
            ui.context_mut().quit = true;
            return;
        }
        let mut ui = ui.layout(flex::column().align(Align::Stretch));
        if let Some(splash) = &mut self.splash {
            if matches!(key, Some((Key::Escape, _))) {
                ui.context_mut().quit = true;
                return;
            }
            let skip = matches!(key, Some((Key::Character(' '), _)));
            if !skip && !ui.child().item(flex::item().grow()).build(splash) {
                return;
            }
            self.splash = None;
            if skip {
                key = None;
            }
        }
        let mut start = false;
        if let Some((key, shift)) = key {
            if self.error.is_some() {
                if matches!(key, Key::Escape | Key::Enter) {
                    self.error = None;
                }
            } else if self.config.modal.is_some() {
                start = self.config.handle_key(key, shift);
            } else {
                match key {
                    Key::Tab => {
                        self.view = match self.view {
                            View::Prepare => View::Progress,
                            View::Progress => View::Prepare,
                        }
                    }
                    Key::Escape if self.view == View::Progress => self.view = View::Prepare,
                    Key::Character('r') if self.view == View::Prepare => {
                        if let Err(error) = self.config.refresh(&self.input_dir) {
                            self.error = Some(ErrorInfo::unknown_error(error));
                        }
                    }
                    _ => match self.view {
                        View::Prepare => start = self.config.handle_key(key, shift),
                        View::Progress => self.progress.handle_key(key),
                    },
                }
            }
        }
        ui.child()
            .item(flex::item().height(Sizing::fixed(2)))
            .build(|ui: Ui<'_>| {
                let mut header = ui.layout(flex::row().gap(1).align(Align::Stretch));
                for (view, label) in [(View::Prepare, "prepare"), (View::Progress, "progress")] {
                    header
                        .child()
                        .item(flex::item().width(Sizing::fixed(20)))
                        .build(|mut ui: Ui<'_>| {
                            let press = ui.interact(interact::press());
                            if press.clicked && self.config.modal.is_none() {
                                self.view = view;
                                self.error = None;
                            }
                            let selected = self.view == view;
                            let mut tab = ui.layout(flex::column().align(Align::Stretch));
                            if selected {
                                tab.insert(
                                    Block::new().border(
                                        Border::new(Color::CYAN).sides(BorderSides::BOTTOM),
                                    ),
                                );
                            }
                            tab.child()
                                .item(flex::item().height(Sizing::fixed(1)))
                                .build(|mut ui: Ui<'_>| {
                                    if press.hovered {
                                        ui.insert(Block::new().background(Color::DARK_GRAY));
                                    }
                                    ui.insert(
                                        Text::new(label)
                                            .color(if press.hovered {
                                                Color::WHITE
                                            } else if selected {
                                                Color::CYAN
                                            } else {
                                                Color::Reset
                                            })
                                            .attributes(if selected {
                                                TextAttributes::BOLD
                                            } else {
                                                TextAttributes::NONE
                                            })
                                            .options(
                                                TextOptions::new()
                                                    .horizontal_align(HorizontalAlign::Center),
                                            ),
                                    );
                                });
                        });
                }
                header
                    .child()
                    .item(flex::item().width(Sizing::grow()))
                    .insert(
                        // solid badge like the panel headers, cyan to match the active tab
                        RichText::new(
                            " comically ",
                            &[Span::new(0..11).style(
                                SpanStyle::new().color(Color::BLACK).background(Color::CYAN),
                            )],
                        )
                        .attributes(TextAttributes::BOLD)
                        .options(
                            TextOptions::new()
                                .horizontal_align(HorizontalAlign::Right)
                                .vertical_align(VerticalAlign::Center),
                        ),
                    );
            });
        ui.child_in(Scope::ROOT, self.view as u8)
            .item(flex::item().grow())
            .build(|ui: Ui<'_>| {
                if let Some(error) = &self.error {
                    error.show(ui);
                } else {
                    match self.view {
                        View::Prepare => start |= self.config.show(ui),
                        View::Progress => self.progress.show(ui, &self.output_dir),
                    }
                }
            });
        let footer = if self.error.is_some() {
            "esc: back  q: quit"
        } else {
            match self.view {
                View::Prepare => "↑/↓: move  v: visual  space: toggle  a: all  enter: process  ←/→: adjust  r: refresh  h: help  tab: views  q: quit",
                View::Progress => "↑/↓/j/k: scroll  r: retry failed  tab/shift+tab: views  esc: prepare  q: quit",
            }
        };
        ui.child()
            .item(flex::item().height(Sizing::fixed(1)))
            .insert(
                Text::new(footer)
                    .options(TextOptions::new().horizontal_align(HorizontalAlign::Center)),
            );
        if start {
            let config = &self.config.config;
            for (file, checked) in &mut self.config.files {
                if *checked {
                    self.progress.comics.push(ComicState {
                        path: file.archive_path.clone(),
                        config: config.clone(),
                        status: Status::Waiting,
                    });
                    *checked = false;
                }
            }
            let _ = settings::save(config);
            self.view = View::Progress;
        }
        let mut available = self.jobs.get().saturating_sub(self.progress.counts().0);
        for id in 0..self.progress.comics.len() {
            if available == 0 {
                break;
            }
            let comic = &self.progress.comics[id];
            if !matches!(comic.status, Status::Waiting) {
                continue;
            }
            // serialize jobs that write the same output
            if self.progress.comics.iter().any(|other| {
                other.path.file_stem() == comic.path.file_stem()
                    && other.config.output_format == comic.config.output_format
                    && matches!(
                        other.status,
                        Status::Processing { .. } | Status::Packaging { .. }
                    )
            }) {
                continue;
            }
            let file = comic.path.clone();
            let config = comic.config.clone();
            self.progress.comics[id].status = Status::Processing {
                processed: 0,
                total: 0,
            };
            available -= 1;
            let output = self.output_dir.clone();
            let tx = self.tx.clone();
            let wake = self.wake.clone();
            std::thread::spawn(move || {
                process_file(id, file, &config, &output, |event| {
                    let _ = tx.send(Event::Progress(event));
                    wake.wake();
                });
            });
        }
    }
}
