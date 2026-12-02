use std::{
    hash::{Hash, Hasher},
    sync::Arc,
};

use blit::{Fit, LogicalRect, Paint, Size, Ui, Widget, state};
use blit_cpu::{Pixel, PixelBuffer, PremultipliedRgbaColor, Renderer, Scanline};
use blit_gui::{
    color::Color,
    display_list::{Compare, DisplayList},
};

/// 8 bit grayscale pixel where 0 is black and 255 is white
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(transparent)]
pub struct Gray8(pub u8);

impl Gray8 {
    #[inline(always)]
    pub fn luma(red: u8, green: u8, blue: u8) -> u8 {
        ((77 * u16::from(red) + 150 * u16::from(green) + 29 * u16::from(blue)) >> 8) as u8
    }
}

impl Pixel for Gray8 {
    #[inline(always)]
    fn blend_translucent(&mut self, color: PremultipliedRgbaColor) {
        let src = Self::luma(color.red, color.green, color.blue);
        let inv = 255 - u16::from(color.alpha);
        self.0 = src.saturating_add(((u16::from(self.0) * inv + 127) / 255) as u8);
    }

    #[inline(always)]
    fn from_rgb(red: u8, green: u8, blue: u8) -> Self {
        Self(Self::luma(red, green, blue))
    }

    #[inline(always)]
    fn to_rgba(self) -> PremultipliedRgbaColor {
        PremultipliedRgbaColor {
            red: self.0,
            green: self.0,
            blue: self.0,
            alpha: 255,
        }
    }

    #[inline(always)]
    fn background() -> Self {
        Self(255)
    }

    fn blend_slice(pixels: &mut [Self], color: PremultipliedRgbaColor) {
        match color.alpha {
            0 => {}
            255 => pixels.fill(Self::from_rgb(color.red, color.green, color.blue)),
            alpha => {
                #[cfg(all(target_arch = "arm", target_feature = "neon"))]
                {
                    let src_luma = Self::luma(color.red, color.green, color.blue);
                    // safety: Gray8 is transparent over u8
                    let raw = unsafe { std::slice::from_raw_parts_mut(pixels.as_mut_ptr().cast::<u8>(), pixels.len()) };
                    let done = crate::simd_arm::blend_slice(raw, src_luma, alpha);
                    for pixel in &mut pixels[done..] {
                        pixel.blend_translucent(color);
                    }
                }
                #[cfg(not(all(target_arch = "arm", target_feature = "neon")))]
                {
                    let _ = alpha;
                    for pixel in pixels {
                        pixel.blend_translucent(color);
                    }
                }
            }
        }
    }

    fn blend_alpha_slice(pixels: &mut [Self], color: Color, alpha: &[u8]) {
        if color.alpha == 0 {
            return;
        }
        let len = pixels.len().min(alpha.len());
        #[cfg(all(target_arch = "arm", target_feature = "neon"))]
        {
            let fg_luma = Self::luma(color.red, color.green, color.blue);
            // safety: Gray8 is transparent over u8
            let raw = unsafe { std::slice::from_raw_parts_mut(pixels.as_mut_ptr().cast::<u8>(), len) };
            let done = crate::simd_arm::blend_alpha_slice(raw, fg_luma, color.alpha, &alpha[..len]);
            for (pixel, &cov) in pixels[done..len].iter_mut().zip(&alpha[done..len]) {
                pixel.blend(PremultipliedRgbaColor::new(color, cov));
            }
        }
        #[cfg(not(all(target_arch = "arm", target_feature = "neon")))]
        {
            for (pixel, &cov) in pixels[..len].iter_mut().zip(&alpha[..len]) {
                pixel.blend(PremultipliedRgbaColor::new(color, cov));
            }
        }
    }

    fn blend_texture_slice_luma(pixels: &mut [Self], source: &[u8]) {
        let len = pixels.len().min(source.len());
        // safety: Gray8 is transparent over u8
        let dst = unsafe { std::slice::from_raw_parts_mut(pixels.as_mut_ptr().cast::<u8>(), len) };
        dst.copy_from_slice(&source[..len]);
    }
}

/// predecoded 8 bit grayscale comic page sized to the panel
#[derive(Clone)]
pub struct GrayPage {
    pub id: u64,
    pub width: u32,
    pub height: u32,
    pub pixels: Arc<Vec<u8>>,
}

impl Compare for GrayPage {
    fn equal(a: &Self, _: &DisplayList, b: &Self, _: &DisplayList) -> bool {
        a.id == b.id && a.width == b.width && a.height == b.height && Arc::ptr_eq(&a.pixels, &b.pixels)
    }

    fn hash(value: &Self, _: &DisplayList, state: &mut impl Hasher) {
        value.id.hash(state);
        value.width.hash(state);
        value.height.hash(state);
    }
}

impl<C> Widget<C, state::Insert> for GrayPage
where
    C: Paint<Self, Scalar = f32>,
{
    type Response = ();

    fn build(self, mut ui: Ui<'_, C, state::Insert>) {
        let size = Size::new(self.width as f32, self.height as f32);
        ui.measure(move |_, constraints| Fit::new(Size::ZERO, constraints.constrain(size)));
        ui.paint(move |cx, area| cx.context_mut().paint(area, &self));
    }
}

pub fn paint_gray_page<B: PixelBuffer<Pixel = Gray8>>(
    renderer: &mut Renderer<B, Scanline>,
    area: LogicalRect,
    page: &GrayPage,
    invert: bool,
) {
    renderer.record(area).push(page.clone(), move |page, cx| {
        let width = page.width as i32;
        let height = page.height as i32;
        let ox = cx.bounds.x + (cx.bounds.width - width) / 2;
        let oy = cx.bounds.y + (cx.bounds.height - height) / 2;
        let pixels = Arc::clone(&page.pixels);
        cx.rasterize(
            (ox, oy, width, height, pixels, invert),
            |(ox, oy, width, height, pixels, invert), cx| {
                let stride = *width as usize;
                cx.for_each_span(|span| {
                    let y = span.y - *oy;
                    if y < 0 || y >= *height {
                        return;
                    }
                    let x0 = span.x - *ox;
                    let row = y as usize * stride;
                    if x0 >= 0 && x0 + span.pixels.len() as i32 <= *width && span.coverage == 255 {
                        let src = &pixels[row + x0 as usize..row + x0 as usize + span.pixels.len()];
                        // safety: Gray8 is transparent over u8
                        let dst = unsafe {
                            std::slice::from_raw_parts_mut(
                                span.pixels.as_mut_ptr().cast::<u8>(),
                                span.pixels.len(),
                            )
                        };
                        if *invert {
                            for (d, &s) in dst.iter_mut().zip(src) {
                                *d = !s;
                            }
                        } else {
                            dst.copy_from_slice(src);
                        }
                        return;
                    }
                    for (i, dst) in span.pixels.iter_mut().enumerate() {
                        let x = x0 + i as i32;
                        if x < 0 || x >= *width {
                            continue;
                        }
                        let raw = pixels[row + x as usize];
                        let luma = if *invert { !raw } else { raw };
                        if span.coverage == 255 {
                            dst.0 = luma;
                        } else {
                            let a = u16::from(span.coverage);
                            let inv = 255 - a;
                            dst.0 = ((u16::from(luma) * a + u16::from(dst.0) * inv + 127) / 255) as u8;
                        }
                    }
                });
            },
        );
    });
}
