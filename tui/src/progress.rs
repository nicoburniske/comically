use crate::utils::panel;
use blit::{Animation, AnimationOptions, Key};
use blit_tui::{
    color::Color,
    layout::{flex, Align, Pad, Sizing},
    text::{HorizontalAlign, Text, TextOptions, VerticalAlign},
    widgets::{
        block::Block,
        gauge::Gauge,
        scroll::{uniform_list::UniformList, ScrollState},
    },
    BoundsClip, Ui,
};
use comically_core::{ComicConfig, OutputFormat, ProgressEvent};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

pub struct ProgressState {
    pub comics: Vec<ComicState>,
    scroll: ScrollState,
}

pub struct ComicState {
    pub path: PathBuf,
    pub config: ComicConfig,
    pub status: Status,
}

pub enum Status {
    Waiting,
    Processing { processed: usize, total: usize },
    Packaging { packaged: usize, total: usize },
    Finished(anyhow::Result<(Duration, Duration, usize)>),
}

impl ProgressState {
    pub fn new() -> Self {
        Self {
            comics: Vec::new(),
            scroll: ScrollState::new(),
        }
    }

    pub fn show(&mut self, ui: Ui<'_>, output: &Path) {
        let mut column = ui.layout(flex::column().align(Align::Stretch));
        column.insert(panel(""));
        column.insert(Pad::new(1));
        if self.comics.is_empty() {
            column
                .child()
                .item(flex::item().grow())
                .build(|mut ui: Ui<'_>| {
                    ui.insert(Block::new().background(Color::DARK_GRAY));
                    ui.insert(
                        Text::new("no jobs yet").color(Color::WHITE).options(
                            TextOptions::new()
                                .horizontal_align(HorizontalAlign::Center)
                                .vertical_align(VerticalAlign::Center),
                        ),
                    );
                });
            return;
        }
        let (running, waiting) = self.counts();
        column.child().insert(Text::new(format_args!(
            "{}/{} finished",
            self.comics.len() - running - waiting,
            self.comics.len(),
        )));
        column.child().item(flex::item().grow()).build(
            UniformList::new(&mut self.scroll, self.comics.iter())
                .clip(BoundsClip)
                .build_scrollbar(
                    |ui: Ui<'_>, comic| {
                        let mut row = ui.layout(flex::row().align(Align::Stretch).gap(1));
                        row.child()
                            .item(flex::item().width(Sizing::percent(0.25)))
                            .insert(Text::new(format_args!(
                                "{} · {}",
                                comic.path.file_stem().unwrap_or_default().to_string_lossy(),
                                match comic.config.output_format {
                                    OutputFormat::Mobi => "MOBI",
                                    OutputFormat::Epub => "EPUB",
                                    OutputFormat::Cbz => "CBZ",
                                }
                            )));
                        row.child()
                            .item(flex::item().width(Sizing::grow()))
                            .build(|ui: Ui<'_>| match &comic.status {
                                Status::Waiting => {
                                    gauge(ui, 0.0, format_args!("waiting"), Color::Reset)
                                }
                                Status::Processing { total: 0, .. } => {
                                    gauge(ui, 0.0, format_args!("opening archive"), Color::MAGENTA)
                                }
                                Status::Processing { processed, total } => gauge(
                                    ui,
                                    *processed as f64 / (*total).max(1) as f64,
                                    format_args!("{processed}/{total} images"),
                                    Color::MAGENTA,
                                ),
                                Status::Packaging { packaged, total } => gauge(
                                    ui,
                                    *packaged as f64 / (*total).max(1) as f64,
                                    format_args!(
                                        "{} {packaged}/{total}",
                                        if packaged == total {
                                            "finalizing"
                                        } else {
                                            "packaging"
                                        }
                                    ),
                                    Color::YELLOW,
                                ),
                                Status::Finished(Ok((processing, packaging, 0))) => gauge(
                                    ui,
                                    1.0,
                                    format_args!(
                                        "{:.1}s",
                                        (*processing + *packaging).as_secs_f64()
                                    ),
                                    Color::GREEN,
                                ),
                                Status::Finished(Ok((processing, packaging, damaged))) => gauge(
                                    ui,
                                    1.0,
                                    format_args!(
                                        "{:.1}s · skipped {damaged} damaged page{}",
                                        (*processing + *packaging).as_secs_f64(),
                                        if *damaged == 1 { "" } else { "s" }
                                    ),
                                    Color::YELLOW,
                                ),
                                Status::Finished(Err(error)) => {
                                    gauge(ui, 1.0, format_args!("{error:#}"), Color::RED)
                                }
                            });
                    },
                    |mut ui: Ui<'_>| {
                        ui.insert(Block::new().background(Color::Reset));
                    },
                    |mut ui: Ui<'_>, _| {
                        ui.insert(Block::new().background(Color::DARK_GRAY));
                    },
                ),
        );
        column
            .child()
            .insert(Text::new(format_args!("output: {}", output.display())));
    }

    pub fn handle_event(&mut self, event: ProgressEvent) {
        match event {
            ProgressEvent::Started { id, total_images } => {
                self.comics[id].status = Status::Processing {
                    processed: 0,
                    total: total_images,
                };
            }
            ProgressEvent::ImageProcessed { id } => {
                if let Status::Processing { processed, .. } = &mut self.comics[id].status {
                    *processed += 1;
                }
            }
            ProgressEvent::Packaging { id, total_images } => {
                self.comics[id].status = Status::Packaging {
                    packaged: 0,
                    total: total_images,
                };
            }
            ProgressEvent::ImagePackaged { id } => {
                if let Status::Packaging { packaged, .. } = &mut self.comics[id].status {
                    *packaged += 1;
                }
            }
            ProgressEvent::Finished { id, result } => {
                self.comics[id].status = Status::Finished(result);
            }
        }
    }

    pub fn handle_key(&mut self, key: Key) {
        if key == Key::Character('r') {
            for comic in &mut self.comics {
                if matches!(comic.status, Status::Finished(Err(_))) {
                    comic.status = Status::Waiting;
                }
            }
            return;
        }
        let delta = match key {
            Key::ArrowUp | Key::Character('k') => -1,
            Key::ArrowDown | Key::Character('j') => 1,
            _ => return,
        };
        self.scroll
            .scroll_by(delta, Animation::default(), AnimationOptions::default());
    }

    pub fn counts(&self) -> (usize, usize) {
        self.comics
            .iter()
            .fold((0, 0), |(running, waiting), comic| match comic.status {
                Status::Waiting => (running, waiting + 1),
                Status::Processing { .. } | Status::Packaging { .. } => (running + 1, waiting),
                Status::Finished(_) => (running, waiting),
            })
    }
}

fn gauge(mut ui: Ui<'_>, ratio: f64, label: std::fmt::Arguments<'_>, color: Color) {
    let label = ui.context_mut().renderer.text_run_fmt(label);
    ui.insert(Gauge::new(ratio).filled(color).label(label));
}
