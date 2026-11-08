use crate::{
    cbz_builder,
    comic::{Comic, ComicConfig, ComicStage, ComicStatus, OutputFormat, ProgressEvent},
    comic_archive, epub_builder, image_processor, mobi_converter, Event,
};
use anyhow::Context;
use rayon::iter::{ParallelBridge, ParallelIterator};
use std::{path::PathBuf, sync::mpsc};

pub fn process_files(
    files: Vec<PathBuf>,
    config: ComicConfig,
    output_dir: PathBuf,
    event_tx: mpsc::Sender<Event>,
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

            event_tx
                .send(Event::Progress(ProgressEvent::RegisterComic {
                    id,
                    file_name: title.clone(),
                }))
                .unwrap();

            match Comic::new(
                id,
                file.clone(),
                output_dir.clone(),
                title,
                config.clone(),
                event_tx.clone(),
            ) {
                Ok(comic) => Some(comic),
                Err(e) => {
                    event_tx
                        .send(Event::Progress(ProgressEvent::ComicUpdate {
                            id,
                            status: ComicStatus::Failed { error: e },
                        }))
                        .unwrap();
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
                    &comic.tx,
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

    event_tx
        .send(Event::Progress(ProgressEvent::ProcessingComplete))
        .unwrap();
}
