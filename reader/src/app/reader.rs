use std::{
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
    time::Duration,
};

use blit::{Sides, Ui};
use blit_executor::TaskScope;
use blit_gui::{
    rectangle::Rectangle,
    text::{HorizontalAlign, Text, TextOptions, TextOverflow, VerticalAlign},
};
use blit_widget::{
    interact,
    layout::{Align, Justify, flex},
};

use super::{
    icons::Glyph,
    theme::{color, sz, text_bold},
    widgets::{Button, HorizontalSwipe, LongPress, Scrub, SliderTrack, scrub_ratio},
};
use crate::{
    comic::{BrowseEntry, DecodeJob, DecodeWorker, PageOpts, PageSource, decode_page_sync},
    pixel::GrayPage,
    platform::{BookProgress, Context},
};

const MAX_CACHED_PAGES: usize = 4;

pub struct Reader {
    path: PathBuf,
    title: String,
    source: PageSource,
    total_pages: usize,
    pages: HashMap<usize, GrayPage>,
    page_order: VecDeque<usize>,
    page_index: usize,
    scrub_preview: Option<usize>,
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
            pages: HashMap::new(),
            page_order: VecDeque::new(),
            page_index,
            scrub_preview: None,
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

    pub fn cover(&self, screen: (u32, u32)) -> Option<GrayPage> {
        if let Some(p) = self.pages.get(&0) {
            return Some(p.clone());
        }
        decode_page_sync(&self.source, 0, screen.0, screen.1, self.opts, None).ok()
    }

    fn reload_current(&mut self, screen: (u32, u32)) {
        self.scope.clear();
        self.pages.clear();
        self.page_order.clear();
        self.zoomed = None;
        if let Ok(page) = decode_page_sync(&self.source, self.page_index, screen.0, screen.1, self.opts, None) {
            self.current = Some(page.clone());
            self.cache_page(self.page_index, page);
        }
        self.prefetch_neighbors(screen);
    }

    fn cache_page(&mut self, index: usize, page: GrayPage) {
        if self.pages.contains_key(&index) {
            return;
        }
        while self.page_order.len() >= MAX_CACHED_PAGES {
            if let Some(old) = self.page_order.pop_front() {
                self.pages.remove(&old);
            }
        }
        self.pages.insert(index, page);
        self.page_order.push_back(index);
    }

    fn prefetch_neighbors(&mut self, screen: (u32, u32)) {
        self.scope.clear();
        let mut targets = [None; 2];
        let mut count = 0;
        if self.page_index + 1 < self.total_pages && !self.pages.contains_key(&(self.page_index + 1)) {
            targets[count] = Some(self.page_index + 1);
            count += 1;
        }
        if self.page_index > 0 && !self.pages.contains_key(&(self.page_index - 1)) {
            targets[count] = Some(self.page_index - 1);
            count += 1;
        }
        for idx in targets[..count].iter().flatten().copied() {
            let fut = self.worker.submit(
                DecodeJob::Page {
                    source: self.source.clone(),
                    index: idx,
                    w: screen.0,
                    h: screen.1,
                    opts: self.opts,
                },
                true,
            );
            self.scope.spawn(async move |cx| {
                if let Some(page) = fut.await {
                    cx.borrow().cache_page(idx, page);
                }
            });
        }
    }

    pub fn build<C: Context>(&mut self, mut ui: Ui<'_, C>, state: &mut super::State, browse: &super::browse::Browse) -> bool {
        let swipe = ui.interact(HorizontalSwipe);
        let mut target_page: Option<usize> = None;
        let mut step: isize = 0;
        let mut toggle_hud = false;
        let mut close_book = false;
        let mut force_flash = false;

        let screen = ui.screen();
        let (screen_w, screen_h) = (screen.width as u32, screen.height as u32);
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
            self.reload_current((screen_w, screen_h));
        }

        let long_press = ui.interact(LongPress {
            duration: panel_zoom_ms.map(|ms| Duration::from_millis(u64::from(ms))),
        });
        let press = ui.interact(interact::press());
        let tap = press
            .clicked
            .then(|| press.contact.and_then(|id| ui.contact_position(id)))
            .flatten();

        let mut zoom_toggled = false;
        if let Some(pos) = long_press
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
                if let Ok(panel) = decode_page_sync(
                    &self.source,
                    self.page_index,
                    screen_w,
                    screen_h,
                    opts,
                    Some((u, v)),
                ) {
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
            let shown_idx = self.scrub_preview.unwrap_or(self.page_index);
            let ratio = if max_idx == 0 {
                0.0
            } else {
                shown_idx as f32 / max_idx as f32
            };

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
                let (scrub_resp, scrub_pos) = {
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
                if let Some(r) = scrub_pos {
                    let idx = (r * max_idx as f32).round() as usize;
                    if scrub_resp.released {
                        self.scrub_preview = None;
                        target_page = Some(idx);
                    } else {
                        self.scrub_preview = Some(idx);
                    }
                } else if !scrub_resp.active {
                    self.scrub_preview = None;
                }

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
                bar.child().item(flex::item().grow()).insert(
                    Text::new(format_args!("{:03} / {:03}", shown_idx + 1, self.total_pages))
                        .style(text_bold(sz::TEXT_MD, color::FG))
                        .options(
                            TextOptions::new()
                                .horizontal_align(HorizontalAlign::Center)
                                .vertical_align(VerticalAlign::Center),
                        ),
                );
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
            && target != self.page_index
        {
            let page = match self.pages.get(&target).cloned() {
                Some(p) => Ok(p),
                None => decode_page_sync(&self.source, target, screen_w, screen_h, opts, None).inspect(|p| {
                    self.cache_page(target, p.clone());
                }),
            };
            if let Ok(page) = page {
                self.page_index = target;
                self.current = Some(page);
                ui.context_mut()
                    .settings()
                    .progress
                    .insert(self.path.clone(), self.progress());
                self.prefetch_neighbors((screen_w, screen_h));
                self.turns_since_flash += 1;
                if let Some(interval) = flash_interval
                    && self.turns_since_flash >= interval
                {
                    self.turns_since_flash = 0;
                    ui.context_mut().request_full_flash();
                }
            }
        }
        true
    }
}
