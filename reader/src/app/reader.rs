use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::Duration,
};

use blit::{Scope, Sides, Ui};
use blit_executor::TaskScope;
use blit_gui::{
    rectangle::Rectangle,
    style::Border,
    text::{HorizontalAlign, Text, TextOptions, TextOverflow, VerticalAlign},
};
use blit_util::cache::{DeferredCache, Scale};
use blit_widget::{
    interact,
    layout::{Align, Justify, flex},
};

use super::{
    icons::{Glyph, Icon},
    theme::{border, color, sz, text, text_bold},
    widgets::{Button, HorizontalSwipe, LongPress, PullUp, Scrub, SliderTrack, UniformGrid, scrub_ratio},
};
use crate::{
    comic::{BrowseEntry, DecodeJob, DecodeWorker, PageOpts, PageSource},
    pixel::GrayPage,
    platform::{BookProgress, Context, Settings},
};

const PAGE_CACHE_BYTES: usize = 16 * 1024 * 1024;
const GRID_COLS: usize = 3;
const GRID_ROWS: usize = 3;
const GRID_PAGES: usize = GRID_COLS * GRID_ROWS;

pub struct Reader {
    path: PathBuf,
    title: String,
    source: PageSource,
    total_pages: usize,
    pages: DeferredCache<usize, GrayPage, PageWeight>,
    page_index: usize,
    scrub_preview: Option<usize>,
    grid: Option<PageGrid>,
    opts: PageOpts,
    current: Option<GrayPage>,
    zoomed: Option<GrayPage>,
    hud_open: bool,
    turns_since_flash: u32,
    worker: &'static DecodeWorker,
    scope: TaskScope<Reader>,
}

impl Reader {
    pub fn open(
        entry: &BrowseEntry,
        start_page: usize,
        worker: &'static DecodeWorker,
        scope: TaskScope<Reader>,
    ) -> Result<Self, String> {
        let source = PageSource::open(entry).map_err(|e| format!("failed to open {}: {e}", entry.title))?;
        let total_pages = source.len();
        let page_index = start_page.min(total_pages.saturating_sub(1));
        Ok(Self {
            path: entry.path.clone(),
            title: entry.title.clone(),
            source,
            total_pages,
            pages: DeferredCache::new(PageWeight, PAGE_CACHE_BYTES),
            page_index,
            scrub_preview: None,
            grid: None,
            opts: PageOpts::default(),
            current: None,
            zoomed: None,
            hud_open: false,
            turns_since_flash: 0,
            worker,
            scope,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn progress(&self) -> BookProgress {
        BookProgress {
            page: self.page_index,
            total: self.total_pages,
        }
    }

    pub fn cover(&mut self) -> Option<GrayPage> {
        if let Some((p, _)) = self.pages.try_get_or_insert(0, |_| None) {
            return Some(p.clone());
        }
        self.worker.decode_page_sync(&self.source, 0, self.opts, None).ok()
    }

    fn prefetch_neighbors(&mut self) {
        self.scope.clear();
        for delta in [1isize, 2, -1] {
            let Some(idx) = self.page_index.checked_add_signed(delta) else {
                continue;
            };
            if idx >= self.total_pages || self.pages.try_get_or_insert(idx, |_| None).is_some() {
                continue;
            }
            let fut = self.worker.submit(
                DecodeJob::Page {
                    source: self.source.clone(),
                    index: idx,
                    size: None,
                    opts: self.opts,
                },
                true,
            );
            self.scope.spawn(async move |cx| {
                if let Some(page) = fut.await {
                    let mut this = cx.borrow();
                    this.pages.get_or_insert(idx, |k| (k, page));
                    this.pages.trim_to_weight();
                }
            });
        }
    }

    fn go_to_page(&mut self, target: usize, settings: &mut Settings) -> bool {
        if target == self.page_index {
            return false;
        }
        let Some((page, _)) = self.pages.try_get_or_insert(target, |idx| {
            self.worker
                .decode_page_sync(&self.source, idx, self.opts, None)
                .ok()
                .map(|p| (idx, p))
        }) else {
            return false;
        };
        self.current = Some(page.clone());
        self.pages.trim_to_weight();
        self.page_index = target;
        settings.progress.insert(self.path.clone(), self.progress());
        self.prefetch_neighbors();
        true
    }

    pub fn build<C: Context>(&mut self, mut ui: Ui<'_, C>, state: &mut super::State, browse: &super::browse::Browse) -> bool {
        let swipe = ui.interact(HorizontalSwipe);
        let screen = ui.screen();
        let (rtl, flash_interval, panel_zoom_ms, opts) = {
            let s = ui.context_mut().settings();
            (
                s.rtl,
                s.flash_interval,
                s.panel_zoom_ms,
                PageOpts {
                    dither: s.dither,
                    contrast: s.contrast,
                    auto_crop: s.auto_crop,
                    rotate_spreads: s.rotate_spreads,
                    rtl: s.rtl,
                },
            )
        };
        if self.current.is_none() || self.opts != opts {
            self.opts = opts;
            self.scope.clear();
            self.pages = DeferredCache::new(PageWeight, PAGE_CACHE_BYTES);
            self.zoomed = None;
            if let Ok(page) = self.worker.decode_page_sync(&self.source, self.page_index, opts, None) {
                self.current = Some(page.clone());
                self.pages.get_or_insert(self.page_index, |k| (k, page));
            }
            self.prefetch_neighbors();
        }

        if let Some(grid) = self.grid.as_mut() {
            let total_sheets = self.total_pages.div_ceil(GRID_PAGES).max(1);
            let sheet = grid.sheet.min(total_sheets - 1);
            let start = sheet * GRID_PAGES;
            let end = (start + GRID_PAGES).min(self.total_pages);

            let (sw, sh) = self.worker.screen();
            let tw = ((sw.saturating_sub(160)) / GRID_COLS as u32).clamp(120, 380);
            let th = ((sh.saturating_sub(420)) / GRID_ROWS as u32).clamp(160, 480);
            for idx in start..end {
                if grid.thumbs.contains_key(&idx) {
                    continue;
                }
                grid.thumbs.insert(idx, None);
                let fut = self.worker.submit(
                    DecodeJob::Page {
                        source: self.source.clone(),
                        index: idx,
                        size: Some((tw, th)),
                        opts: PageOpts::default(),
                    },
                    false,
                );
                self.scope.spawn(async move |cx| {
                    let page = fut.await;
                    if let Some(g) = &mut cx.borrow().grid {
                        g.thumbs.insert(idx, page);
                    }
                });
            }

            let mut close_grid = false;
            let mut next_sheet = None;
            let mut picked_page = None;

            let mut page = ui
                .layout(flex::column().gap(sz::LG).align(Align::Stretch))
                .pad(Sides::xy(56.0, 48.0));
            page.insert(Rectangle::new().background(color::BG));

            // header
            {
                let mut hdr = page
                    .child()
                    .layout(flex::column().gap(sz::MD).align(Align::Stretch));
                {
                    let mut row = hdr
                        .child()
                        .layout(flex::row().gap(sz::MD).align(Align::Center).justify(Justify::SpaceBetween));
                    if row.child().build(Button::new().label("BACK").icon(Glyph::Back)) {
                        close_grid = true;
                    }
                    row.child().item(flex::item().grow()).insert(
                        Text::new(&self.title)
                            .style(text_bold(sz::TEXT_MD, color::FG))
                            .options(
                                TextOptions::new()
                                    .overflow(TextOverflow::Ellipsis)
                                    .horizontal_align(HorizontalAlign::Center)
                                    .vertical_align(VerticalAlign::Center),
                            ),
                    );
                    row.child().insert(
                        Text::new(format_args!("{:03} / {:03}", self.page_index + 1, self.total_pages))
                            .style(text(sz::TEXT_SM, color::MUTED))
                            .options(TextOptions::new().vertical_align(VerticalAlign::Center)),
                    );
                }
                hdr.child()
                    .item(flex::item().height(sz::RULE_STRONG))
                    .insert(Rectangle::new().background(color::FG));
            }

            // 3x3 page grid
            {
                let mut tiles = page.child().item(flex::item().grow()).layout(UniformGrid {
                    cols: GRID_COLS,
                    rows: GRID_ROWS,
                    gap: 28.0,
                });
                for idx in start..end {
                    let is_current = idx == self.page_index;
                    let thumb = grid.thumbs.get(&idx).and_then(Clone::clone);
                    let mut cell = tiles.child_in(Scope::ROOT, idx);
                    let cell_press = cell.interact(interact::press());
                    let bw = if is_current { 6.0 } else { sz::BORDER };
                    let mut frame = cell.layout(flex::column().align(Align::Stretch)).pad(bw);
                    frame.insert(
                        Rectangle::new()
                            .background(if thumb.is_some() { color::BG } else { color::SURFACE })
                            .border(Border::solid(bw, color::FG)),
                    );
                    if let Some(t) = thumb {
                        frame.child().item(flex::item().grow()).insert(t);
                    } else {
                        frame.child().item(flex::item().grow()).insert(());
                    }
                    let (lbg, lfg) = if is_current ^ cell_press.active {
                        (color::FG, color::BG)
                    } else {
                        (color::BG, color::FG)
                    };
                    if !is_current {
                        frame
                            .child()
                            .item(flex::item().height(sz::RULE))
                            .insert(Rectangle::new().background(color::RULE));
                    }
                    let mut label = frame
                        .child()
                        .item(flex::item().height(42.0))
                        .layout(flex::row().align(Align::Center).justify(Justify::Center));
                    label.insert(Rectangle::new().background(lbg));
                    label.child().insert(
                        Text::new(format_args!("{}", idx + 1))
                            .style(text_bold(sz::TEXT_XS, lfg))
                            .options(
                                TextOptions::new()
                                    .horizontal_align(HorizontalAlign::Center)
                                    .vertical_align(VerticalAlign::Center),
                            ),
                    );
                    if cell_press.clicked {
                        picked_page = Some(idx);
                    }
                }
            }

            // footer with sheet scrubber and prev/next
            {
                let max_sheet = total_sheets.saturating_sub(1);
                let mut fcol = page
                    .child()
                    .layout(flex::column().gap(sz::SM).align(Align::Stretch));
                fcol.child()
                    .item(flex::item().height(sz::RULE))
                    .insert(Rectangle::new().background(color::RULE));

                if let Some(s) = scrub_bar(&mut fcol, max_sheet, sheet, &mut grid.scrub)
                    && s != sheet
                {
                    next_sheet = Some(s);
                }

                let shown_start = grid.scrub.unwrap_or(sheet) * GRID_PAGES;
                let shown_end = (shown_start + GRID_PAGES).min(self.total_pages);
                let mut footer = fcol
                    .child()
                    .layout(flex::row().gap(sz::MD).align(Align::Center).justify(Justify::SpaceBetween));
                if footer.child().build(
                    Button::new()
                        .label("PREV")
                        .icon(Glyph::ChevronLeft)
                        .enabled(sheet > 0),
                ) {
                    next_sheet = Some(sheet - 1);
                }
                footer.child().insert(
                    Text::new(format_args!(
                        "{:03}–{:03} / {:03}",
                        shown_start + 1,
                        shown_end,
                        self.total_pages
                    ))
                    .style(text_bold(sz::TEXT_MD, color::FG))
                    .options(TextOptions::new().vertical_align(VerticalAlign::Center)),
                );
                if footer.child().build(
                    Button::new()
                        .label("NEXT")
                        .icon(Glyph::ChevronRight)
                        .icon_after(true)
                        .enabled(sheet + 1 < total_sheets),
                ) {
                    next_sheet = Some(sheet + 1);
                }
            }

            if next_sheet.is_none() && swipe != 0 {
                if swipe < 0 && sheet + 1 < total_sheets {
                    next_sheet = Some(sheet + 1);
                } else if swipe > 0 && sheet > 0 {
                    next_sheet = Some(sheet - 1);
                }
            }

            if picked_page.is_some() || close_grid {
                self.grid = None;
                self.scope.clear();
                if let Some(idx) = picked_page
                    && self.go_to_page(idx, page.context_mut().settings())
                {
                    self.turns_since_flash = 0;
                } else {
                    self.prefetch_neighbors();
                }
                page.context_mut().request_full_flash();
            } else if let Some(next) = next_sheet {
                self.scope.clear();
                if let Some(grid) = &mut self.grid {
                    grid.thumbs.retain(|_, v| v.is_some());
                    grid.sheet = next;
                }
                page.context_mut().request_full_flash();
            }
            return true;
        }

        let mut target_page: Option<usize> = None;
        let mut step: isize = 0;
        let mut toggle_hud = false;
        let mut open_grid = false;
        let mut close_book = false;
        let mut force_flash = false;

        let pull_up = ui.interact(PullUp {
            bottom_band: screen.height * 0.75,
        });
        let long_press = ui.interact(LongPress {
            duration: panel_zoom_ms.map(|ms| Duration::from_millis(u64::from(ms))),
        });
        let press = ui.interact(interact::press());
        let tap = press
            .clicked
            .then(|| press.contact.and_then(|id| ui.contact_position(id)))
            .flatten();

        let mut zoom_toggled = false;
        if pull_up && self.zoomed.is_none() {
            open_grid = true;
        } else if let Some(pos) = long_press
            && !self.hud_open
            && self.zoomed.is_none()
            && let Some(page) = &self.current
        {
            let edge_x = screen.width * 0.04;
            let edge_y = screen.height * 0.04;
            let ox = (screen.width - page.width as f32) * 0.5;
            let oy = (screen.height - page.height as f32) * 0.5;
            let in_page = pos.x >= ox.max(edge_x)
                && pos.x <= (ox + page.width as f32).min(screen.width - edge_x)
                && pos.y >= oy.max(edge_y)
                && pos.y <= (oy + page.height as f32).min(screen.height - edge_y);
            if in_page {
                let u = ((pos.x - ox) / page.width.max(1) as f32).clamp(0.0, 1.0);
                let v = ((pos.y - oy) / page.height.max(1) as f32).clamp(0.0, 1.0);
                if let Ok(panel) = self
                    .worker
                    .decode_page_sync(&self.source, self.page_index, opts, Some((u, v)))
                {
                    self.zoomed = Some(panel);
                    zoom_toggled = true;
                }
            }
        } else if self.zoomed.is_some() {
            if tap.is_some() || swipe != 0 {
                self.zoomed = None;
                zoom_toggled = true;
            }
        } else if self.hud_open {
            if tap.is_some() {
                toggle_hud = true;
            }
        } else if swipe != 0 {
            step = if swipe > 0 {
                if rtl { 1 } else { -1 }
            } else if rtl {
                -1
            } else {
                1
            };
        } else if let Some(pos) = tap {
            let in_band = pos.y < screen.height * 0.15 || pos.y > screen.height * 0.85;
            if in_band {
                toggle_hud = true;
            } else if pos.x < screen.width * 0.25 {
                step = if rtl { 1 } else { -1 };
            } else if pos.x > screen.width * 0.75 {
                step = if rtl { -1 } else { 1 };
            } else {
                toggle_hud = true;
            }
        }

        if let Some(page) = self.zoomed.as_ref().or(self.current.as_ref()) {
            ui.insert(page.clone());
        }
        if zoom_toggled {
            self.turns_since_flash += 1;
            if let Some(interval) = flash_interval
                && self.turns_since_flash >= interval
            {
                self.turns_since_flash = 0;
                ui.context_mut().request_full_flash();
            }
            return true;
        }

        let mut ui = ui.layout(flex::column().align(Align::Stretch).justify(Justify::SpaceBetween));
        if self.hud_open {
            // top bar flush to top edge
            {
                let mut top = ui.child().item(flex::item().height(122.0));
                top.interact(interact::press());
                let mut outer = top.layout(flex::column().align(Align::Stretch));
                outer.insert(Rectangle::new().background(color::BG));
                {
                    let mut bar = outer
                        .child()
                        .item(flex::item().grow())
                        .layout(flex::row().gap(sz::SM).align(Align::Center).justify(Justify::SpaceBetween))
                        .pad(Sides::xy(sz::LG, sz::MD));
                    if bar.child().build(Button::new().label("LIBRARY").icon(Glyph::Back)) {
                        close_book = true;
                    }

                    bar.child().item(flex::item().grow()).insert(
                        Text::new(&self.title)
                            .style(text_bold(sz::TEXT_MD, color::FG))
                            .options(
                                TextOptions::new()
                                    .overflow(TextOverflow::Ellipsis)
                                    .horizontal_align(HorizontalAlign::Center)
                                    .vertical_align(VerticalAlign::Center),
                            ),
                    );

                    if bar.child().build(Button::new().icon(Glyph::Refresh)) {
                        force_flash = true;
                    }
                }
                outer
                    .child()
                    .item(flex::item().height(sz::RULE_STRONG))
                    .insert(Rectangle::new().background(color::FG));
            }

            // bottom bar flush to bottom edge with draggable page scrubber
            let max_idx = self.total_pages.saturating_sub(1);
            {
                let mut bottom = ui.child();
                bottom.interact(interact::press());
                let mut outer = bottom.layout(flex::column().align(Align::Stretch));
                outer.insert(Rectangle::new().background(color::BG));
                outer
                    .child()
                    .item(flex::item().height(sz::RULE_STRONG))
                    .insert(Rectangle::new().background(color::FG));

                let mut col = outer
                    .child()
                    .layout(flex::column().gap(sz::SM).align(Align::Stretch))
                    .pad(Sides::xy(sz::LG, sz::MD));

                // draggable page scrubber previews smoothly while dragging and decodes on release
                if let Some(idx) = scrub_bar(&mut col, max_idx, self.page_index, &mut self.scrub_preview) {
                    target_page = Some(idx);
                }
                let shown_idx = self.scrub_preview.unwrap_or(self.page_index);

                // navigation controls
                let mut bar = col.child().layout(
                    flex::row()
                        .gap(sz::SM)
                        .align(Align::Center)
                        .justify(Justify::SpaceBetween),
                );
                if bar.child().build(Button::new().label("-10")) {
                    step = -10;
                }
                if bar.child().build(Button::new().icon(Glyph::ChevronLeft)) {
                    step = -1;
                }
                {
                    let mut counter = bar
                        .child()
                        .hit(Sides::all(sz::HIT))
                        .item(flex::item().grow().height(sz::BTN));
                    let counter_press = counter.interact(interact::press());
                    let (cbg, cfg) = if counter_press.active {
                        (color::FG, color::BG)
                    } else {
                        (color::BG, color::FG)
                    };
                    let mut cbox = counter
                        .layout(flex::row().gap(sz::SM).align(Align::Center).justify(Justify::Center));
                    cbox.insert(Rectangle::new().background(cbg).border(border(color::FG)));
                    cbox.child().insert(Icon::new(Glyph::Grid, sz::ICON_SM, cfg));
                    cbox.child().insert(
                        Text::new(format_args!("{:03} / {:03}", shown_idx + 1, self.total_pages))
                            .style(text_bold(sz::TEXT_MD, cfg))
                            .options(TextOptions::new().vertical_align(VerticalAlign::Center)),
                    );
                    if counter_press.clicked {
                        open_grid = true;
                    }
                }
                if bar.child().build(Button::new().icon(Glyph::ChevronRight)) {
                    step = 1;
                }
                if bar.child().build(Button::new().label("+10")) {
                    step = 10;
                }
                let dir_label = if rtl { "RTL" } else { "LTR" };
                if bar.child().build(Button::new().label(dir_label).inverted(rtl)) {
                    bar.context_mut().settings().rtl = !rtl;
                }
            }
        }

        if close_book {
            ui.context_mut().request_full_flash();
            return false;
        }
        if open_grid {
            self.hud_open = false;
            self.scrub_preview = None;
            self.scope.clear();
            self.grid = Some(PageGrid {
                sheet: self.page_index / GRID_PAGES,
                scrub: None,
                thumbs: HashMap::new(),
            });
            ui.context_mut().request_full_flash();
            return true;
        }
        if force_flash {
            self.turns_since_flash = 0;
            self.hud_open = false;
            ui.context_mut().request_full_flash();
            return true;
        }
        if toggle_hud {
            self.hud_open = !self.hud_open;
            return true;
        }

        if step > 0 && self.page_index + 1 >= self.total_pages {
            if let Some(entry) = browse.next_comic_after(&self.path) {
                state.overlay = super::Overlay::JumpToBook { entry, start_page: 0 };
            }
            return true;
        }
        if step < 0 && self.page_index == 0 {
            if let Some(entry) = browse.prev_comic_before(&self.path) {
                state.overlay = super::Overlay::JumpToBook {
                    entry,
                    start_page: usize::MAX,
                };
            }
            return true;
        }

        let target = target_page.or_else(|| {
            (step != 0).then(|| {
                (self.page_index as isize + step).clamp(0, self.total_pages.saturating_sub(1) as isize) as usize
            })
        });
        if let Some(target) = target
            && self.go_to_page(target, ui.context_mut().settings())
        {
            self.turns_since_flash += 1;
            if let Some(interval) = flash_interval
                && self.turns_since_flash >= interval
            {
                self.turns_since_flash = 0;
                ui.context_mut().request_full_flash();
            }
        }
        true
    }
}

struct PageGrid {
    sheet: usize,
    scrub: Option<usize>,
    thumbs: HashMap<usize, Option<GrayPage>>,
}

struct PageWeight;

impl Scale<usize, GrayPage> for PageWeight {
    fn weight(&self, _: &usize, page: &GrayPage) -> usize {
        page.pixels.len().max(1)
    }
}

fn scrub_bar<C: Context>(
    col: &mut Ui<'_, C, blit::state::Open<flex::Layout<f32>>>,
    max_idx: usize,
    current: usize,
    preview: &mut Option<usize>,
) -> Option<usize> {
    let shown = preview.unwrap_or(current);
    let ratio = if max_idx == 0 {
        0.0
    } else {
        shown as f32 / max_idx as f32
    };
    let (resp, pos) = {
        let mut scrub_ui = col.child().hit(Sides::all(sz::HIT_SM)).item(flex::item().height(sz::BTN));
        let resp = scrub_ui.interact(Scrub);
        let pos = resp.x.and_then(|x| Some(scrub_ratio(x, scrub_ui.area()?)));
        scrub_ui.insert(SliderTrack {
            ratio,
            ticks: 8,
            dragging: resp.active,
        });
        (resp, pos)
    };
    if let Some(r) = pos {
        let idx = (r * max_idx as f32).round() as usize;
        if resp.released {
            *preview = None;
            return Some(idx);
        }
        *preview = Some(idx);
    } else if !resp.active {
        *preview = None;
    }
    None
}
