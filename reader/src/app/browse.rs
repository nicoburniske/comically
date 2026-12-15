use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use blit::{Axis, Fit, Id, LayoutCx, Scope, Sides, Ui, Widget, state};
use blit_executor::TaskScope;
use blit_gui::{
    rectangle::Rectangle,
    style::Border,
    text::{HorizontalAlign, Text, TextOptions, TextOverflow, TextWrap, VerticalAlign},
};
use blit_widget::{
    interact,
    layout::{
        Align, Justify,
        absolute::{self, Anchor, Sizing},
        flex,
    },
};

use super::{
    icons::{CornerBadge, Glyph, Icon},
    theme::{border, color, sz, text, text_bold},
    widgets::{Button, ButtonKind, HorizontalSwipe, LongPress},
};
use crate::{
    comic::{BrowseEntry, DecodeJob, DecodeWorker, EntryKind, scan_dir},
    pixel::GrayPage,
    platform::{BookProgress, Context, LibraryView},
};

const ITEMS_PER_PAGE: usize = 9;
const GRID_COLS: usize = 3;
const GRID_ROWS: usize = 3;

pub struct Browse {
    dir: PathBuf,
    entries: Vec<BrowseEntry>,
    thumbs: HashMap<PathBuf, Option<GrayPage>>,
    worker: &'static DecodeWorker,
    scope: TaskScope<Browse>,
    page: usize,
    menu_item: Option<(usize, bool)>,
    status: Option<String>,
}

impl Browse {
    pub fn new(dir: PathBuf, worker: &'static DecodeWorker, scope: TaskScope<Browse>) -> Self {
        let entries = scan_dir(&dir);
        Self {
            dir,
            entries,
            thumbs: HashMap::new(),
            worker,
            scope,
            page: 0,
            menu_item: None,
            status: None,
        }
    }
}

impl<C: Context> Widget<C> for &mut Browse {
    type Response = Option<BrowseEntry>;

    fn build(self, mut ui: Ui<'_, C>) -> Option<BrowseEntry> {
        let swipe = ui.interact(HorizontalSwipe);
        enum Event {
            None,
            Select(usize),
            LongPress(usize),
            GoUp,
            Reload,
            ToggleView,
            Page(usize),
        }

        let mut page = ui
            .layout(flex::column().gap(sz::XL).align(Align::Stretch))
            .pad(Sides::xy(56.0, 48.0));
        let screen = page.screen();
        let view = page.context_mut().settings().view;
        let has_parent = self.dir.parent().is_some();
        let total_items = self.entries.len();
        let total_pages = total_items.div_ceil(ITEMS_PER_PAGE).max(1);
        let start = self.page * ITEMS_PER_PAGE;
        let end = (start + ITEMS_PER_PAGE).min(total_items);

        if view == LibraryView::Grid {
            let (tw, th) = thumb_size(screen.width as u32, screen.height as u32);
            for entry in &self.entries[start..end] {
                if entry.kind == EntryKind::Folder || self.thumbs.contains_key(&entry.path) {
                    continue;
                }
                let path = entry.path.clone();
                self.thumbs.insert(path.clone(), None);
                let fut = self.worker.submit(
                    DecodeJob::Thumb {
                        entry: entry.clone(),
                        w: tw,
                        h: th,
                        cache_dir: page.context_mut().settings().cache_dir.clone(),
                    },
                    false,
                );
                self.scope.spawn(async move |cx| {
                    let page = fut.await;
                    cx.borrow().thumbs.insert(path, page);
                });
            }
        }

        let dir_label = self
            .dir
            .file_name()
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string_lossy())
            .unwrap_or_else(|| self.dir.to_string_lossy());
        let mut event = Event::None;

        // header
        {
            let mut hdr = page
                .child()
                .layout(flex::column().gap(sz::LG).align(Align::Stretch));
            {
                let mut row = hdr
                    .child()
                    .layout(flex::row().gap(sz::MD).align(Align::Center).justify(Justify::SpaceBetween));
                if has_parent {
                    let mut ui = row
                        .child()
                        .hit(Sides::all(sz::HIT))
                        .item(flex::item().grow().height(sz::BTN_LG));
                    let press = ui.interact(interact::press());
                    let fg = if press.active { color::MUTED } else { color::FG };
                    let mut back = ui.layout(flex::row().gap(sz::MD).align(Align::Center));
                    back.child()
                        .item(flex::item().width(sz::BTN_LG).height(sz::BTN_LG))
                        .insert(Icon::new(Glyph::ChevronLeft, (sz::BTN_LG * 0.48).round(), fg));
                    back.child().item(flex::item().grow()).insert(
                        Text::new(&dir_label)
                            .style(text_bold(sz::TEXT_XL, fg))
                            .options(
                                TextOptions::new()
                                    .overflow(TextOverflow::Ellipsis)
                                    .vertical_align(VerticalAlign::Center),
                            ),
                    );
                    if press.clicked {
                        event = Event::GoUp;
                    }
                } else {
                    row.child().item(flex::item().grow().height(sz::BTN_LG)).insert(
                        Text::new(&dir_label)
                            .style(text_bold(sz::TEXT_XL, color::FG))
                            .options(
                                TextOptions::new()
                                    .overflow(TextOverflow::Ellipsis)
                                    .vertical_align(VerticalAlign::Center),
                            ),
                    );
                }
                let mut actions = row.child().layout(flex::row().gap(sz::MD).align(Align::Center));
                let view_glyph = if view == LibraryView::List { Glyph::Grid } else { Glyph::List };
                if actions
                    .child()
                    .build(Button::new().icon(view_glyph).kind(ButtonKind::Large))
                {
                    event = Event::ToggleView;
                }
                if actions
                    .child()
                    .build(Button::new().icon(Glyph::Refresh).kind(ButtonKind::Large))
                {
                    event = Event::Reload;
                }
            }
            hdr.child()
                .item(flex::item().height(sz::RULE_STRONG))
                .insert(Rectangle::new().background(color::FG));
        }

        // content
        {
            let content = page.child().item(flex::item().grow());
            if total_items == 0 {
                content
                    .layout(flex::column().align(Align::Stretch))
                    .child()
                    .item(flex::item().grow())
                    .insert(
                        Text::new(format_args!("EMPTY DIRECTORY · {dir_label}"))
                            .style(text(sz::TEXT_MD, color::MUTED))
                            .options(
                                TextOptions::new()
                                    .horizontal_align(HorizontalAlign::Center)
                                    .vertical_align(VerticalAlign::Center),
                            ),
                    );
            } else if view == LibraryView::List {
                let mut list = content.layout(flex::column().align(Align::Stretch));
                for idx in start..end {
                    let entry = &self.entries[idx];
                    let prog = list.context_mut().settings().progress.get(&entry.path).copied();
                    let (clicked, held) = list_row(&mut list, idx, entry, prog);
                    if held {
                        event = Event::LongPress(idx);
                    } else if clicked {
                        event = Event::Select(idx);
                    }
                }
            } else {
                let mut grid = content.layout(UniformGrid {
                    cols: GRID_COLS,
                    rows: GRID_ROWS,
                    gap: 44.0,
                });
                for idx in start..end {
                    let entry = &self.entries[idx];
                    let thumb = self.thumbs.get(&entry.path).and_then(Clone::clone);
                    let prog = grid.context_mut().settings().progress.get(&entry.path).copied();
                    let (clicked, held) = grid_tile(&mut grid, idx, thumb, entry, prog);
                    if held {
                        event = Event::LongPress(idx);
                    } else if clicked {
                        event = Event::Select(idx);
                    }
                }
            }
        }

        if let Some(status) = &self.status {
            page.child().insert(
                Text::new(status)
                    .style(text(sz::TEXT_SM, color::FG))
                    .options(TextOptions::new().horizontal_align(HorizontalAlign::Center)),
            );
        }

        // footer
        {
            let mut fcol = page
                .child()
                .layout(flex::column().gap(sz::LG).align(Align::Stretch));
            fcol.child()
                .item(flex::item().height(sz::RULE))
                .insert(Rectangle::new().background(color::RULE));
            let mut footer = fcol
                .child()
                .layout(flex::row().gap(sz::MD).align(Align::Center).justify(Justify::SpaceBetween));
            if footer.child().build(
                Button::new()
                    .label("PREV")
                    .icon(Glyph::ChevronLeft)
                    .enabled(self.page > 0),
            ) {
                event = Event::Page(self.page - 1);
            }
            footer.child().insert(
                Text::new(format_args!("{:02} / {:02}", self.page + 1, total_pages))
                    .style(text_bold(sz::TEXT_MD, color::FG))
                    .options(TextOptions::new().vertical_align(VerticalAlign::Center)),
            );
            if footer.child().build(
                Button::new()
                    .label("NEXT")
                    .icon(Glyph::ChevronRight)
                    .icon_after(true)
                    .enabled(self.page + 1 < total_pages),
            ) {
                event = Event::Page(self.page + 1);
            }
        }

        if let Some((idx, mut confirm_delete)) = self.menu_item
            && let Some(entry) = self.entries.get(idx)
        {
            match item_menu(&mut page, entry, &mut confirm_delete) {
                MenuResult::Open => self.menu_item = Some((idx, confirm_delete)),
                MenuResult::Close => self.menu_item = None,
                MenuResult::Delete => {
                    let entry = entry.clone();
                    self.menu_item = None;
                    let res = match entry.kind {
                        EntryKind::Cbz => std::fs::remove_file(&entry.path),
                        EntryKind::ImageFolder | EntryKind::Folder => std::fs::remove_dir_all(&entry.path),
                    };
                    match res {
                        Ok(()) => {
                            eprintln!("delete: {}", entry.path.display());
                            let s = page.context_mut().settings();
                            s.progress.retain(|p, _| !p.starts_with(&entry.path));
                            if s.last_book.as_ref().is_some_and(|p| p.starts_with(&entry.path)) {
                                s.last_book = None;
                            }
                            self.thumbs.remove(&entry.path);
                            self.entries = scan_dir(&self.dir);
                            let max_page = self.entries.len().div_ceil(ITEMS_PER_PAGE).saturating_sub(1);
                            self.page = self.page.min(max_page);
                            page.context_mut().request_full_flash();
                        }
                        Err(err) => {
                            eprintln!("delete failed: {}: {err}", entry.path.display());
                            self.status = Some(format!("DELETE FAILED: {err}"));
                        }
                    }
                }
            }
            return None;
        }

        if matches!(event, Event::None) && swipe != 0 {
            if swipe < 0 && self.page + 1 < total_pages {
                event = Event::Page(self.page + 1);
            } else if swipe > 0 && self.page > 0 {
                event = Event::Page(self.page - 1);
            }
        }

        match event {
            Event::None => None,
            Event::LongPress(idx) => {
                self.menu_item = Some((idx, false));
                None
            }
            Event::ToggleView => {
                page.context_mut().settings().view = match view {
                    LibraryView::List => LibraryView::Grid,
                    LibraryView::Grid => LibraryView::List,
                };
                page.context_mut().request_full_flash();
                None
            }
            Event::GoUp => {
                if let Some(parent) = self.dir.parent().map(PathBuf::from) {
                    let prev = self.dir.clone();
                    self.set_dir(parent.clone());
                    if let Some(pos) = self.entries.iter().position(|e| e.path == prev) {
                        self.page = pos / ITEMS_PER_PAGE;
                    }
                    page.context_mut().settings().dir = parent;
                    page.context_mut().request_full_flash();
                }
                None
            }
            Event::Reload => {
                let dir = self.dir.clone();
                self.set_dir(dir);
                page.context_mut().request_full_flash();
                None
            }
            Event::Page(next) => {
                self.scope.clear();
                self.thumbs.retain(|_, v| v.is_some());
                self.page = next;
                page.context_mut().request_full_flash();
                None
            }
            Event::Select(idx) => {
                let entry = self.entries[idx].clone();
                match entry.kind {
                    EntryKind::Folder => {
                        self.set_dir(entry.path.clone());
                        page.context_mut().settings().dir = entry.path;
                        page.context_mut().request_full_flash();
                        None
                    }
                    EntryKind::ImageFolder | EntryKind::Cbz => {
                        page.context_mut().request_full_flash();
                        Some(entry)
                    }
                }
            }
        }
    }
}

impl Browse {
    pub fn entries(&self) -> &[BrowseEntry] {
        &self.entries
    }

    pub fn next_comic_after(&self, path: &Path) -> Option<BrowseEntry> {
        let pos = self.entries.iter().position(|e| e.path == path)?;
        self.entries[pos + 1..]
            .iter()
            .find(|e| e.kind != EntryKind::Folder)
            .cloned()
    }

    pub fn prev_comic_before(&self, path: &Path) -> Option<BrowseEntry> {
        let pos = self.entries.iter().position(|e| e.path == path)?;
        self.entries[..pos]
            .iter()
            .rev()
            .find(|e| e.kind != EntryKind::Folder)
            .cloned()
    }

    pub fn set_status(&mut self, msg: String) {
        self.status = Some(msg);
    }

    pub fn pause(&mut self) {
        self.scope.clear();
        self.thumbs.retain(|_, v| v.is_some());
    }

    pub fn clear_thumbs(&mut self) {
        self.scope.clear();
        self.thumbs.clear();
    }

    fn set_dir(&mut self, dir: PathBuf) {
        self.dir = dir;
        self.entries = scan_dir(&self.dir);
        self.scope.clear();
        self.thumbs.retain(|_, v| v.is_some());
        self.page = 0;
        self.menu_item = None;
        self.status = None;
    }
}

enum MenuResult {
    Open,
    Close,
    Delete,
}

fn item_menu<C: Context>(
    root: &mut Ui<'_, C, impl state::Owned>,
    entry: &BrowseEntry,
    confirm_delete: &mut bool,
) -> MenuResult {
    let mut result = MenuResult::Open;
    let prog = root.context_mut().settings().progress.get(&entry.path).copied();
    let is_read = prog.is_some_and(BookProgress::is_read);

    // backdrop tap closes menu
    let backdrop = {
        let mut ui = root
            .place(Id::ROOT, absolute::place().width(Sizing::full()).height(Sizing::full()))
            .parent(Id::ROOT)
            .z_index(25);
        ui.insert(Rectangle::new().background(color::SCRIM));
        ui.interact(interact::press()).clicked
    };
    if backdrop {
        result = MenuResult::Close;
    }

    let mut ui = root
        .place(
            Id::ROOT,
            absolute::place()
                .target_anchor(Anchor::Center)
                .child_anchor(Anchor::Center)
                .width(720.0),
        )
        .parent(Id::ROOT)
        .z_index(35);
    ui.interact(interact::press());
    let mut card = ui
        .layout(flex::column().gap(sz::MD).align(Align::Stretch))
        .pad(sz::XL);
    card.insert(Rectangle::new().background(color::BG).border(border(color::FG)));

    if *confirm_delete {
        card.child()
            .insert(Text::new("DELETE PERMANENTLY?").style(text(sz::TEXT_XS, color::MUTED)));
        card.child().insert(
            Text::new(&entry.title)
                .style(text_bold(sz::TEXT_MD, color::FG))
                .options(TextOptions::new().overflow(TextOverflow::Ellipsis)),
        );

        card.child()
            .item(flex::item().height(sz::RULE))
            .insert(Rectangle::new().background(color::RULE));

        if card.child().build(Button::new().label("DELETE").inverted(true)) {
            result = MenuResult::Delete;
        }
        if card.child().build(Button::new().label("CANCEL")) {
            *confirm_delete = false;
        }
        return result;
    }

    card.child().insert(
        Text::new(&entry.title)
            .style(text_bold(sz::TEXT_MD, color::FG))
            .options(TextOptions::new().overflow(TextOverflow::Ellipsis)),
    );
    let is_folder = entry.kind == EntryKind::Folder;
    let status_style = text(sz::TEXT_XS, color::MUTED);
    if is_folder {
        card.child().insert(
            Text::new(format_args!("{} ITEMS", entry.item_count.unwrap_or(0))).style(status_style),
        );
    } else {
        match prog {
            Some(p) if p.is_read() => card.child().insert(Text::new("READ").style(status_style)),
            Some(p) => card
                .child()
                .insert(Text::new(format_args!("PAGE {} / {}", p.page + 1, p.total)).style(status_style)),
            None => card.child().insert(Text::new("UNREAD").style(status_style)),
        }
    }

    card.child()
        .item(flex::item().height(sz::RULE))
        .insert(Rectangle::new().background(color::RULE));

    if !is_folder {
        let toggle_label = if is_read { "MARK AS UNREAD" } else { "MARK AS READ" };
        if card.child().build(Button::new().label(toggle_label).inverted(!is_read)) {
            let s = card.context_mut().settings();
            if is_read {
                s.progress.remove(&entry.path);
            } else {
                let total = prog.map_or(1, |p| p.total.max(1));
                s.progress.insert(
                    entry.path.clone(),
                    BookProgress {
                        page: total - 1,
                        total,
                    },
                );
            }
            result = MenuResult::Close;
        }
    }

    if prog.is_some() && !is_read && card.child().build(Button::new().label("RESET PROGRESS")) {
        card.context_mut().settings().progress.remove(&entry.path);
        result = MenuResult::Close;
    }

    if card.child().build(Button::new().label("DELETE")) {
        *confirm_delete = true;
    }

    if card.child().build(Button::new().label("CLOSE")) {
        result = MenuResult::Close;
    }

    result
}

fn list_row<C: Context>(
    list: &mut Ui<'_, C, blit::state::Open<flex::Layout<f32>>>,
    key: usize,
    entry: &BrowseEntry,
    progress: Option<BookProgress>,
) -> (bool, bool) {
    let icon = (entry.kind == EntryKind::Folder).then_some(Glyph::Folder);
    let ev = {
        let mut ui = list
            .child_in(Scope::ROOT, key)
            .item(flex::item().height(sz::ROW));
        let press = ui.interact(interact::press());
        let held = ui.interact(LongPress::default()).is_some();
        let mut row = ui
            .layout(
                flex::row()
                    .gap(sz::MD)
                    .align(Align::Center)
                    .justify(Justify::SpaceBetween),
            )
            .pad(Sides::x(sz::SM));
        row.insert(Rectangle::new().background(color::BG));
        if let Some(glyph) = icon {
            row.child().insert(Icon::new(glyph, sz::ICON_MD, color::FG));
        }
        row.child().item(flex::item().grow()).insert(
            Text::new(&entry.title)
                .style(text_bold(sz::TEXT_MD, color::FG))
                .options(
                    TextOptions::new()
                        .overflow(TextOverflow::Ellipsis)
                        .vertical_align(VerticalAlign::Center),
                ),
        );
        let mut meta = row.child().layout(flex::row().gap(sz::SM).align(Align::Center));
        match (progress, entry.item_count) {
            (Some(p), _) if p.is_read() => {
                meta.child().insert(Icon::new(Glyph::Check, sz::ICON_SM, color::FG));
            }
            (Some(p), _) => {
                meta.child().insert(
                    Text::new(format_args!("{} / {}", p.page + 1, p.total))
                        .style(text(sz::TEXT_XS, color::MUTED))
                        .options(TextOptions::new().vertical_align(VerticalAlign::Center)),
                );
            }
            (None, Some(n)) => {
                meta.child().insert(Icon::new(Glyph::File, sz::ICON_SM, color::MUTED));
                meta.child().insert(
                    Text::new(format_args!("{n}"))
                        .style(text(sz::TEXT_XS, color::MUTED))
                        .options(TextOptions::new().vertical_align(VerticalAlign::Center)),
                );
            }
            (None, None) => {}
        }
        meta.child().insert(Icon::new(Glyph::ChevronRight, sz::ICON_SM, color::MUTED));
        (press.clicked, held)
    };
    list.child()
        .item(flex::item().height(sz::RULE))
        .insert(Rectangle::new().background(color::RULE));
    ev
}

fn grid_tile<C: Context>(
    grid: &mut Ui<'_, C, blit::state::Open<UniformGrid>>,
    key: usize,
    thumb: Option<GrayPage>,
    entry: &BrowseEntry,
    progress: Option<BookProgress>,
) -> (bool, bool) {
    let icon = (entry.kind == EntryKind::Folder).then_some(Glyph::Folder);
    let mut ui = grid.child_in(Scope::ROOT, key);
    let press = ui.interact(interact::press());
    let held = ui.interact(LongPress::default()).is_some();
    let badge = progress.map(|p| {
        if p.is_read() {
            CornerBadge::Read
        } else {
            CornerBadge::Reading
        }
    });
    let mut frame = ui.layout(flex::column().align(Align::Stretch)).pad(sz::BORDER);

    if let Some(page) = thumb {
        frame.insert(Rectangle::new().background(color::BG).border(Border::solid(sz::BORDER, color::FG)));
        let mut body = frame.child().item(flex::item().grow());
        body.insert(page);
        if let Some(b) = badge {
            body.insert(b);
        }
    } else {
        frame.insert(
            Rectangle::new()
                .background(color::SURFACE)
                .border(Border::solid(sz::BORDER, color::FG)),
        );
        let mut inner = frame
            .child()
            .item(flex::item().grow())
            .layout(
                flex::column()
                    .gap(sz::MD)
                    .align(Align::Center)
                    .justify(Justify::Center),
            )
            .pad(sz::LG);
        if let Some(glyph) = icon {
            inner.child().insert(Icon::new(glyph, sz::ICON_LG, color::FG));
        }
        inner.child().insert(
            Text::new(&entry.title)
                .style(text_bold(sz::TEXT_XL, color::FG))
                .options(
                    TextOptions::new()
                        .wrap(TextWrap::Word)
                        .horizontal_align(HorizontalAlign::Center),
                ),
        );
        if let Some(n) = entry.item_count {
            let mut row = inner.child().layout(flex::row().gap(sz::XS).align(Align::Center));
            row.child().insert(Icon::new(Glyph::File, sz::ICON_SM, color::MUTED));
            row.child().insert(
                Text::new(format_args!("{n}"))
                    .style(text(sz::TEXT_SM, color::MUTED))
                    .options(TextOptions::new().vertical_align(VerticalAlign::Center)),
            );
        }
        if let Some(b) = badge {
            inner.insert(b);
        }
    }
    (press.clicked, held)
}

fn thumb_size(screen_w: u32, screen_h: u32) -> (u32, u32) {
    let w = ((screen_w.saturating_sub(160)) / GRID_COLS as u32).clamp(120, 380);
    let h = ((screen_h.saturating_sub(360)) / GRID_ROWS as u32).clamp(160, 480);
    (w, h)
}

/// fixed cols by rows grid where every cell gets an equal share of the extent regardless of content
struct UniformGrid {
    cols: usize,
    rows: usize,
    gap: f32,
}

impl<C: blit::Context<Scalar = f32>> blit::Layout<C> for UniformGrid {
    type Item = ();

    fn fit(&self, _: &mut LayoutCx<'_, C>, _: Axis) -> Fit<f32> {
        Fit::ZERO
    }

    fn distribute(&self, cx: &mut LayoutCx<'_, C>, axis: Axis, extent: f32) {
        let tracks = match axis {
            Axis::Horizontal => self.cols,
            Axis::Vertical => self.rows,
        };
        let cell = ((extent - self.gap * (tracks - 1) as f32) / tracks as f32).floor().max(0.0);
        for (i, child) in cx.children().enumerate() {
            let track = match axis {
                Axis::Horizontal => i % self.cols,
                Axis::Vertical => i / self.cols,
            };
            cx.set_extent(child, cell);
            cx.set_offset(child, track as f32 * (cell + self.gap));
        }
    }
}
