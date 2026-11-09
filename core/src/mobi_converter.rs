mod index;
#[cfg(test)]
mod tests;
mod text;

use anyhow::{ensure, Context, Result};
use imageproc::image::{self, codecs::jpeg::JpegEncoder, DynamicImage};
use index::{Index, Strings};
use rayon::prelude::*;
use std::{
    fs::{self, File},
    io::{self, BufWriter, Read, Write},
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

use crate::comic::{Comic, ImageFormat};

// comic format structures adapted from kindling see THIRD_PARTY_NOTICES
pub fn create_mobi(comic: &Comic, page_done: impl Fn() + Sync) -> Result<()> {
    let page_count = comic.processed_files.len();
    ensure!(page_count > 0, "No images found to create MOBI");
    ensure!(page_count < u16::MAX as usize, "Too many pages for MOBI");
    ensure!(comic.title.len() <= 65_535, "MOBI title is too long");
    let (width, height) = comic.config.device_dimensions();
    ensure!(width > 0 && height > 0, "Invalid MOBI page dimensions");
    let quality = match comic.config.image_format {
        ImageFormat::Jpeg { quality } => quality,
        _ => anyhow::bail!("MOBI requires JPEG pages"),
    };

    let mut legacy = String::from("<html><head></head><body>");
    let mut modern = String::new();
    let mut pages = Vec::with_capacity(page_count);
    let mut skeletons = Index::new();
    let mut fragments = Index::new();
    let mut selectors = Strings::new();
    let mut navigation = Index::new();
    let mut labels = Strings::new();
    let label_width = (page_count - 1).to_string().len();
    for (i, page) in comic.processed_files.iter().enumerate() {
        let (w, h) = page.dimensions;
        ensure!(
            w > 0 && h > 0,
            "Invalid image dimensions for page {}",
            i + 1
        );
        let id = base32(i as u32);
        let skeleton = format!(
            "<html xmlns=\"http://www.w3.org/1999/xhtml\"><head><title>Page {}</title>\
             <meta name=\"viewport\" content=\"width={w},height={h}\"/></head>\
             <body aid=\"{id}\" style=\"margin:0;padding:0\"></body></html>",
            i + 1,
        );
        let fragment = format!(
            "<div style=\"width:{w}px;height:{h}px\"><img src=\"kindle:embed:{}?mime=image/jpeg\" \
             style=\"width:100%;height:100%\"/></div>",
            base32(i as u32 + 1),
        );
        let start = modern.len() as u32;
        let insert = start + skeleton.find("</body>").unwrap() as u32;
        skeletons.add(
            format!("SKEL{i:010}"),
            0x0a,
            &[
                1,
                1,
                start,
                skeleton.len() as u32,
                start,
                skeleton.len() as u32,
            ],
        );
        let selector = selectors.add(&format!("P-//*[@aid='{id}']"));
        fragments.add(
            format!("{insert:010}"),
            0x0f,
            &[selector, i as u32, i as u32, 0, fragment.len() as u32],
        );
        modern.push_str(&skeleton);
        modern.push_str(&fragment);
        let length = modern.len() as u32 - start;
        pages.push((start as usize, length as usize));
        let label = labels.add(&format!("Page {}", i + 1));
        navigation.add(
            format!("{i:0label_width$}"),
            0x1f,
            &[start, length, label, 0, i as u32, 0],
        );
        legacy.push_str(&format!(
            "<p align=\"center\"><img recindex=\"{}\"/></p><mbp:pagebreak/>",
            i + 1
        ));
    }
    legacy.push_str("</body></html>");

    let mut records = vec![Record::Bytes(Vec::new())];
    records.extend(text::records(&legacy, &[]).map(Record::Bytes));
    let legacy_text_count = records.len() as u32 - 1;
    let first_image = records.len() as u32;
    let mut hd_images = Vec::new();
    let mut hd_width = 0;
    let mut hd_height = 0;
    let mut hd_references = String::new();
    let images = comic
        .processed_files
        .par_iter()
        .enumerate()
        .map(|(i, page)| -> Result<_> {
            let size = fs::metadata(&page.path)
                .with_context(|| format!("Cannot read page {}", page.path.display()))?
                .len();
            ensure!(
                image::ImageReader::open(&page.path)?
                    .with_guessed_format()?
                    .format()
                    == Some(image::ImageFormat::Jpeg),
                "MOBI page {} is not a JPEG",
                i + 1,
            );
            let original = Record::Image {
                path: page.path.clone(),
                size,
                hd: size > 128 * 1024,
            };
            let image = if size <= 128 * 1024 {
                (original, None)
            } else {
                let reduced = bounded_jpeg(image::open(&page.path)?, quality, Some(size))?;
                (Record::Bytes(reduced), Some(original))
            };
            page_done();
            Ok(image)
        })
        .collect::<Result<Vec<_>>>()?;
    for (i, (image, original)) in images.into_iter().enumerate() {
        records.push(image);
        if let Some(original) = original {
            hd_images.push((i, original));
            let page = &comic.processed_files[i];
            hd_width = hd_width.max(page.dimensions.0);
            hd_height = hd_height.max(page.dimensions.1);
            hd_references.push_str(&format!(
                "kindle:embed:{}?mime=image/jpg|",
                base32(i as u32 + 1)
            ));
        }
    }
    let cover = image::open(&comic.processed_files[0].path)?.thumbnail(330, 470);
    records.push(Record::Bytes(bounded_jpeg(cover, 80, None)?));
    let hd_count = hd_images.len() as u32;
    let legacy_flis = records.len() as u32;
    records.push(Record::Bytes(flis()));
    records.push(Record::Bytes(fcis(legacy.len() as u32)));
    records.push(Record::Bytes(b"BOUNDARY".to_vec()));

    let modern_start = records.len();
    records.push(Record::Bytes(Vec::new()));
    records.extend(text::records(&modern, &pages).map(Record::Bytes));
    let modern_text_count = (records.len() - modern_start - 1) as u32;
    records.push(Record::Bytes(vec![0; 2]));
    let fragment_index = (records.len() - modern_start) as u32;
    records.extend(
        fragments
            .finish(&[[2, 1, 1], [3, 1, 2], [4, 1, 4], [6, 2, 8]], selectors)
            .into_iter()
            .map(Record::Bytes),
    );
    let skeleton_index = (records.len() - modern_start) as u32;
    records.extend(
        skeletons
            .finish(&[[1, 1, 3], [6, 2, 12]], Strings::new())
            .into_iter()
            .map(Record::Bytes),
    );
    let navigation_index = (records.len() - modern_start) as u32;
    records.extend(
        navigation
            .finish(
                &[[1, 1, 1], [2, 1, 2], [3, 1, 4], [4, 1, 8], [6, 2, 16]],
                labels,
            )
            .into_iter()
            .map(Record::Bytes),
    );
    let fdst_index = (records.len() - modern_start) as u32;
    let mut fdst = b"FDST".to_vec();
    for word in [12u32, 1, 0, modern.len() as u32] {
        fdst.extend_from_slice(&word.to_be_bytes());
    }
    records.push(Record::Bytes(fdst));
    let modern_flis = (records.len() - modern_start) as u32;
    records.push(Record::Bytes(flis()));
    records.push(Record::Bytes(fcis(modern.len() as u32)));
    records.push(Record::Bytes(vec![0xe9, 0x8e, 0x0d, 0x0a]));

    let uid = u32::from_be_bytes(uuid::Uuid::new_v4().as_bytes()[..4].try_into().unwrap());
    let resolution = format!("{width}x{height}");
    let thumb = format!("kindle:embed:{}", base32(page_count as u32));
    for (offset, version, text_length, text_count, first_resource, flis) in [
        (
            0,
            6,
            legacy.len(),
            legacy_text_count,
            first_image,
            legacy_flis,
        ),
        (
            modern_start,
            8,
            modern.len(),
            modern_text_count,
            fdst_index,
            modern_flis,
        ),
    ] {
        let mut exth = Exth::new();
        for (kind, value) in [
            (100, "comically"),
            (524, "en-US"),
            (
                525,
                if comic.config.right_to_left {
                    "horizontal-rl"
                } else {
                    "horizontal-lr"
                },
            ),
            (535, concat!("comically-", env!("CARGO_PKG_VERSION"))),
            (129, thumb.as_str()),
            (122, "true"),
            (123, "comic"),
            (124, "none"),
            (126, resolution.as_str()),
            (127, "true"),
            (128, "true"),
            (
                527,
                if comic.config.right_to_left {
                    "rtl"
                } else {
                    "ltr"
                },
            ),
            (547, "InMemory"),
        ] {
            exth.add(kind, value.as_bytes());
        }
        for (kind, value) in [
            (131, 0),
            (204, 201),
            (205, 2),
            (206, 9),
            (207, 0),
            (201, 0),
            (202, page_count as u32),
            (203, 0),
            (542, uid),
            (
                125,
                if version == 6 {
                    page_count as u32 + 1
                } else {
                    0
                },
            ),
        ] {
            exth.add(kind, &value.to_be_bytes());
        }
        let mut font_signature = [0; 36];
        font_signature[0] = 1;
        font_signature[15] = 0x80;
        exth.add(300, &font_signature);
        if version == 6 {
            exth.add(121, &(modern_start as u32).to_be_bytes());
            if hd_count > 0 {
                exth.add(
                    536,
                    format!("{hd_width}x{hd_height}:0-{}|", page_count + 3).as_bytes(),
                );
            }
        }
        let exth = exth.finish();
        let mut record = vec![0; 280];
        record[..2].copy_from_slice(&1u16.to_be_bytes());
        put32(&mut record, 4, text_length as u32);
        record[8..10].copy_from_slice(&u16::try_from(text_count)?.to_be_bytes());
        record[10..12].copy_from_slice(&4096u16.to_be_bytes());
        record[16..20].copy_from_slice(b"MOBI");
        let header = &mut record[16..];
        for at in [
            24, 28, 32, 36, 40, 44, 48, 52, 56, 60, 148, 152, 208, 216, 220, 228, 232, 236, 240,
            244, 248, 256,
        ] {
            put32(header, at, u32::MAX);
        }
        for (at, value) in [
            (4, 264),
            (8, 2),
            (12, 65001),
            (16, uid),
            (20, version),
            (64, text_count + 2),
            (68, 280 + exth.len() as u32),
            (72, comic.title.len() as u32),
            (76, 9),
            (88, version),
            (92, first_resource),
            (112, 0x50),
            (176, fdst_index),
            (180, 1),
            (184, flis + 1),
            (188, 1),
            (192, flis),
            (196, 1),
            (224, 3),
        ] {
            put32(header, at, value);
        }
        if version == 8 {
            for (at, value) in [
                (24, fragment_index),
                (228, navigation_index),
                (232, fragment_index),
                (236, skeleton_index),
            ] {
                put32(header, at, value);
            }
        } else {
            put32(header, 64, first_image);
            put32(header, 112, 0x850);
            put32(header, 176, (1 << 16) | (flis - 1));
            put32(header, 208, 0);
        }
        record.extend_from_slice(&exth);
        record.extend_from_slice(comic.title.as_bytes());
        record.resize(record.len().next_multiple_of(4).max(8892), 0);
        records[offset] = Record::Bytes(record);
    }

    if hd_count > 0 {
        records.push(Record::Bytes(b"BOUNDARY".to_vec()));
        let slots = page_count as u32 + 1;
        let mut exth = Exth::new();
        for (kind, value) in [
            (125, 4u32),
            (204, 202),
            (205, 0),
            (206, 1),
            (207, 0),
            (542, uid),
        ] {
            exth.add(kind, &value.to_be_bytes());
        }
        exth.add(
            535,
            concat!("comically-", env!("CARGO_PKG_VERSION")).as_bytes(),
        );
        exth.add(539, b"application/image");
        exth.add(538, format!("{hd_width}x{hd_height}").as_bytes());
        exth.add(543, b"HD_CONTAINER");
        let exth = exth.finish();
        let size = 48 + exth.len() + comic.title.len().next_multiple_of(4).max(256);
        let mut cont = b"CONT".to_vec();
        for value in [
            size as u32,
            (1 << 16) | (slots + 3),
            65001,
            0,
            1,
            slots,
            hd_count,
            slots + 1,
            1,
            48 + exth.len() as u32,
            comic.title.len() as u32,
        ] {
            cont.extend_from_slice(&value.to_be_bytes());
        }
        cont.extend_from_slice(&exth);
        cont.extend_from_slice(comic.title.as_bytes());
        cont.resize(size, 0);
        records.push(Record::Bytes(cont));
        let mut originals = hd_images.into_iter().peekable();
        for i in 0..=page_count {
            let record = if originals.peek().is_some_and(|&(index, _)| index == i) {
                originals.next().unwrap().1
            } else {
                Record::Bytes(vec![0xa0; 4])
            };
            records.push(record);
        }
        records.push(Record::Bytes(hd_references.into_bytes()));
        records.push(Record::Bytes(b"CONTBOUNDARY".to_vec()));
        records.push(Record::Bytes(vec![0xe9, 0x8e, 0x0d, 0x0a]));
    }

    let count = u16::try_from(records.len()).context("Too many MOBI records")?;
    let mut offset = 80 + u64::from(count) * 8;
    let mut header = vec![0; offset as usize];
    let mut name_length = 0;
    for c in comic.title.chars() {
        let c = if c.is_whitespace() || "()[]:/\\*?\"<>|".contains(c) {
            '_'
        } else {
            c
        };
        if name_length + c.len_utf8() > 31 {
            break;
        }
        c.encode_utf8(&mut header[name_length..name_length + c.len_utf8()]);
        name_length += c.len_utf8();
    }
    let timestamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() + 2_082_844_800;
    put32(&mut header, 36, timestamp as u32);
    put32(&mut header, 40, timestamp as u32);
    header[60..68].copy_from_slice(b"BOOKMOBI");
    put32(&mut header, 68, (u32::from(count) - 1) * 2 + 1);
    header[76..78].copy_from_slice(&count.to_be_bytes());
    for (i, record) in records.iter().enumerate() {
        put32(
            &mut header,
            78 + i * 8,
            u32::try_from(offset).context("MOBI exceeds 4 GiB")?,
        );
        put32(&mut header, 82 + i * 8, i as u32 * 2);
        offset += match record {
            Record::Bytes(bytes) => bytes.len() as u64,
            Record::Image { size, hd, .. } => size + if *hd { 12 } else { 0 },
        };
    }
    ensure!(offset <= u64::from(u32::MAX), "MOBI exceeds 4 GiB");
    let output = comic.output_path();
    let mut temporary = tempfile::NamedTempFile::new_in(&comic.output_dir)?;
    {
        let mut writer = BufWriter::new(temporary.as_file_mut());
        writer.write_all(&header)?;
        for record in records {
            match record {
                Record::Bytes(bytes) => writer.write_all(&bytes)?,
                Record::Image { path, size, hd } => {
                    let mut image = File::open(path)?;
                    if hd {
                        writer.write_all(b"CRES\0\0\0\0\0\0\0\x0c")?;
                    } else {
                        // kindle expects JFIF density units to be dpi
                        let mut prefix = [0; 14];
                        image.read_exact(&mut prefix)?;
                        if &prefix[6..11] == b"JFIF\0" {
                            prefix[13] = 1;
                        }
                        writer.write_all(&prefix)?;
                    }
                    let expected = if hd { size } else { size - 14 };
                    ensure!(
                        io::copy(&mut image, &mut writer)? == expected,
                        "Image changed while writing MOBI"
                    );
                }
            }
        }
        writer.flush()?;
    }
    temporary
        .persist(&output)
        .with_context(|| format!("Cannot save MOBI to {}", output.display()))?;
    Ok(())
}

enum Record {
    Bytes(Vec<u8>),
    Image { path: PathBuf, size: u64, hd: bool },
}

fn bounded_jpeg(
    mut image: DynamicImage,
    quality: u8,
    encoded_size: Option<u64>,
) -> Result<Vec<u8>> {
    let mut size = encoded_size.unwrap_or(0);
    let mut bytes = Vec::new();
    loop {
        if size > 128 * 1024 {
            let scale = (128.0 * 1024.0 / size as f64).sqrt() * 0.95;
            image = image.resize(
                ((image.width() as f64 * scale) as u32).max(1),
                ((image.height() as f64 * scale) as u32).max(1),
                image::imageops::FilterType::Lanczos3,
            );
        }
        bytes.clear();
        let mut encoder = JpegEncoder::new_with_quality(&mut bytes, quality.clamp(1, 100));
        encoder.set_pixel_density(image::codecs::jpeg::PixelDensity::dpi(1));
        image.write_with_encoder(encoder)?;
        if bytes.len() <= 128 * 1024 {
            return Ok(bytes);
        }
        ensure!(
            image.width() > 1 || image.height() > 1,
            "Cannot fit MOBI image record"
        );
        size = bytes.len() as u64;
    }
}

struct Exth {
    bytes: Vec<u8>,
    count: u32,
}

impl Exth {
    fn new() -> Self {
        Self {
            bytes: vec![0; 12],
            count: 0,
        }
    }

    fn add(&mut self, kind: u32, bytes: &[u8]) {
        self.bytes.extend_from_slice(&kind.to_be_bytes());
        self.bytes
            .extend_from_slice(&(bytes.len() as u32 + 8).to_be_bytes());
        self.bytes.extend_from_slice(bytes);
        self.count += 1;
    }

    fn finish(mut self) -> Vec<u8> {
        self.bytes.resize(self.bytes.len().next_multiple_of(4), 0);
        let length = self.bytes.len() as u32;
        self.bytes[..4].copy_from_slice(b"EXTH");
        put32(&mut self.bytes, 4, length);
        put32(&mut self.bytes, 8, self.count);
        self.bytes
    }
}

fn flis() -> Vec<u8> {
    let mut bytes = b"FLIS".to_vec();
    for value in [8u32, 0x00410000, 0, u32::MAX, 0x00010003, 3, 1, u32::MAX] {
        bytes.extend_from_slice(&value.to_be_bytes());
    }
    bytes
}

fn fcis(text_length: u32) -> Vec<u8> {
    let mut bytes = b"FCIS".to_vec();
    for value in [20, 16, 1, 0, text_length, 0, 0x20, 8, 0x00010001, 0] {
        bytes.extend_from_slice(&value.to_be_bytes());
    }
    bytes
}

fn base32(mut value: u32) -> String {
    let mut bytes = [b'0'; 7];
    let mut start = bytes.len();
    loop {
        start -= 1;
        bytes[start] = b"0123456789ABCDEFGHIJKLMNOPQRSTUV"[(value & 31) as usize];
        value >>= 5;
        if value == 0 && bytes.len() - start >= 4 {
            break;
        }
    }
    String::from_utf8(bytes[start..].to_vec()).unwrap()
}

fn vwi(bytes: &mut Vec<u8>, mut value: u32) {
    let mut encoded = [0; 5];
    let mut start = 4;
    encoded[start] = (value & 127) as u8 | 128;
    value >>= 7;
    while value > 0 {
        start -= 1;
        encoded[start] = (value & 127) as u8;
        value >>= 7;
    }
    bytes.extend_from_slice(&encoded[start..]);
}

fn put32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_be_bytes());
}
