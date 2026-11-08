use crate::{
    cbz_builder,
    comic::{Comic, ComicConfig, ComicStage, ComicStatus, OutputFormat, ProgressEvent},
    comic_archive, epub_builder, image_processor, mobi_converter,
};
use anyhow::Context;
use rayon::iter::{ParallelBridge, ParallelIterator};
use std::path::PathBuf;

/// processes archives in parallel and reports progress from worker threads
pub fn process_files(
    files: Vec<PathBuf>,
    config: ComicConfig,
    output_dir: PathBuf,
    progress: impl Fn(ProgressEvent) + Sync,
) {
    log::info!("processing with config: {:?}", config);
    log::info!("processing {} files", files.len());

    let comics: Vec<_> = files
        .into_iter()
        .enumerate()
        .filter_map(|(id, file)| {
            let title = file
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();

            progress(ProgressEvent::RegisterComic {
                id,
                file_name: title.clone(),
            });

            match Comic::new(
                id,
                file.clone(),
                output_dir.clone(),
                title,
                config.clone(),
                &progress,
            ) {
                Ok(comic) => Some(comic),
                Err(e) => {
                    progress(ProgressEvent::ComicUpdate {
                        id,
                        status: ComicStatus::Failed { error: e },
                    });
                    None
                }
            }
        })
        .collect();

    comics
        .into_iter()
        .par_bridge()
        .filter_map(|mut comic| {
            let images = comic.with_try(|comic| {
                let archive_iter = comic_archive::unarchive_comic_iter(&comic.input)?;
                let num_images = archive_iter.num_images();
                let start = comic.image_processing_start(num_images);
                let images = image_processor::process_archive_images(
                    archive_iter,
                    config.clone(),
                    comic.processed_dir(),
                    comic.id,
                    comic.progress,
                )?;
                comic.image_processing_complete(start.elapsed());
                Ok(images)
            })?;

            log::info!("Processed {} images for {}", images.len(), comic.title);

            comic.processed_files = images;

            comic.with_try(|comic| {
                let start = comic.update_status(ComicStage::Package, 0.0);
                match config.output_format {
                    OutputFormat::Cbz => cbz_builder::build_cbz(comic)?,
                    OutputFormat::Epub => {
                        epub_builder::build_epub(comic)?;
                        let output_path = comic.output_path();
                        std::fs::rename(comic.epub_file(), &output_path).with_context(|| {
                            format!("Failed to move EPUB to output: {:?}", output_path)
                        })?;
                    }
                    OutputFormat::Mobi => mobi_converter::create_mobi(comic)?,
                }
                comic.stage_completed(ComicStage::Package, start.elapsed());
                comic.success();
                Ok(())
            })?;
            Some(())
        })
        .for_each(|_| {});

    progress(ProgressEvent::ProcessingComplete);
}
