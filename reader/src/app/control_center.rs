use blit::{Constraints, Sides, Ui};
use blit_gui::{
    rectangle::Rectangle,
    text::{HorizontalAlign, Text, TextOptions, VerticalAlign},
};
use blit_widget::{
    interact,
    layout::{Align, Justify, flex},
};

use super::{
    icons::{Glyph, Icon},
    theme::{border, color, sz, text, text_bold},
    widgets::{Button, ButtonKind, Scrub, SliderTrack, Swipe, scrub_ratio},
};
use crate::platform::Context;

pub fn build<C: Context>(mut ui: Ui<'_, C>, state: &mut super::State) {
    let brightness = ui.context_mut().brightness();
    let auto_brightness = ui.context_mut().auto_brightness();
    let warmth = ui.context_mut().warmth();
    let battery = ui.context_mut().battery();
    let dark_mode = ui.context_mut().settings().dark_mode;

    // dimmed backdrop tap or swipe up closes shade
    ui.insert(Rectangle::new().background(color::SCRIM));
    let swiped_up = ui.interact(Swipe).1 < 0;
    if ui.interact(interact::press()).clicked || swiped_up {
        state.controls_open = false;
        if dark_mode {
            ui.context_mut().request_full_flash();
        }
    }

    let mut backdrop = ui.layout(flex::column().align(Align::Stretch));
    let mut shade = backdrop.child().ui();
    // absorb taps inside shade so they do not fall through to backdrop
    shade.interact(interact::press());
    let mut outer = shade.layout(flex::column().align(Align::Stretch));
    outer.insert(Rectangle::new().background(color::BG));

    {
        let mut col = outer
            .child()
            .layout(flex::column().gap(sz::LG).align(Align::Stretch))
            .pad(Sides::xy(sz::XL, sz::LG));

        // header
        {
            let mut hdr = col
                .child()
                .layout(flex::row().gap(sz::SM).align(Align::Center).justify(Justify::SpaceBetween));
            // safety: time and localtime_r operate on valid stack pointers
            let (hour, min) = unsafe {
                let now = libc::time(std::ptr::null_mut());
                let mut tm: libc::tm = std::mem::zeroed();
                libc::localtime_r(&now, &mut tm);
                (tm.tm_hour, tm.tm_min)
            };
            hdr.child().insert(
                Text::new(format_args!("{hour:02}:{min:02}"))
                    .style(text_bold(sz::TEXT_XL, color::FG))
                    .options(TextOptions::new().vertical_align(VerticalAlign::Center)),
            );
            if let Some((pct, charging)) = battery {
                let mut right = hdr.child().layout(flex::row().gap(sz::SM).align(Align::Center));
                right
                    .child()
                    .insert(Icon::new(Glyph::Battery(pct, charging), sz::ICON_MD, color::FG));
                right.child().insert(
                    Text::new(format_args!("{pct}%"))
                        .style(text(sz::TEXT_SM, color::MUTED))
                        .options(TextOptions::new().vertical_align(VerticalAlign::Center)),
                );
            }
        }

        // hairline rule
        col.child()
            .item(flex::item().height(sz::RULE))
            .insert(Rectangle::new().background(color::RULE));

        // quick action tiles
        {
            let mut tiles = col.child().layout(flex::row().gap(sz::MD).align(Align::Stretch));
            if action_tile(tiles.child().item(flex::item().grow()).ui(), Glyph::Moon, "DARK MODE", dark_mode) {
                tiles.context_mut().settings().dark_mode = !dark_mode;
                tiles.context_mut().request_full_flash();
            }
            if action_tile(tiles.child().item(flex::item().grow()).ui(), Glyph::Settings, "SETTINGS", false) {
                tiles.context_mut().request_full_flash();
                state.controls_open = false;
                state.overlay = super::Overlay::Settings;
            }
            if action_tile(tiles.child().item(flex::item().grow()).ui(), Glyph::Refresh, "REFRESH", false) {
                tiles.context_mut().request_full_flash();
                state.controls_open = false;
            }
            if action_tile(tiles.child().item(flex::item().grow()).ui(), Glyph::Power, "QUIT", false) {
                tiles.context_mut().quit();
            }
        }

        // brightness
        {
            let mut section = col.child().layout(flex::column().gap(sz::XS).align(Align::Stretch));
            {
                let mut top = section
                    .child()
                    .layout(flex::row().align(Align::Center).justify(Justify::SpaceBetween));
                {
                    let mut left = top.child().layout(flex::row().gap(sz::SM).align(Align::Center));
                    left.child().insert(Icon::new(Glyph::Sun, sz::ICON_MD, color::FG));
                    left.child().insert(
                        Text::new("BRIGHTNESS")
                            .style(text_bold(sz::TEXT_SM, color::FG))
                            .options(TextOptions::new().vertical_align(VerticalAlign::Center)),
                    );
                }
                top.child().insert(
                    Text::new(format_args!("{brightness:02} / 24"))
                        .style(text(sz::TEXT_SM, color::MUTED))
                        .options(TextOptions::new().vertical_align(VerticalAlign::Center)),
                );
            }
            let mut row = section.child().layout(flex::row().gap(sz::SM).align(Align::Center));
            if let Some(v) = slider(row.child().item(flex::item().grow()).ui(), brightness, 24) {
                row.context_mut().set_brightness(v);
            }
            if let Some(enabled) = auto_brightness
                && Button::new().label("AUTO").inverted(enabled).build(row.child().ui())
            {
                row.context_mut().set_auto_brightness(!enabled);
            }
        }

        // warmth
        {
            let mut section = col.child().layout(flex::column().gap(sz::XS).align(Align::Stretch));
            {
                let mut top = section
                    .child()
                    .layout(flex::row().align(Align::Center).justify(Justify::SpaceBetween));
                {
                    let mut left = top.child().layout(flex::row().gap(sz::SM).align(Align::Center));
                    left.child().insert(Icon::new(Glyph::Moon, sz::ICON_MD, color::FG));
                    left.child().insert(
                        Text::new("WARMTH")
                            .style(text_bold(sz::TEXT_SM, color::FG))
                            .options(TextOptions::new().vertical_align(VerticalAlign::Center)),
                    );
                }
                top.child().insert(
                    Text::new(format_args!("{warmth:02} / 24"))
                        .style(text(sz::TEXT_SM, color::MUTED))
                        .options(TextOptions::new().vertical_align(VerticalAlign::Center)),
                );
            }
            if let Some(v) = slider(section.child().ui(), warmth, 24) {
                section.context_mut().set_warmth(v);
            }
        }

        // bottom grab handle
        let mut handle_row = col.child().layout(flex::row().justify(Justify::Center));
        handle_row
            .child()
            .item(flex::item().width(96.0).height(6.0))
            .insert(Rectangle::new().background(color::RULE));
    }

    // crisp bottom border of shade
    outer
        .child()
        .item(flex::item().height(sz::RULE_STRONG))
        .insert(Rectangle::new().background(color::FG));
}

fn action_tile<C: Context>(mut ui: Ui<'_, C>, glyph: Glyph, label: &str, active: bool) -> bool {
    ui.hit(Sides::all(sz::HIT_SM)).constrain(Constraints::new().height(sz::TILE));
    let press = ui.interact(interact::press());
    let (bg, fg) = if active ^ press.active {
        (color::FG, color::BG)
    } else {
        (color::BG, color::FG)
    };
    let mut tile = ui
        .layout(flex::column().gap(sz::SM).align(Align::Center).justify(Justify::Center))
        .pad(sz::SM);
    tile.insert(Rectangle::new().background(bg).border(border(color::FG)));
    tile.child().insert(Icon::new(glyph, sz::ICON_LG, fg));
    tile.child().insert(
        Text::new(label)
            .style(text_bold(sz::TEXT_SM, fg))
            .options(TextOptions::new().horizontal_align(HorizontalAlign::Center)),
    );
    press.clicked
}

fn slider<C: Context>(ui: Ui<'_, C>, value: u8, max: u8) -> Option<u8> {
    let mut updated = None;
    let mut row = ui.layout(flex::row().gap(sz::SM).align(Align::Center));
    if Button::new().label("-").kind(ButtonKind::Nudge).build(row.child().ui()) {
        updated = Some(value.saturating_sub(1));
    }
    let scrubbed = {
        let mut scrub_ui = row.child().item(flex::item().grow().height(sz::BTN)).ui();
        scrub_ui.hit(Sides::all(sz::HIT_SM));
        let resp = scrub_ui.interact(Scrub);
        let ratio = resp.x.and_then(|x| Some(scrub_ratio(x, scrub_ui.area()?)));
        scrub_ui.insert(SliderTrack {
            ratio: f32::from(value) / f32::from(max.max(1)),
            ticks: 6,
            dragging: resp.active,
        });
        ratio
    };
    if let Some(r) = scrubbed {
        updated = Some((r * f32::from(max)).round() as u8);
    }
    if Button::new().label("+").kind(ButtonKind::Nudge).build(row.child().ui()) {
        updated = Some(value.saturating_add(1).min(max));
    }
    updated
}
