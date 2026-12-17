use std::{
    collections::HashMap,
    fmt,
    path::PathBuf,
};

use blit::{Id, Scope, Sides, Ui, Widget, state};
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
    widgets::{Button, ButtonKind, LongPress, Swipe, UniformGrid},
};
use crate::{
    comic::{BrowseEntry, DecodeJob, DecodeWorker, EntryKind, scan_dir},
    pixel::GrayPage,
    platform::{BookProgress, Context, LibraryView, unix_now},
};

const GRID_COLS: usize = 3;
const GRID_ROWS: usize = 3;
const GRID_ITEMS: usize = GRID_COLS * GRID_ROWS;
const LIST_ITEMS: usize = 8;
const ROW_THUMB_W: u32 = 72;
const ROW_THUMB_H: u32 = 104;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Library,
    History,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HistoryFilter {
    All,
    Reading,
    Finished,
}

pub struct Browse {
    pub dir: PathBuf,
    pub entries: Vec<BrowseEntry>,
    pub thumbs: HashMap<PathBuf, Option<GrayPage>>,
    pub row_thumbs: HashMap<PathBuf, Option<GrayPage>>,
    pub worker: &'static DecodeWorker,
    pub page: usize,
    pub menu_item: Option<(BrowseEntry, bool)>,
    pub status: Option<String>,
    pub history_dirty: bool,
    tab: Tab,
    history_filter: HistoryFilter,
    history_page: usize,
    history_entries: Vec<(BrowseEntry, BookProgress)>,
    confirm_clear: bool,
}

impl Browse {
    pub fn new(dir: PathBuf, worker: &'static DecodeWorker) -> Self {
        let entries = scan_dir(&dir);
        Self {
            dir,
            entries,
            thumbs: HashMap::new(),
            row_thumbs: HashMap::new(),
            worker,
            page: 0,
            menu_item: None,
            status: None,
            history_dirty: true,
            tab: Tab::Library,
            history_filter: HistoryFilter::All,
            history_page: 0,
            history_entries: Vec::new(),
            confirm_clear: false,
        }
    }

    pub fn clear_thumbs(&mut self) {
        self.thumbs.clear();
        self.row_thumbs.clear();
    }

    pub fn retain_loaded_thumbs(&mut self) {
        self.thumbs.retain(|_, v| v.is_some());
        self.row_thumbs.retain(|_, v| v.is_some());
    }

    fn set_dir(&mut self, dir: PathBuf) {
        self.dir = dir;
        self.entries = scan_dir(&self.dir);
        self.worker.clear_queue();
        self.retain_loaded_thumbs();
        self.page = 0;
        self.menu_item = None;
        self.status = None;
    }
}

impl<C: Context> Widget<C> for &mut Browse {
    type Response = Option<BrowseEntry>;

    fn build(self, mut ui: Ui<'_, C>) -> Option<BrowseEntry> {
        let (swipe, _) = ui.interact(Swipe);
        enum Event {
            None,
            Select(BrowseEntry),
            LongPress(BrowseEntry),
            GoUp,
            Reload,
            ToggleView,
            Tab(Tab),
            Filter(HistoryFilter),
            ClearHistory,
            Page(usize),
        }

        let mut page = ui
            .layout(flex::column().align(Align::Stretch))
            .pad(Sides::xy(56.0, 48.0));
        let view = page.context_mut().settings().view;
        let has_parent = self.dir.parent().is_some();

        if self.tab == Tab::History && self.history_dirty {
            self.history_entries.clear();
            for (path, &prog) in &page.context_mut().settings().progress {
                if prog.last_read == 0 || !path.exists() {
                    continue;
                }
                let kind = if path.is_dir() {
                    EntryKind::ImageFolder
                } else {
                    EntryKind::Cbz
                };
                let title = match kind {
                    EntryKind::Cbz => path.file_stem().or_else(|| path.file_name()),
                    _ => path.file_name(),
                }
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
                self.history_entries.push((
                    BrowseEntry {
                        path: path.clone(),
                        title,
                        kind,
                        item_count: None,
                    },
                    prog,
                ));
            }
            self.history_entries.sort_by(|a, b| {
                b.1.last_read
                    .cmp(&a.1.last_read)
                    .then_with(|| a.0.title.cmp(&b.0.title))
            });
            self.history_dirty = false;
        }

        let matches_filter = |prog: BookProgress| match self.history_filter {
            HistoryFilter::All => true,
            HistoryFilter::Reading => !prog.is_read(),
            HistoryFilter::Finished => prog.is_read(),
        };

        let is_grid = self.tab == Tab::Library && view == LibraryView::Grid;
        let per_page = if is_grid { GRID_ITEMS } else { LIST_ITEMS };

        let (cur_page, total_items, total_pages) = match self.tab {
            Tab::Library => {
                let n = self.entries.len();
                let pages = n.div_ceil(per_page).max(1);
                self.page = self.page.min(pages - 1);
                (self.page, n, pages)
            }
            Tab::History => {
                let n = self
                    .history_entries
                    .iter()
                    .filter(|(_, p)| matches_filter(*p))
                    .count();
                let pages = n.div_ceil(per_page).max(1);
                self.history_page = self.history_page.min(pages - 1);
                (self.history_page, n, pages)
            }
        };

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
                .layout(flex::column().gap(sz::MD).align(Align::Stretch));
            {
                let mut row = hdr
                    .child()
                    .layout(flex::row().gap(sz::MD).align(Align::Center).justify(Justify::SpaceBetween));
                if let Some(tab) = segments(
                    &mut row,
                    &[("LIBRARY", Tab::Library), ("HISTORY", Tab::History)],
                    self.tab,
                ) {
                    event = Event::Tab(tab);
                }
                let mut actions = row.child().layout(flex::row().gap(sz::MD).align(Align::Center));
                match self.tab {
                    Tab::Library => {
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
                    Tab::History => {
                        if actions.child().build(
                            Button::new()
                                .label("CLEAR")
                                .kind(ButtonKind::Large)
                                .enabled(!self.history_entries.is_empty()),
                        ) {
                            event = Event::ClearHistory;
                        }
                    }
                }
            }
            hdr.child()
                .item(flex::item().height(sz::RULE_STRONG))
                .insert(Rectangle::new().background(color::FG));

            // subheader
            match self.tab {
                Tab::Library if has_parent => {
                    {
                        let mut sub = hdr
                            .child()
                            .layout(flex::row().gap(sz::MD).align(Align::Center).justify(Justify::SpaceBetween));
                        {
                            let mut ui = sub
                                .child()
                                .hit(Sides::all(sz::HIT))
                                .item(flex::item().grow().height(75.0));
                            let press = ui.interact(interact::press());
                            let fg = if press.active { color::MUTED } else { color::FG };
                            let mut back = ui.layout(flex::row().gap(sz::SM).align(Align::Center));
                            back.child()
                                .item(flex::item().width(44.0).height(44.0))
                                .insert(Icon::new(Glyph::ChevronLeft, sz::ICON_MD, fg));
                            back.child().item(flex::item().grow()).insert(
                                Text::new(&dir_label)
                                    .style(text_bold(sz::TEXT_LG, fg))
                                    .options(
                                        TextOptions::new()
                                            .overflow(TextOverflow::Ellipsis)
                                            .vertical_align(VerticalAlign::Center),
                                    ),
                            );
                            if press.clicked {
                                event = Event::GoUp;
                            }
                        }
                        let suffix = if total_items == 1 { "ITEM" } else { "ITEMS" };
                        sub.child().insert(
                            Text::new(format_args!("{total_items} {suffix}"))
                                .style(text(sz::TEXT_XS, color::MUTED))
                                .options(TextOptions::new().vertical_align(VerticalAlign::Center)),
                        );
                    }
                    hdr.child()
                        .item(flex::item().height(sz::RULE))
                        .insert(Rectangle::new().background(color::RULE));
                }
                Tab::History => {
                    {
                        let mut bar = hdr
                            .child()
                            .layout(flex::row().gap(sz::MD).align(Align::Center).justify(Justify::SpaceBetween));
                        if let Some(filter) = segments(
                            &mut bar,
                            &[
                                ("ALL", HistoryFilter::All),
                                ("READING", HistoryFilter::Reading),
                                ("FINISHED", HistoryFilter::Finished),
                            ],
                            self.history_filter,
                        ) {
                            event = Event::Filter(filter);
                        }
                        let suffix = if total_items == 1 { "BOOK" } else { "BOOKS" };
                        bar.child().insert(
                            Text::new(format_args!("{total_items} {suffix}"))
                                .style(text(sz::TEXT_XS, color::MUTED))
                                .options(TextOptions::new().vertical_align(VerticalAlign::Center)),
                        );
                    }
                    hdr.child()
                        .item(flex::item().height(sz::RULE))
                        .insert(Rectangle::new().background(color::RULE));
                }
                Tab::Library => {}
            }
        }

        // content
        {
            let content = page.child().item(flex::item().grow());
            if total_items == 0 {
                let mut empty = content.layout(flex::column().align(Align::Stretch));
                let mut slot = empty.child().item(flex::item().grow());
                let opts = TextOptions::new()
                    .horizontal_align(HorizontalAlign::Center)
                    .vertical_align(VerticalAlign::Center);
                match self.tab {
                    Tab::Library => slot.insert(
                        Text::new(format_args!("EMPTY DIRECTORY · {dir_label}"))
                            .style(text(sz::TEXT_MD, color::MUTED))
                            .options(opts),
                    ),
                    Tab::History => {
                        let msg = match self.history_filter {
                            HistoryFilter::All => "NO READING HISTORY",
                            HistoryFilter::Reading => "NO BOOKS IN PROGRESS",
                            HistoryFilter::Finished => "NO FINISHED BOOKS",
                        };
                        slot.insert(Text::new(msg).style(text(sz::TEXT_MD, color::MUTED)).options(opts));
                    }
                }
            } else if is_grid {
                let start = self.page * per_page;
                let end = (start + per_page).min(self.entries.len());
                let mut grid = content
                    .layout(UniformGrid {
                        cols: GRID_COLS,
                        rows: GRID_ROWS,
                        gap: 44.0,
                    })
                    .pad(Sides::y(sz::LG));
                for idx in start..end {
                    let entry = &self.entries[idx];
                    let request = (entry.kind != EntryKind::Folder && !self.thumbs.contains_key(&entry.path))
                        .then(|| {
                            self.thumbs.insert(entry.path.clone(), None);
                            ThumbRequest {
                                worker: self.worker,
                                entry: entry.clone(),
                                small: false,
                            }
                        });
                    let thumb = self.thumbs.get(&entry.path).and_then(Clone::clone);
                    let prog = grid.context_mut().settings().progress.get(&entry.path).copied();
                    let (clicked, held) = grid_tile(&mut grid, idx, thumb, request, entry, prog);
                    if held {
                        event = Event::LongPress(entry.clone());
                    } else if clicked {
                        event = Event::Select(entry.clone());
                    }
                }
            } else {
                let mut list = content.layout(UniformGrid {
                    cols: 1,
                    rows: LIST_ITEMS,
                    gap: 0.0,
                });
                match self.tab {
                    Tab::Library => {
                        let start = self.page * per_page;
                        let end = (start + per_page).min(self.entries.len());
                        for (slot, idx) in (start..end).enumerate() {
                            let entry = &self.entries[idx];
                            let request = (entry.kind != EntryKind::Folder && !self.row_thumbs.contains_key(&entry.path))
                                .then(|| {
                                    self.row_thumbs.insert(entry.path.clone(), None);
                                    ThumbRequest {
                                        worker: self.worker,
                                        entry: entry.clone(),
                                        small: true,
                                    }
                                });
                            let thumb = self.row_thumbs.get(&entry.path).and_then(Clone::clone);
                            let prog = list.context_mut().settings().progress.get(&entry.path).copied();
                            let (clicked, held) =
                                item_row(&mut list, idx, slot + 1 < per_page, thumb, request, entry, |row| {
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
                                match (prog, entry.item_count) {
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
                                meta.child()
                                    .insert(Icon::new(Glyph::ChevronRight, sz::ICON_SM, color::MUTED));
                            });
                            if held {
                                event = Event::LongPress(entry.clone());
                            } else if clicked {
                                event = Event::Select(entry.clone());
                            }
                        }
                    }
                    Tab::History => {
                        let now = unix_now();
                        let skip = self.history_page * per_page;
                        for (slot, (entry, prog)) in self
                            .history_entries
                            .iter()
                            .filter(|(_, p)| matches_filter(*p))
                            .skip(skip)
                            .take(per_page)
                            .enumerate()
                        {
                            let request = (!self.row_thumbs.contains_key(&entry.path)).then(|| {
                                self.row_thumbs.insert(entry.path.clone(), None);
                                ThumbRequest {
                                    worker: self.worker,
                                    entry: entry.clone(),
                                    small: true,
                                }
                            });
                            let thumb = self.row_thumbs.get(&entry.path).and_then(Clone::clone);
                            let prog = *prog;
                            let (clicked, held) =
                                item_row(&mut list, skip + slot, slot + 1 < per_page, thumb, request, entry, |row| {
                                    {
                                        let mut info = row.child().item(flex::item().grow()).layout(
                                            flex::column()
                                                .gap(sz::XS)
                                                .align(Align::Stretch)
                                                .justify(Justify::Center),
                                        );
                                        info.child().insert(
                                            Text::new(&entry.title)
                                                .style(text_bold(sz::TEXT_MD, color::FG))
                                                .options(TextOptions::new().overflow(TextOverflow::Ellipsis)),
                                        );
                                        let age = Age(now, prog.last_read);
                                        let folder = entry
                                            .path
                                            .parent()
                                            .and_then(|p| p.file_name())
                                            .filter(|s| !s.is_empty())
                                            .map(|s| s.to_string_lossy());
                                        match folder {
                                            Some(dir) => info.child().insert(
                                                Text::new(format_args!("{dir} · {age}"))
                                                    .style(text(sz::TEXT_XS, color::MUTED))
                                                    .options(TextOptions::new().overflow(TextOverflow::Ellipsis)),
                                            ),
                                            None => info.child().insert(
                                                Text::new(format_args!("{age}"))
                                                    .style(text(sz::TEXT_XS, color::MUTED))
                                                    .options(TextOptions::new().overflow(TextOverflow::Ellipsis)),
                                            ),
                                        }
                                    }
                                    if prog.is_read() {
                                        let mut badge = row.child().layout(flex::row().gap(sz::XS).align(Align::Center));
                                        badge.child().insert(Icon::new(Glyph::Check, sz::ICON_SM, color::FG));
                                        badge.child().insert(
                                            Text::new("READ")
                                                .style(text_bold(sz::TEXT_SM, color::FG))
                                                .options(TextOptions::new().vertical_align(VerticalAlign::Center)),
                                        );
                                    } else {
                                        let mut right = row.child().layout(
                                            flex::column()
                                                .gap(sz::XS)
                                                .align(Align::End)
                                                .justify(Justify::Center),
                                        );
                                        let bar_w = 180.0;
                                        let ratio =
                                            ((prog.page + 1) as f32 / prog.total.max(1) as f32).clamp(0.0, 1.0);
                                        let fill_w = ((bar_w - sz::BORDER * 2.0) * ratio).round();
                                        {
                                            let mut bar = right
                                                .child()
                                                .item(flex::item().width(bar_w).height(18.0))
                                                .layout(flex::row().align(Align::Stretch))
                                                .pad(sz::BORDER);
                                            bar.insert(
                                                Rectangle::new().background(color::BG).border(border(color::FG)),
                                            );
                                            if fill_w > 0.0 {
                                                bar.child()
                                                    .item(flex::item().width(fill_w))
                                                    .insert(Rectangle::new().background(color::FG));
                                            }
                                        }
                                        right.child().insert(
                                            Text::new(format_args!("{} / {}", prog.page + 1, prog.total))
                                                .style(text(sz::TEXT_XS, color::MUTED)),
                                        );
                                    }
                                });
                            if held {
                                event = Event::LongPress(entry.clone());
                            } else if clicked {
                                event = Event::Select(entry.clone());
                            }
                        }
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
                    .enabled(cur_page > 0),
            ) {
                event = Event::Page(cur_page - 1);
            }
            footer.child().insert(
                Text::new(format_args!("{:02} / {:02}", cur_page + 1, total_pages))
                    .style(text_bold(sz::TEXT_MD, color::FG))
                    .options(TextOptions::new().vertical_align(VerticalAlign::Center)),
            );
            if footer.child().build(
                Button::new()
                    .label("NEXT")
                    .icon(Glyph::ChevronRight)
                    .icon_after(true)
                    .enabled(cur_page + 1 < total_pages),
            ) {
                event = Event::Page(cur_page + 1);
            }
        }

        if self.confirm_clear {
            let (backdrop, confirmed) = modal_card(&mut page, |card| {
                card.child()
                    .insert(Text::new("CLEAR READING HISTORY?").style(text_bold(sz::TEXT_MD, color::FG)));
                card.child().insert(
                    Text::new("PROGRESS AND READ BADGES ARE KEPT").style(text(sz::TEXT_XS, color::MUTED)),
                );
                card.child()
                    .item(flex::item().height(sz::RULE))
                    .insert(Rectangle::new().background(color::RULE));
                if card.child().build(Button::new().label("CLEAR").inverted(true)) {
                    Some(true)
                } else if card.child().build(Button::new().label("CANCEL")) {
                    Some(false)
                } else {
                    None
                }
            });
            match confirmed.or(backdrop.then_some(false)) {
                Some(true) => {
                    self.confirm_clear = false;
                    for prog in page.context_mut().settings().progress.values_mut() {
                        prog.last_read = 0;
                    }
                    self.history_dirty = true;
                    self.history_page = 0;
                    page.context_mut().request_full_flash();
                }
                Some(false) => self.confirm_clear = false,
                None => {}
            }
            return None;
        }

        if let Some((entry, mut confirm_delete)) = self.menu_item.clone() {
            let prog = page.context_mut().settings().progress.get(&entry.path).copied();
            let is_read = prog.is_some_and(BookProgress::is_read);
            enum MenuResult {
                Open,
                Close,
                Delete,
            }
            let (backdrop, mut result) = modal_card(&mut page, |card| {
                if confirm_delete {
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
                        return MenuResult::Delete;
                    }
                    if card.child().build(Button::new().label("CANCEL")) {
                        confirm_delete = false;
                    }
                    return MenuResult::Open;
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
                        Some(p) => card.child().insert(
                            Text::new(format_args!("PAGE {} / {}", p.page + 1, p.total)).style(status_style),
                        ),
                        None => card.child().insert(Text::new("UNREAD").style(status_style)),
                    }
                }

                card.child()
                    .item(flex::item().height(sz::RULE))
                    .insert(Rectangle::new().background(color::RULE));

                let mut res = MenuResult::Open;
                if !is_folder {
                    let toggle_label = if is_read { "MARK AS UNREAD" } else { "MARK AS READ" };
                    if card.child().build(Button::new().label(toggle_label).inverted(!is_read)) {
                        let s = card.context_mut().settings();
                        if is_read {
                            s.progress.remove(&entry.path);
                        } else {
                            let total = prog.map_or(1, |p| p.total.max(1));
                            let last_read = prog.map_or(0, |p| p.last_read);
                            s.progress.insert(
                                entry.path.clone(),
                                BookProgress {
                                    page: total - 1,
                                    total,
                                    last_read,
                                },
                            );
                        }
                        res = MenuResult::Close;
                    }
                }
                if prog.is_some_and(|p| p.last_read > 0)
                    && card.child().build(Button::new().label("REMOVE FROM HISTORY"))
                {
                    if let Some(p) = card.context_mut().settings().progress.get_mut(&entry.path) {
                        p.last_read = 0;
                    }
                    res = MenuResult::Close;
                }
                if prog.is_some() && !is_read && card.child().build(Button::new().label("RESET PROGRESS")) {
                    card.context_mut().settings().progress.remove(&entry.path);
                    res = MenuResult::Close;
                }
                if card.child().build(Button::new().label("DELETE")) {
                    confirm_delete = true;
                }
                if card.child().build(Button::new().label("CLOSE")) {
                    res = MenuResult::Close;
                }
                res
            });
            if backdrop && matches!(result, MenuResult::Open) {
                result = MenuResult::Close;
            }
            match result {
                MenuResult::Open => self.menu_item = Some((entry, confirm_delete)),
                MenuResult::Close => {
                    self.menu_item = None;
                    self.history_dirty = true;
                }
                MenuResult::Delete => {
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
                            self.row_thumbs.remove(&entry.path);
                            self.entries = scan_dir(&self.dir);
                            let max_page = self.entries.len().div_ceil(per_page).saturating_sub(1);
                            self.page = self.page.min(max_page);
                            self.history_dirty = true;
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
            if swipe < 0 && cur_page + 1 < total_pages {
                event = Event::Page(cur_page + 1);
            } else if swipe > 0 && cur_page > 0 {
                event = Event::Page(cur_page - 1);
            }
        }

        match event {
            Event::None => None,
            Event::LongPress(entry) => {
                self.menu_item = Some((entry, false));
                None
            }
            Event::Tab(tab) => {
                if self.tab != tab {
                    self.worker.clear_queue();
                    self.retain_loaded_thumbs();
                    self.tab = tab;
                    if tab == Tab::History {
                        self.history_dirty = true;
                    }
                    page.context_mut().request_full_flash();
                }
                None
            }
            Event::Filter(filter) => {
                if self.history_filter != filter {
                    self.history_filter = filter;
                    self.history_page = 0;
                    page.context_mut().request_full_flash();
                }
                None
            }
            Event::ClearHistory => {
                self.confirm_clear = true;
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
                        self.page = pos / per_page;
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
                self.worker.clear_queue();
                self.retain_loaded_thumbs();
                match self.tab {
                    Tab::Library => self.page = next,
                    Tab::History => self.history_page = next,
                }
                page.context_mut().request_full_flash();
                None
            }
            Event::Select(entry) => match entry.kind {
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
            },
        }
    }
}

fn segments<C: Context, T: Copy + PartialEq>(
    parent: &mut Ui<'_, C, blit::state::Open<flex::Layout<f32>>>,
    items: &[(&str, T)],
    active: T,
) -> Option<T> {
    let mut picked = None;
    let mut group = parent
        .child()
        .layout(flex::row().gap(sz::BORDER).align(Align::Stretch))
        .pad(sz::BORDER);
    group.insert(Rectangle::new().background(color::FG));
    for &(label, value) in items {
        if group.child().build(
            Button::new()
                .label(label)
                .kind(ButtonKind::Segment)
                .inverted(active == value),
        ) {
            picked = Some(value);
        }
    }
    picked
}

fn modal_card<C: Context, R>(
    root: &mut Ui<'_, C, impl state::Owned>,
    body: impl FnOnce(&mut Ui<'_, C, blit::state::Open<flex::Layout<f32>>>) -> R,
) -> (bool, R) {
    let backdrop = {
        let mut ui = root
            .place(Id::ROOT, absolute::place().width(Sizing::full()).height(Sizing::full()))
            .parent(Id::ROOT)
            .z_index(25);
        ui.insert(Rectangle::new().background(color::SCRIM));
        ui.interact(interact::press()).clicked
    };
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
    (backdrop, body(&mut card))
}

fn item_row<C: Context>(
    list: &mut Ui<'_, C, blit::state::Open<UniformGrid>>,
    key: usize,
    divider: bool,
    thumb: Option<GrayPage>,
    request: Option<ThumbRequest>,
    entry: &BrowseEntry,
    body: impl FnOnce(&mut Ui<'_, C, blit::state::Open<flex::Layout<f32>>>),
) -> (bool, bool) {
    let mut cell = list
        .child_in(Scope::ROOT, key)
        .layout(flex::column().align(Align::Stretch));
    let ev = {
        let mut ui = cell.child().item(flex::item().grow());
        let press = ui.interact(interact::press());
        let held = ui.interact(LongPress::default()).is_some();
        let mut row = ui
            .layout(flex::row().gap(sz::MD).align(Align::Center).justify(Justify::SpaceBetween))
            .pad(Sides::x(sz::XS));
        row.insert(Rectangle::new().background(color::BG));

        {
            let mut frame = row
                .child()
                .item(
                    flex::item()
                        .width(ROW_THUMB_W as f32 + sz::BORDER * 2.0)
                        .height(ROW_THUMB_H as f32 + sz::BORDER * 2.0),
                )
                .layout(flex::column().align(Align::Stretch))
                .pad(sz::BORDER);
            if let Some(page) = thumb {
                frame.insert(Rectangle::new().background(color::BG).border(border(color::FG)));
                frame.child().item(flex::item().grow()).insert(page);
            } else {
                frame.insert(Rectangle::new().background(color::SURFACE).border(border(color::FG)));
                let (glyph, col) = if entry.kind == EntryKind::Folder {
                    (Glyph::Folder, color::FG)
                } else {
                    (Glyph::File, color::MUTED)
                };
                let mut inner = frame
                    .child()
                    .item(flex::item().grow())
                    .layout(flex::column().align(Align::Center).justify(Justify::Center));
                inner.child().insert(Icon::new(glyph, sz::ICON_MD, col));
                if let Some(req) = request {
                    inner.insert(req);
                }
            }
        }

        body(&mut row);
        (press.clicked, held)
    };
    if divider {
        cell.child()
            .item(flex::item().height(sz::RULE))
            .insert(Rectangle::new().background(color::RULE));
    }
    ev
}

fn grid_tile<C: Context>(
    grid: &mut Ui<'_, C, blit::state::Open<UniformGrid>>,
    key: usize,
    thumb: Option<GrayPage>,
    request: Option<ThumbRequest>,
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
        if let Some(req) = request {
            inner.insert(req);
        }
        if let Some(b) = badge {
            inner.insert(b);
        }
    }
    (press.clicked, held)
}

struct ThumbRequest {
    worker: &'static DecodeWorker,
    entry: BrowseEntry,
    small: bool,
}

impl<C: Context> Widget<C, state::Insert> for ThumbRequest {
    type Response = ();

    fn build(self, mut ui: Ui<'_, C, state::Insert>) {
        let entry = std::cell::Cell::new(Some(self.entry));
        ui.paint(move |cx, area| {
            let Some(entry) = entry.take() else { return };
            let w = (area.width.floor() as u32).max(1);
            let h = (area.height.floor() as u32).max(1);
            let cache_dir = cx.context_mut().settings().cache_dir.clone();
            self.worker.submit(
                DecodeJob::CoverThumb {
                    entry,
                    w,
                    h,
                    small: self.small,
                    cache_dir,
                },
                false,
            );
        });
    }
}

struct Age(u64, u64);

impl fmt::Display for Age {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let delta = self.0.saturating_sub(self.1);
        if delta < 60 {
            f.write_str("JUST NOW")
        } else if delta < 3600 {
            write!(f, "{}M AGO", delta / 60)
        } else if delta < 86_400 {
            write!(f, "{}H AGO", delta / 3600)
        } else if delta < 2 * 86_400 {
            f.write_str("YESTERDAY")
        } else if delta < 7 * 86_400 {
            write!(f, "{}D AGO", delta / 86_400)
        } else if delta < 30 * 86_400 {
            write!(f, "{}W AGO", delta / (7 * 86_400))
        } else {
            const MONTHS: [&str; 12] = [
                "JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC",
            ];
            let z = (self.1 / 86_400) as i64 + 719_468;
            let doe = z.rem_euclid(146_097) as u64;
            let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
            let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
            let mp = (5 * doy + 2) / 153;
            let day = doy - (153 * mp + 2) / 5 + 1;
            let mon = (if mp < 10 { mp + 2 } else { mp - 10 }) as usize;
            write!(f, "{} {day:02}", MONTHS[mon])
        }
    }
}
