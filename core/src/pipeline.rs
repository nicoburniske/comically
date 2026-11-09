use crate::{
    cbz_builder,
    comic::{Comic, ComicConfig, OutputFormat},
    comic_archive, epub_builder, image_processor, mobi_converter,
};
use anyhow::{Context, Result};
use std::{
    num::NonZeroUsize,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
    thread,
    time::{Duration, Instant},
};

pub enum ProgressEvent {
    Started {
        id: usize,
        total_images: usize,
    },
    ImageProcessed {
        id: usize,
    },
    Packaging {
        id: usize,
        total_images: usize,
    },
    ImagePackaged {
        id: usize,
    },
    Finished {
        id: usize,
        result: Result<(Duration, Duration)>,
    },
}

/// processes at most jobs archives at once while image work uses the shared pool
pub fn process_files(
    files: Vec<PathBuf>,
    config: ComicConfig,
    output_dir: PathBuf,
    jobs: NonZeroUsize,
    progress: impl Fn(ProgressEvent) + Sync,
) {
    let workers = jobs.get().min(files.len());
    let next = AtomicUsize::new(0);
    thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| loop {
                let id = next.fetch_add(1, Ordering::Relaxed);
                let Some(file) = files.get(id) else {
                    break;
                };
                let result = (|| -> Result<_> {
                    let mut comic = Comic::new(file.clone(), output_dir.clone(), config.clone())?;
                    let archive_iter = comic_archive::unarchive_comic_iter(&comic.input)?;
                    progress(ProgressEvent::Started {
                        id,
                        total_images: archive_iter.num_images(),
                    });
                    let start = Instant::now();
                    comic.processed_files = image_processor::process_archive_images(
                        archive_iter,
                        &config,
                        comic.processed_dir(),
                        || progress(ProgressEvent::ImageProcessed { id }),
                    )?;
                    let processing = start.elapsed();
                    progress(ProgressEvent::Packaging {
                        id,
                        total_images: comic.processed_files.len(),
                    });
                    let start = Instant::now();
                    let page_done = || progress(ProgressEvent::ImagePackaged { id });
                    match config.output_format {
                        OutputFormat::Cbz => cbz_builder::build_cbz(&comic, page_done)?,
                        OutputFormat::Epub => {
                            epub_builder::build_epub(&comic, page_done)?;
                            let output_path = comic.output_path();
                            std::fs::rename(comic.epub_file(), &output_path).with_context(
                                || format!("Failed to move EPUB to output: {:?}", output_path),
                            )?;
                        }
                        OutputFormat::Mobi => mobi_converter::create_mobi(&comic, page_done)?,
                    }
                    Ok((processing, start.elapsed()))
                })();
                progress(ProgressEvent::Finished { id, result });
            });
        }
    });
}
