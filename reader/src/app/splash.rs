use std::{sync::Arc, time::Duration};

use blit::{Id, Sides, Ui};
use blit_gui::{
    rectangle::Rectangle,
    style::Border,
    text::{HorizontalAlign, Text, TextOptions},
};
use blit_widget::{
    interact,
    layout::{
        Align, Justify,
        absolute::{self, Anchor},
        flex,
    },
};

use super::theme::{color, sz, text_bold};
use crate::{pixel::GrayPage, platform::Context};

const REVEAL_STEPS: u8 = 14;
const BAYER: [[u8; 4]; 4] = [
    [0, 8, 2, 10],
    [12, 4, 14, 6],
    [3, 11, 1, 9],
    [15, 7, 13, 5],
];

pub struct Splash {
    src: Option<(u32, u32, Vec<u8>)>,
    stage: u8,
    page: Option<GrayPage>,
}

impl Splash {
    pub fn new() -> Self {
        Self {
            src: None,
            stage: u8::MAX,
            page: None,
        }
    }

    /// returns true once the splash finishes or is dismissed by a tap
    pub fn build<C: Context>(&mut self, mut ui: Ui<'_, C>) -> bool {
        let tick = ui.interval(Duration::from_millis(55)).count();
        let dismissed = tick >= 34 || ui.interact(interact::press()).clicked;
        if dismissed {
            return true;
        }

        if self.src.is_none() {
            let Ok(img) = image::load_from_memory(include_bytes!(
                "../../../tui/assets/splash-processed.png"
            )) else {
                return true;
            };
            let luma = img.to_luma8();
            self.src = Some((luma.width(), luma.height(), luma.into_raw()));
        }

        let Some((sw, sh, raw)) = self.src.as_ref() else {
            return true;
        };

        let next_stage = (tick as u8).min(REVEAL_STEPS);
        if self.stage != next_stage {
            self.stage = next_stage;
            let screen = ui.screen();
            let cell = ((screen.width / 156.0).round() as usize).clamp(4, 10);
            let cols = ((screen.width as usize).saturating_sub(32) / cell).max(32);
            let rows = ((cols * *sh as usize) / (*sw as usize).max(1)).max(24);
            let pw = cols * cell;
            let ph = rows * cell;
            let dark_invert =
                cfg!(all(target_os = "linux", target_arch = "arm")) && ui.context_mut().settings().dark_mode;
            let (bg_px, fg_px) = if dark_invert { (0u8, 255u8) } else { (255u8, 0u8) };
            let mut buf = vec![bg_px; pw * ph];
            let brightness = 0.04 + 0.96 * (f32::from(next_stage) / f32::from(REVEAL_STEPS));

            for gy in 0..rows {
                let sy = (gy * *sh as usize / rows).min(*sh as usize - 1);
                let srow = sy * *sw as usize;
                for gx in 0..cols {
                    let sx = (gx * *sw as usize / cols).min(*sw as usize - 1);
                    let ink = f32::from(255 - raw[srow + sx]) * brightness;
                    let threshold = f32::from(BAYER[gy & 3][gx & 3] * 16 + 8);
                    if ink > threshold {
                        let x0 = gx * cell;
                        let y0 = gy * cell;
                        for dy in 0..cell {
                            let off = (y0 + dy) * pw + x0;
                            buf[off..off + cell].fill(fg_px);
                        }
                    }
                }
            }

            self.page = Some(GrayPage {
                id: 0x5350_4c41_5348 + u64::from(next_stage),
                width: pw as u32,
                height: ph as u32,
                pixels: Arc::new(buf),
            });
        }

        let mut root = ui.layout(
            flex::column()
                .align(Align::Center)
                .justify(Justify::Center),
        );
        root.insert(Rectangle::new().background(color::BG));
        if let Some(p) = self.page.as_ref() {
            root.child().insert(p.clone());
        }

        if tick >= u32::from(REVEAL_STEPS) + 2 {
            let mut frame = root
                .child()
                .place(
                    Id::ROOT,
                    absolute::place()
                        .target_anchor(Anchor::Center)
                        .child_anchor(Anchor::Center),
                )
                .layout(flex::column())
                .pad(6.0);
            frame.insert(
                Rectangle::new()
                    .background(color::BG)
                    .border(Border::new(sz::RULE_STRONG, color::FG)),
            );
            let mut inner = frame
                .child()
                .layout(flex::column().align(Align::Center).justify(Justify::Center))
                .pad(Sides::xy(sz::XL * 1.5, sz::LG));
            inner.insert(
                Rectangle::new()
                    .background(color::BG)
                    .border(Border::new(sz::RULE, color::FG)),
            );
            inner.child().insert(
                Text::new("COMICALLY")
                    .style(text_bold(sz::TEXT_XL * 1.5, color::FG))
                    .options(TextOptions::new().horizontal_align(HorizontalAlign::Center)),
            );
        }

        false
    }
}
