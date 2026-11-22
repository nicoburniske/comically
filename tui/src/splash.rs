use blit::{
    AnimationOptions, Atom, AtomCx, Constraints, Easing, Id, NodeTarget, PhysicalRect, Size, Tween,
    Widget,
};
use blit_tui::{
    cell::Cell,
    color::Color,
    layout::{absolute, absolute::Anchor},
    text::{HorizontalAlign, Text, TextOptions},
    widgets::block::{Block, Border, BorderStyle},
    TuiContext, Ui,
};
use image::GrayImage;
use std::{rc::Rc, time::Duration};

pub struct SplashScreen {
    image: Rc<GrayImage>,
}

impl SplashScreen {
    pub fn new() -> anyhow::Result<Self> {
        let image = image::load_from_memory(include_bytes!("../../assets/splash-processed.png"))?
            .to_luma8();
        Ok(Self {
            image: Rc::new(image),
        })
    }
}

impl Widget<TuiContext> for &mut SplashScreen {
    type Response = bool;

    fn build(self, mut ui: Ui<'_>) -> bool {
        if ui.timer(Id::new("splash end"), Duration::from_millis(2500)) {
            return true;
        }
        let brightness = ui.animate(
            Id::new("splash brightness"),
            1.0,
            Tween::new(Duration::from_millis(400), Easing::LINEAR),
            AnimationOptions::new().initial(0.2),
        );
        let title_progress = ui.animate(
            Id::new("splash title"),
            1.0,
            Tween::new(Duration::from_secs(1), Easing::LINEAR),
            AnimationOptions::new().initial(0.0),
        );
        let mut root = ui.layout(());
        root.insert(SplashImage {
            image: self.image.clone(),
            brightness,
        });
        if title_progress >= 1.0 {
            let mut title = root
                .child()
                .place(
                    NodeTarget::Parent,
                    absolute::place()
                        .target_anchor(Anchor::Center)
                        .child_anchor(Anchor::Center)
                        .width(absolute::Sizing::fixed(72))
                        .height(absolute::Sizing::fixed(7)),
                )
                .layout(());
            title.insert(
                Block::new()
                    .background(Color::Reset)
                    .border(Border::new(Color::MAGENTA).style(BorderStyle::Double)),
            );
            title
                .child()
                .place(
                    NodeTarget::Parent,
                    absolute::place()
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
        false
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
        constraints.max
    }

    fn paint(&self, cx: &mut AtomCx<'_, blit_tui::TuiContext>, area: PhysicalRect) {
        let context = cx.context_mut();
        let cell = context.renderer.cell_size();
        let aspect = self.image.width() as f32 * cell.height as f32
            / (self.image.height() as f32 * cell.width as f32);
        let width = ((area.height as f32 * aspect).round() as i32)
            .min(area.width)
            .max(0);
        let height = ((area.width as f32 / aspect).round() as i32)
            .min(area.height)
            .max(0);
        let mut cells = context.renderer.cells(area);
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
