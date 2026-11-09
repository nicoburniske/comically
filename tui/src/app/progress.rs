use super::utils::panel;
use blit::{Animation, AnimationOptions, Key};
use blit_tui::{
    atom::Gauge,
    color::Color,
    layout::{flex, Align, Sizing},
    widget::{Block, ScrollState, Text, UniformList},
    BoundsClip, Ui,
};
use comically_core::ProgressEvent;
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

pub struct ProgressState {
    start: Instant,
    comics: Vec<ComicState>,
    complete: Option<Duration>,
    scroll: ScrollState,
}

struct ComicState {
    title: String,
    status: Status,
}

enum Status {
    Waiting,
    Processing {
        start: Instant,
        processed: usize,
        total: usize,
    },
    Packaging {
        start: Instant,
        packaged: usize,
        total: usize,
    },
    Finished(anyhow::Result<(Duration, Duration)>),
}

impl ProgressState {
    pub fn new(files: &[PathBuf]) -> Self {
        Self {
            start: Instant::now(),
            comics: files
                .iter()
                .map(|file| ComicState {
                    title: file
                        .file_stem()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                    status: Status::Waiting,
                })
                .collect(),
            complete: files.is_empty().then_some(Duration::ZERO),
            scroll: ScrollState::new(),
        }
    }

    pub fn show(&mut self, ui: Ui<'_>) {
        let mut column = ui.layout(flex::column().align(Align::Stretch));
        let finished = self
            .comics
            .iter()
            .filter(|comic| matches!(comic.status, Status::Finished(_)))
            .count();
        let failed = self
            .comics
            .iter()
            .filter(|comic| matches!(comic.status, Status::Finished(Err(_))))
            .count();
        let ratio = finished as f64 / self.comics.len().max(1) as f64;
        let elapsed = self.complete.unwrap_or_else(|| self.start.elapsed());
        column
            .child()
            .item(flex::item().height(Sizing::fixed(3)))
            .build(|ui: Ui<'_>| {
                let mut summary = ui.layout(flex::column().pad(1).align(Align::Stretch));
                summary.insert(panel("progress"));
                summary.child().build(|ui: Ui<'_>| {
                    gauge(
                        ui,
                        ratio,
                        format_args!(
                            "{finished}/{} finished · {failed} failed ({:.1}s)",
                            self.comics.len(),
                            elapsed.as_secs_f64()
                        ),
                        Color::CYAN,
                    )
                });
            });
        {
            let mut list = column
                .child()
                .item(flex::item().grow())
                .layout(flex::column().pad(1).align(Align::Stretch));
            list.insert(panel("files / status / total"));
            list.child().item(flex::item().grow()).build(
                UniformList::new(&mut self.scroll, self.comics.iter())
                    .clip(BoundsClip)
                    .build_scrollbar(
                        |ui: Ui<'_>, comic| {
                            let mut row = ui.layout(flex::row().align(Align::Stretch).gap(1));
                            row.child()
                                .item(flex::item().width(Sizing::percent(0.25)))
                                .insert(Text::new(&comic.title));
                            row.child().item(flex::item().width(Sizing::grow())).build(
                                |ui: Ui<'_>| match &comic.status {
                                    Status::Waiting => {
                                        gauge(ui, 0.0, format_args!("waiting"), Color::DARK_GRAY)
                                    }
                                    Status::Processing {
                                        start,
                                        processed,
                                        total,
                                    } => gauge(
                                        ui,
                                        *processed as f64 / (*total).max(1) as f64,
                                        format_args!(
                                            "{processed}/{total} images {:.1}s",
                                            start.elapsed().as_secs_f64()
                                        ),
                                        Color::MAGENTA,
                                    ),
                                    Status::Packaging {
                                        start,
                                        packaged,
                                        total,
                                    } => gauge(
                                        ui,
                                        *packaged as f64 / (*total).max(1) as f64,
                                        format_args!(
                                            "{} {packaged}/{total} pages {:.1}s",
                                            if packaged == total {
                                                "finalizing"
                                            } else {
                                                "packaging"
                                            },
                                            start.elapsed().as_secs_f64()
                                        ),
                                        Color::YELLOW,
                                    ),
                                    Status::Finished(Ok((processing, packaging))) => gauge(
                                        ui,
                                        1.0,
                                        format_args!(
                                            "process {:.1}s · package {:.1}s · total {:.1}s",
                                            processing.as_secs_f64(),
                                            packaging.as_secs_f64(),
                                            (*processing + *packaging).as_secs_f64()
                                        ),
                                        Color::GREEN,
                                    ),
                                    Status::Finished(Err(error)) => {
                                        gauge(ui, 1.0, format_args!("{error:#}"), Color::RED)
                                    }
                                },
                            );
                        },
                        |mut ui: Ui<'_>| {
                            ui.insert(Block::new().background(Color::Reset));
                        },
                        |mut ui: Ui<'_>, _| {
                            ui.insert(Block::new().background(Color::DARK_GRAY));
                        },
                    ),
            );
        }
    }

    pub fn handle_event(&mut self, event: ProgressEvent) {
        match event {
            ProgressEvent::Started { id, total_images } => {
                self.comics[id].status = Status::Processing {
                    start: Instant::now(),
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
                    start: Instant::now(),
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
                if self
                    .comics
                    .iter()
                    .all(|comic| matches!(comic.status, Status::Finished(_)))
                {
                    self.complete = Some(self.start.elapsed());
                }
            }
        }
    }

    pub fn handle_key(&mut self, key: Key) {
        let delta = match key {
            Key::ArrowUp | Key::Character('k') => -1,
            Key::ArrowDown | Key::Character('j') => 1,
            _ => return,
        };
        self.scroll
            .scroll_by(delta, Animation::default(), AnimationOptions::default());
    }

    pub fn is_complete(&self) -> bool {
        self.complete.is_some()
    }
}

fn gauge(mut ui: Ui<'_>, ratio: f64, label: std::fmt::Arguments<'_>, color: Color) {
    let label = ui.context_mut().renderer_mut().text_run_fmt(label);
    ui.insert(Gauge::new(ratio).filled(color).label(label));
}
