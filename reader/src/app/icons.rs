use blit::{state, LogicalRect, Size, Ui, Widget};
use blit_gui::{
    color::Color,
    path::{Cap, FillRule, Join, PathBuilder, Stroke},
};

use crate::platform::Context;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glyph {
    Sun,
    Moon,
    Settings,
    Refresh,
    Power,
    Back,
    Up,
    Grid,
    List,
    Folder,
    File,
    Check,
    ChevronLeft,
    ChevronRight,
    Battery(u8, bool),
}

#[derive(Clone, Copy, Debug)]
pub struct Icon {
    glyph: Glyph,
    size: f32,
    color: Color,
}

impl Icon {
    pub fn new(glyph: Glyph, size: f32, color: Color) -> Self {
        Self { glyph, size, color }
    }
}

impl<C: Context> Widget<C, state::Insert> for Icon {
    type Response = ();

    fn build(self, mut ui: Ui<'_, C, state::Insert>) {
        let intrinsic = match self.glyph {
            Glyph::Battery(..) => Size::new((self.size * 1.75).round(), self.size),
            _ => Size::new(self.size, self.size),
        };
        ui.measure(move |_, constraints| constraints.constrain(intrinsic));
        ui.paint(move |cx, area| {
            paint_glyph(cx.context_mut(), area, self.glyph, self.size, self.color)
        });
    }
}

fn paint_glyph<C: Context>(cx: &mut C, area: LogicalRect, glyph: Glyph, size: f32, color: Color) {
    let s = size / 24.0;
    let sw = (2.1 * s).max(1.8);
    let stroke = Stroke::new(sw).cap(Cap::Square).join(Join::Miter);

    if let Glyph::Battery(pct, charging) = glyph {
        let w = (size * 1.75).round();
        let h = size * 0.72;
        let x0 = area.x + (area.width - w) * 0.5;
        let y0 = area.y + (area.height - h) * 0.5;
        let nub_w = (3.5 * s).max(3.0);
        let body_w = w - nub_w - sw;

        let mut outline = PathBuilder::new();
        outline.rect(LogicalRect {
            x: x0,
            y: y0,
            width: body_w,
            height: h,
        });
        outline.path().fill(color).stroke(stroke).paint(cx);

        let mut fill = PathBuilder::new();
        let nub_h = h * 0.44;
        fill.rect(LogicalRect {
            x: x0 + body_w + sw * 0.5,
            y: y0 + (h - nub_h) * 0.5,
            width: nub_w,
            height: nub_h,
        });
        let pad = (sw * 1.5).max(3.0);
        let inner_w = (body_w - pad * 2.0).max(0.0);
        let fill_w = inner_w * (f32::from(pct.min(100)) / 100.0);
        if fill_w > 1.0 {
            fill.rect(LogicalRect {
                x: x0 + pad,
                y: y0 + pad,
                width: fill_w,
                height: (h - pad * 2.0).max(1.0),
            });
        }
        fill.path().fill(color).paint(cx);

        if charging {
            let cx0 = x0 + body_w * 0.5;
            let cy0 = y0 + h * 0.5;
            let bh = h * 0.52;
            let bw = bh * 0.65;
            let mut bolt = PathBuilder::new();
            bolt.move_to(cx0 + bw * 0.15, cy0 - bh)
                .line_to(cx0 - bw * 0.65, cy0 + bh * 0.12)
                .line_to(cx0 - bw * 0.02, cy0 + bh * 0.12)
                .line_to(cx0 - bw * 0.15, cy0 + bh)
                .line_to(cx0 + bw * 0.65, cy0 - bh * 0.12)
                .line_to(cx0 + bw * 0.02, cy0 - bh * 0.12)
                .close();
            let path = bolt.path();
            path.fill(super::theme::color::BG)
                .stroke(Stroke::new(sw * 1.4).cap(Cap::Round).join(Join::Round))
                .paint(cx);
            path.fill(color).paint(cx);
        }
        return;
    }

    let ox = area.x + (area.width - size) * 0.5;
    let oy = area.y + (area.height - size) * 0.5;
    let pt = |x: f32, y: f32| (ox + x * s, oy + y * s);

    let mut pb = PathBuilder::new();
    match glyph {
        Glyph::Sun => {
            let (cx0, cy0) = pt(12.0, 12.0);
            pb.circle(cx0, cy0, 4.2 * s);
            for i in 0..8 {
                let a = (i as f32) * std::f32::consts::FRAC_PI_4;
                let (c, sn) = (a.cos(), a.sin());
                let (x1, y1) = pt(12.0 + c * 7.4, 12.0 + sn * 7.4);
                let (x2, y2) = pt(12.0 + c * 10.6, 12.0 + sn * 10.6);
                pb.move_to(x1, y1).line_to(x2, y2);
            }
            pb.path().fill(color).stroke(stroke).paint(cx);
        }
        Glyph::Moon => {
            // solid crescent facing upper right
            let steps = 28;
            let a0 = 35.0f32.to_radians();
            let a1 = 275.0f32.to_radians();
            for i in 0..=steps {
                let t = i as f32 / steps as f32;
                let a = a0 + t * (a1 - a0);
                let (px, py) = pt(12.0 + a.cos() * 8.8, 12.0 + a.sin() * 8.8);
                if i == 0 {
                    pb.move_to(px, py);
                } else {
                    pb.line_to(px, py);
                }
            }
            let b0 = 239.0f32.to_radians();
            let b1 = 70.0f32.to_radians();
            for i in 0..=steps {
                let t = i as f32 / steps as f32;
                let a = b0 + t * (b1 - b0);
                let (px, py) = pt(16.2 + a.cos() * 7.2, 8.8 + a.sin() * 7.2);
                pb.line_to(px, py);
            }
            pb.close();
            pb.path().fill(color).paint(cx);
        }
        Glyph::Settings => {
            // solid 8 tooth mechanical gear with even odd center bore
            let teeth = 8;
            let r_outer = 10.4;
            let r_inner = 7.4;
            let step = std::f32::consts::TAU / teeth as f32;
            for i in 0..teeth {
                let base = i as f32 * step;
                let angles = [
                    (base - step * 0.24, r_inner),
                    (base - step * 0.14, r_outer),
                    (base + step * 0.14, r_outer),
                    (base + step * 0.24, r_inner),
                ];
                for (j, (a, r)) in angles.iter().enumerate() {
                    let (px, py) = pt(12.0 + a.cos() * r, 12.0 + a.sin() * r);
                    if i == 0 && j == 0 {
                        pb.move_to(px, py);
                    } else {
                        pb.line_to(px, py);
                    }
                }
            }
            pb.close();
            let (cx0, cy0) = pt(12.0, 12.0);
            pb.circle(cx0, cy0, 3.6 * s);
            pb.path().fill(color).rule(FillRule::EvenOdd).paint(cx);
        }
        Glyph::Refresh => {
            let r = 8.5;
            let start = 0.0f32;
            let end = 332.0f32.to_radians();
            let steps = 32;
            for i in 0..=steps {
                let t = i as f32 / steps as f32;
                let a = start + t * (end - start);
                let (px, py) = pt(12.0 + a.cos() * r, 12.0 + a.sin() * r);
                if i == 0 {
                    pb.move_to(px, py);
                } else {
                    pb.line_to(px, py);
                }
            }
            let (h1x, h1y) = pt(19.8, 3.0);
            let (h2x, h2y) = pt(19.8, 8.2);
            let (h3x, h3y) = pt(14.6, 8.2);
            pb.move_to(h1x, h1y).line_to(h2x, h2y).line_to(h3x, h3y);
            pb.path()
                .fill(color)
                .stroke(Stroke::new(sw).cap(Cap::Round).join(Join::Round))
                .paint(cx);
        }
        Glyph::Power => {
            let (x1, y1) = pt(12.0, 2.8);
            let (x2, y2) = pt(12.0, 11.2);
            pb.move_to(x1, y1).line_to(x2, y2);
            let steps = 24;
            let start = -50.0f32.to_radians();
            let end = 230.0f32.to_radians();
            for i in 0..=steps {
                let t = i as f32 / steps as f32;
                let a = start + t * (end - start);
                let (px, py) = pt(12.0 + a.cos() * 7.8, 12.8 + a.sin() * 7.8);
                if i == 0 {
                    pb.move_to(px, py);
                } else {
                    pb.line_to(px, py);
                }
            }
            pb.path()
                .fill(color)
                .stroke(Stroke::new(sw).cap(Cap::Square))
                .paint(cx);
        }
        Glyph::Back => {
            let (x1, y1) = pt(19.0, 12.0);
            let (x2, y2) = pt(5.5, 12.0);
            let (x3, y3) = pt(11.5, 6.0);
            let (x4, y4) = pt(11.5, 18.0);
            pb.move_to(x1, y1)
                .line_to(x2, y2)
                .move_to(x3, y3)
                .line_to(x2, y2)
                .line_to(x4, y4);
            pb.path().fill(color).stroke(stroke).paint(cx);
        }
        Glyph::Up => {
            let (x1, y1) = pt(12.0, 19.0);
            let (x2, y2) = pt(12.0, 5.5);
            let (x3, y3) = pt(6.0, 11.5);
            let (x4, y4) = pt(18.0, 11.5);
            pb.move_to(x1, y1)
                .line_to(x2, y2)
                .move_to(x3, y3)
                .line_to(x2, y2)
                .line_to(x4, y4);
            pb.path().fill(color).stroke(stroke).paint(cx);
        }
        Glyph::Grid => {
            for (gx, gy) in [(3.5, 3.5), (13.8, 3.5), (3.5, 13.8), (13.8, 13.8)] {
                let (rx, ry) = pt(gx, gy);
                pb.rect(LogicalRect {
                    x: rx,
                    y: ry,
                    width: 6.7 * s,
                    height: 6.7 * s,
                });
            }
            pb.path().fill(color).stroke(stroke).paint(cx);
        }
        Glyph::List => {
            let mut dots = PathBuilder::new();
            for ly in [6.0, 12.0, 18.0] {
                let (dx, dy) = pt(3.2, ly - 1.3);
                dots.rect(LogicalRect {
                    x: dx,
                    y: dy,
                    width: 2.6 * s,
                    height: 2.6 * s,
                });
                let (x1, y1) = pt(8.5, ly);
                let (x2, y2) = pt(20.5, ly);
                pb.move_to(x1, y1).line_to(x2, y2);
            }
            dots.path().fill(color).paint(cx);
            pb.path().fill(color).stroke(stroke).paint(cx);
        }
        Glyph::Folder => {
            let (x0, y0) = pt(3.0, 5.5);
            let (x1, y1) = pt(9.5, 5.5);
            let (x2, y2) = pt(11.5, 8.0);
            let (x3, y3) = pt(21.0, 8.0);
            let (x4, y4) = pt(21.0, 18.5);
            let (x5, y5) = pt(3.0, 18.5);
            pb.move_to(x0, y0)
                .line_to(x1, y1)
                .line_to(x2, y2)
                .line_to(x3, y3)
                .line_to(x4, y4)
                .line_to(x5, y5)
                .close();
            pb.path().fill(color).stroke(stroke).paint(cx);
        }
        Glyph::File => {
            let (x0, y0) = pt(5.0, 3.0);
            let (x1, y1) = pt(14.5, 3.0);
            let (x2, y2) = pt(19.0, 7.5);
            let (x3, y3) = pt(19.0, 21.0);
            let (x4, y4) = pt(5.0, 21.0);
            pb.move_to(x0, y0)
                .line_to(x1, y1)
                .line_to(x2, y2)
                .line_to(x3, y3)
                .line_to(x4, y4)
                .close();
            let (fx, fy) = pt(14.5, 7.5);
            pb.move_to(x1, y1).line_to(fx, fy).line_to(x2, y2);
            pb.path().fill(color).stroke(stroke).paint(cx);
        }
        Glyph::Check => {
            let (x0, y0) = pt(4.5, 12.5);
            let (x1, y1) = pt(9.8, 17.8);
            let (x2, y2) = pt(19.5, 6.5);
            pb.move_to(x0, y0).line_to(x1, y1).line_to(x2, y2);
            pb.path().fill(color).stroke(stroke).paint(cx);
        }
        Glyph::ChevronLeft => {
            let (x1, y1) = pt(15.0, 5.5);
            let (x2, y2) = pt(8.5, 12.0);
            let (x3, y3) = pt(15.0, 18.5);
            pb.move_to(x1, y1).line_to(x2, y2).line_to(x3, y3);
            pb.path().fill(color).stroke(stroke).paint(cx);
        }
        Glyph::ChevronRight => {
            let (x1, y1) = pt(9.0, 5.5);
            let (x2, y2) = pt(15.5, 12.0);
            let (x3, y3) = pt(9.0, 18.5);
            pb.move_to(x1, y1).line_to(x2, y2).line_to(x3, y3);
            pb.path().fill(color).stroke(stroke).paint(cx);
        }
        Glyph::Battery(..) => unreachable!(),
    }
}

/// top right corner dog ear badge for reading (folded corner) or read (filled + check)
#[derive(Clone, Copy, Debug)]
pub enum CornerBadge {
    Reading,
    Read,
}

impl<C: Context> Widget<C, state::Insert> for CornerBadge {
    type Response = ();

    fn build(self, mut ui: Ui<'_, C, state::Insert>) {
        ui.measure(|_, constraints| constraints.constrain(Size::new(0.0, 0.0)));
        ui.paint(move |cx, area| {
            let cx = cx.context_mut();
            let d = 72.0f32.min(area.width * 0.35).min(area.height * 0.35);
            let rx = area.x + area.width;
            let ty = area.y;

            match self {
                Self::Reading => {
                    // folded page dog ear: white upper-right mask + crisp folded flap triangle
                    let mut mask = PathBuilder::new();
                    mask.move_to(rx - d, ty)
                        .line_to(rx, ty)
                        .line_to(rx, ty + d)
                        .close();
                    mask.path().fill(Color::rgb(255, 255, 255)).paint(cx);

                    let mut flap = PathBuilder::new();
                    flap.move_to(rx - d, ty)
                        .line_to(rx - d, ty + d)
                        .line_to(rx, ty + d)
                        .close();
                    flap.path().fill(Color::rgb(236, 236, 236)).paint(cx);

                    let mut fold = PathBuilder::new();
                    fold.move_to(rx - d, ty)
                        .line_to(rx - d, ty + d)
                        .line_to(rx, ty + d)
                        .line_to(rx - d, ty)
                        .close();
                    fold.path()
                        .fill(Color::rgb(0, 0, 0))
                        .stroke(Stroke::new(2.5).cap(Cap::Square).join(Join::Miter))
                        .paint(cx);
                }
                Self::Read => {
                    let mut tri = PathBuilder::new();
                    tri.move_to(rx - d, ty)
                        .line_to(rx, ty)
                        .line_to(rx, ty + d)
                        .close();
                    tri.path().fill(Color::rgb(0, 0, 0)).paint(cx);

                    let mut chk = PathBuilder::new();
                    chk.move_to(rx - d * 0.48, ty + d * 0.28)
                        .line_to(rx - d * 0.34, ty + d * 0.42)
                        .line_to(rx - d * 0.14, ty + d * 0.18);
                    chk.path()
                        .fill(Color::rgb(255, 255, 255))
                        .stroke(Stroke::new(3.5).cap(Cap::Square).join(Join::Miter))
                        .paint(cx);
                }
            }
        });
    }
}
