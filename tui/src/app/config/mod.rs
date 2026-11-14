mod device_selector;
mod help;

use super::utils::{adjuster, button, control, panel, SelectedRow};
use super::Event;
use crate::settings;
use anyhow::Context;
use blit::{Animation, AnimationOptions, Easing, Id, Key, Tween};
use blit_tui::{
    color::Color,
    image::{ImageData, ImageFit, ImageFormat as PixelFormat, ImageHandle, ImagePixels},
    interact,
    layout::{absolute, flex, Align, Pad, Sizing},
    text::{HorizontalAlign, Span, Text, TextAttributes, TextOptions, TextWrap, VerticalAlign},
    widgets::{
        block::{Block, Border, BorderStyle},
        scroll::{area::ScrollArea, uniform_list::UniformList, ScrollState},
        tint::Tint,
    },
    BoundsClip, Image, TuiContext, Ui, WakeHandle,
};
use comically_core::{
    comic_archive, image_processor, ComicConfig, ImageFormat, OutputFormat, PngCompression,
    SplitStrategy,
};
use device_selector::DEVICE_PRESETS;
use help::KEYBINDINGS;
use image::DynamicImage;
use rand::Rng;
use std::{
    path::{Path, PathBuf},
    sync::mpsc,
    thread,
    time::Duration,
};

pub struct ConfigState {
    pub files: Vec<(MangaFile, bool)>,
    pub selected: usize,
    pub config: ComicConfig,
    preview: PreviewState,
    selected_field: Option<Field>,
    pub modal: Option<Modal>,
    file_scroll: ScrollState,
    settings_scroll: ScrollState,
    preview_tx: mpsc::Sender<PreviewRequest>,
    // anchor of the vim style visual range, the cursor is the other end
    visual: Option<usize>,
}

pub struct MangaFile {
    pub archive_path: PathBuf,
    pub name: String,
    failed: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Field {
    Quality,
    Brightness,
    Gamma,
}

#[derive(Clone, Copy, PartialEq)]
enum ModalKind {
    Help,
    Devices,
    Setting(usize),
}

pub struct Modal {
    kind: ModalKind,
    selected: usize,
    scroll: ScrollState,
}

const SETTINGS: [(&str, char, &[&str]); 6] = [
    (
        "reading direction",
        'm',
        &["left to right", "right to left"],
    ),
    (
        "spread splitter",
        's',
        &["none", "split", "rotate", "split & rotate"],
    ),
    ("auto crop", 'c', &["no", "yes"]),
    ("output format", 'f', &["AZW3/MOBI", "EPUB", "CBZ"]),
    ("margin color", 'o', &["none", "black", "white"]),
    ("image format", 'i', &["JPEG", "PNG", "WebP"]),
];

#[derive(Default)]
struct PreviewState {
    loading: bool,
    generation: u64,
    requested: Option<(usize, ComicConfig, usize)>,
    loaded: Option<LoadedPreview>,
    error: Option<String>,
}

struct LoadedPreview {
    file: usize,
    page: usize,
    total_pages: usize,
    image: ImageHandle,
}

pub struct PreviewEvent {
    generation: u64,
    file: usize,
    path: PathBuf,
    result: Result<PreviewData, String>,
}

struct PreviewData {
    page: usize,
    total_pages: usize,
    image: ImageData,
}

struct PreviewRequest {
    generation: u64,
    file: usize,
    path: PathBuf,
    config: ComicConfig,
    page: usize,
}

impl ConfigState {
    pub fn new(
        input_dir: &Path,
        event_tx: mpsc::Sender<Event>,
        wake: WakeHandle,
    ) -> anyhow::Result<Self> {
        let (preview_tx, requests) = mpsc::channel::<PreviewRequest>();
        thread::spawn(move || {
            while let Ok(mut request) = requests.recv() {
                while let Ok(newer) = requests.recv_timeout(Duration::from_millis(200)) {
                    request = newer;
                }
                let result = load_preview(&request.path, &request.config, request.page)
                    .map(|(image, page, total_pages)| {
                        let pixels = image.into_rgb8();
                        let (width, height) = pixels.dimensions();
                        PreviewData {
                            page,
                            total_pages,
                            image: ImageData::new(
                                ImagePixels::Owned(pixels.into_raw().into_boxed_slice()),
                                PixelFormat::Rgb8,
                                width,
                                height,
                            ),
                        }
                    })
                    .map_err(|error| error.to_string());
                if event_tx
                    .send(Event::Preview(PreviewEvent {
                        generation: request.generation,
                        file: request.file,
                        path: request.path,
                        result,
                    }))
                    .is_err()
                {
                    break;
                }
                wake.wake();
            }
        });
        let mut state = Self {
            files: Vec::new(),
            selected: 0,
            config: settings::load().unwrap_or_default(),
            preview: PreviewState::default(),
            selected_field: None,
            modal: None,
            file_scroll: ScrollState::new(),
            settings_scroll: ScrollState::new(),
            preview_tx,
            visual: None,
        };
        state.refresh(input_dir)?;
        Ok(state)
    }

    pub fn show(&mut self, ui: Ui<'_>) -> bool {
        let blocked = self.modal.is_some();
        let count = self.files.iter().filter(|(_, selected)| *selected).count();
        let mut start = false;
        let mut main = ui.layout(flex::row().align(Align::Stretch));
        {
            let mut files = main
                .child()
                .item(flex::item().width(Sizing::grow()))
                .layout(flex::column().align(Align::Stretch));
            files.insert(panel("files"));
            files.insert(Pad::new(1));
            // vim style mode badge so visual mode reads at a glance
            let (badge, color, amount, hint) = match self.visual {
                Some(anchor) => (
                    " VISUAL ",
                    Color::CYAN,
                    format!(" {} in range", anchor.abs_diff(self.selected) + 1),
                    "  space toggle  esc cancel",
                ),
                None => (
                    " FILES ",
                    Color::YELLOW,
                    format!(" {count}/{} selected", self.files.len()),
                    "",
                ),
            };
            let spans = [
                Span::new(badge)
                    .color(Color::BLACK)
                    .background(color)
                    .attributes(TextAttributes::BOLD),
                Span::new(&amount).color(color),
                Span::new(hint).attributes(TextAttributes::DIM),
            ];
            files
                .child()
                .insert(Text::rich(&spans).options(TextOptions::new().max_lines(1)));
            if self.files.is_empty() {
                files
                    .child()
                    .insert(Text::new("no comics found\n[r] refresh folder"));
            }
            files
                .child()
                .item(flex::item().grow())
                .id(Id::new("file list"))
                .build(
                    UniformList::new(&mut self.file_scroll, 0..self.files.len())
                        .clip(BoundsClip)
                        .id(|_, index, _| Id::new(("file", index)))
                        .build_scrollbar(
                            |mut ui: Ui<'_>, index| {
                                let press = ui.interact(interact::press());
                                // in visual mode a click extends the range instead of toggling
                                if !blocked && press.clicked {
                                    self.selected = index;
                                    self.selected_field = None;
                                    if self.visual.is_none() {
                                        self.files[index].1 = !self.files[index].1;
                                    }
                                }
                                let (file, checked) = &self.files[index];
                                let selected = index == self.selected;
                                if selected {
                                    ui.insert(SelectedRow);
                                } else if self.visual.is_some_and(|anchor| {
                                    (anchor.min(self.selected)..=anchor.max(self.selected))
                                        .contains(&index)
                                }) {
                                    ui.insert(Block::new().background(Color::DARK_GRAY));
                                }
                                let color = if file.failed {
                                    Color::RED
                                } else {
                                    Color::Reset
                                };
                                let spans = [
                                    Span::new(if *checked { "[✓] " } else { "[ ] " }),
                                    Span::new(if file.failed { "✗ " } else { "" }).color(color),
                                    Span::new(&file.name).color(color),
                                ];
                                ui.insert(Text::rich(&spans).attributes(if selected {
                                    TextAttributes::INVERSE
                                } else {
                                    TextAttributes::NONE
                                }));
                            },
                            |mut ui: Ui<'_>| {
                                ui.insert(Block::new().background(Color::Reset));
                            },
                            |mut ui: Ui<'_>, _| {
                                ui.insert(Block::new().background(Color::DARK_GRAY));
                            },
                        ),
                );
        }
        let mut settings_scroll = std::mem::take(&mut self.settings_scroll);
        main.child()
            .item(flex::item().width(Sizing::grow()))
            .build(|ui: Ui<'_>| {
                let mut settings = ui.layout(flex::column().align(Align::Stretch));
                settings.insert(panel("settings"));
                settings.insert(Pad::new(1));
                settings.child().item(flex::item().grow()).build(
                    ScrollArea::new(&mut settings_scroll)
                        .clip(BoundsClip)
                        .build(|ui: Ui<'_>| {
                            let mut column = ui.layout(flex::column().gap(1).align(Align::Stretch));
                            for row in 0..3 {
                                let mut controls = column
                                    .child()
                                    .item(flex::item().height(Sizing::fixed(4)))
                                    .layout(flex::row().gap(1).align(Align::Stretch));
                                for index in row * 2..row * 2 + 2 {
                                    let (label, key, options) = SETTINGS[index];
                                    if key == 'i' && self.config.output_format == OutputFormat::Mobi
                                    {
                                        continue;
                                    }
                                    let _ = controls.area(Id::new(("setting", key)));
                                    let value = options[self.setting_selection(index)];
                                    if controls
                                        .child()
                                        .id(Id::new(("setting", key)))
                                        .item(flex::item().width(Sizing::grow()))
                                        .build(|ui: Ui<'_>| {
                                            control(
                                                ui,
                                                label,
                                                key,
                                                value,
                                                self.modal.as_ref().is_some_and(|modal| {
                                                    modal.kind == ModalKind::Setting(index)
                                                }),
                                            )
                                        })
                                        && !blocked
                                    {
                                        self.handle_key(Key::Character(key), false);
                                    }
                                }
                            }
                            {
                                let mut row = column
                                    .child()
                                    .item(flex::item().height(Sizing::fixed(4)))
                                    .layout(flex::row().gap(1).align(Align::Stretch));
                                for field in [Field::Quality, Field::Brightness, Field::Gamma] {
                                    let selected = self.selected_field == Some(field);
                                    let delta = row
                                        .child()
                                        .item(flex::item().width(Sizing::grow()))
                                        .build(|ui: Ui<'_>| match field {
                                            Field::Quality => match self.config.image_format {
                                                ImageFormat::Jpeg { quality }
                                                | ImageFormat::WebP { quality } => adjuster(
                                                    ui,
                                                    "quality",
                                                    'u',
                                                    format_args!("{quality}"),
                                                    selected,
                                                ),
                                                ImageFormat::Png { compression } => adjuster(
                                                    ui,
                                                    "compression",
                                                    'u',
                                                    format_args!("{compression:?}"),
                                                    selected,
                                                ),
                                            },
                                            Field::Brightness => adjuster(
                                                ui,
                                                "brightness",
                                                'b',
                                                format_args!("{}", self.config.brightness),
                                                selected,
                                            ),
                                            Field::Gamma => adjuster(
                                                ui,
                                                "gamma",
                                                'g',
                                                format_args!("{:.2}", self.config.gamma),
                                                selected,
                                            ),
                                        });
                                    if !blocked && delta != 0 {
                                        self.selected_field = Some(field);
                                        self.adjust(field, delta > 0, false);
                                    }
                                }
                            }
                            if column
                                .child()
                                .id(Id::new("device button"))
                                .build(|ui: Ui<'_>| {
                                    control(
                                        ui,
                                        "device",
                                        'd',
                                        format_args!(
                                            "{} ({}×{})",
                                            self.config.device.name,
                                            self.config.device.dimensions.0,
                                            self.config.device.dimensions.1
                                        ),
                                        self.modal
                                            .as_ref()
                                            .is_some_and(|modal| modal.kind == ModalKind::Devices),
                                    )
                                })
                                && !blocked
                            {
                                self.handle_key(Key::Character('d'), false);
                            }
                        }),
                );
                if settings
                    .child()
                    .id(Id::new("start button"))
                    .item(flex::item().height(Sizing::fixed(3)))
                    .build(|ui: Ui<'_>| {
                        button(
                            ui,
                            format_args!(
                                "▶ process {count} comic{} [enter]",
                                if count == 1 { "" } else { "s" }
                            ),
                            count > 0,
                            Color::GREEN,
                        )
                    })
                    && !blocked
                {
                    start = true;
                }
            });
        self.settings_scroll = settings_scroll;
        {
            let mut preview = main
                .child()
                .item(flex::item().width(Sizing::grow()))
                .layout(flex::column().gap(1).align(Align::Stretch));
            preview.insert(panel("preview"));
            preview.insert(Pad::new(1));
            if let Some(loaded) = &self.preview.loaded {
                // page badge mirrors the files header
                let page = format!(" {}/{} ", loaded.page + 1, loaded.total_pages);
                let spans = [
                    Span::new(&page)
                        .color(Color::BLACK)
                        .background(Color::CYAN)
                        .attributes(TextAttributes::BOLD),
                    Span::new(" "),
                    Span::new(&self.files[loaded.file].0.name).attributes(TextAttributes::BOLD),
                ];
                preview
                    .child()
                    .insert(Text::rich(&spans).options(TextOptions::new().max_lines(1)));
            }
            preview
                .child()
                .item(flex::item().grow())
                .build(|mut ui: Ui<'_>| {
                    if self.preview.loading
                        && self.preview.loaded.as_ref().is_none_or(|loaded| {
                            loaded.file != self.selected
                                || self
                                    .preview
                                    .requested
                                    .as_ref()
                                    .is_some_and(|(_, _, page)| *page != loaded.page)
                        })
                    {
                        let phase = ui.animate_loop(
                            Id::new("preview loading"),
                            Tween::new(Duration::from_millis(1400), Easing::LINEAR),
                        );
                        let spans = std::array::from_fn::<_, 10, _>(|index| {
                            if index == 9 {
                                Span::new("\n\nloading preview").attributes(TextAttributes::DIM)
                            } else {
                                let level = ((phase * std::f32::consts::TAU - index as f32 * 0.55)
                                    .sin()
                                    * 3.5
                                    + 3.5)
                                    .round() as usize;
                                Span::new(["▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"][level])
                                    .color(Color::CYAN)
                            }
                        });
                        ui.insert(
                            Text::rich(&spans).options(
                                TextOptions::new()
                                    .horizontal_align(HorizontalAlign::Center)
                                    .vertical_align(VerticalAlign::Center),
                            ),
                        );
                    } else if let Some(error) = &self.preview.error {
                        ui.insert(
                            Text::new(error)
                                .color(Color::YELLOW)
                                .options(TextOptions::new().wrap(TextWrap::Word)),
                        );
                    } else if !matches!(
                        self.modal.as_ref().map(|modal| modal.kind),
                        Some(ModalKind::Help | ModalKind::Devices)
                    ) {
                        if let Some(loaded) = &self.preview.loaded {
                            ui.insert(Image::new(&loaded.image).fit(ImageFit::Contain));
                        }
                    }
                });
            let mut navigation = preview
                .child()
                .item(flex::item().height(Sizing::fixed(3)))
                .layout(flex::row().gap(1).align(Align::Stretch));
            let total_pages = self
                .preview
                .loaded
                .as_ref()
                .filter(|loaded| loaded.file == self.selected)
                .map_or(0, |loaded| loaded.total_pages);
            for (label, direction) in [("◀ prev", -1), ("random", 0), ("next ▶", 1)] {
                if navigation
                    .child()
                    .item(flex::item().width(Sizing::grow()))
                    .build(|ui: Ui<'_>| button(ui, label, total_pages > 0, Color::CYAN))
                    && !blocked
                {
                    let page = self
                        .preview
                        .requested
                        .as_ref()
                        .filter(|(file, _, _)| *file == self.selected)
                        .map(|(_, _, page)| *page)
                        .unwrap_or(0);
                    self.request_preview(
                        self.selected,
                        match direction {
                            -1 => page.saturating_sub(1),
                            1 => page.saturating_add(1).min(total_pages - 1),
                            _ => rand::rng().random_range(0..total_pages),
                        },
                    );
                }
            }
        }
        if let Some(mut modal) = self.modal.take() {
            let screen = main.screen().size();
            let (title, count) = match modal.kind {
                ModalKind::Help => ("help [h/esc]", KEYBINDINGS.len()),
                ModalKind::Devices => ("select device [esc]", DEVICE_PRESETS.len()),
                ModalKind::Setting(index) => ("", SETTINGS[index].2.len()),
            };
            let dropdown = matches!(modal.kind, ModalKind::Setting(_));
            let (x, y, width, height) = if let ModalKind::Setting(index) = modal.kind {
                let area = main
                    .area(Id::new(("setting", SETTINGS[index].1)))
                    .unwrap_or_default();
                let width = (SETTINGS[index]
                    .2
                    .iter()
                    .map(|option| option.len())
                    .max()
                    .unwrap_or(0) as i32
                    + 6)
                .max(area.width)
                .min(screen.width);
                let height = (count as i32 + 2).min(screen.height);
                let x = area.x.clamp(0, (screen.width - width).max(0));
                let y = if area.y + area.height + height <= screen.height {
                    area.y + area.height
                } else {
                    (area.y - height).max(0).min(screen.height - height)
                };
                (x, y, width, height)
            } else {
                let width = (screen.width - 4).clamp(0, 96);
                let height = (screen.height - 4).clamp(0, 28);
                (
                    (screen.width - width) / 2,
                    (screen.height - height) / 2,
                    width,
                    height,
                )
            };
            let mut overlay = main
                .child()
                .id(Id::new("modal backdrop"))
                .parent(blit::NodeTarget::Root)
                .z_index(1)
                .place(
                    blit::NodeTarget::Root,
                    absolute::place()
                        .width(absolute::Sizing::full())
                        .height(absolute::Sizing::full()),
                )
                .layout(());
            let mut close = overlay.interact(interact::press()).clicked;
            overlay.interact(interact::scroll());
            if !dropdown {
                overlay.insert(Tint::new([0, 0, 0], 150));
            }
            let mut popup = overlay
                .child()
                .id(Id::new("modal popup"))
                .place(
                    blit::NodeTarget::Parent,
                    absolute::place()
                        .x(x)
                        .y(y)
                        .width(absolute::Sizing::fixed(width))
                        .height(absolute::Sizing::fixed(height)),
                )
                .layout(
                    flex::column()
                        .gap(if dropdown { 0 } else { 1 })
                        .align(Align::Stretch),
                );
            if dropdown {
                popup.insert(
                    Block::new()
                        .background(Color::Reset)
                        .border(Border::new(Color::Reset).style(BorderStyle::Rounded)),
                );
            } else {
                popup.insert(panel(title));
            }
            popup.insert(Pad::new(1));
            let mut content = popup
                .child()
                .item(flex::item().grow())
                .layout(flex::row().gap(1).align(Align::Stretch));
            let mut confirm = false;
            content
                .child()
                .item(flex::item().width(Sizing::grow()))
                .id(Id::new("modal list"))
                .build(
                    UniformList::new(&mut modal.scroll, 0..count)
                        .clip(BoundsClip)
                        .id(|_, index, _| Id::new(("modal row", index)))
                        .build(|mut ui: Ui<'_>, index| {
                            let press = ui.interact(interact::press());
                            if press.clicked {
                                modal.selected = index;
                                confirm = dropdown;
                            }
                            let selected = modal.selected == index;
                            if selected && !dropdown {
                                ui.insert(SelectedRow);
                            }
                            let attributes = if selected {
                                TextAttributes::INVERSE
                            } else {
                                TextAttributes::NONE
                            };
                            match modal.kind {
                                ModalKind::Help => {
                                    let binding = &KEYBINDINGS[index];
                                    ui.insert(
                                        Text::new(format_args!(
                                            "{:<12} {}",
                                            binding.key, binding.action
                                        ))
                                        .attributes(attributes),
                                    );
                                }
                                ModalKind::Devices => {
                                    let device = &DEVICE_PRESETS[index];
                                    ui.insert(
                                        Text::new(format_args!(
                                            "{:<20} {:>4}×{:<4} {}",
                                            device.name,
                                            device.dimensions.0,
                                            device.dimensions.1,
                                            if *device == self.config.device {
                                                "✓"
                                            } else {
                                                ""
                                            }
                                        ))
                                        .attributes(attributes),
                                    );
                                }
                                ModalKind::Setting(setting) => {
                                    if selected {
                                        ui.insert(Block::new().background(Color::CYAN));
                                    } else if press.hovered {
                                        ui.insert(Tint::new([255; 3], 24));
                                    }
                                    ui.insert(
                                        Text::new(format_args!(
                                            " {} {} ",
                                            if self.setting_selection(setting) == index {
                                                "●"
                                            } else {
                                                " "
                                            },
                                            SETTINGS[setting].2[index],
                                        ))
                                        .color(if selected { Color::BLACK } else { Color::Reset })
                                        .options(TextOptions::new().max_lines(1)),
                                    );
                                }
                            }
                        }),
                );
            if modal.kind == ModalKind::Help {
                content
                    .child()
                    .item(flex::item().width(Sizing::grow()))
                    .insert(
                        Text::new(KEYBINDINGS[modal.selected].docs)
                            .options(TextOptions::new().wrap(TextWrap::Word)),
                    );
            }
            drop(content);
            if !dropdown {
                let mut buttons = popup
                    .child()
                    .item(flex::item().height(Sizing::fixed(3)))
                    .layout(flex::row().gap(1).align(Align::Stretch));
                confirm = modal.kind == ModalKind::Devices
                    && buttons
                        .child()
                        .item(flex::item().width(Sizing::grow()))
                        .build(|ui: Ui<'_>| button(ui, "confirm [enter]", true, Color::CYAN));
                close |= buttons
                    .child()
                    .item(flex::item().width(Sizing::grow()))
                    .build(|ui: Ui<'_>| button(ui, "close [esc]", true, Color::CYAN));
            }
            drop(popup);
            drop(overlay);
            if confirm {
                match modal.kind {
                    ModalKind::Devices => {
                        self.config.device = DEVICE_PRESETS[modal.selected].clone()
                    }
                    ModalKind::Setting(index) => self.apply_setting(index, modal.selected),
                    ModalKind::Help => {}
                }
            }
            if !confirm && !close {
                self.modal = Some(modal);
            }
        }
        let requested = self.preview.requested.as_ref();
        if self.modal.is_none()
            && self.files.get(self.selected).is_some()
            && requested
                .is_none_or(|(file, config, _)| *file != self.selected || config != &self.config)
        {
            let page = requested
                .filter(|(file, _, _)| *file == self.selected)
                .map_or(0, |(_, _, page)| *page);
            self.request_preview(self.selected, page);
        }
        start
    }

    pub fn handle_key(&mut self, key: Key, shift: bool) -> bool {
        if let Some(mut modal) = self.modal.take() {
            let count = match modal.kind {
                ModalKind::Help => KEYBINDINGS.len(),
                ModalKind::Devices => DEVICE_PRESETS.len(),
                ModalKind::Setting(index) => SETTINGS[index].2.len(),
            };
            match key {
                Key::Escape => return false,
                Key::Character('h') if modal.kind == ModalKind::Help => return false,
                Key::Character('d') if modal.kind == ModalKind::Devices => return false,
                Key::Enter if modal.kind == ModalKind::Devices => {
                    self.config.device = DEVICE_PRESETS[modal.selected].clone();
                    return false;
                }
                Key::Enter if matches!(modal.kind, ModalKind::Setting(_)) => {
                    if let ModalKind::Setting(index) = modal.kind {
                        self.apply_setting(index, modal.selected);
                    }
                    return false;
                }
                Key::ArrowUp | Key::Character('k') => {
                    modal.selected = if modal.kind == ModalKind::Help {
                        (modal.selected + count - 1) % count
                    } else {
                        modal.selected.saturating_sub(1)
                    };
                    modal.scroll.scroll_to_widget(
                        Id::new(("modal row", modal.selected)),
                        Animation::default(),
                        AnimationOptions::default(),
                    );
                }
                Key::ArrowDown | Key::Character('j') => {
                    modal.selected = if modal.kind == ModalKind::Help {
                        (modal.selected + 1) % count
                    } else {
                        (modal.selected + 1).min(count - 1)
                    };
                    modal.scroll.scroll_to_widget(
                        Id::new(("modal row", modal.selected)),
                        Animation::default(),
                        AnimationOptions::default(),
                    );
                }
                _ => {}
            }
            self.modal = Some(modal);
            return false;
        }
        match key {
            Key::Enter => return self.files.iter().any(|(_, checked)| *checked),
            Key::Escape if self.visual.is_some() => self.visual = None,
            Key::Escape => self.selected_field = None,
            Key::Character('v') => {
                self.visual = match self.visual {
                    None if !self.files.is_empty() => Some(self.selected),
                    _ => None,
                }
            }
            Key::Character(' ') if self.visual.is_some() => {
                let anchor = self.visual.take().unwrap_or(self.selected);
                let range = &mut self.files[anchor.min(self.selected)..=anchor.max(self.selected)];
                let checked = !range.iter().all(|(_, checked)| *checked);
                for file in range {
                    file.1 = checked;
                }
            }
            Key::ArrowUp | Key::Character('k') => self.selected = self.selected.saturating_sub(1),
            Key::ArrowDown | Key::Character('j') => {
                self.selected = (self.selected + 1).min(self.files.len().saturating_sub(1))
            }
            Key::Character(' ') => {
                if let Some((_, checked)) = self.files.get_mut(self.selected) {
                    *checked = !*checked;
                }
            }
            Key::Character('a') => {
                let checked = !self.files.iter().all(|(_, checked)| *checked);
                for file in &mut self.files {
                    file.1 = checked;
                }
            }
            Key::Character(character @ ('m' | 's' | 'c' | 'f' | 'i' | 'o')) => {
                if character == 'i' && self.config.output_format == OutputFormat::Mobi {
                    return false;
                }
                let index = SETTINGS
                    .iter()
                    .position(|(_, key, _)| *key == character)
                    .unwrap();
                self.modal = Some(Modal {
                    kind: ModalKind::Setting(index),
                    selected: self.setting_selection(index),
                    scroll: ScrollState::new(),
                });
            }
            Key::Character('u') => self.selected_field = Some(Field::Quality),
            Key::Character('b') => self.selected_field = Some(Field::Brightness),
            Key::Character('g') => self.selected_field = Some(Field::Gamma),
            Key::ArrowLeft | Key::ArrowRight => {
                if let Some(field) = self.selected_field {
                    self.adjust(field, key == Key::ArrowRight, shift);
                }
            }
            Key::Character('h') | Key::Character('d') => {
                let kind = if key == Key::Character('h') {
                    ModalKind::Help
                } else {
                    ModalKind::Devices
                };
                let selected = if kind == ModalKind::Devices {
                    DEVICE_PRESETS
                        .iter()
                        .position(|device| *device == self.config.device)
                        .unwrap_or(0)
                } else {
                    0
                };
                let mut scroll = ScrollState::new();
                scroll.scroll_to_widget(
                    Id::new(("modal row", selected)),
                    Animation::default(),
                    AnimationOptions::default(),
                );
                self.modal = Some(Modal {
                    kind,
                    selected,
                    scroll,
                });
            }
            _ => {}
        }
        if matches!(
            key,
            Key::ArrowUp | Key::ArrowDown | Key::Character('j' | 'k')
        ) {
            self.file_scroll.scroll_to_widget(
                Id::new(("file", self.selected)),
                Animation::default(),
                AnimationOptions::default(),
            );
        }
        false
    }

    pub fn refresh(&mut self, input_dir: &Path) -> anyhow::Result<()> {
        let mut files = Vec::new();
        for entry in std::fs::read_dir(input_dir)
            .with_context(|| format!("cannot read {}", input_dir.display()))?
        {
            let path = entry?.path();
            if path.is_file()
                && path
                    .extension()
                    .and_then(|extension| extension.to_str())
                    .is_some_and(|extension| {
                        ["cbz", "cbr", "zip", "rar"]
                            .iter()
                            .any(|supported| extension.eq_ignore_ascii_case(supported))
                    })
            {
                let previous = self
                    .files
                    .iter()
                    .find(|(file, _)| file.archive_path == path);
                let checked = previous.is_none_or(|(_, checked)| *checked);
                files.push((
                    MangaFile {
                        name: path
                            .file_stem()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned(),
                        failed: previous.is_some_and(|(file, _)| file.failed),
                        archive_path: path,
                    },
                    checked,
                ));
            }
        }
        files.sort_by(|(a, _), (b, _)| a.name.cmp(&b.name));
        self.selected = self
            .files
            .get(self.selected)
            .and_then(|(selected, _)| {
                files
                    .iter()
                    .position(|(file, _)| file.archive_path == selected.archive_path)
            })
            .unwrap_or(0);
        self.files = files;
        self.visual = None;
        self.preview.generation += 1;
        self.preview.loaded = None;
        self.preview.loading = false;
        self.preview.error = None;
        self.request_preview(self.selected, 0);
        Ok(())
    }

    fn setting_selection(&self, setting: usize) -> usize {
        match setting {
            0 => usize::from(self.config.right_to_left),
            1 => match self.config.split {
                SplitStrategy::None => 0,
                SplitStrategy::Split => 1,
                SplitStrategy::Rotate => 2,
                SplitStrategy::RotateAndSplit => 3,
            },
            2 => usize::from(self.config.auto_crop),
            3 => match self.config.output_format {
                OutputFormat::Mobi => 0,
                OutputFormat::Epub => 1,
                OutputFormat::Cbz => 2,
            },
            4 => match self.config.margin_color {
                None => 0,
                Some(0) => 1,
                Some(_) => 2,
            },
            _ => match self.config.image_format {
                ImageFormat::Jpeg { .. } => 0,
                ImageFormat::Png { .. } => 1,
                ImageFormat::WebP { .. } => 2,
            },
        }
    }

    fn apply_setting(&mut self, setting: usize, selected: usize) {
        if self.setting_selection(setting) == selected {
            return;
        }
        let quality = match self.config.image_format {
            ImageFormat::Jpeg { quality } | ImageFormat::WebP { quality } => quality,
            ImageFormat::Png { .. } => 85,
        };
        match setting {
            0 => self.config.right_to_left = selected == 1,
            1 => {
                self.config.split = [
                    SplitStrategy::None,
                    SplitStrategy::Split,
                    SplitStrategy::Rotate,
                    SplitStrategy::RotateAndSplit,
                ][selected]
            }
            2 => self.config.auto_crop = selected == 1,
            3 => {
                self.config.output_format =
                    [OutputFormat::Mobi, OutputFormat::Epub, OutputFormat::Cbz][selected];
                if self.config.output_format == OutputFormat::Mobi {
                    self.config.image_format = ImageFormat::Jpeg { quality };
                }
            }
            4 => self.config.margin_color = [None, Some(0), Some(255)][selected],
            _ => {
                self.config.image_format = match selected {
                    0 => ImageFormat::Jpeg { quality },
                    1 => ImageFormat::Png {
                        compression: PngCompression::Default,
                    },
                    _ => ImageFormat::WebP { quality },
                }
            }
        }
    }

    fn adjust(&mut self, field: Field, increase: bool, fine: bool) {
        match field {
            Field::Quality => self.config.image_format.adjust_quality(increase, fine),
            Field::Brightness => {
                self.config.brightness = (self.config.brightness
                    + if increase {
                        if fine {
                            1
                        } else {
                            5
                        }
                    } else if fine {
                        -1
                    } else {
                        -5
                    })
                .clamp(-100, 100);
            }
            Field::Gamma => {
                let step = if fine { 0.05 } else { 0.1 };
                self.config.gamma =
                    (self.config.gamma + if increase { step } else { -step }).clamp(0.1, 3.0);
            }
        }
    }

    fn request_preview(&mut self, index: usize, page: usize) {
        if let Some((file, _)) = self.files.get(index) {
            self.preview.generation += 1;
            self.preview.loading = true;
            self.preview.error = None;
            self.preview.requested = Some((index, self.config.clone(), page));
            let _ = self.preview_tx.send(PreviewRequest {
                generation: self.preview.generation,
                file: index,
                path: file.archive_path.clone(),
                config: self.config.clone(),
                page,
            });
        }
    }

    pub fn handle_preview(&mut self, event: PreviewEvent, context: &mut TuiContext) {
        // stale results still describe their file, matched by path since refresh reorders
        if let Some((file, _)) = self
            .files
            .iter_mut()
            .find(|(file, _)| file.archive_path == event.path)
        {
            file.failed = event.result.is_err();
        }
        if event.generation != self.preview.generation {
            return;
        }
        self.preview.loading = false;
        match event.result {
            Ok(data) => {
                if let Some((_, _, page)) = &mut self.preview.requested {
                    *page = data.page;
                }
                self.preview.loaded = Some(LoadedPreview {
                    file: event.file,
                    page: data.page,
                    total_pages: data.total_pages,
                    image: context.renderer.create_image(data.image),
                })
            }
            Err(error) => self.preview.error = Some(error),
        }
    }
}

fn load_preview(
    path: &PathBuf,
    config: &ComicConfig,
    page: usize,
) -> anyhow::Result<(DynamicImage, usize, usize)> {
    let mut images: Vec<_> = comic_archive::unarchive_comic_iter(path)?
        .filter_map(Result::ok)
        .collect();
    images.sort_by(|a, b| a.file_stem().cmp(b.file_stem()));
    anyhow::ensure!(!images.is_empty(), "no images in archive");
    let total = images.len();
    let index = page.min(total - 1);
    let image = image::load_from_memory(&images.swap_remove(index).data)?;
    let processed = image_processor::process_image(image, config)
        .into_iter()
        .next()
        .ok_or_else(|| anyhow::anyhow!("no processed images"))?;
    let mut compressed = Vec::new();
    let quality = match config.image_format {
        ImageFormat::Jpeg { quality } | ImageFormat::WebP { quality } => quality,
        _ => 85,
    };
    image_processor::compress_to_jpeg(&processed, &mut compressed, quality)?;
    Ok((image::load_from_memory(&compressed)?, index, total))
}
