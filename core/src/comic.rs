use anyhow::Context;
use std::{borrow::Cow, path::PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum SplitStrategy {
    None,
    Split,
    Rotate,
    RotateAndSplit,
}

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum OutputFormat {
    Mobi,
    Epub,
    Cbz,
}

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum PngCompression {
    Fast,
    Default,
    Best,
}

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum ImageFormat {
    Jpeg { quality: u8 },
    Png { compression: PngCompression },
    WebP { quality: u8 },
}

impl ImageFormat {
    pub fn extension(&self) -> &'static str {
        match self {
            ImageFormat::Jpeg { .. } => "jpg",
            ImageFormat::Png { .. } => "png",
            ImageFormat::WebP { .. } => "webp",
        }
    }

    pub fn adjust_quality(&mut self, increase: bool, fine: bool) {
        let step = if fine { 1 } else { 5 };
        match self {
            ImageFormat::Jpeg { quality } | ImageFormat::WebP { quality } => {
                if increase {
                    *quality = (*quality + step).min(100);
                } else {
                    *quality = quality.saturating_sub(step);
                }
            }
            ImageFormat::Png { compression } => {
                *compression = if increase {
                    match compression {
                        PngCompression::Fast => PngCompression::Default,
                        PngCompression::Default => PngCompression::Best,
                        PngCompression::Best => PngCompression::Best,
                    }
                } else {
                    match compression {
                        PngCompression::Fast => PngCompression::Fast,
                        PngCompression::Default => PngCompression::Fast,
                        PngCompression::Best => PngCompression::Default,
                    }
                };
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ComicConfig {
    pub device: DevicePreset,
    pub right_to_left: bool,
    pub split: SplitStrategy,
    pub auto_crop: bool,
    pub brightness: i32,
    // Gamma correction: 0.0-3.0
    pub gamma: f32,
    pub output_format: OutputFormat,
    pub margin_color: Option<u8>,
    pub image_format: ImageFormat,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DevicePreset {
    pub name: Cow<'static, str>,
    pub dimensions: (u32, u32),
}

impl Default for ComicConfig {
    fn default() -> Self {
        Self {
            device: DevicePreset {
                name: Cow::Borrowed("Kindle PW 11"),
                dimensions: (1236, 1648),
            },
            right_to_left: true,
            split: SplitStrategy::RotateAndSplit,
            auto_crop: true,
            brightness: -10,
            gamma: 1.8,
            output_format: OutputFormat::Mobi,
            margin_color: None,
            image_format: ImageFormat::Jpeg { quality: 85 },
        }
    }
}

impl ComicConfig {
    pub fn device_dimensions(&self) -> (u32, u32) {
        self.device.dimensions
    }
}

#[derive(Debug, Clone)]
pub struct ProcessedImage {
    pub path: PathBuf,
    pub dimensions: (u32, u32),
}

pub struct Comic {
    pub temp_dir: tempfile::TempDir,
    pub processed_dir: PathBuf,
    pub processed_files: Vec<ProcessedImage>,
    pub title: String,
    pub output_dir: PathBuf,
    pub input: PathBuf,
    pub config: ComicConfig,
}

impl Comic {
    pub fn new(file: PathBuf, output_dir: PathBuf, config: ComicConfig) -> anyhow::Result<Self> {
        let temp_dir = tempfile::tempdir()?;

        let comic = Comic {
            processed_dir: temp_dir.path().join("Processed"),
            temp_dir,
            processed_files: Vec::new(),
            title: file
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            output_dir,
            input: file,
            config,
        };

        std::fs::create_dir_all(comic.processed_dir())?;

        Ok(comic)
    }

    pub fn processed_dir(&self) -> &std::path::Path {
        &self.processed_dir
    }

    pub fn epub_dir(&self) -> PathBuf {
        self.temp_dir.path().join("EPUB")
    }

    pub fn output_path(&self) -> PathBuf {
        let filename = self.input.file_stem().unwrap().to_string_lossy();

        let extension = match self.config.output_format {
            OutputFormat::Mobi => "mobi",
            OutputFormat::Epub => "epub",
            OutputFormat::Cbz => "cbz",
        };

        // don't use .with_extension() bc it replaces everything after the first dot
        self.output_dir.join(format!("{}.{}", filename, extension))
    }

    /// writes to a hidden file beside the output and persists it once complete so a failed build
    /// never leaves a broken book under the real name
    pub fn write_output(
        &self,
        write: impl FnOnce(&mut std::fs::File) -> anyhow::Result<()>,
    ) -> anyhow::Result<()> {
        let mut builder = tempfile::Builder::new();
        // temp files default to owner only but outputs should be readable like any other file
        #[cfg(unix)]
        builder.permissions(std::os::unix::fs::PermissionsExt::from_mode(0o644));
        let mut temporary = builder.tempfile_in(&self.output_dir)?;
        write(temporary.as_file_mut())?;
        let output = self.output_path();
        temporary
            .persist(&output)
            .with_context(|| format!("Cannot save {}", output.display()))?;
        Ok(())
    }
}

#[test]
fn output_path_with_dots() {
    use tempfile::TempDir;

    let temp_dir = TempDir::new().unwrap();
    let output_dir = temp_dir.path().join("output");

    let mut config = ComicConfig::default();
    config.output_format = OutputFormat::Cbz;

    let comic = Comic::new(
        PathBuf::from("Dr. STONE v01 (2018) (Digital) (1r0n).cbz"),
        output_dir.clone(),
        config,
    )
    .unwrap();

    let output_path = comic.output_path();
    assert_eq!(
        output_path,
        output_dir.join("Dr. STONE v01 (2018) (Digital) (1r0n).cbz")
    );

    assert_eq!(
        output_path.file_name().unwrap().to_str().unwrap(),
        "Dr. STONE v01 (2018) (Digital) (1r0n).cbz",
        "filename is preserved"
    );
}
