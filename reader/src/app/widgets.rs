use blit::{Axis, Constraints, Content, Fit, Id, LayoutCx, LogicalRect, Sides, Size, Ui};
use blit_gui::{
    path::{PathBuilder, Stroke},
    rectangle::Rectangle,
    text::{Text, TextOptions, VerticalAlign},
};
use blit_widget::{
    interact,
    layout::{
        Align, Justify,
        absolute::{self, Sizing},
        flex,
    },
};

use super::{
    icons::{Glyph, Icon},
    theme::{border, color, sz, text_bold},
};
use crate::platform::Context;

#[derive(Clone, Copy, Default)]
pub enum ButtonKind {
    #[default]
    Default,
    Large,
    Nudge,
    Segment,
}

blit::builder! {
    #[derive(Clone, Copy)]
    pub struct Button<'a> {
        new(),
        #[into]
        label: Option<&'a str> = None,
        #[into]
        icon: Option<Glyph> = None,
        kind: ButtonKind = ButtonKind::Default,
        icon_after: bool = false,
        inverted: bool = false,
        enabled: bool = true,
    }
}

impl Button<'_> {
    pub fn build<C: Context>(self, mut ui: Ui<'_, C>) -> bool {
        let (bg_idle, text_size, bordered, hit, min) = match self.kind {
            ButtonKind::Default => (color::BG, sz::TEXT_SM, true, sz::HIT, Size::new(sz::BTN, sz::BTN)),
            ButtonKind::Large => (color::BG, sz::TEXT_SM, true, sz::HIT, Size::new(sz::BTN_LG, sz::BTN_LG)),
            ButtonKind::Nudge => (color::SURFACE, sz::TEXT_LG, true, sz::HIT, Size::new(sz::BTN, sz::BTN)),
            ButtonKind::Segment => (color::BG, sz::TEXT_SM, false, sz::HIT_SM, Size::new(116.0, 70.0)),
        };
        ui.hit(Sides::all(hit)).constrain(Constraints::new().min(min));
        let press = ui.interact(interact::press());
        let (bg, fg, bc) = if !self.enabled {
            (bg_idle, color::RULE, color::RULE)
        } else if self.inverted ^ press.active {
            (color::FG, color::BG, color::FG)
        } else {
            (bg_idle, color::FG, color::FG)
        };
        let mut rect = Rectangle::new().background(bg);
        if bordered {
            rect = rect.border(border(bc));
        }

        match (self.label, self.icon) {
            (Some(label), icon) => {
                let mut row = ui
                    .layout(flex::row().gap(sz::SM).align(Align::Center).justify(Justify::Center))
                    .pad(Sides::x(sz::MD));
                row.insert(rect);
                if let Some(glyph) = icon
                    && !self.icon_after
                {
                    row.child().insert(Icon::new(glyph, sz::ICON_SM, fg));
                }
                row.child().insert(
                    Text::new(label)
                        .style(text_bold(text_size, fg))
                        .options(TextOptions::new().vertical_align(VerticalAlign::Center)),
                );
                if let Some(glyph) = icon
                    && self.icon_after
                {
                    row.child().insert(Icon::new(glyph, sz::ICON_SM, fg));
                }
            }
            (None, Some(glyph)) => {
                ui.insert(rect);
                ui.insert(Icon::new(glyph, (min.height * 0.48).round(), fg));
            }
            (None, None) => {
                ui.insert(rect);
            }
        }
        self.enabled && press.clicked
    }
}

/// draggable slider track returning (ratio, released) while pressed or released
pub fn slider<C: Context>(mut ui: Ui<'_, C>, ratio: f32, ticks: u32) -> Option<(f32, bool)> {
    ui.hit(Sides::all(sz::HIT_SM)).constrain(Constraints::new().height(sz::BTN));
    let resp = ui.interact(interact::drag().on_press(true));
    let pos = (resp.active || resp.released)
        .then(|| {
            let area = ui.area()?;
            let pad = 12.0;
            Some(((resp.position.x - area.x - pad) / (area.width - pad * 2.0).max(1.0)).clamp(0.0, 1.0))
        })
        .flatten();
    ui.insert(SliderTrack {
        ratio,
        ticks,
        dragging: resp.active,
    });
    pos.map(|r| (r, resp.released))
}

#[derive(Clone, Copy, Debug)]
struct SliderTrack {
    ratio: f32,
    ticks: u32,
    dragging: bool,
}

impl<C: Context> Content<C> for SliderTrack {
    fn insert(self, ui: &mut Ui<'_, C>) {
        ui.fit(Fit::exact(Size::new(200.0, 78.0)));
        ui.paint(move |cx, area| {
            let cx = cx.context_mut();
            let ratio = self.ratio.clamp(0.0, 1.0);
            let pad_x = 12.0;
            let track_x = area.x + pad_x;
            let track_w = (area.width - pad_x * 2.0).max(1.0);
            let cy = area.y + area.height * 0.5;

            let mut rail = PathBuilder::new();
            rail.rect(LogicalRect {
                x: track_x,
                y: cy - 2.5,
                width: track_w,
                height: 5.0,
            });
            rail.path().fill(color::RULE).paint(cx);

            if self.ticks > 1 {
                let mut ticks = PathBuilder::new();
                for i in 0..=self.ticks {
                    let tx = track_x + (i as f32 / self.ticks as f32) * track_w;
                    ticks.move_to(tx, cy - 14.0).line_to(tx, cy + 14.0);
                }
                ticks.path().fill(color::RULE).stroke(Stroke::new(2.0)).paint(cx);
            }

            let thumb_x = track_x + ratio * track_w;
            if thumb_x > track_x + 0.5 {
                let mut active = PathBuilder::new();
                active.rect(LogicalRect {
                    x: track_x,
                    y: cy - 4.5,
                    width: thumb_x - track_x,
                    height: 9.0,
                });
                active.path().fill(color::FG).paint(cx);
            }

            // circle thumb hidden while dragging to avoid e-ink ghost trails
            if !self.dragging {
                let mut thumb = PathBuilder::new();
                thumb.circle(thumb_x, cy, 18.0);
                thumb.path().fill(color::FG).paint(cx);

                let mut dot = PathBuilder::new();
                dot.circle(thumb_x, cy, 5.0);
                dot.path().fill(color::BG).paint(cx);
            }
        });
    }
}

pub fn swipe<C: Context>(ui: &mut Ui<'_, C>) -> (i8, i8) {
    let drag = ui.interact(interact::drag());
    let Some(contact) = drag.released.then(|| drag.contact.and_then(|id| ui.contact(id))).flatten() else {
        return (0, 0);
    };
    let dx = contact.position.x - contact.origin.x;
    let dy = contact.position.y - contact.origin.y;
    if dx.abs() >= 90.0 && dx.abs() > dy.abs() * 1.2 {
        (if dx > 0.0 { 1 } else { -1 }, 0)
    } else if dy.abs() >= 90.0 && dy.abs() > dx.abs() * 1.2 {
        (0, if dy > 0.0 { 1 } else { -1 })
    } else {
        (0, 0)
    }
}

/// dimmed backdrop over the whole screen, whether it was tapped, and the centered card to fill
pub fn modal_card<'a, C: Context>(ui: Ui<'a, C>) -> (bool, blit::Container<'a, C, flex::Layout<f32>>) {
    let mut backdrop = ui.place(Id::ROOT, absolute::place().width(Sizing::full()).height(Sizing::full()));
    backdrop.parent(Id::ROOT).z_index(25);
    backdrop.insert(Rectangle::new().background(color::SCRIM));
    let dismissed = backdrop.interact(interact::press()).clicked;
    let mut ui = backdrop
        .layout(flex::column().align(Align::Center).justify(Justify::Center))
        .into_child()
        .item(flex::item().width(720.0))
        .ui();
    // absorb taps inside the card so they do not reach the backdrop
    ui.interact(interact::press());
    let mut card = ui.layout(flex::column().gap(sz::MD).align(Align::Stretch)).pad(sz::XL);
    card.insert(Rectangle::new().background(color::BG).border(border(color::FG)));
    (dismissed, card)
}

/// fixed cols by rows grid where every cell gets an equal share of the extent regardless of content
pub struct UniformGrid {
    pub cols: usize,
    pub rows: usize,
    pub gap: f32,
}

impl<C: blit::Context<Scalar = f32>> blit::Layout<C> for UniformGrid {
    type Item = ();

    fn fit(&self, _: &mut LayoutCx<'_, C>, _: Axis) -> Fit<f32> {
        Fit::ZERO
    }

    fn distribute(&self, cx: &mut LayoutCx<'_, C>, axis: Axis, extent: f32) {
        let tracks = match axis {
            Axis::Horizontal => self.cols,
            Axis::Vertical => self.rows,
        };
        let cell = ((extent - self.gap * (tracks - 1) as f32) / tracks as f32).floor().max(0.0);
        for (i, child) in cx.children().enumerate() {
            let track = match axis {
                Axis::Horizontal => i % self.cols,
                Axis::Vertical => i / self.cols,
            };
            cx.set_extent(child, cell);
            cx.set_offset(child, track as f32 * (cell + self.gap));
        }
    }
}
