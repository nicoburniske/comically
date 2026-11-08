use std::{path::PathBuf, sync::mpsc, time::Duration};

use blit::{Frame, FrameInfo, Input, Key, KeyInput, Modifiers, MouseButton, PhysicalPoint, Size};
use blit_tui::{RendererConfig, TuiContext, TuiRenderer};

use super::*;
use comically_core::ComicConfig;

struct Harness {
    app: App,
    context: TuiContext,
    frame: Frame<TuiContext>,
    size: Size<i32>,
}

impl Harness {
    fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        let mut config = ConfigState::new(Vec::new(), tx.clone());
        config.config = ComicConfig::default();
        config.files = ["one", "two"]
            .map(|name| {
                (
                    MangaFile {
                        archive_path: PathBuf::from(format!("{name}.cbz")),
                        name: name.into(),
                    },
                    true,
                )
            })
            .into();
        let app = App {
            state: AppState::Config(config),
            splash: None,
            output_dir: PathBuf::from("output"),
            tx,
            rx,
        };
        let context = TuiContext::new(TuiRenderer::new(
            RendererConfig::new().columns(160).rows(40),
        ));
        let mut harness = Self {
            app,
            context,
            frame: Frame::default(),
            size: Size::new(160, 40),
        };
        harness.step(Input::None);
        harness.step(Input::None);
        harness
    }

    fn step(&mut self, input: Input<i32>) {
        self.frame.build(
            &mut self.context,
            FrameInfo::new(self.size),
            Duration::ZERO,
            input,
            |ui: Ui<'_>| self.app.show(ui),
        );
        self.frame.layout(&mut self.context);
        self.context.begin_paint();
        self.frame.paint(&mut self.context);
        self.context.finish_paint();
    }

    fn config(&mut self) -> &mut ConfigState {
        match &mut self.app.state {
            AppState::Config(state) => state,
            _ => panic!("expected configuration"),
        }
    }

    fn click(&mut self, position: PhysicalPoint) {
        self.step(Input::MouseDown {
            position,
            button: MouseButton::Primary,
            modifiers: Modifiers::NONE,
        });
        self.step(Input::MouseUp {
            position,
            button: MouseButton::Primary,
            modifiers: Modifiers::NONE,
            leave: false,
        });
    }
}

#[test]
fn keyboard_settings_and_modal_keys_stay_scoped() {
    let mut ui = Harness::new();
    ui.step(Input::Text('m'));
    assert!(ui.config().config.right_to_left);
    ui.step(Input::Key(KeyInput::new(Key::ArrowUp)));
    ui.step(Input::Key(KeyInput::new(Key::Enter)));
    assert!(!ui.config().config.right_to_left);
    ui.step(Input::Text('b'));
    ui.step(Input::Key(KeyInput {
        modifiers: Modifiers::SHIFT,
        ..KeyInput::new(Key::ArrowRight)
    }));
    assert_eq!(ui.config().config.brightness, -9);
    ui.step(Input::Text('h'));
    ui.step(Input::Text('m'));
    ui.step(Input::Key(KeyInput::new(Key::Enter)));
    assert!(!ui.config().config.right_to_left);
    assert!(ui.context.renderer().plain_text().contains("help [h/esc]"));
    ui.step(Input::Key(KeyInput::new(Key::Escape)));
    ui.step(Input::Text('d'));
    ui.step(Input::Key(KeyInput::new(Key::ArrowDown)));
    ui.step(Input::Key(KeyInput::new(Key::Enter)));
    assert_eq!(ui.config().config.device.name, "Kindle PW 12");
}

#[test]
fn clicks_activate_once_and_modals_block_background_controls() {
    let mut ui = Harness::new();
    let area = ui.frame.area(Id::new(("setting", 'm'))).unwrap();
    let position = PhysicalPoint::new(area.x + area.width / 2, area.y + 2);
    ui.click(position);
    assert!(ui.config().config.right_to_left);
    ui.step(Input::None);
    let option = ui.frame.area(Id::new(("modal row", 0))).unwrap();
    assert_eq!(option.y, area.y + area.height + 1);
    ui.click(PhysicalPoint::new(option.x, option.y));
    assert!(!ui.config().config.right_to_left);
    ui.step(Input::None);
    ui.click(position);
    ui.step(Input::None);
    ui.click(PhysicalPoint::new(2, 5));
    assert!(ui.config().files[0].1);
    ui.step(Input::Text('b'));
    ui.step(Input::Key(KeyInput::new(Key::ArrowRight)));
    assert_eq!(ui.config().config.brightness, -5);
    ui.step(Input::Text('h'));
    ui.step(Input::None);
    ui.click(position);
    assert!(!ui.config().config.right_to_left);
    ui.step(Input::Key(KeyInput::new(Key::Escape)));
    ui.step(Input::None);
    ui.click(position);
    ui.step(Input::None);
    let option = ui.frame.area(Id::new(("modal row", 1))).unwrap();
    ui.click(PhysicalPoint::new(option.x, option.y));
    assert!(ui.config().config.right_to_left);
}

#[test]
fn dropdowns_cancel_without_changes_and_keep_mobi_images_as_jpeg() {
    use comically_core::{ImageFormat, OutputFormat};

    let mut ui = Harness::new();
    ui.step(Input::Text('f'));
    ui.step(Input::Key(KeyInput::new(Key::ArrowDown)));
    ui.step(Input::Key(KeyInput::new(Key::Escape)));
    assert_eq!(ui.config().config.output_format, OutputFormat::Mobi);
    ui.step(Input::Text('f'));
    ui.step(Input::Key(KeyInput::new(Key::ArrowDown)));
    ui.step(Input::Key(KeyInput::new(Key::Enter)));
    assert_eq!(ui.config().config.output_format, OutputFormat::Epub);
    ui.step(Input::Text('i'));
    ui.step(Input::Key(KeyInput::new(Key::ArrowDown)));
    ui.step(Input::Key(KeyInput::new(Key::Enter)));
    assert!(matches!(
        ui.config().config.image_format,
        ImageFormat::Png { .. }
    ));
    ui.step(Input::Text('f'));
    ui.step(Input::Key(KeyInput::new(Key::ArrowUp)));
    ui.step(Input::Key(KeyInput::new(Key::Enter)));
    assert!(matches!(
        ui.config().config.image_format,
        ImageFormat::Jpeg { .. }
    ));
    ui.step(Input::Text('i'));
    ui.step(Input::Text('b'));
    ui.step(Input::Key(KeyInput::new(Key::ArrowRight)));
    assert_eq!(ui.config().config.brightness, -5);
}

#[test]
fn help_backdrop_tints_the_footer() {
    use blit_tui::color::PaletteSlot;

    let mut ui = Harness::new();
    ui.context
        .renderer_mut()
        .set_palette_color(PaletteSlot::Foreground, [200; 3]);
    ui.context
        .renderer_mut()
        .set_palette_color(PaletteSlot::Background, [20; 3]);
    ui.step(Input::Text('h'));
    let output = std::str::from_utf8(ui.context.renderer().output()).unwrap();
    let footer = output
        .find("↑/↓/j/k:")
        .expect("the footer should be repainted by the tint");
    let style = output[..footer]
        .rsplit("\x1b[")
        .find_map(|sequence| {
            let (parameters, _) = sequence.split_once('m')?;
            parameters
                .chars()
                .all(|character| character.is_ascii_digit() || character == ';')
                .then_some(parameters)
        })
        .unwrap();
    assert!(style.contains("48;2;8;8;8"), "footer style {style}");
}

#[test]
fn screens_render_at_small_sizes_and_files_scroll_to_keyboard_selection() {
    let mut ui = Harness::new();
    ui.config().files.extend((2..100).map(|index| {
        (
            MangaFile {
                archive_path: PathBuf::from(format!("{index}.cbz")),
                name: format!("comic {index}"),
            },
            true,
        )
    }));
    for _ in 0..90 {
        ui.step(Input::Text('j'));
    }
    ui.step(Input::None);
    assert_eq!(ui.config().selected, 90);
    assert!(ui.context.renderer().plain_text().contains("comic 90"));
    for (width, height) in [(80, 24), (20, 8), (1, 1)] {
        ui.size = Size::new(width, height);
        ui.context.renderer_mut().resize(
            RendererConfig::new()
                .columns(width as u16)
                .rows(height as u16),
        );
        ui.step(Input::None);
        ui.step(Input::Text('h'));
        ui.step(Input::Key(KeyInput::new(Key::Escape)));
        ui.step(Input::Text('m'));
        let popup = ui.frame.area(Id::new("modal popup")).unwrap();
        assert!(popup.x >= 0 && popup.y >= 0);
        assert!(popup.x + popup.width <= width && popup.y + popup.height <= height);
        ui.step(Input::Key(KeyInput::new(Key::Escape)));
    }
}

#[test]
fn preview_worker_and_conversion_use_the_same_blit_event_loop() {
    use comically_core::{DevicePreset, OutputFormat, SplitStrategy};
    use std::{fs::File, io::Write};

    let directory = tempfile::tempdir().unwrap();
    let input = directory.path().join("book.cbz");
    let output = directory.path().join("output");
    std::fs::create_dir(&output).unwrap();
    let mut archive = zip::ZipWriter::new(File::create(&input).unwrap());
    for name in ["002.jpg", "001.jpg"] {
        archive
            .start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        archive
            .write_all(include_bytes!("../../assets/splash.jpg"))
            .unwrap();
    }
    archive.finish().unwrap();

    let mut ui = Harness::new();
    ui.config().files = vec![(
        MangaFile {
            archive_path: input.clone(),
            name: "book".into(),
        },
        true,
    )];
    ui.config().config = ComicConfig {
        device: DevicePreset {
            name: "test".into(),
            dimensions: (40, 60),
        },
        output_format: OutputFormat::Cbz,
        split: SplitStrategy::None,
        auto_crop: false,
        brightness: 0,
        gamma: 1.0,
        ..ComicConfig::default()
    };
    ui.step(Input::Text('p'));
    assert!(ui.config().preview.loading);
    let event = ui.app.rx.recv_timeout(Duration::from_secs(10)).unwrap();
    match event {
        Event::Preview(event) => {
            if let AppState::Config(state) = &mut ui.app.state {
                state.handle_preview(event, &mut ui.context);
            }
        }
        _ => panic!("expected a preview response"),
    }
    ui.step(Input::None);
    assert!(!ui.config().preview.loading);
    assert!(ui.context.renderer().plain_text().contains("page 1 of 2"));
    assert!(std::str::from_utf8(ui.context.renderer().output())
        .unwrap()
        .contains("\x1b_Ga=t,"));

    let mut config = ui.config().config.clone();
    for format in [OutputFormat::Cbz, OutputFormat::Mobi] {
        config.output_format = format;
        ui.app.state = AppState::Processing(ProgressState::new(format));
        process_files(
            vec![input.clone()],
            config.clone(),
            output.clone(),
            |event| {
                let _ = ui.app.tx.send(Event::Progress(event));
            },
        );
        ui.step(Input::None);
        ui.step(Input::None);
        assert!(matches!(&ui.app.state, AppState::Processing(state) if state.is_complete()));
        assert!(ui.context.renderer().plain_text().contains("1/1 complete"));
    }
    let archive = zip::ZipArchive::new(File::open(output.join("book.cbz")).unwrap()).unwrap();
    assert_eq!(archive.len(), 2);
    assert!(output.join("book.mobi").exists());
}
