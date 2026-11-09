pub use comic::{
    ComicConfig, DevicePreset, ImageFormat, OutputFormat, PngCompression, ProcessedImage,
    SplitStrategy,
};
pub use pipeline::{process_file, process_files, ProgressEvent};

pub mod comic_archive;
pub mod image_processor;

mod cbz_builder;
mod comic;
mod epub_builder;
mod mobi_converter;
mod pipeline;
