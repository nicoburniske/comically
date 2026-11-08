use super::*;
use crate::comic::{ComicConfig, ProcessedImage};

#[test]
fn dual_comic_preserves_pages_metadata_and_hd() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let progress = |_| {};
    let mut comic = Comic::new(
        0,
        directory.path().join("日本語.cbz"),
        directory.path().into(),
        "日本語".into(),
        ComicConfig::default(),
        &progress,
    )?;
    let page = comic.processed_dir().join("page.jpg");
    image::RgbImage::new(16, 24).save(&page)?;
    comic.processed_files = vec![
        ProcessedImage {
            path: page,
            dimensions: (16, 24)
        };
        4000
    ];
    let hd = comic.processed_dir().join("hd.jpg");
    let mut seed = 1u32;
    let noise = image::GrayImage::from_fn(640, 960, |_, _| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        image::Luma([seed as u8])
    });
    let mut original = Vec::new();
    JpegEncoder::new_with_quality(&mut original, 100).encode_image(&noise)?;
    assert!(original.len() > 128 * 1024);
    fs::write(&hd, &original)?;
    comic.processed_files.push(ProcessedImage {
        path: hd,
        dimensions: (640, 960),
    });
    create_mobi(&comic)?;
    assert!(!comic.epub_file().exists());
    let data = fs::read(comic.output_path())?;
    assert_eq!(&data[60..68], b"BOOKMOBI");
    let word = |bytes: &[u8], at: usize| {
        u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize
    };
    let count = u16::from_be_bytes(data[76..78].try_into().unwrap()) as usize;
    let records: Vec<_> = (0..count)
        .map(|i| {
            let end = if i + 1 < count {
                word(&data, 86 + i * 8)
            } else {
                data.len()
            };
            &data[word(&data, 78 + i * 8)..end]
        })
        .collect();
    let exth_value = |record: &[u8], wanted| {
        let mut offset = 16 + word(record, 20) + 12;
        while offset + 8 <= record.len() {
            let kind = word(record, offset);
            let length = word(record, offset + 4);
            if kind == wanted {
                return record[offset + 8..offset + length].to_vec();
            }
            if length < 8 {
                break;
            }
            offset += length;
        }
        panic!("missing EXTH {wanted}")
    };
    let boundary = word(&exth_value(records[0], 121), 0);
    assert_eq!(records[boundary - 1], b"BOUNDARY");
    for (start, version) in [(0, 6), (boundary, 8)] {
        let header = records[start];
        assert_eq!(word(header, 36), version);
        let title = word(header, 84);
        assert_eq!(
            &header[title..title + word(header, 88)],
            "日本語".as_bytes()
        );
        assert_eq!(exth_value(header, 527), b"rtl");
        assert_eq!(exth_value(header, 525), b"horizontal-rl");
        assert_eq!(exth_value(header, 126), b"1236x1648");
        assert_eq!(word(&exth_value(header, 201), 0), 0);
        assert_eq!(word(&exth_value(header, 202), 0), 4001);
        let text_count = u16::from_be_bytes(header[8..10].try_into().unwrap()) as usize;
        assert!(text_count > 1);
        let mut text = Vec::new();
        for (i, record) in records[start + 1..=start + text_count].iter().enumerate() {
            let trailer_length = (record[record.len() - 1] & 127) as usize;
            let end = record.len() - trailer_length - 1;
            if i + 1 < text_count {
                assert_eq!(end, 4096);
            }
            text.extend_from_slice(&record[..end]);
        }
        assert_eq!(text.len(), word(header, 4));
        let text = String::from_utf8(text)?;
        assert_eq!(text.matches("<img ").count(), 4001);
        if version == 8 {
            for at in [244, 248, 252] {
                let index = records[start + word(header, at)];
                assert_eq!(&index[..4], b"INDX");
                assert!(word(index, 24) > 1);
                assert_eq!(word(index, 36), 4001);
            }
            assert_eq!(word(header, 256), u32::MAX as usize);
        }
    }
    let first_image = word(records[0], 108);
    for record in &records[first_image..first_image + 4002] {
        assert!(record.starts_with(b"\xff\xd8"));
        assert!(record.len() <= 128 * 1024);
    }
    assert_eq!(
        image::load_from_memory(records[first_image + 4000])?.color(),
        image::ColorType::L8
    );
    let cres = records.iter().find(|r| r.starts_with(b"CRES")).unwrap();
    assert_eq!(&cres[12..], original);
    assert_eq!(records.iter().filter(|r| r.starts_with(b"CRES")).count(), 1);

    // a failed conversion must preserve a previous successful output
    comic.processed_files.truncate(2);
    let broken = directory.path().join("broken.jpg");
    fs::write(&broken, b"\xff\xd8\xff")?;
    comic.processed_files[1].path = broken;
    assert!(create_mobi(&comic).is_err());
    assert_eq!(fs::read(comic.output_path())?, data);
    Ok(())
}

#[test]
fn navigation_trailers_match_reference_records() {
    let offsets = [
        927, 3044, 4938, 52388, 106655, 153104, 231736, 290843, 356200, 418731, 497431, 599014,
        688414, 742564, 776048, 837875,
    ];
    let length = 898065;
    let pages: Vec<_> = offsets
        .iter()
        .enumerate()
        .map(|(i, &offset)| {
            (
                offset,
                offsets.get(i + 1).copied().unwrap_or(length) - offset,
            )
        })
        .collect();
    let text = " ".repeat(length);
    let records: Vec<_> = text::records(&text, &pages).collect();
    // reference trailers decoded from kindlegen by kindling
    for (i, expected) in [
        (0, &[0x86, 0x88, 0x02, 0x84][..]),
        (1, &[0x8e, 0x88, 0x02, 0x84]),
        (2, &[0x93, 0x88, 0x80, 0x84]),
        (12, &[0x96, 0x88, 0x02, 0x84]),
        (219, &[0xfa, 0x88, 0x83]),
    ] {
        assert!(records[i].ends_with(expected), "record {i}");
    }
}
