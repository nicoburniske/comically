use std::time::Duration;

use blit::{
    Axis, CaptureCx, Constraints, ContactId, ContactSource, Content, Fit, Interact, InteractCx, LayoutCx, LogicalRect,
    Phase, Point, Sides, Size, Ui, input::MouseButton,
};
use blit_gui::{
    path::{PathBuilder, Stroke},
    rectangle::Rectangle,
    text::{Text, TextOptions, VerticalAlign},
};
use blit_widget::{
    interact,
    layout::{Align, Justify, flex},
};

use super::{
    icons::{Glyph, Icon},
    theme::{border, color, sz, text_bold},
};
use crate::platform::Context;

const LONG_PRESS_DURATION: Duration = Duration::from_millis(450);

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

#[derive(Clone, Copy, Debug)]
pub struct SliderTrack {
    pub ratio: f32,
    pub ticks: u32,
    pub dragging: bool,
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

#[derive(Clone, Copy, Debug, Default)]
pub struct ScrubResponse {
    pub x: Option<f32>,
    pub active: bool,
    pub released: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Scrub;

impl<C: Context> Interact<C> for Scrub {
    type State = ();
    type Response = ScrubResponse;

    fn capture(&self, (): &mut (), cx: &mut CaptureCx<'_, f32>) {
        if cx.contacts().any(|c| c.owned) {
            return;
        }
        let contact = cx.contacts().find(|c| {
            c.phase == Phase::Started
                && matches!(
                    c.source,
                    ContactSource::Touch(_) | ContactSource::Mouse(MouseButton::Primary)
                )
        });
        if let Some(contact) = contact {
            cx.capture(contact.id);
        }
    }

    fn update(&self, (): &mut (), cx: &mut InteractCx<'_, f32>) -> ScrubResponse {
        let Some(contact) = cx.contacts().find(|c| c.owned) else {
            return ScrubResponse::default();
        };
        match contact.phase {
            Phase::Started | Phase::Changed => ScrubResponse {
                x: Some(contact.position.x),
                active: true,
                released: false,
            },
            Phase::Ended => ScrubResponse {
                x: Some(contact.position.x),
                active: false,
                released: true,
            },
            Phase::Cancelled => ScrubResponse::default(),
            Phase::Held => ScrubResponse {
                x: None,
                active: true,
                released: false,
            },
        }
    }
}

pub fn scrub_ratio(x: f32, area: LogicalRect) -> f32 {
    let pad = 12.0;
    ((x - area.x - pad) / (area.width - pad * 2.0).max(1.0)).clamp(0.0, 1.0)
}

/// captures a contact once it moves past slop so presses beneath it never click
#[derive(Clone, Copy)]
pub struct Swipe;

impl<C: Context> Interact<C> for Swipe {
    type State = ();
    type Response = (i8, i8);

    fn capture(&self, (): &mut (), cx: &mut CaptureCx<'_, f32>) {
        if cx.contacts().any(|c| c.owned) {
            return;
        }
        let slop = cx.slop();
        for c in cx.contacts() {
            let slop = match c.source {
                ContactSource::Touch(_) => slop.touch,
                ContactSource::Mouse(MouseButton::Primary) => slop.mouse,
                ContactSource::Mouse(_) => continue,
            };
            let dx = c.position.x - c.origin.x;
            let dy = c.position.y - c.origin.y;
            if matches!(c.phase, Phase::Changed | Phase::Ended) && dx * dx + dy * dy >= slop * slop {
                cx.capture(c.id);
                return;
            }
        }
    }

    fn update(&self, (): &mut (), cx: &mut InteractCx<'_, f32>) -> (i8, i8) {
        for contact in cx.contacts() {
            if contact.phase == Phase::Ended && contact.owned {
                let dx = contact.position.x - contact.origin.x;
                let dy = contact.position.y - contact.origin.y;
                if dx.abs() >= 90.0 && dx.abs() > dy.abs() * 1.2 {
                    return (if dx > 0.0 { 1 } else { -1 }, 0);
                }
                if dy.abs() >= 90.0 && dy.abs() > dx.abs() * 1.2 {
                    return (0, if dy > 0.0 { 1 } else { -1 });
                }
            }
        }
        (0, 0)
    }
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

/// composes alongside interact::press and captures the contact once held past duration
#[derive(Clone, Copy)]
pub struct LongPress {
    pub duration: Option<Duration>,
}

impl Default for LongPress {
    fn default() -> Self {
        Self {
            duration: Some(LONG_PRESS_DURATION),
        }
    }
}

impl<C: Context> Interact<C> for LongPress {
    type State = Option<ContactId>;
    type Response = Option<Point<f32>>;

    fn capture(&self, _: &mut Option<ContactId>, cx: &mut CaptureCx<'_, f32>) {
        let Some(duration) = self.duration else {
            return;
        };
        if cx.contacts().any(|c| c.owned) {
            return;
        }
        let slop = cx.slop();
        for c in cx.contacts() {
            let slop = match c.source {
                ContactSource::Touch(_) => slop.touch,
                ContactSource::Mouse(MouseButton::Primary) => slop.mouse,
                ContactSource::Mouse(_) => continue,
            };
            let dx = c.position.x - c.origin.x;
            let dy = c.position.y - c.origin.y;
            if !matches!(c.phase, Phase::Started | Phase::Held | Phase::Changed) || dx * dx + dy * dy >= slop * slop {
                continue;
            }
            let deadline = c.started + duration;
            if cx.time() >= deadline {
                cx.capture(c.id);
            } else {
                cx.wake_at(deadline);
            }
            return;
        }
    }

    fn update(&self, fired: &mut Option<ContactId>, cx: &mut InteractCx<'_, f32>) -> Option<Point<f32>> {
        // fires once on the update that captured the contact
        let held = cx.contacts().find(|c| c.owned);
        let fire = held.filter(|c| *fired != Some(c.id)).map(|c| c.origin);
        *fired = held.map(|c| c.id);
        fire
    }
}
