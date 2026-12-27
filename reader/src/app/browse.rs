use std::{
    collections::HashMap,
    fmt,
    path::{Path, PathBuf},
};

use blit::{Scope, Sides, Ui};
use blit_gui::{
    rectangle::Rectangle,
    style::Border,
    text::{HorizontalAlign, Text, TextOptions, TextOverflow, TextWrap, VerticalAlign},
};
use blit_widget::{
    interact,
    layout::{Align, Justify, flex},
};

use super::{
    icons::{CornerBadge, Glyph, Icon},
    theme::{border, color, sz, text, text_bold},
    widgets::{Button, ButtonKind, UniformGrid, modal_card},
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

#[derive(Clone)]
enum Modal {
    ClearHistory,
    Item {
        entry: BrowseEntry,
        confirm_delete: bool,
    },
}

pub struct Browse {
    pub dir: PathBuf,
    pub entries: Vec<BrowseEntry>,
    pub grid_thumbs: HashMap<PathBuf, Option<GrayPage>>,
    pub row_thumbs: HashMap<PathBuf, Option<GrayPage>>,
    pub status: Option<String>,
    pub history_dirty: bool,
    page: usize,
    tab: Tab,
    history_filter: HistoryFilter,
    history_page: usize,
    history_entries: Vec<(BrowseEntry, BookProgress)>,
    modal: Option<Modal>,
}

impl Browse {
    pub fn new(dir: PathBuf) -> Self {
        let entries = scan_dir(&dir);
        Self {
            dir,
            entries,
            grid_thumbs: HashMap::new(),
            row_thumbs: HashMap::new(),
            status: None,
            history_dirty: true,
            page: 0,
            tab: Tab::Library,
            history_filter: HistoryFilter::All,
            history_page: 0,
            history_entries: Vec::new(),
            modal: None,
        }
    }

    pub fn clear_thumbs(&mut self) {
        self.grid_thumbs.clear();
        self.row_thumbs.clear();
    }

    pub fn retain_loaded_thumbs(&mut self) {
        self.grid_thumbs.retain(|_, v| v.is_some());
        self.row_thumbs.retain(|_, v| v.is_some());
    }

    pub fn show_book_folder(&mut self, book: &Path, view: LibraryView, worker: &DecodeWorker) {
        self.tab = Tab::Library;
        if let Some(parent) = book.parent()
            && parent != self.dir
        {
            self.set_dir(parent.to_path_buf(), worker);
        }
        if let Some(pos) = self.entries.iter().position(|e| e.path == book) {
            let per_page = if view == LibraryView::Grid { GRID_ITEMS } else { LIST_ITEMS };
            self.page = pos / per_page;
        }
    }

    fn set_dir(&mut self, dir: PathBuf, worker: &DecodeWorker) {
        self.dir = dir;
        self.entries = scan_dir(&self.dir);
        worker.clear_queue();
        self.retain_loaded_thumbs();
        self.page = 0;
        self.modal = None;
        self.status = None;
    }

    fn set_page(&mut self, next: usize, cx: &mut Context) {
        cx.worker.clear_queue();
        self.retain_loaded_thumbs();
        match self.tab {
            Tab::Library => self.page = next,
            Tab::History => self.history_page = next,
        }
        cx.full_flash = true;
    }

    pub fn build(&mut self, ui: Ui<'_, Context>, swipe: i8) -> Option<BrowseEntry> {
        let mut page = ui
            .layout(flex::column().align(Align::Stretch))
            .pad(Sides::xy(56.0, 48.0));
        let mut view = page.context().settings.view;
        let center_v = TextOptions::new().vertical_align(VerticalAlign::Center);
        let ellipsis = TextOptions::new().overflow(TextOverflow::Ellipsis);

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
                    row.child().ui(),
                    &[("LIBRARY", Tab::Library), ("HISTORY", Tab::History)],
                    self.tab,
                ) && tab != self.tab
                {
                    let cx = row.context_mut();
                    cx.worker.clear_queue();
                    self.retain_loaded_thumbs();
                    self.tab = tab;
                    if tab == Tab::History {
                        self.history_dirty = true;
                    }
                    cx.full_flash = true;
                }

                if self.tab == Tab::History && self.history_dirty {
                    self.history_entries.clear();
                    for (path, &prog) in &row.context().settings.progress {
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

                let mut actions = row.child().layout(flex::row().gap(sz::MD).align(Align::Center));
                match self.tab {
                    Tab::Library => {
                        let glyph = if view == LibraryView::List { Glyph::Grid } else { Glyph::List };
                        if Button::new().icon(glyph).kind(ButtonKind::Large).build(actions.child().ui()) {
                            view = match view {
                                LibraryView::List => LibraryView::Grid,
                                LibraryView::Grid => LibraryView::List,
                            };
                            let cx = actions.context_mut();
                            cx.settings.view = view;
                            cx.full_flash = true;
                        }
                        if Button::new().icon(Glyph::Refresh).kind(ButtonKind::Large).build(actions.child().ui()) {
                            let dir = self.dir.clone();
                            let cx = actions.context_mut();
                            self.set_dir(dir, cx.worker);
                            cx.full_flash = true;
                        }
                    }
                    Tab::History => {
                        if Button::new()
                            .label("CLEAR")
                            .kind(ButtonKind::Large)
                            .enabled(!self.history_entries.is_empty())
                            .build(actions.child().ui())
                        {
                            self.modal = Some(Modal::ClearHistory);
                        }
                    }
                }
            }
            hdr.child()
                .item(flex::item().height(sz::RULE_STRONG))
                .insert(Rectangle::new().background(color::FG));

            // subheader
            match self.tab {
                Tab::Library if self.dir.parent().is_some() => {
                    {
                        let mut sub = hdr
                            .child()
                            .layout(flex::row().gap(sz::MD).align(Align::Center).justify(Justify::SpaceBetween));
                        {
                            let mut ui = sub.child().item(flex::item().grow().height(75.0)).ui();
                            ui.hit(Sides::all(sz::HIT));
                            let press = ui.interact(interact::press());
                            let fg = if press.active { color::MUTED } else { color::FG };
                            let mut back = ui.layout(flex::row().gap(sz::SM).align(Align::Center));
                            back.child()
                                .item(flex::item().width(44.0).height(44.0))
                                .insert(Icon::new(Glyph::ChevronLeft, sz::ICON_MD, fg));
                            let label = self
                                .dir
                                .file_name()
                                .filter(|s| !s.is_empty())
                                .unwrap_or(self.dir.as_os_str())
                                .to_string_lossy();
                            back.child().item(flex::item().grow()).insert(
                                Text::new(&label)
                                    .style(text_bold(sz::TEXT_LG, fg))
                                    .options(ellipsis.vertical_align(VerticalAlign::Center)),
                            );
                            if press.clicked
                                && let Some(parent) = self.dir.parent().map(PathBuf::from)
                            {
                                let prev = self.dir.clone();
                                let per_page = if view == LibraryView::Grid { GRID_ITEMS } else { LIST_ITEMS };
                                let cx = back.context_mut();
                                self.set_dir(parent.clone(), cx.worker);
                                if let Some(pos) = self.entries.iter().position(|e| e.path == prev) {
                                    self.page = pos / per_page;
                                }
                                cx.settings.dir = parent;
                                cx.full_flash = true;
                            }
                        }
                        let n = self.entries.len();
                        let suffix = if n == 1 { "ITEM" } else { "ITEMS" };
                        sub.child().insert(
                            Text::new(format_args!("{n} {suffix}"))
                                .style(text(sz::TEXT_XS, color::MUTED))
                                .options(center_v),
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
                            bar.child().ui(),
                            &[
                                ("ALL", HistoryFilter::All),
                                ("READING", HistoryFilter::Reading),
                                ("FINISHED", HistoryFilter::Finished),
                            ],
                            self.history_filter,
                        ) && filter != self.history_filter
                        {
                            self.history_filter = filter;
                            self.history_page = 0;
                            bar.context_mut().full_flash = true;
                        }
                        let n = self
                            .history_entries
                            .iter()
                            .filter(|(_, p)| self.history_filter.matches(*p))
                            .count();
                        let suffix = if n == 1 { "BOOK" } else { "BOOKS" };
                        bar.child().insert(
                            Text::new(format_args!("{n} {suffix}"))
                                .style(text(sz::TEXT_XS, color::MUTED))
                                .options(center_v),
                        );
                    }
                    hdr.child()
                        .item(flex::item().height(sz::RULE))
                        .insert(Rectangle::new().background(color::RULE));
                }
                Tab::Library => {}
            }
        }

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
                    .filter(|(_, p)| self.history_filter.matches(*p))
                    .count();
                let pages = n.div_ceil(per_page).max(1);
                self.history_page = self.history_page.min(pages - 1);
                (self.history_page, n, pages)
            }
        };

        // content
        let mut picked = None;
        {
            let content = page.child().item(flex::item().grow());
            if total_items == 0 {
                let mut empty = content.layout(flex::column().align(Align::Stretch));
                let slot = empty.child().item(flex::item().grow());
                let opts = center_v.horizontal_align(HorizontalAlign::Center);
                match self.tab {
                    Tab::Library => {
                        let label = self.dir.file_name().filter(|s| !s.is_empty()).unwrap_or(self.dir.as_os_str()).to_string_lossy();
                        slot.insert(
                            Text::new(format_args!("EMPTY DIRECTORY · {label}"))
                                .style(text(sz::TEXT_MD, color::MUTED))
                                .options(opts),
                        );
                    }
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
                    let (thumb, need_thumb) = lookup_thumb(&mut self.grid_thumbs, entry);
                    let prog = grid.context().settings.progress.get(&entry.path).copied();
                    let mut tile = grid.child().key(Scope::ROOT, idx).ui();
                    let press = tile.interact(interact::press());
                    let held = tile.interact(interact::long_press().duration(0.45)).activated;
                    let badge = prog.map(|p| if p.is_read() { CornerBadge::Read } else { CornerBadge::Reading });
                    let mut frame = tile.layout(flex::column().align(Align::Stretch)).pad(sz::BORDER);
                    if let Some(page) = thumb {
                        frame.insert(Rectangle::new().background(color::BG).border(Border::new(sz::BORDER, color::FG)));
                        let mut body = frame.child().item(flex::item().grow()).ui();
                        body.insert(page);
                        if let Some(b) = badge {
                            body.insert(b);
                        }
                    } else {
                        frame.insert(
                            Rectangle::new()
                                .background(color::SURFACE)
                                .border(Border::new(sz::BORDER, color::FG)),
                        );
                        let mut slot = frame.child().item(flex::item().grow()).ui();
                        if need_thumb {
                            submit_cover(&mut slot, entry, false);
                        }
                        let mut inner = slot
                            .layout(
                                flex::column()
                                    .gap(sz::MD)
                                    .align(Align::Center)
                                    .justify(Justify::Center),
                            )
                            .pad(sz::LG);
                        if entry.kind == EntryKind::Folder {
                            inner.child().insert(Icon::new(Glyph::Folder, sz::ICON_LG, color::FG));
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
                                    .options(center_v),
                            );
                        }
                        if let Some(b) = badge {
                            inner.insert(b);
                        }
                    }
                    if held || press.clicked {
                        picked = Some((entry.clone(), held));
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
                            let (thumb, need_thumb) = lookup_thumb(&mut self.row_thumbs, entry);
                            let prog = list.context().settings.progress.get(&entry.path).copied();
                            let (clicked, held, mut row) = item_row(
                                list.child().key(Scope::ROOT, idx).ui(),
                                slot + 1 < per_page,
                                thumb,
                                need_thumb,
                                entry,
                            );
                            row.child().item(flex::item().grow()).insert(
                                Text::new(&entry.title)
                                    .style(text_bold(sz::TEXT_MD, color::FG))
                                    .options(ellipsis.vertical_align(VerticalAlign::Center)),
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
                                            .options(center_v),
                                    );
                                }
                                (None, Some(n)) => {
                                    meta.child().insert(Icon::new(Glyph::File, sz::ICON_SM, color::MUTED));
                                    meta.child().insert(
                                        Text::new(format_args!("{n}"))
                                            .style(text(sz::TEXT_XS, color::MUTED))
                                            .options(center_v),
                                    );
                                }
                                (None, None) => {}
                            }
                            meta.child()
                                .insert(Icon::new(Glyph::ChevronRight, sz::ICON_SM, color::MUTED));
                            if held || clicked {
                                picked = Some((entry.clone(), held));
                            }
                        }
                    }
                    Tab::History => {
                        let now = unix_now();
                        let skip = self.history_page * per_page;
                        for (slot, (entry, prog)) in self
                            .history_entries
                            .iter()
                            .filter(|(_, p)| self.history_filter.matches(*p))
                            .skip(skip)
                            .take(per_page)
                            .enumerate()
                        {
                            let (thumb, need_thumb) = lookup_thumb(&mut self.row_thumbs, entry);
                            let prog = *prog;
                            let (clicked, held, mut row) = item_row(
                                list.child().key(Scope::ROOT, skip + slot).ui(),
                                slot + 1 < per_page,
                                thumb,
                                need_thumb,
                                entry,
                            );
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
                                        .options(ellipsis),
                                );
                                let age = Age(now, prog.last_read);
                                let folder = entry
                                    .path
                                    .parent()
                                    .and_then(|p| p.file_name())
                                    .filter(|s| !s.is_empty())
                                    .map(|s| s.to_string_lossy());
                                let (dir, sep) = match folder.as_deref() {
                                    Some(d) => (d, " · "),
                                    None => ("", ""),
                                };
                                info.child().insert(
                                    Text::new(format_args!("{dir}{sep}{age}"))
                                        .style(text(sz::TEXT_XS, color::MUTED))
                                        .options(ellipsis),
                                );
                            }
                            if prog.is_read() {
                                let mut badge = row.child().layout(flex::row().gap(sz::XS).align(Align::Center));
                                badge.child().insert(Icon::new(Glyph::Check, sz::ICON_SM, color::FG));
                                badge.child().insert(
                                    Text::new("READ")
                                        .style(text_bold(sz::TEXT_SM, color::FG))
                                        .options(center_v),
                                );
                            } else {
                                let mut right = row.child().layout(
                                    flex::column()
                                        .gap(sz::XS)
                                        .align(Align::End)
                                        .justify(Justify::Center),
                                );
                                let bar_w = 180.0;
                                let ratio = ((prog.page + 1) as f32 / prog.total.max(1) as f32).clamp(0.0, 1.0);
                                let fill_w = ((bar_w - sz::BORDER * 2.0) * ratio).round();
                                {
                                    let mut bar = right
                                        .child()
                                        .item(flex::item().width(bar_w).height(18.0))
                                        .layout(flex::row().align(Align::Stretch))
                                        .pad(sz::BORDER);
                                    bar.insert(Rectangle::new().background(color::BG).border(border(color::FG)));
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
                            if held || clicked {
                                picked = Some((entry.clone(), held));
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
            if Button::new()
                .label("PREV")
                .icon(Glyph::ChevronLeft)
                .enabled(cur_page > 0)
                .build(footer.child().ui())
            {
                self.set_page(cur_page - 1, footer.context_mut());
            }
            footer.child().insert(
                Text::new(format_args!("{:02} / {:02}", cur_page + 1, total_pages))
                    .style(text_bold(sz::TEXT_MD, color::FG))
                    .options(center_v),
            );
            if Button::new()
                .label("NEXT")
                .icon(Glyph::ChevronRight)
                .icon_after(true)
                .enabled(cur_page + 1 < total_pages)
                .build(footer.child().ui())
            {
                self.set_page(cur_page + 1, footer.context_mut());
            }
        }

        // active modal blocks page swipes underneath
        if let Some(modal) = self.modal.clone() {
            match modal {
                Modal::ClearHistory => {
                    let (backdrop, mut card) = modal_card(page.child().ui());
                    card.child().insert(
                        Text::new("CLEAR READING HISTORY?").style(text_bold(sz::TEXT_MD, color::FG)),
                    );
                    card.child().insert(
                        Text::new("PROGRESS AND READ BADGES ARE KEPT").style(text(sz::TEXT_XS, color::MUTED)),
                    );
                    card.child()
                        .item(flex::item().height(sz::RULE))
                        .insert(Rectangle::new().background(color::RULE));
                    if Button::new().label("CLEAR").inverted(true).build(card.child().ui()) {
                        let cx = card.context_mut();
                        for prog in cx.settings.progress.values_mut() {
                            prog.last_read = 0;
                        }
                        self.modal = None;
                        self.history_dirty = true;
                        self.history_page = 0;
                        cx.full_flash = true;
                    } else if Button::new().label("CANCEL").build(card.child().ui()) || backdrop {
                        self.modal = None;
                    }
                }
                Modal::Item { entry, confirm_delete } => {
                    let prog = page.context().settings.progress.get(&entry.path).copied();
                    let is_read = prog.is_some_and(BookProgress::is_read);
                    let (backdrop, mut card) = modal_card(page.child().ui());
                    let muted = text(sz::TEXT_XS, color::MUTED);
                    if confirm_delete {
                        card.child().insert(Text::new("DELETE PERMANENTLY?").style(muted));
                    }
                    card.child().insert(
                        Text::new(&entry.title)
                            .style(text_bold(sz::TEXT_MD, color::FG))
                            .options(ellipsis),
                    );
                    let is_folder = entry.kind == EntryKind::Folder;
                    if !confirm_delete {
                        match (is_folder, prog) {
                            (true, _) => card.child().insert(
                                Text::new(format_args!("{} ITEMS", entry.item_count.unwrap_or(0))).style(muted),
                            ),
                            (false, Some(p)) if p.is_read() => card.child().insert(Text::new("READ").style(muted)),
                            (false, Some(p)) => card.child().insert(
                                Text::new(format_args!("PAGE {} / {}", p.page + 1, p.total)).style(muted),
                            ),
                            (false, None) => card.child().insert(Text::new("UNREAD").style(muted)),
                        }
                    }
                    card.child()
                        .item(flex::item().height(sz::RULE))
                        .insert(Rectangle::new().background(color::RULE));

                    if confirm_delete {
                        if Button::new().label("DELETE").inverted(true).build(card.child().ui()) {
                            self.modal = None;
                            let res = match entry.kind {
                                EntryKind::Cbz => std::fs::remove_file(&entry.path),
                                EntryKind::ImageFolder | EntryKind::Folder => std::fs::remove_dir_all(&entry.path),
                            };
                            match res {
                                Ok(()) => {
                                    eprintln!("delete: {}", entry.path.display());
                                    let cx = card.context_mut();
                                    cx.settings.progress.retain(|p, _| !p.starts_with(&entry.path));
                                    if cx.settings.last_book.as_ref().is_some_and(|p| p.starts_with(&entry.path)) {
                                        cx.settings.last_book = None;
                                    }
                                    self.grid_thumbs.remove(&entry.path);
                                    self.row_thumbs.remove(&entry.path);
                                    self.entries = scan_dir(&self.dir);
                                    self.page =
                                        self.page.min(self.entries.len().div_ceil(per_page).saturating_sub(1));
                                    self.history_dirty = true;
                                    cx.full_flash = true;
                                }
                                Err(err) => {
                                    eprintln!("delete failed: {}: {err}", entry.path.display());
                                    self.status = Some(format!("DELETE FAILED: {err}"));
                                }
                            }
                        } else if Button::new().label("CANCEL").build(card.child().ui()) {
                            self.modal = Some(Modal::Item {
                                entry,
                                confirm_delete: false,
                            });
                        } else if backdrop {
                            self.modal = None;
                        }
                    } else {
                        if !is_folder {
                            let label = if is_read { "MARK AS UNREAD" } else { "MARK AS READ" };
                            if Button::new().label(label).inverted(!is_read).build(card.child().ui()) {
                                let s = &mut card.context_mut().settings;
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
                                self.modal = None;
                                self.history_dirty = true;
                            }
                        }
                        if prog.is_some_and(|p| p.last_read > 0)
                            && Button::new().label("REMOVE FROM HISTORY").build(card.child().ui())
                        {
                            if let Some(p) = card.context_mut().settings.progress.get_mut(&entry.path) {
                                p.last_read = 0;
                            }
                            self.modal = None;
                            self.history_dirty = true;
                        }
                        if prog.is_some()
                            && !is_read
                            && Button::new().label("RESET PROGRESS").build(card.child().ui())
                        {
                            card.context_mut().settings.progress.remove(&entry.path);
                            self.modal = None;
                            self.history_dirty = true;
                        }
                        if Button::new().label("DELETE").build(card.child().ui()) {
                            self.modal = Some(Modal::Item {
                                entry,
                                confirm_delete: true,
                            });
                        }
                        if Button::new().label("CLOSE").build(card.child().ui()) || backdrop {
                            self.modal = None;
                        }
                    }
                }
            }
            return None;
        }

        if let Some((entry, held)) = picked {
            if held {
                self.modal = Some(Modal::Item {
                    entry,
                    confirm_delete: false,
                });
                return None;
            }
            let cx = page.context_mut();
            return match entry.kind {
                EntryKind::Folder => {
                    self.set_dir(entry.path.clone(), cx.worker);
                    cx.settings.dir = entry.path;
                    cx.full_flash = true;
                    None
                }
                EntryKind::ImageFolder | EntryKind::Cbz => {
                    cx.full_flash = true;
                    Some(entry)
                }
            };
        }

        if swipe < 0 && cur_page + 1 < total_pages {
            self.set_page(cur_page + 1, page.context_mut());
        } else if swipe > 0 && cur_page > 0 {
            self.set_page(cur_page - 1, page.context_mut());
        }
        None
    }
}

impl HistoryFilter {
    fn matches(self, prog: BookProgress) -> bool {
        match self {
            Self::All => true,
            Self::Reading => !prog.is_read(),
            Self::Finished => prog.is_read(),
        }
    }
}

fn lookup_thumb(
    map: &mut HashMap<PathBuf, Option<GrayPage>>,
    entry: &BrowseEntry,
) -> (Option<GrayPage>, bool) {
    match map.get(&entry.path) {
        Some(t) => (t.clone(), false),
        None if entry.kind != EntryKind::Folder => {
            map.insert(entry.path.clone(), None);
            (None, true)
        }
        None => (None, false),
    }
}

fn submit_cover(slot: &mut Ui<'_, Context>, entry: &BrowseEntry, small: bool) {
    let entry = entry.clone();
    slot.paint(move |cx, area| {
        let cx = cx.context();
        cx.worker.submit(
            DecodeJob::CoverThumb {
                entry: entry.clone(),
                w: (area.width.floor() as u32).max(1),
                h: (area.height.floor() as u32).max(1),
                small,
                cache_dir: cx.settings.cache_dir.clone(),
            },
            false,
        );
    });
}

fn segments<T: Copy + PartialEq>(ui: Ui<'_, Context>, items: &[(&str, T)], active: T) -> Option<T> {
    let mut picked = None;
    let mut group = ui.layout(flex::row().gap(sz::BORDER).align(Align::Stretch)).pad(sz::BORDER);
    group.insert(Rectangle::new().background(color::FG));
    for &(label, value) in items {
        if Button::new()
            .label(label)
            .kind(ButtonKind::Segment)
            .inverted(active == value)
            .build(group.child().ui())
        {
            picked = Some(value);
        }
    }
    picked
}

/// whether the row was clicked or held, and the row to fill after its thumbnail
fn item_row<'a>(
    ui: Ui<'a, Context>,
    divider: bool,
    thumb: Option<GrayPage>,
    need_thumb: bool,
    entry: &BrowseEntry,
) -> (bool, bool, blit::Container<'a, Context, flex::Layout<f32>>) {
    let mut cell = ui.layout(flex::column().align(Align::Stretch)).pad(Sides {
        bottom: if divider { sz::RULE } else { 0.0 },
        ..Sides::all(0.0)
    });
    if divider {
        cell.insert(Rectangle::new().background(color::RULE));
    }
    let mut ui = cell.into_child().item(flex::item().grow()).ui();
    let press = ui.interact(interact::press());
    let held = ui.interact(interact::long_press().duration(0.45)).activated;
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
            let mut slot = frame.child().item(flex::item().grow()).ui();
            if need_thumb {
                submit_cover(&mut slot, entry, true);
            }
            slot.layout(flex::column().align(Align::Center).justify(Justify::Center))
                .child()
                .insert(Icon::new(glyph, sz::ICON_MD, col));
        }
    }
    (press.clicked, held, row)
}

struct Age(u64, u64);

impl fmt::Display for Age {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        const MONTHS: [&str; 12] = [
            "JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC",
        ];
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
            let t = self.1 as _;
            let mut tm: libc::tm = unsafe { std::mem::zeroed() };
            // safety: t and tm are valid stack pointers
            unsafe { libc::localtime_r(&t, &mut tm) };
            let mon = (tm.tm_mon as usize).min(11);
            write!(f, "{} {:02}", MONTHS[mon], tm.tm_mday)
        }
    }
}
