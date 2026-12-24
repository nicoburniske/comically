use std::{
    collections::{HashMap, hash_map::Entry},
    path::PathBuf,
};

use blit::{Scope, Sides, Ui};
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
    theme::{border, color, sz, text_bold},
    widgets::{self, Button, UniformGrid},
};
use crate::{
    comic::{BrowseEntry, DecodeJob, DecodeWorker, EntryKind, PageOpts, PageSource, scan_dir},
    pixel::GrayPage,
    platform::{BookProgress, Context},
};

const PAGE_CACHE_BYTES: usize = 16 * 1024 * 1024;
const GRID_COLS: usize = 3;
const GRID_ROWS: usize = 2;
const GRID_PAGES: usize = GRID_COLS * GRID_ROWS;

pub struct Reader {
    pub path: PathBuf,
    pub title: String,
    pub source: PageSource,
    pub total_pages: usize,
    pub pages: DeferredCache<usize, GrayPage, PageWeight>,
    pub page_index: usize,
    pub scrub_preview: Option<usize>,
    pub grid: Option<PageGrid>,
    pub opts: PageOpts,
    pub current: Option<GrayPage>,
    pub zoomed: Option<GrayPage>,
    pub hud_open: bool,
    pub turns_since_flash: u32,
    neighbors: Option<(Option<BrowseEntry>, Option<BrowseEntry>)>,
}

impl Reader {
    pub fn open(entry: &BrowseEntry, start_page: usize) -> Result<Self, String> {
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
            neighbors: None,
        })
    }

    pub fn progress(&self) -> BookProgress {
        BookProgress {
            page: self.page_index,
            total: self.total_pages,
            last_read: crate::platform::unix_now(),
        }
    }

    fn prefetch_neighbors(&mut self, worker: &DecodeWorker) {
        worker.clear_queue();
        for delta in [1isize, 2, -1] {
            let Some(idx) = self.page_index.checked_add_signed(delta) else {
                continue;
            };
            if idx >= self.total_pages || self.pages.try_get_or_insert(idx, |_| None).is_some() {
                continue;
            }
            worker.submit(
                DecodeJob::Page {
                    path: self.path.clone(),
                    source: self.source.clone(),
                    index: idx,
                    opts: self.opts,
                },
                true,
            );
        }
    }

    fn go_to_page<C: Context>(&mut self, target: usize, cx: &mut C) -> bool {
        if target == self.page_index {
            return false;
        }
        let Some((page, _)) = self.pages.try_get_or_insert(target, |idx| {
            cx.worker()
                .decode_page_sync(&self.source, idx, self.opts, None)
                .ok()
                .map(|p| (idx, p))
        }) else {
            return false;
        };
        self.current = Some(page.clone());
        self.pages.trim_to_weight();
        self.page_index = target;
        cx.settings().progress.insert(self.path.clone(), self.progress());
        self.prefetch_neighbors(cx.worker());
        true
    }

    pub fn build<C: Context>(
        &mut self,
        mut ui: Ui<'_, C>,
        state: &mut super::State,
        (swipe, vswipe): (i8, i8),
    ) -> bool {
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
            ui.context_mut().worker().clear_queue();
            self.pages = DeferredCache::new(PageWeight, PAGE_CACHE_BYTES);
            self.zoomed = None;
            if let Ok(page) = ui
                .context_mut()
                .worker()
                .decode_page_sync(&self.source, self.page_index, opts, None)
            {
                self.current = Some(page.clone());
                self.pages.get_or_insert(self.page_index, |k| (k, page));
            }
            self.prefetch_neighbors(ui.context_mut().worker());
        }

        if let Some(grid) = self.grid.as_mut() {
            let total_sheets = self.total_pages.div_ceil(GRID_PAGES).max(1);
            let sheet = grid.sheet.min(total_sheets - 1);
            let start = sheet * GRID_PAGES;
            let end = (start + GRID_PAGES).min(self.total_pages);

            let mut close_grid = false;
            let mut next_sheet = None;
            let mut picked_page = None;

            // keep current page visible behind dimmed scrim so peeking feels grounded
            if let Some(cur) = self.current.as_ref() {
                ui.insert(cur.clone());
            }
            ui.insert(Rectangle::new().background(color::SCRIM));
            if ui.interact(interact::press()).clicked || vswipe > 0 {
                close_grid = true;
            }

            let mut backdrop = ui.layout(flex::column().align(Align::Stretch).justify(Justify::End));
            {
                let mut drawer = backdrop
                    .child()
                    .item(flex::item().height((screen.height * 0.62).round()))
                    .ui();
                // absorb taps inside drawer so they do not fall through to backdrop
                drawer.interact(interact::press());
                let mut outer = drawer.layout(flex::column().align(Align::Stretch));
                outer.insert(Rectangle::new().background(color::BG));
                outer
                    .child()
                    .item(flex::item().height(sz::RULE_STRONG))
                    .insert(Rectangle::new().background(color::FG));

                let mut col = outer
                    .child()
                    .item(flex::item().grow())
                    .layout(flex::column().gap(sz::MD).align(Align::Stretch))
                    .pad(Sides::xy(sz::XL, sz::MD));

                // top grab handle mirroring control center
                {
                    let mut handle_row = col.child().layout(flex::row().justify(Justify::Center));
                    handle_row
                        .child()
                        .item(flex::item().width(96.0).height(6.0))
                        .insert(Rectangle::new().background(color::RULE));
                }

                // 2x3 page grid
                {
                    let mut tiles = col.child().item(flex::item().grow()).layout(UniformGrid {
                        cols: GRID_COLS,
                        rows: GRID_ROWS,
                        gap: 24.0,
                    });
                    for idx in start..end {
                        let is_current = idx == self.page_index;
                        let (thumb, need_thumb) = match grid.thumbs.entry(idx) {
                            Entry::Occupied(e) => (e.get().clone(), false),
                            Entry::Vacant(e) => {
                                e.insert(None);
                                (None, true)
                            }
                        };
                        let mut cell = tiles.child().key(Scope::ROOT, idx).ui();
                        let cell_press = cell.interact(interact::press());
                        let bw = if is_current { 6.0 } else { sz::BORDER };
                        let mut frame = cell.layout(flex::column().align(Align::Stretch)).pad(bw);
                        frame.insert(
                            Rectangle::new()
                                .background(if thumb.is_some() { color::BG } else { color::SURFACE })
                                .border(Border::new(bw, color::FG)),
                        );
                        {
                            let mut slot = frame.child().item(flex::item().grow()).ui();
                            if let Some(t) = thumb {
                                slot.insert(t);
                            } else if need_thumb {
                                let path = self.path.clone();
                                let source = self.source.clone();
                                slot.paint(move |cx, area| {
                                    cx.context_mut().submit_image(DecodeJob::GridThumb {
                                        path: path.clone(),
                                        source: source.clone(),
                                        index: idx,
                                        w: (area.width.floor() as u32).max(1),
                                        h: (area.height.floor() as u32).max(1),
                                    });
                                });
                            }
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
                    let mut fcol = col
                        .child()
                        .layout(flex::column().gap(sz::SM).align(Align::Stretch));
                    fcol.child()
                        .item(flex::item().height(sz::RULE))
                        .insert(Rectangle::new().background(color::RULE));

                    if let Some(s) = scrub_bar(fcol.child().ui(), max_sheet, sheet, &mut grid.scrub)
                        && s != sheet
                    {
                        next_sheet = Some(s);
                    }

                    let shown_start = grid.scrub.unwrap_or(sheet) * GRID_PAGES;
                    let shown_end = (shown_start + GRID_PAGES).min(self.total_pages);
                    let mut footer = fcol
                        .child()
                        .layout(flex::row().gap(sz::MD).align(Align::Center).justify(Justify::SpaceBetween));
                    if Button::new()
                        .label("PREV")
                        .icon(Glyph::ChevronLeft)
                        .enabled(sheet > 0)
                        .build(footer.child().ui())
                    {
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
                    if Button::new()
                        .label("NEXT")
                        .icon(Glyph::ChevronRight)
                        .icon_after(true)
                        .enabled(sheet + 1 < total_sheets)
                        .build(footer.child().ui())
                    {
                        next_sheet = Some(sheet + 1);
                    }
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
                backdrop.context_mut().worker().clear_queue();
                if let Some(idx) = picked_page
                    && self.go_to_page(idx, backdrop.context_mut())
                {
                    self.turns_since_flash = 0;
                } else {
                    self.prefetch_neighbors(backdrop.context_mut().worker());
                }
                backdrop.context_mut().request_full_flash();
            } else if let Some(next) = next_sheet {
                backdrop.context_mut().worker().clear_queue();
                if let Some(grid) = &mut self.grid {
                    grid.thumbs.retain(|_, v| v.is_some());
                    grid.sheet = next;
                }
                backdrop.context_mut().request_full_flash();
            }
            return true;
        }

        let mut target_page: Option<usize> = None;
        let mut step: isize = 0;
        let mut toggle_hud = false;
        let mut open_grid = false;
        let mut close_book = false;
        let mut force_flash = false;

        let long_press = panel_zoom_ms.and_then(|ms| {
            let resp = ui.interact(interact::long_press().duration(ms as f32 / 1000.0));
            resp.activated
                .then(|| resp.contact.and_then(|id| ui.contact(id)).map(|c| c.origin))
                .flatten()
        });
        let press = ui.interact(interact::press());
        let tap = press
            .clicked
            .then(|| press.contact.and_then(|id| ui.contact(id)).map(|c| c.position))
            .flatten();

        let mut zoom_toggled = false;
        if vswipe < 0 && self.zoomed.is_none() {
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
                if let Ok(panel) = ui
                    .context_mut()
                    .worker()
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
                let mut top = ui.child().item(flex::item().height(122.0)).ui();
                top.interact(interact::press());
                let mut outer = top.layout(flex::column().align(Align::Stretch));
                outer.insert(Rectangle::new().background(color::BG));
                {
                    let mut bar = outer
                        .child()
                        .item(flex::item().grow())
                        .layout(flex::row().gap(sz::SM).align(Align::Center).justify(Justify::SpaceBetween))
                        .pad(Sides::xy(sz::LG, sz::MD));
                    if Button::new().label("LIBRARY").icon(Glyph::Back).build(bar.child().ui()) {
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

                    if Button::new().icon(Glyph::Refresh).build(bar.child().ui()) {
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
                let mut bottom = ui.child().ui();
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
                if let Some(idx) = scrub_bar(col.child().ui(), max_idx, self.page_index, &mut self.scrub_preview) {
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
                if Button::new().label("-10").build(bar.child().ui()) {
                    step = -10;
                }
                if Button::new().icon(Glyph::ChevronLeft).build(bar.child().ui()) {
                    step = -1;
                }
                {
                    let mut counter = bar.child().item(flex::item().grow().height(sz::BTN)).ui();
                    counter.hit(Sides::all(sz::HIT));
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
                if Button::new().icon(Glyph::ChevronRight).build(bar.child().ui()) {
                    step = 1;
                }
                if Button::new().label("+10").build(bar.child().ui()) {
                    step = 10;
                }
                let dir_label = if rtl { "RTL" } else { "LTR" };
                if Button::new().label(dir_label).inverted(rtl).build(bar.child().ui()) {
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
            ui.context_mut().worker().clear_queue();
            self.grid = Some(PageGrid {
                sheet: self.page_index / GRID_PAGES,
                scrub: None,
                thumbs: HashMap::new(),
            });
            if ui.context_mut().settings().dark_mode {
                ui.context_mut().request_full_flash();
            }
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

        let boundary = (step > 0 && self.page_index + 1 >= self.total_pages)
            || (step < 0 && self.page_index == 0);
        if boundary {
            let (prev, next) = self.neighbors.get_or_insert_with(|| {
                let Some(parent) = self.path.parent() else {
                    return (None, None);
                };
                let entries = scan_dir(parent);
                let Some(pos) = entries.iter().position(|e| e.path == self.path) else {
                    return (None, None);
                };
                let prev = entries[..pos].iter().rev().find(|e| e.kind != EntryKind::Folder).cloned();
                let next = entries[pos + 1..].iter().find(|e| e.kind != EntryKind::Folder).cloned();
                (prev, next)
            });
            let jump = if step > 0 {
                next.clone().map(|entry| (entry, 0))
            } else {
                prev.clone().map(|entry| (entry, usize::MAX))
            };
            if let Some((entry, start_page)) = jump {
                state.overlay = super::Overlay::JumpToBook { entry, start_page };
            }
            return true;
        }

        let target = target_page.or_else(|| {
            (step != 0).then(|| {
                (self.page_index as isize + step).clamp(0, self.total_pages.saturating_sub(1) as isize) as usize
            })
        });
        if let Some(target) = target
            && self.go_to_page(target, ui.context_mut())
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

pub struct PageGrid {
    pub sheet: usize,
    pub scrub: Option<usize>,
    pub thumbs: HashMap<usize, Option<GrayPage>>,
}

pub struct PageWeight;

impl Scale<usize, GrayPage> for PageWeight {
    fn weight(&self, _: &usize, page: &GrayPage) -> usize {
        page.pixels.len().max(1)
    }
}

fn scrub_bar<C: Context>(
    ui: Ui<'_, C>,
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
    match widgets::slider(ui, ratio, 8) {
        Some((r, true)) => {
            *preview = None;
            Some((r * max_idx as f32).round() as usize)
        }
        Some((r, false)) => {
            *preview = Some((r * max_idx as f32).round() as usize);
            None
        }
        None => {
            *preview = None;
            None
        }
    }
}
