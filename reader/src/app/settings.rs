use blit::{Sides, Ui};
use blit_gui::{
    rectangle::Rectangle,
    text::{HorizontalAlign, Text, TextOptions, VerticalAlign},
};
use blit_widget::{
    interact,
    layout::{Align, Justify, flex},
};

use super::{
    icons::Glyph,
    theme::{color, sz, text, text_bold},
    widgets::{Button, ButtonKind},
};
use crate::{
    comic::{clear_thumb_cache, thumb_cache_stats},
    platform::{Context, Contrast, LibraryView},
};

pub fn build<C: Context>(mut ui: Ui<'_, C>, state: &mut super::State, browse: &mut super::browse::Browse) {
    let screen = ui.screen();
    let (rtl, view, flash_interval, dither, contrast, auto_crop, rotate_spreads, panel_zoom_ms, cache_files, cache_bytes) = {
        let s = ui.context_mut().settings();
        let (files, bytes) = *state
            .cache_stats
            .get_or_insert_with(|| thumb_cache_stats(s.cache_dir.as_deref()));
        (
            s.rtl,
            s.view,
            s.flash_interval,
            s.dither,
            s.contrast,
            s.auto_crop,
            s.rotate_spreads,
            s.panel_zoom_ms,
            files,
            bytes,
        )
    };

    // absorb taps so they do not reach library or reader underneath
    ui.interact(interact::press());
    let mut page = ui.layout(flex::column().align(Align::Stretch)).pad(Sides::xy(sz::XL, sz::LG));
    page.insert(Rectangle::new().background(color::BG));

    // header
    {
        let mut hdr = page
            .child()
            .item(flex::item().height(98.0))
            .layout(flex::row().gap(sz::SM).align(Align::Center).justify(Justify::SpaceBetween));
        if Button::new().label("BACK").icon(Glyph::Back).build(hdr.child().ui()) {
            hdr.context_mut().request_full_flash();
            state.cache_stats = None;
            state.overlay = super::Overlay::None;
        }

        hdr.child().item(flex::item().grow()).insert(
            Text::new("SETTINGS")
                .style(text_bold(sz::TEXT_XL, color::FG))
                .options(
                    TextOptions::new()
                        .horizontal_align(HorizontalAlign::Center)
                        .vertical_align(VerticalAlign::Center),
                ),
        );

        // match left back button width so title stays dead center
        hdr.child().item(flex::item().width(190.0)).insert(());
    }

    // header rule
    page.child()
        .item(flex::item().height(sz::RULE_STRONG))
        .insert(Rectangle::new().background(color::FG));

    // 01 reading direction
    let rtl_idx = if rtl { 0 } else { 1 };
    if let Some(sel) = setting_row(page.child().ui(), "01", "READING DIRECTION", &["RTL", "LTR"], rtl_idx) {
        page.context_mut().settings().rtl = sel == 0;
    }

    // 02 library layout
    let view_idx = match view {
        LibraryView::Grid => 0,
        LibraryView::List => 1,
    };
    if let Some(sel) = setting_row(page.child().ui(), "02", "LIBRARY LAYOUT", &["GRID", "LIST"], view_idx) {
        page.context_mut().settings().view = if sel == 0 { LibraryView::Grid } else { LibraryView::List };
    }

    // 03 full flash interval
    let flash_idx = match flash_interval {
        Some(4) => 0,
        Some(6) => 1,
        Some(12) => 2,
        None => 3,
        _ => 1,
    };
    if let Some(sel) = setting_row(page.child().ui(), "03", "FULL FLASH EVERY", &["4", "6", "12", "OFF"], flash_idx) {
        page.context_mut().settings().flash_interval = match sel {
            0 => Some(4),
            1 => Some(6),
            2 => Some(12),
            _ => None,
        };
    }

    // 04 dithering
    let dither_idx = if dither { 0 } else { 1 };
    if let Some(sel) = setting_row(page.child().ui(), "04", "DITHERING", &["BAYER", "NONE"], dither_idx) {
        page.context_mut().settings().dither = sel == 0;
    }

    // 05 contrast
    let contrast_idx = match contrast {
        Contrast::Off => 0,
        Contrast::Auto => 1,
        Contrast::High => 2,
    };
    if let Some(sel) = setting_row(page.child().ui(), "05", "CONTRAST", &["OFF", "AUTO", "HIGH"], contrast_idx) {
        page.context_mut().settings().contrast = match sel {
            1 => Contrast::Auto,
            2 => Contrast::High,
            _ => Contrast::Off,
        };
    }

    // 06 auto crop
    let crop_idx = if auto_crop { 0 } else { 1 };
    if let Some(sel) = setting_row(page.child().ui(), "06", "AUTO CROP", &["ON", "OFF"], crop_idx) {
        page.context_mut().settings().auto_crop = sel == 0;
    }

    // 07 spreads
    let spread_idx = usize::from(rotate_spreads);
    if let Some(sel) = setting_row(page.child().ui(), "07", "SPREADS", &["FIT", "ROTATE"], spread_idx) {
        page.context_mut().settings().rotate_spreads = sel == 1;
    }

    // 08 panel zoom
    let zoom_idx = match panel_zoom_ms {
        Some(ms) if ms <= 350 => 0,
        Some(ms) if ms <= 550 => 1,
        Some(_) => 2,
        None => 3,
    };
    if let Some(sel) = setting_row(page.child().ui(), "08", "PANEL ZOOM", &["0.3S", "0.5S", "0.7S", "OFF"], zoom_idx) {
        page.context_mut().settings().panel_zoom_ms = match sel {
            0 => Some(300),
            1 => Some(450),
            2 => Some(700),
            _ => None,
        };
    }

    // 09 thumbnail cache
    {
        let mut row = page
            .child()
            .item(flex::item().height(sz::ROW))
            .layout(flex::row().gap(sz::SM).align(Align::Center).justify(Justify::SpaceBetween));
        {
            let mut left = row.child().layout(flex::row().gap(sz::MD).align(Align::Center));
            left.child().insert(
                Text::new("09")
                    .style(text(sz::TEXT_SM, color::MUTED))
                    .options(TextOptions::new().vertical_align(VerticalAlign::Center)),
            );
            left.child().insert(
                Text::new("THUMBNAIL CACHE")
                    .style(text_bold(sz::TEXT_MD, color::FG))
                    .options(TextOptions::new().vertical_align(VerticalAlign::Center)),
            );
        }

        let mut right = row.child().layout(flex::row().gap(sz::MD).align(Align::Center));
        let mb = cache_bytes as f64 / (1024.0 * 1024.0);
        right.child().insert(
            Text::new(format_args!("{cache_files} FILES · {mb:.1} MB"))
                .style(text(sz::TEXT_SM, color::MUTED))
                .options(TextOptions::new().vertical_align(VerticalAlign::Center)),
        );
        if Button::new().label("CLEAR").build(right.child().ui()) {
            clear_thumb_cache(right.context_mut().settings().cache_dir.as_deref());
            right.context_mut().worker().clear_queue();
            browse.clear_thumbs();
            state.cache_stats = Some((0, 0));
        }
    }

    page.child()
        .item(flex::item().height(sz::RULE))
        .insert(Rectangle::new().background(color::RULE));

    // spacer pushing footer down
    page.child().item(flex::item().grow()).insert(());

    // footer
    page.child()
        .item(flex::item().height(sz::RULE))
        .insert(Rectangle::new().background(color::RULE));
    {
        let mut footer = page
            .child()
            .item(flex::item().height(68.0))
            .layout(flex::row().align(Align::Center).justify(Justify::SpaceBetween));
        footer.child().insert(
            Text::new(format_args!(
                "{}x{} · 8BPP · {}",
                screen.width as u32,
                screen.height as u32,
                std::env::consts::ARCH,
            ))
            .style(text(sz::TEXT_XS, color::MUTED))
            .options(TextOptions::new().vertical_align(VerticalAlign::Center)),
        );
        footer.child().insert(
            Text::new(format_args!(
                "COMICALLY {} · {}",
                env!("CARGO_PKG_VERSION"),
                option_env!("COMICALLY_GIT_REV").unwrap_or("dev"),
            ))
            .style(text(sz::TEXT_XS, color::MUTED))
            .options(TextOptions::new().vertical_align(VerticalAlign::Center)),
        );
    }
}

fn setting_row<C: Context>(
    ui: Ui<'_, C>,
    num: &str,
    label: &str,
    options: &[&str],
    selected: usize,
) -> Option<usize> {
    let mut picked = None;
    let mut col = ui.layout(flex::column().align(Align::Stretch));
    {
        let mut row = col
            .child()
            .item(flex::item().height(sz::ROW))
            .layout(flex::row().gap(sz::SM).align(Align::Center).justify(Justify::SpaceBetween));
        {
            let mut left = row.child().layout(flex::row().gap(sz::MD).align(Align::Center));
            left.child().insert(
                Text::new(num)
                    .style(text(sz::TEXT_SM, color::MUTED))
                    .options(TextOptions::new().vertical_align(VerticalAlign::Center)),
            );
            left.child().insert(
                Text::new(label)
                    .style(text_bold(sz::TEXT_MD, color::FG))
                    .options(TextOptions::new().vertical_align(VerticalAlign::Center)),
            );
        }

        let mut group = row
            .child()
            .layout(flex::row().gap(sz::BORDER).align(Align::Stretch))
            .pad(sz::BORDER);
        group.insert(Rectangle::new().background(color::FG));
        for (i, &opt) in options.iter().enumerate() {
            if Button::new()
                .label(opt)
                .kind(ButtonKind::Segment)
                .inverted(i == selected)
                .build(group.child().ui())
            {
                picked = Some(i);
            }
        }
    }

    col.child()
        .item(flex::item().height(sz::RULE))
        .insert(Rectangle::new().background(color::RULE));

    picked
}
