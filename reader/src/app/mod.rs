mod browse;
mod control_center;
mod icons;
mod reader;
mod settings;
mod splash;
pub mod theme;
mod widgets;

use std::path::PathBuf;

use blit::{Id, Ui};
use blit_gui::{
    rectangle::Rectangle,
    text::{Text, TextOptions, TextOverflow},
};
use blit_widget::{
    interact,
    layout::{
        Align, Justify,
        absolute::{self, Sizing},
        flex,
    },
};

use self::{
    browse::Browse,
    reader::Reader,
    splash::Splash,
    theme::{border, color, sz, text, text_bold},
    widgets::{Button, Swipe},
};
use crate::{
    comic::{BrowseEntry, DecodeResult, DecodeWorker},
    pixel::GrayPage,
    platform::{Context, Settings},
};

pub struct App {
    state: State,
    browse: Browse,
    reader: Option<Reader>,
    splash: Option<Splash>,
    decoded: Vec<DecodeResult>,
}

pub struct State {
    pub worker: &'static DecodeWorker,
    pub overlay: Overlay,
    pub controls_open: bool,
    pub cache_stats: Option<(usize, u64)>,
}

#[derive(Clone, PartialEq, Eq)]
pub enum Overlay {
    None,
    Settings,
    JumpToBook {
        entry: BrowseEntry,
        start_page: usize,
    },
}

impl App {
    pub fn new(initial_dir: PathBuf, screen: (u32, u32), wake: impl Fn() + Send + Sync + 'static) -> Self {
        let worker = DecodeWorker::spawn(screen, wake);
        let browse = Browse::new(initial_dir, worker);

        Self {
            state: State {
                worker,
                overlay: Overlay::None,
                controls_open: false,
                cache_stats: None,
            },
            browse,
            reader: None,
            splash: Some(Splash::new()),
            decoded: Vec::new(),
        }
    }

    pub fn drain_decoded(&mut self) -> bool {
        self.state.worker.drain(&mut self.decoded);
        if self.decoded.is_empty() {
            return false;
        }
        for res in self.decoded.drain(..) {
            match res {
                DecodeResult::Page { path, index, page } => {
                    if let Some(reader) = &mut self.reader
                        && reader.path == path
                        && let Some(page) = page
                    {
                        reader.pages.get_or_insert(index, |k| (k, page));
                        reader.pages.trim_to_weight();
                    }
                }
                DecodeResult::GridThumb { path, index, page } => {
                    if let Some(reader) = &mut self.reader
                        && reader.path == path
                        && let Some(grid) = &mut reader.grid
                    {
                        grid.thumbs.insert(index, page);
                    }
                }
                DecodeResult::CoverThumb { path, small, page } => {
                    if small {
                        self.browse.row_thumbs.insert(path, page);
                    } else {
                        self.browse.thumbs.insert(path, page);
                    }
                }
            }
        }
        true
    }

    pub fn resume_if_needed(&mut self, settings: &Settings) {
        if !settings.in_reader {
            return;
        }
        let Some(last) = &settings.last_book else {
            return;
        };
        let Some(entry) = self.browse.entries.iter().find(|e| &e.path == last).cloned() else {
            return;
        };
        let start_page = settings.progress.get(&entry.path).map_or(0, |p| p.page);
        self.open_comic(&entry, start_page);
    }

    pub fn sleep_cover<C: Context>(&mut self, cx: &mut C) -> Option<GrayPage> {
        if let Some(reader) = &mut self.reader {
            if let Some((p, _)) = reader.pages.try_get_or_insert(0, |_| None) {
                return Some(p.clone());
            }
            return self.state.worker.decode_page_sync(&reader.source, 0, reader.opts, None).ok();
        }
        let path = cx.settings().last_book.clone()?;
        let kind = if path.is_dir() {
            crate::comic::EntryKind::ImageFolder
        } else {
            crate::comic::EntryKind::Cbz
        };
        let entry = BrowseEntry {
            path,
            title: String::new(),
            kind,
            item_count: None,
        };
        let source = crate::comic::PageSource::open(&entry).ok()?;
        self.state
            .worker
            .decode_page_sync(&source, 0, crate::comic::PageOpts::default(), None)
            .ok()
    }

    fn open_comic(
        &mut self,
        entry: &BrowseEntry,
        start_page: usize,
    ) -> Option<crate::platform::BookProgress> {
        match Reader::open(entry, start_page, self.state.worker) {
            Ok(reader) => {
                // cancel pending thumbnail decodes while reading but keep browse page and cached thumbs
                self.state.worker.clear_queue();
                self.browse.retain_loaded_thumbs();
                let prog = reader.progress();
                self.reader = Some(reader);
                Some(prog)
            }
            Err(err) => {
                self.browse.status = Some(err);
                None
            }
        }
    }

    pub fn build<C: Context>(&mut self, ui: Ui<'_, C>) {
        let mut root = ui.layout(flex::column().align(Align::Stretch));
        root.insert(Rectangle::new().background(color::BG));

        if let Some(splash) = &mut self.splash {
            let done = root
                .child()
                .item(flex::item().grow())
                .build(|ui: Ui<'_, C>| splash.build(ui));
            if done {
                self.splash = None;
                root.context_mut().request_full_flash();
            } else {
                return;
            }
        }

        let (_, vswipe) = root.interact(Swipe);
        let grid_open = self.reader.as_ref().is_some_and(|r| r.grid.is_some());
        if vswipe > 0 && !self.state.controls_open && !grid_open && matches!(self.state.overlay, Overlay::None) {
            self.state.controls_open = true;
            if root.context_mut().settings().dark_mode {
                root.context_mut().request_full_flash();
            }
        }

        if let Some(reader) = &mut self.reader {
            let keep = root
                .child()
                .item(flex::item().grow())
                .build(|ui: Ui<'_, C>| reader.build(ui, &mut self.state, &self.browse));
            if !keep {
                if let Some(reader) = self.reader.take() {
                    let s = root.context_mut().settings();
                    s.progress.insert(reader.path.clone(), reader.progress());
                    s.in_reader = false;
                }
                self.browse.history_dirty = true;
                root.context_mut().request_full_flash();
            }
        } else if let Some(entry) = root
            .child()
            .item(flex::item().grow())
            .build(&mut self.browse)
        {
            let start_page = match root
                .context_mut()
                .settings()
                .progress
                .get(&entry.path)
                .copied()
            {
                Some(p) if !p.is_read() => p.page,
                _ => 0,
            };
            if let Some(prog) = self.open_comic(&entry, start_page) {
                let s = root.context_mut().settings();
                s.progress.insert(entry.path.clone(), prog);
                s.last_book = Some(entry.path);
                s.in_reader = true;
                root.context_mut().request_full_flash();
            }
        }

        let overlay_place = absolute::place()
            .width(Sizing::full())
            .height(Sizing::full());
        match &self.state.overlay {
            Overlay::None => {}
            Overlay::Settings => {
                root.place(Id::ROOT, overlay_place)
                    .parent(Id::ROOT)
                    .z_index(40)
                    .build(|ui: Ui<'_, C>| settings::build(ui, &mut self.state, &mut self.browse));
            }
            Overlay::JumpToBook { entry, start_page } => {
                let entry = entry.clone();
                let start_page = *start_page;
                let eyebrow = if start_page == 0 {
                    "NEXT BOOK"
                } else {
                    "PREVIOUS BOOK"
                };
                match root
                    .place(Id::ROOT, overlay_place)
                    .parent(Id::ROOT)
                    .z_index(25)
                    .build(|ui: Ui<'_, C>| jump_prompt(ui, eyebrow, &entry.title))
                {
                    None => {}
                    Some(false) => self.state.overlay = Overlay::None,
                    Some(true) => {
                        self.state.overlay = Overlay::None;
                        if let Some(prog) = self.open_comic(&entry, start_page) {
                            let s = root.context_mut().settings();
                            s.progress.insert(entry.path.clone(), prog);
                            s.last_book = Some(entry.path);
                            s.in_reader = true;
                            root.context_mut().request_full_flash();
                        }
                    }
                }
            }
        }

        if self.state.controls_open {
            root.place(Id::ROOT, overlay_place)
                .parent(Id::ROOT)
                .z_index(50)
                .build(|ui: Ui<'_, C>| control_center::build(ui, &mut self.state));
        }
    }
}

fn jump_prompt<C: Context>(mut ui: Ui<'_, C>, eyebrow: &str, title: &str) -> Option<bool> {
    let mut choice = None;
    ui.insert(Rectangle::new().background(color::SCRIM));
    if ui.interact(interact::press()).clicked {
        choice = Some(false);
    }

    let mut backdrop = ui.layout(flex::column().align(Align::Center).justify(Justify::Center));
    {
        let mut dialog = backdrop.child().item(flex::item().width(720.0));
        dialog.interact(interact::press());
        let mut card = dialog
            .layout(flex::column().gap(sz::MD).align(Align::Stretch))
            .pad(sz::XL);
        card.insert(
            Rectangle::new()
                .background(color::BG)
                .border(border(color::FG)),
        );

        card.child()
            .insert(Text::new(eyebrow).style(text(sz::TEXT_XS, color::MUTED)));
        card.child().insert(
            Text::new(title)
                .style(text_bold(sz::TEXT_MD, color::FG))
                .options(TextOptions::new().overflow(TextOverflow::Ellipsis)),
        );

        card.child()
            .item(flex::item().height(sz::RULE))
            .insert(Rectangle::new().background(color::RULE));

        let mut row = card
            .child()
            .layout(flex::row().gap(sz::MD).align(Align::Stretch));
        if row
            .child()
            .item(flex::item().grow())
            .build(Button::new().label("STAY"))
        {
            choice = Some(false);
        }
        if row
            .child()
            .item(flex::item().grow())
            .build(Button::new().label("OPEN").inverted(true))
        {
            choice = Some(true);
        }
    }

    choice
}
