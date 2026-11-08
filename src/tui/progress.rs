use super::utils::panel;
use crate::comic::{ComicStage, ComicStatus, OutputFormat, ProgressEvent};
use blit::{Animation, AnimationOptions, Key};
use blit_tui::{
    atom::Gauge,
    color::Color,
    layout::{flex, Align, Sizing},
    text::{HorizontalAlign, TextOptions},
    widget::{Block, ScrollState, Text, UniformList},
    BoundsClip, Ui,
};
use std::time::{Duration, Instant};

pub struct ProgressState {
    start: Instant,
    comics: Vec<ComicState>,
    complete: Option<Duration>,
    scroll: ScrollState,
    output_format: OutputFormat,
}

struct ComicState {
    title: String,
    status: ComicStatus,
    timings: Vec<(ComicStage, Duration)>,
    images_processed: usize,
    total_images: usize,
}

impl ProgressState {
    pub fn new(output_format: OutputFormat) -> Self {
        Self {
            start: Instant::now(),
            comics: Vec::new(),
            complete: None,
            scroll: ScrollState::new(),
            output_format,
        }
    }

    pub fn show(&mut self, ui: Ui<'_>) {
        let mut column = ui.layout(flex::column().align(Align::Stretch));
        let successful = self
            .comics
            .iter()
            .filter(|comic| matches!(comic.status, ComicStatus::Success))
            .count();
        let failed = self
            .comics
            .iter()
            .filter(|comic| matches!(comic.status, ComicStatus::Failed { .. }))
            .count();
        let ratio = self
            .comics
            .iter()
            .map(|comic| comic.ratio(self.output_format))
            .sum::<f64>()
            / self.comics.len().max(1) as f64;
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
                            "{successful}/{} complete · {failed} failed ({:.1}s)",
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
                                    ComicStatus::Waiting => {
                                        gauge(ui, 0.0, format_args!("waiting"), Color::DARK_GRAY)
                                    }
                                    ComicStatus::Progress {
                                        stage,
                                        progress,
                                        start,
                                    } => gauge(
                                        ui,
                                        progress / 100.0,
                                        format_args!(
                                            "{stage} {:.1}s",
                                            start.elapsed().as_secs_f64()
                                        ),
                                        stage_color(*stage),
                                    ),
                                    ComicStatus::ImageProcessingStart { start, .. } => gauge(
                                        ui,
                                        comic.images_processed as f64
                                            / comic.total_images.max(1) as f64,
                                        format_args!(
                                            "{}/{} images {:.1}s",
                                            comic.images_processed,
                                            comic.total_images,
                                            start.elapsed().as_secs_f64()
                                        ),
                                        Color::MAGENTA,
                                    ),
                                    ComicStatus::Success => {
                                        let total: Duration = comic
                                            .timings
                                            .iter()
                                            .map(|(_, duration)| *duration)
                                            .sum();
                                        let mut timing =
                                            ui.layout(flex::row().align(Align::Stretch));
                                        {
                                            let mut bar = timing
                                                .child()
                                                .item(flex::item().width(Sizing::grow()))
                                                .layout(flex::row().align(Align::Stretch));
                                            for (stage, duration) in &comic.timings {
                                                let fraction = (duration.as_secs_f64()
                                                    / total.as_secs_f64().max(f64::EPSILON))
                                                    as f32;
                                                let mut segment = bar
                                                    .child()
                                                    .item(flex::item().width(Sizing::percent(
                                                        fraction.clamp(0.0, 1.0),
                                                    )))
                                                    .layout(());
                                                segment.insert(
                                                    Block::new().background(stage_color(*stage)),
                                                );
                                                segment.insert(
                                                    Text::new(format_args!(
                                                        "{:.1}s",
                                                        duration.as_secs_f64()
                                                    ))
                                                    .options(
                                                        TextOptions::new().horizontal_align(
                                                            HorizontalAlign::Center,
                                                        ),
                                                    ),
                                                );
                                            }
                                        }
                                        timing
                                            .child()
                                            .item(flex::item().width(Sizing::fixed(10)))
                                            .insert(
                                                Text::new(format_args!(
                                                    "{:.1}s",
                                                    total.as_secs_f64()
                                                ))
                                                .options(
                                                    TextOptions::new()
                                                        .horizontal_align(HorizontalAlign::Center),
                                                ),
                                            );
                                    }
                                    ComicStatus::Failed { error } => {
                                        gauge(ui, 1.0, format_args!("{error}"), Color::RED)
                                    }
                                    _ => unreachable!(
                                        "transient events do not replace the current status"
                                    ),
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
        let mut legend = column
            .child()
            .item(flex::item().height(Sizing::fixed(1)))
            .layout(flex::row().gap(2));
        for stage in [
            ComicStage::Process,
            ComicStage::Package,
            ComicStage::Convert,
        ] {
            if matches!(stage, ComicStage::Convert) && self.output_format != OutputFormat::Mobi {
                continue;
            }
            legend
                .child()
                .insert(Text::new(format_args!("██ {stage}")).color(stage_color(stage)));
        }
    }

    pub fn handle_event(&mut self, event: ProgressEvent) {
        match event {
            ProgressEvent::RegisterComic { id, file_name } => {
                let comic = ComicState {
                    title: file_name,
                    status: ComicStatus::Waiting,
                    timings: Vec::new(),
                    images_processed: 0,
                    total_images: 0,
                };
                if id == self.comics.len() {
                    self.comics.push(comic);
                } else {
                    self.comics[id] = comic;
                }
            }
            ProgressEvent::ComicUpdate { id, status } => {
                let comic = &mut self.comics[id];
                match status {
                    ComicStatus::StageCompleted { stage, duration } => {
                        comic.timings.push((stage, duration))
                    }
                    ComicStatus::ImageProcessingComplete { duration } => {
                        comic.timings.push((ComicStage::Process, duration))
                    }
                    ComicStatus::ImageProcessed => comic.images_processed += 1,
                    ComicStatus::ImageProcessingStart {
                        total_images,
                        start,
                    } => {
                        comic.total_images = total_images;
                        comic.images_processed = 0;
                        comic.status = ComicStatus::ImageProcessingStart {
                            total_images,
                            start,
                        };
                    }
                    status => comic.status = status,
                }
            }
            ProgressEvent::ProcessingComplete => self.complete = Some(self.start.elapsed()),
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

impl ComicState {
    fn ratio(&self, format: OutputFormat) -> f64 {
        match self.status {
            ComicStatus::Success | ComicStatus::Failed { .. } => 1.0,
            ComicStatus::Progress {
                stage, progress, ..
            } => {
                let completed = match stage {
                    ComicStage::Process => 0.0,
                    ComicStage::Package => format.stage_weight(ComicStage::Process),
                    ComicStage::Convert => {
                        format.stage_weight(ComicStage::Process)
                            + format.stage_weight(ComicStage::Package)
                    }
                };
                (completed + format.stage_weight(stage) * progress / 100.0).clamp(0.0, 1.0)
            }
            ComicStatus::ImageProcessingStart { .. } => {
                format.stage_weight(ComicStage::Process) * self.images_processed as f64
                    / self.total_images.max(1) as f64
            }
            _ => 0.0,
        }
    }
}

fn gauge(mut ui: Ui<'_>, ratio: f64, label: std::fmt::Arguments<'_>, color: Color) {
    let label = ui.context_mut().renderer_mut().text_run_fmt(label);
    ui.insert(Gauge::new(ratio).filled(color).label(label));
}

fn stage_color(stage: ComicStage) -> Color {
    match stage {
        ComicStage::Process => Color::MAGENTA,
        ComicStage::Package => Color::GREEN,
        ComicStage::Convert => Color::BLUE,
    }
}

#[test]
fn transient_progress_events_preserve_status_and_timings() {
    let mut state = ProgressState::new(OutputFormat::Epub);
    state.handle_event(ProgressEvent::RegisterComic {
        id: 0,
        file_name: "comic".into(),
    });
    state.handle_event(ProgressEvent::ComicUpdate {
        id: 0,
        status: ComicStatus::ImageProcessingStart {
            total_images: 100,
            start: Instant::now(),
        },
    });
    for _ in 0..100 {
        state.handle_event(ProgressEvent::ComicUpdate {
            id: 0,
            status: ComicStatus::ImageProcessed,
        });
    }
    let processed = state.comics[0].ratio(OutputFormat::Epub);
    state.handle_event(ProgressEvent::ComicUpdate {
        id: 0,
        status: ComicStatus::ImageProcessingComplete {
            duration: Duration::from_secs(2),
        },
    });
    assert!(matches!(
        state.comics[0].status,
        ComicStatus::ImageProcessingStart { .. }
    ));
    state.handle_event(ProgressEvent::ComicUpdate {
        id: 0,
        status: ComicStatus::Progress {
            stage: ComicStage::Package,
            progress: 0.0,
            start: Instant::now(),
        },
    });
    assert_eq!(state.comics[0].ratio(OutputFormat::Epub), processed);
    state.handle_event(ProgressEvent::ComicUpdate {
        id: 0,
        status: ComicStatus::StageCompleted {
            stage: ComicStage::Package,
            duration: Duration::from_secs(1),
        },
    });
    state.handle_event(ProgressEvent::ComicUpdate {
        id: 0,
        status: ComicStatus::Success,
    });
    state.handle_event(ProgressEvent::ProcessingComplete);
    assert_eq!(state.comics[0].timings.len(), 2);
    assert_eq!(state.comics[0].ratio(OutputFormat::Epub), 1.0);
    assert!(state.is_complete());
}
