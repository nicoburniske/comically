use blit::{Atom, AtomCx, Constraints, PhysicalRect, Size};
use blit_tui::{
    atom::{Border, BorderStyle},
    cell::Cell,
    color::Color,
    layout::{absolute, absolute::Anchor},
    text::{HorizontalAlign, TextOptions},
    widget::{Block, Text},
    Ui,
};
use imageproc::image::{self, GrayImage};
use std::{
    rc::Rc,
    time::{Duration, Instant},
};

pub struct SplashScreen {
    image: Rc<GrayImage>,
    start: Instant,
}

impl SplashScreen {
    pub fn new() -> anyhow::Result<Self> {
        let image =
            image::load_from_memory(include_bytes!(concat!(env!("OUT_DIR"), "/splash.jpg")))?
                .to_luma8();
        Ok(Self {
            image: Rc::new(image),
            start: Instant::now(),
        })
    }

    pub fn is_complete(&self) -> bool {
        self.start.elapsed() >= Duration::from_millis(2500)
    }

    pub fn show(&self, ui: Ui<'_>) {
        let mut root = ui.layout(());
        root.insert(SplashImage {
            image: self.image.clone(),
            brightness: (self.start.elapsed().as_secs_f32() * 2.0).clamp(0.2, 1.0),
        });
        if self.start.elapsed() >= Duration::from_secs(1) {
            let mut title = root.child().layout(
                absolute::place(())
                    .target_anchor(Anchor::Center)
                    .child_anchor(Anchor::Center)
                    .width(absolute::Sizing::fixed(72))
                    .height(absolute::Sizing::fixed(7)),
            );
            title.insert(
                Block::new()
                    .background(Color::Reset)
                    .border(Border::new(Color::MAGENTA).style(BorderStyle::Double)),
            );
            title
                .child()
                .layout(
                    absolute::place(())
                        .x(1)
                        .y(1)
                        .width(absolute::Sizing::fixed(70))
                        .height(absolute::Sizing::fixed(5)),
                )
                .insert(
                    Text::new(TITLE)
                        .color(Color::MAGENTA)
                        .options(TextOptions::new().horizontal_align(HorizontalAlign::Center)),
                );
        }
    }
}

struct SplashImage {
    image: Rc<GrayImage>,
    brightness: f32,
}

impl Atom<blit_tui::TuiContext> for SplashImage {
    fn measure(
        &self,
        _: &mut AtomCx<'_, blit_tui::TuiContext>,
        constraints: Constraints<i32>,
    ) -> Size<i32> {
        constraints.constrain(Size::new(1, 1))
    }

    fn paint(&self, cx: &mut AtomCx<'_, blit_tui::TuiContext>, area: PhysicalRect) {
        let context = cx.context_mut();
        let cell = context.renderer().cell_size();
        let aspect = self.image.width() as f32 * cell.height as f32
            / (self.image.height() as f32 * cell.width as f32);
        let width = ((area.height as f32 * aspect).round() as i32)
            .min(area.width)
            .max(0);
        let height = ((area.width as f32 / aspect).round() as i32)
            .min(area.height)
            .max(0);
        let mut cells = context.cells(area);
        cells.clear(Cell::new(' '));
        if width == 0 || height == 0 {
            return;
        }
        for y in 0..height {
            for x in 0..width {
                let pixel_x =
                    (x as u32 * self.image.width() / width as u32).min(self.image.width() - 1);
                let sample = |half: u32| {
                    let pixel_y = ((y as u32 * 2 + half) * self.image.height()
                        / (height as u32 * 2))
                        .min(self.image.height() - 1);
                    let value = self.image.get_pixel(pixel_x, pixel_y).0[0];
                    let ink = f32::from(255 - value) * self.brightness;
                    // dithering uses the terminal's foreground and background
                    let threshold = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]]
                        [(y as usize * 2 + half as usize) % 4][x as usize % 4];
                    ink > (threshold * 16 + 8) as f32
                };
                cells.set_cell(
                    (x + (area.width - width) / 2) as usize,
                    (y + (area.height - height) / 2) as usize,
                    Cell::new(match (sample(0), sample(1)) {
                        (true, true) => '█',
                        (true, false) => '▀',
                        (false, true) => '▄',
                        (false, false) => ' ',
                    }),
                );
            }
        }
    }
}

const TITLE: &str = "██████  ██████  ▄████████▄  ██  ██████  ▄████▄  ██      ██      ██  ██
██      ██  ██  ██  ██  ██  ██  ██      ██  ██  ██      ██      ██  ██
██      ██  ██  ██  ██  ██  ██  ██      ██████  ██      ██      ██████
██      ██  ██  ██  ██  ██  ██  ██      ██  ██  ██      ██          ██
██████  ██████  ██  ██  ██  ██  ██████  ██  ██  ██████  ██████  ██████";

#[test]
fn splash_paper_and_ink_use_terminal_defaults() {
    use blit::{Frame, FrameInfo, Input};
    use blit_tui::{RendererConfig, TuiContext, TuiRenderer};

    let mut context = TuiContext::new(TuiRenderer::new(RendererConfig::new().columns(1).rows(1)));
    let mut frame = Frame::default();
    for (value, expected) in [(255, ""), (0, "█")] {
        frame.build(
            &mut context,
            FrameInfo::new(Size::new(1, 1)),
            Duration::ZERO,
            Input::None,
            |ui: Ui<'_>| {
                ui.layout(()).insert(SplashImage {
                    image: Rc::new(GrayImage::from_pixel(1, 2, image::Luma([value]))),
                    brightness: 1.0,
                })
            },
        );
        frame.layout(&mut context);
        context.begin_paint();
        frame.paint(&mut context);
        context.finish_paint();
        assert_eq!(context.renderer().plain_text().trim(), expected);
        let output = std::str::from_utf8(context.renderer().output()).unwrap();
        assert!(!output.contains("38;2;") && !output.contains("48;2;"));
    }
}
