use std::{
    cmp::Ordering,
    collections::VecDeque,
    fs::{self, File},
    future::Future,
    hash::{DefaultHasher, Hash, Hasher},
    io::{Cursor, Read, Write},
    path::{Path, PathBuf},
    pin::Pin,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicU64, Ordering as AtomicOrdering},
    },
    task::{Context, Poll, Waker},
    thread,
};

use zune_jpeg::{JpegDecoder, zune_core::colorspace::ColorSpace, zune_core::options::DecoderOptions};

use crate::{pixel::GrayPage, platform::Contrast};

static NEXT_PAGE_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind {
    Folder,
    ImageFolder,
    Cbz,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrowseEntry {
    pub path: PathBuf,
    pub title: String,
    pub kind: EntryKind,
    pub item_count: Option<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct PageOpts {
    pub dither: bool,
    pub contrast: Contrast,
    pub auto_crop: bool,
    pub rotate_spreads: bool,
    pub rtl: bool,
}

impl Default for PageOpts {
    fn default() -> Self {
        Self {
            dither: true,
            contrast: Contrast::Off,
            auto_crop: false,
            rotate_spreads: false,
            rtl: true,
        }
    }
}

pub enum DecodeJob {
    Page {
        source: PageSource,
        index: usize,
        size: Option<(u32, u32)>,
        opts: PageOpts,
    },
    Thumb {
        entry: BrowseEntry,
        w: u32,
        h: u32,
        cache_dir: Option<PathBuf>,
    },
}

struct Shared {
    next_id: u64,
    queue: VecDeque<(u64, DecodeJob)>,
    done: Vec<(u64, Option<GrayPage>)>,
    wakers: Vec<(u64, Waker)>,
}

/// background decode thread pool with priority queue and cancel on drop futures
pub struct DecodeWorker {
    screen: (u32, u32),
    shared: Mutex<Shared>,
    condvar: Condvar,
}

impl DecodeWorker {
    pub fn spawn(screen: (u32, u32)) -> &'static Self {
        let worker: &'static Self = Box::leak(Box::new(Self {
            screen,
            shared: Mutex::new(Shared {
                next_id: 1,
                queue: VecDeque::new(),
                done: Vec::new(),
                wakers: Vec::new(),
            }),
            condvar: Condvar::new(),
        }));
        let threads = thread::available_parallelism().map_or(2, |n| n.get().clamp(2, 4));
        for _ in 0..threads {
            thread::spawn(move || {
                let mut scratch = DecodeScratch::default();
                loop {
                    let (id, job) = {
                        let mut guard = worker.shared.lock().unwrap();
                        while guard.queue.is_empty() {
                            guard = worker.condvar.wait(guard).unwrap();
                        }
                        guard.queue.pop_front().unwrap()
                    };
                    let result = match job {
                        DecodeJob::Page {
                            source,
                            index,
                            size,
                            opts,
                        } => {
                            let (w, h) = size.unwrap_or(worker.screen);
                            decode_page(&source, index, w, h, opts, None, &mut scratch).ok()
                        }
                        DecodeJob::Thumb {
                            entry,
                            w,
                            h,
                            cache_dir,
                        } => load_or_decode_thumb(&entry, w, h, cache_dir.as_deref(), &mut scratch),
                    };
                    let waker = {
                        let mut guard = worker.shared.lock().unwrap();
                        guard.done.push((id, result));
                        guard
                            .wakers
                            .iter()
                            .position(|(k, _)| *k == id)
                            .map(|i| guard.wakers.swap_remove(i).1)
                    };
                    if let Some(waker) = waker {
                        waker.wake();
                    }
                }
            });
        }
        worker
    }

    pub fn screen(&self) -> (u32, u32) {
        self.screen
    }

    pub fn decode_page_sync(
        &self,
        source: &PageSource,
        index: usize,
        opts: PageOpts,
        panel_point: Option<(f32, f32)>,
    ) -> Result<GrayPage, String> {
        let mut scratch = DecodeScratch::default();
        decode_page(source, index, self.screen.0, self.screen.1, opts, panel_point, &mut scratch)
    }

    pub fn submit(&'static self, job: DecodeJob, urgent: bool) -> DecodeFuture {
        let mut guard = self.shared.lock().unwrap();
        let id = guard.next_id;
        guard.next_id += 1;
        if urgent {
            guard.queue.push_front((id, job));
        } else {
            guard.queue.push_back((id, job));
        }
        self.condvar.notify_one();
        DecodeFuture { id, worker: self }
    }
}

pub struct DecodeFuture {
    id: u64,
    worker: &'static DecodeWorker,
}

impl Future for DecodeFuture {
    type Output = Option<GrayPage>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let mut guard = self.worker.shared.lock().unwrap();
        if let Some(pos) = guard.done.iter().position(|(k, _)| *k == self.id) {
            return Poll::Ready(guard.done.swap_remove(pos).1);
        }
        if let Some((_, w)) = guard.wakers.iter_mut().find(|(k, _)| *k == self.id) {
            w.clone_from(cx.waker());
        } else {
            guard.wakers.push((self.id, cx.waker().clone()));
        }
        Poll::Pending
    }
}

impl Drop for DecodeFuture {
    fn drop(&mut self) {
        let mut guard = self.worker.shared.lock().unwrap();
        guard.queue.retain(|(k, _)| *k != self.id);
        guard.wakers.retain(|(k, _)| *k != self.id);
        guard.done.retain(|(k, _)| *k != self.id);
    }
}

pub fn thumb_cache_stats(dir: Option<&Path>) -> (usize, u64) {
    let Some(dir) = dir else {
        return (0, 0);
    };
    let Ok(entries) = fs::read_dir(dir) else {
        return (0, 0);
    };
    let mut count = 0usize;
    let mut bytes = 0u64;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) == Some("thumb")
            && let Ok(meta) = entry.metadata()
        {
            count += 1;
            bytes += meta.len();
        }
    }
    (count, bytes)
}

pub fn clear_thumb_cache(dir: Option<&Path>) {
    let Some(dir) = dir else {
        return;
    };
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) == Some("thumb") {
            let _ = fs::remove_file(path);
        }
    }
}

fn load_or_decode_thumb(
    entry: &BrowseEntry,
    max_w: u32,
    max_h: u32,
    cache_dir: Option<&Path>,
    scratch: &mut DecodeScratch,
) -> Option<GrayPage> {
    let cache_path = cache_dir.map(|dir| {
        let mut hasher = DefaultHasher::new();
        entry.path.hash(&mut hasher);
        max_w.hash(&mut hasher);
        max_h.hash(&mut hasher);
        dir.join(format!("{:016x}.thumb", hasher.finish()))
    });

    if let Some(path) = &cache_path
        && let Ok(bytes) = fs::read(path)
        && bytes.len() >= 8
    {
        let w = u32::from_le_bytes(bytes[0..4].try_into().unwrap());
        let h = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
        if w > 0 && h > 0 && w <= max_w && h <= max_h && bytes.len() == 8 + (w as usize * h as usize) {
            return Some(GrayPage {
                id: NEXT_PAGE_ID.fetch_add(1, AtomicOrdering::Relaxed),
                width: w,
                height: h,
                pixels: Arc::new(bytes[8..].to_vec()),
            });
        }
    }

    let source = PageSource::open(entry).ok()?;
    let page = decode_page(&source, 0, max_w, max_h, PageOpts::default(), None, scratch).ok()?;

    if let Some(path) = &cache_path
        && let Ok(mut f) = File::create(path)
    {
        let _ = f.write_all(&page.width.to_le_bytes());
        let _ = f.write_all(&page.height.to_le_bytes());
        let _ = f.write_all(&page.pixels);
    }
    Some(page)
}

pub fn scan_dir(dir: &Path) -> Vec<BrowseEntry> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut items = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else {
            continue;
        };
        if name.starts_with('.') || name.ends_with(".sdr") {
            continue;
        }
        if path.is_dir() {
            let kind = if has_images(&path) {
                EntryKind::ImageFolder
            } else {
                EntryKind::Folder
            };
            let item_count = (kind == EntryKind::Folder).then(|| count_folder_items(&path));
            items.push(BrowseEntry {
                path,
                title: name,
                kind,
                item_count,
            });
        } else if is_cbz(&path) {
            let title = path
                .file_stem()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or(name);
            items.push(BrowseEntry {
                path,
                title,
                kind: EntryKind::Cbz,
                item_count: None,
            });
        }
    }
    items.sort_by(|a, b| {
        let rank = |k: EntryKind| match k {
            EntryKind::Folder => 0,
            EntryKind::ImageFolder | EntryKind::Cbz => 1,
        };
        rank(a.kind)
            .cmp(&rank(b.kind))
            .then_with(|| natural_cmp(&a.title, &b.title))
    });
    items
}

pub struct ZipSource {
    archive: Mutex<zip::ZipArchive<File>>,
    names: Vec<String>,
}

#[derive(Clone)]
pub enum PageSource {
    Zip(Arc<ZipSource>),
    Folder(Arc<[PathBuf]>),
}

impl PageSource {
    pub fn open(entry: &BrowseEntry) -> Result<Self, String> {
        if entry.kind == EntryKind::Cbz {
            let file = File::open(&entry.path).map_err(|e| e.to_string())?;
            let archive = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
            let mut names: Vec<String> = archive
                .file_names()
                .filter(|name| !name.ends_with('/') && !name.starts_with("__MACOSX/") && is_image_name(name))
                .map(str::to_owned)
                .collect();
            names.sort_by(|a, b| natural_cmp(a, b));
            if names.is_empty() {
                return Err("archive has no images".into());
            }
            Ok(Self::Zip(Arc::new(ZipSource {
                archive: Mutex::new(archive),
                names,
            })))
        } else {
            let mut files: Vec<PathBuf> = fs::read_dir(&entry.path)
                .map_err(|e| e.to_string())?
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_file() && p.to_str().is_some_and(is_image_name))
                .collect();
            files.sort_by(|a, b| natural_cmp(&a.to_string_lossy(), &b.to_string_lossy()));
            if files.is_empty() {
                return Err("folder has no images".into());
            }
            Ok(Self::Folder(Arc::from(files)))
        }
    }

    pub fn len(&self) -> usize {
        match self {
            Self::Zip(zip) => zip.names.len(),
            Self::Folder(files) => files.len(),
        }
    }

    fn read_bytes(&self, index: usize, out: &mut Vec<u8>) -> Result<(), String> {
        out.clear();
        match self {
            Self::Zip(zip) => {
                let mut archive = zip.archive.lock().unwrap();
                let mut entry = archive.by_name(&zip.names[index]).map_err(|e| e.to_string())?;
                out.reserve(entry.size() as usize);
                entry.read_to_end(out).map_err(|e| e.to_string())?;
                Ok(())
            }
            Self::Folder(files) => {
                let mut file = File::open(&files[index]).map_err(|e| e.to_string())?;
                file.read_to_end(out).map_err(|e| e.to_string())?;
                Ok(())
            }
        }
    }
}

#[derive(Default)]
struct ResizeScratch {
    mid: Vec<u8>,
    taps: Vec<Tap>,
    weights: Vec<u16>,
    raw_weights: Vec<f32>,
}

#[derive(Default)]
struct DecodeScratch {
    encoded: Vec<u8>,
    luma: Vec<u8>,
    rot: Vec<u8>,
    resize: ResizeScratch,
}

struct Tap {
    start: usize,
    offset: usize,
    len: usize,
}

fn decode_page(
    source: &PageSource,
    index: usize,
    target_w: u32,
    target_h: u32,
    opts: PageOpts,
    panel_point: Option<(f32, f32)>,
    scratch: &mut DecodeScratch,
) -> Result<GrayPage, String> {
    source.read_bytes(index, &mut scratch.encoded)?;
    let (mut src_w, mut src_h) = decode_luma(&scratch.encoded, &mut scratch.luma)?;

    if opts.auto_crop && src_w > 32 && src_h > 32 {
        let is_content = |buf: &[u8], x: usize, y: usize| -> bool {
            if buf[y * src_w + x] >= 245 {
                return false;
            }
            let x0 = x.saturating_sub(1);
            let y0 = y.saturating_sub(1);
            let x1 = (x + 1).min(src_w - 1);
            let y1 = (y + 1).min(src_h - 1);
            let mut dark = 0u8;
            for ny in y0..=y1 {
                let row = ny * src_w;
                for nx in x0..=x1 {
                    if buf[row + nx] < 245 {
                        dark += 1;
                        if dark >= 2 {
                            return true;
                        }
                    }
                }
            }
            false
        };
        let luma = &scratch.luma;
        let mut left = src_w;
        'left: for x in (0..src_w).step_by(2) {
            for y in (0..src_h).step_by(2) {
                if is_content(luma, x, y) {
                    left = x;
                    break 'left;
                }
            }
        }
        let mut right = 0;
        'right: for x in (0..src_w).rev().step_by(2) {
            for y in (0..src_h).step_by(2) {
                if is_content(luma, x, y) {
                    right = x;
                    break 'right;
                }
            }
        }
        let mut top = src_h;
        'top: for y in (0..src_h).step_by(2) {
            for x in (0..src_w).step_by(2) {
                if is_content(luma, x, y) {
                    top = y;
                    break 'top;
                }
            }
        }
        let mut bottom = 0;
        'bottom: for y in (0..src_h).rev().step_by(2) {
            for x in (0..src_w).step_by(2) {
                if is_content(luma, x, y) {
                    bottom = y;
                    break 'bottom;
                }
            }
        }
        if left < right && top < bottom {
            let x0 = left.saturating_sub(6);
            let x1 = (right + 6).min(src_w - 1);
            let y0 = top.saturating_sub(6);
            let y1 = (bottom + 6).min(src_h - 1);
            let cw = x1 - x0 + 1;
            let ch = y1 - y0 + 1;
            if (src_w - cw >= 12 || src_h - ch >= 12) && cw > 32 && ch > 32 {
                for y in 0..ch {
                    let src_start = (y0 + y) * src_w + x0;
                    scratch.luma.copy_within(src_start..src_start + cw, y * cw);
                }
                src_w = cw;
                src_h = ch;
            }
        }
    }

    let rotated = opts.rotate_spreads && src_w > src_h;
    if let Some((u, v)) = panel_point {
        let (su, sv) = if rotated {
            if opts.rtl { (v, 1.0 - u) } else { (1.0 - v, u) }
        } else {
            (u, v)
        };
        let rect = crate::panel::detect_panel(&scratch.luma, src_w, src_h, su, sv);
        if rect.w < src_w || rect.h < src_h {
            for y in 0..rect.h {
                let src_start = (rect.y + y) * src_w + rect.x;
                scratch.luma.copy_within(src_start..src_start + rect.w, y * rect.w);
            }
            src_w = rect.w;
            src_h = rect.h;
        }
    }

    let tw = target_w as usize;
    let th = target_h as usize;
    let (dst_w, dst_h, mut canvas) = if rotated {
        let (rw, rh) = fit_dimensions(src_w, src_h, th, tw);
        scratch.rot.resize(rw * rh, 255);
        if src_w == rw && src_h == rh {
            scratch.rot.copy_from_slice(&scratch.luma[..rw * rh]);
        } else {
            resize_luma_into(
                &scratch.luma,
                src_w,
                src_h,
                &mut scratch.rot,
                rw,
                rh,
                &mut scratch.resize,
            );
        }
        let (out_w, out_h) = (rh, rw);
        let mut canvas = vec![255u8; out_w * out_h];
        if opts.rtl {
            // 90 deg clockwise
            for y in 0..rh {
                let row = y * rw;
                let dx = rh - 1 - y;
                for x in 0..rw {
                    canvas[x * out_w + dx] = scratch.rot[row + x];
                }
            }
        } else {
            // 90 deg counter clockwise
            for y in 0..rh {
                let row = y * rw;
                for x in 0..rw {
                    let dy = rw - 1 - x;
                    canvas[dy * out_w + y] = scratch.rot[row + x];
                }
            }
        }
        (out_w, out_h, canvas)
    } else {
        let (dst_w, dst_h) = fit_dimensions(src_w, src_h, tw, th);
        let canvas = if src_w == dst_w && src_h == dst_h {
            scratch.luma[..dst_w * dst_h].to_vec()
        } else {
            let mut canvas = vec![255u8; dst_w * dst_h];
            resize_luma_into(
                &scratch.luma,
                src_w,
                src_h,
                &mut canvas,
                dst_w,
                dst_h,
                &mut scratch.resize,
            );
            canvas
        };
        (dst_w, dst_h, canvas)
    };

    if opts.contrast != Contrast::Off {
        let (mut min, mut max) = (u8::MAX, u8::MIN);
        for &px in &canvas {
            min = min.min(px);
            max = max.max(px);
        }
        let mut lut = [0u8; 256];
        let span = f32::from(max.saturating_sub(min)).max(1.0);
        let gamma = if opts.contrast == Contrast::High { 1.5f32 } else { 1.0f32 };
        for (i, slot) in lut.iter_mut().enumerate() {
            let t = ((i as f32 - f32::from(min)) / span).clamp(0.0, 1.0);
            let v = if gamma > 1.0 { t.powf(gamma) } else { t };
            *slot = (v * 255.0).round() as u8;
        }
        for px in &mut canvas {
            *px = lut[usize::from(*px)];
        }
    }
    if opts.dither {
        bayer_dither_16_simd(&mut canvas, dst_w, dst_w, dst_h);
    }

    Ok(GrayPage {
        id: NEXT_PAGE_ID.fetch_add(1, AtomicOrdering::Relaxed),
        width: dst_w as u32,
        height: dst_h as u32,
        pixels: Arc::new(canvas),
    })
}

fn decode_luma(bytes: &[u8], out: &mut Vec<u8>) -> Result<(usize, usize), String> {
    // fast path: decode jpeg straight to luma skipping ycbcr to rgb
    if bytes.len() >= 2 && bytes[0] == 0xff && bytes[1] == 0xd8 {
        let opts = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::Luma);
        let mut decoder = JpegDecoder::new_with_options(Cursor::new(bytes), opts);
        if decoder.decode_headers().is_ok()
            && let Some((w, h)) = decoder.dimensions()
        {
            out.resize(w * h, 0);
            if decoder.decode_into(out).is_ok() {
                return Ok((w, h));
            }
        }
    }

    let img = image::load_from_memory(bytes).map_err(|e| e.to_string())?;
    let (w, h) = (img.width() as usize, img.height() as usize);
    out.resize(w * h, 0);
    match img {
        image::DynamicImage::ImageLuma8(buf) => out.copy_from_slice(&buf),
        image::DynamicImage::ImageRgb8(buf) => rgb_to_luma_simd(&buf, out),
        image::DynamicImage::ImageRgba8(buf) => rgba_to_luma_simd(&buf, out),
        other => out.copy_from_slice(&other.to_luma8()),
    }
    Ok((w, h))
}

fn rgb_to_luma_simd(rgb: &[u8], out: &mut [u8]) {
    #[cfg(all(target_arch = "arm", target_feature = "neon"))]
    {
        crate::simd_arm::rgb_to_luma(rgb, out);
    }
    #[cfg(not(all(target_arch = "arm", target_feature = "neon")))]
    {
        for (dst, &[r, g, b]) in out.iter_mut().zip(rgb.as_chunks::<3>().0) {
            *dst = ((77 * u16::from(r) + 150 * u16::from(g) + 29 * u16::from(b)) >> 8) as u8;
        }
    }
}

fn rgba_to_luma_simd(rgba: &[u8], out: &mut [u8]) {
    #[cfg(all(target_arch = "arm", target_feature = "neon"))]
    {
        crate::simd_arm::rgba_to_luma(rgba, out);
    }
    #[cfg(not(all(target_arch = "arm", target_feature = "neon")))]
    {
        for (dst, &[r, g, b, _]) in out.iter_mut().zip(rgba.as_chunks::<4>().0) {
            *dst = ((77 * u16::from(r) + 150 * u16::from(g) + 29 * u16::from(b)) >> 8) as u8;
        }
    }
}

fn fit_dimensions(src_w: usize, src_h: usize, max_w: usize, max_h: usize) -> (usize, usize) {
    if src_w == 0 || src_h == 0 || max_w == 0 || max_h == 0 {
        return (1, 1);
    }
    // skip tiny upscales so native res pages stay 1:1 sharp and avoid a full resize pass
    if src_w <= max_w && src_h <= max_h && (src_w * 100 >= max_w * 96 || src_h * 100 >= max_h * 96) {
        return (src_w, src_h);
    }
    let sx = max_w as f32 / src_w as f32;
    let sy = max_h as f32 / src_h as f32;
    let scale = sx.min(sy);
    let w = ((src_w as f32 * scale).round() as usize).clamp(1, max_w);
    let h = ((src_h as f32 * scale).round() as usize).clamp(1, max_h);
    (w, h)
}

/// separable fixed point triangle resizer writing into dst using scratch buffers
fn resize_luma_into(
    src: &[u8],
    src_w: usize,
    src_h: usize,
    dst: &mut [u8],
    dst_w: usize,
    dst_h: usize,
    scratch: &mut ResizeScratch,
) {
    let ResizeScratch {
        mid,
        taps,
        weights,
        raw_weights: raw,
    } = scratch;
    fn build_taps(src_len: usize, dst_len: usize, taps: &mut Vec<Tap>, weights: &mut Vec<u16>, raw: &mut Vec<f32>) {
        taps.clear();
        weights.clear();
        let scale = src_len as f32 / dst_len as f32;
        let radius = scale.max(1.0);

        for dst_i in 0..dst_len {
            let center = (dst_i as f32 + 0.5) * scale - 0.5;
            let left = (center - radius).floor().max(0.0) as usize;
            let right = (center + radius).ceil().min((src_len - 1) as f32) as usize;
            raw.clear();
            let mut sum = 0.0f32;
            for src_i in left..=right {
                let d = ((src_i as f32 - center) / radius).abs();
                let w = (1.0 - d).max(0.0);
                raw.push(w);
                sum += w;
            }
            let offset = weights.len();
            if sum > 0.0 {
                let mut acc = 0u16;
                let mut max_idx = offset;
                let mut max_val = 0u16;
                for &w in raw.iter() {
                    let q = ((w / sum) * 256.0).floor() as u16;
                    if q >= max_val {
                        max_val = q;
                        max_idx = weights.len();
                    }
                    weights.push(q);
                    acc += q;
                }
                if acc < 256 {
                    weights[max_idx] += 256 - acc;
                } else if acc > 256 {
                    weights[max_idx] = weights[max_idx].saturating_sub(acc - 256);
                }
            } else {
                weights.push(256);
            }
            taps.push(Tap {
                start: left,
                offset,
                len: weights.len() - offset,
            });
        }
    }

    // vertical pass first shrinks row count before horizontal pass
    build_taps(src_h, dst_h, taps, weights, raw);
    mid.resize(src_w * dst_h, 0);

    for (dst_y, tap) in taps.iter().enumerate() {
        let dst_row = if src_w == dst_w {
            &mut dst[dst_y * dst_w..(dst_y + 1) * dst_w]
        } else {
            &mut mid[dst_y * src_w..(dst_y + 1) * src_w]
        };
        let ws = &weights[tap.offset..tap.offset + tap.len];
        #[cfg(all(target_arch = "arm", target_feature = "neon"))]
        {
            crate::simd_arm::convolve_vertical_row(src, src_w, tap.start, ws, dst_row);
        }
        #[cfg(not(all(target_arch = "arm", target_feature = "neon")))]
        {
            for (x, dst_px) in dst_row.iter_mut().enumerate().take(src_w) {
                let mut acc = 128u32;
                for (k, &w) in ws.iter().enumerate() {
                    acc += u32::from(src[(tap.start + k) * src_w + x]) * u32::from(w);
                }
                *dst_px = (acc >> 8) as u8;
            }
        }
    }

    if src_w == dst_w {
        return;
    }

    build_taps(src_w, dst_w, taps, weights, raw);
    for y in 0..dst_h {
        let srow = &mid[y * src_w..(y + 1) * src_w];
        let drow = &mut dst[y * dst_w..(y + 1) * dst_w];
        for (dst_x, tap) in taps.iter().enumerate() {
            let ws = &weights[tap.offset..tap.offset + tap.len];
            let mut acc = 128u32;
            for (k, &w) in ws.iter().enumerate() {
                acc += u32::from(srow[tap.start + k]) * u32::from(w);
            }
            drow[dst_x] = (acc >> 8) as u8;
        }
    }
}

/// 16 wide simd 8x8 bayer ordered dithering to 16 e-ink grayscale levels
fn bayer_dither_16_simd(pixels: &mut [u8], stride: usize, width: usize, height: usize) {
    #[cfg(all(target_arch = "arm", target_feature = "neon"))]
    {
        crate::simd_arm::bayer_dither_16(pixels, stride, width, height);
    }
    #[cfg(not(all(target_arch = "arm", target_feature = "neon")))]
    {
        const BAYER8: [[i16; 8]; 8] = [
            [-8, 0, -6, 2, -8, 0, -6, 2],
            [4, -4, 6, -2, 4, -4, 6, -2],
            [-5, 3, -7, 1, -5, 3, -7, 1],
            [7, -1, 5, -3, 7, -1, 5, -3],
            [-7, 1, -5, 3, -8, 0, -6, 2],
            [5, -3, 7, -1, 4, -4, 6, -2],
            [-6, 2, -8, 0, -5, 3, -7, 1],
            [6, -2, 4, -4, 7, -1, 5, -3],
        ];

        for y in 0..height {
            let b = BAYER8[y & 7];
            let row = &mut pixels[y * stride..y * stride + width];
            for (x, px) in row.iter_mut().enumerate() {
                let v = (i16::from(*px) + b[x & 7]).clamp(0, 255) as u8;
                let hi = v >> 4;
                *px = (hi << 4) | hi;
            }
        }
    }
}

fn is_cbz(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("cbz"))
}

fn is_image_name(name: &str) -> bool {
    Path::new(name).extension().and_then(|e| e.to_str()).is_some_and(|ext| {
        ext.eq_ignore_ascii_case("jpg")
            || ext.eq_ignore_ascii_case("jpeg")
            || ext.eq_ignore_ascii_case("png")
            || ext.eq_ignore_ascii_case("webp")
    })
}

fn count_folder_items(dir: &Path) -> usize {
    let Ok(rd) = fs::read_dir(dir) else {
        return 0;
    };
    rd.flatten()
        .filter(|e| {
            let p = e.path();
            let hidden = p
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with('.') || n.ends_with(".sdr"));
            !hidden && (p.is_dir() || is_cbz(&p))
        })
        .count()
}

fn has_images(dir: &Path) -> bool {
    fs::read_dir(dir)
        .ok()
        .is_some_and(|rd| rd.flatten().any(|e| e.path().is_file() && e.path().to_str().is_some_and(is_image_name)))
}

fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut ia, mut ib) = (a.as_bytes(), b.as_bytes());
    while !ia.is_empty() && !ib.is_empty() {
        if ia[0].is_ascii_digit() && ib[0].is_ascii_digit() {
            let na_len = ia.iter().take_while(|c| c.is_ascii_digit()).count();
            let nb_len = ib.iter().take_while(|c| c.is_ascii_digit()).count();
            let na: u64 = std::str::from_utf8(&ia[..na_len]).unwrap_or("0").parse().unwrap_or(0);
            let nb: u64 = std::str::from_utf8(&ib[..nb_len]).unwrap_or("0").parse().unwrap_or(0);
            match na.cmp(&nb) {
                Ordering::Equal => {
                    ia = &ia[na_len..];
                    ib = &ib[nb_len..];
                }
                other => return other,
            }
        } else {
            match ia[0].to_ascii_lowercase().cmp(&ib[0].to_ascii_lowercase()) {
                Ordering::Equal => {
                    ia = &ia[1..];
                    ib = &ib[1..];
                }
                other => return other,
            }
        }
    }
    ia.len().cmp(&ib.len())
}
