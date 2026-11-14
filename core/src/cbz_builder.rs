use anyhow::{Context, Result};
use std::fs::File;
use std::io::{self, BufWriter, Write};
use zip::write::SimpleFileOptions;
use zip::ZipWriter;

use crate::comic::Comic;

pub fn build_cbz(comic: &Comic, page_done: impl Fn()) -> Result<()> {
    comic.write_output(|file| {
        let mut zip = ZipWriter::new(BufWriter::new(file));
        let options =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);

        // Add images in order
        for image in comic.processed_files.iter() {
            let file_name = image.path.file_name().unwrap().to_string_lossy();
            zip.start_file(file_name, options)?;
            let mut image_file = File::open(&image.path)
                .with_context(|| format!("Failed to read image: {:?}", image.path))?;
            io::copy(&mut image_file, &mut zip)?;
            page_done();
        }

        // TODO: Add ComicInfo.xml if we have metadata

        zip.finish()?.flush()?;
        Ok(())
    })
}
