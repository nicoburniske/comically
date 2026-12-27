use std::{
    hash::{Hash, Hasher},
    sync::Arc,
};

use blit::{Content, Fit, Size, Ui};
use blit_cpu::{Pixel, PremultipliedRgbaColor};
use blit_gui::{
    color::Color,
    display_list::{Compare, DisplayList},
};

use crate::platform::Context;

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
}

/// predecoded 8 bit grayscale comic page sized to the panel
#[derive(Clone)]
pub struct GrayPage {
    pub id: u64,
    pub width: u32,
    pub height: u32,
    pub pixels: Arc<Vec<u8>>,
}

impl Content<Context> for GrayPage {
    fn insert(self, ui: &mut Ui<'_, Context>) {
        ui.fit(Fit::loose(Size::new(self.width as f32, self.height as f32)));
        ui.paint(move |cx, area| {
            struct PageInput {
                page: GrayPage,
                invert: bool,
            }

            impl Compare for PageInput {
                fn equal(a: &Self, _: &DisplayList, b: &Self, _: &DisplayList) -> bool {
                    a.invert == b.invert
                        && a.page.id == b.page.id
                        && a.page.width == b.page.width
                        && a.page.height == b.page.height
                        && Arc::ptr_eq(&a.page.pixels, &b.page.pixels)
                }

                fn hash(value: &Self, _: &DisplayList, state: &mut impl Hasher) {
                    value.invert.hash(state);
                    value.page.id.hash(state);
                    value.page.width.hash(state);
                    value.page.height.hash(state);
                }
            }

            let invert = cfg!(all(target_os = "linux", target_arch = "arm")) && cx.context().settings.dark_mode;
            let input = PageInput {
                page: self.clone(),
                invert,
            };
            cx.platform_mut().record(area).push(input, |input, cx| {
                let width = input.page.width as i32;
                let height = input.page.height as i32;
                let ox = cx.bounds.x + (cx.bounds.width - width) / 2;
                let oy = cx.bounds.y + (cx.bounds.height - height) / 2;
                let pixels = Arc::clone(&input.page.pixels);
                cx.rasterize(
                    (ox, oy, width, height, pixels, input.invert),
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
        });
    }
}
