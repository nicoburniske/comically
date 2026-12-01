use core::arch::arm::*;

/// deinterleaving neon rgb8 to rec601 luma8 (16 pixels per vld3q_u8)
pub fn rgb_to_luma(rgb: &[u8], out: &mut [u8]) {
    let pixels = (rgb.len() / 3).min(out.len());
    // safety: target_feature = "neon" is enabled for armv7 cortex-a7 builds
    unsafe {
        let wr = vdup_n_u8(77);
        let wg = vdup_n_u8(150);
        let wb = vdup_n_u8(29);
        let mut i = 0;
        while i + 16 <= pixels {
            let v = vld3q_u8(rgb.as_ptr().add(i * 3));
            let lo = vmlal_u8(
                vmlal_u8(vmull_u8(vget_low_u8(v.0), wr), vget_low_u8(v.1), wg),
                vget_low_u8(v.2),
                wb,
            );
            let hi = vmlal_u8(
                vmlal_u8(vmull_u8(vget_high_u8(v.0), wr), vget_high_u8(v.1), wg),
                vget_high_u8(v.2),
                wb,
            );
            let y = vcombine_u8(vshrn_n_u16::<8>(lo), vshrn_n_u16::<8>(hi));
            vst1q_u8(out.as_mut_ptr().add(i), y);
            i += 16;
        }
        while i < pixels {
            let b = i * 3;
            out[i] = ((77 * u16::from(rgb[b]) + 150 * u16::from(rgb[b + 1]) + 29 * u16::from(rgb[b + 2])) >> 8) as u8;
            i += 1;
        }
    }
}

/// deinterleaving neon rgba8 to rec601 luma8 (16 pixels per vld4q_u8)
pub fn rgba_to_luma(rgba: &[u8], out: &mut [u8]) {
    let pixels = (rgba.len() / 4).min(out.len());
    // safety: target_feature = "neon" is enabled for armv7 cortex-a7 builds
    unsafe {
        let wr = vdup_n_u8(77);
        let wg = vdup_n_u8(150);
        let wb = vdup_n_u8(29);
        let mut i = 0;
        while i + 16 <= pixels {
            let v = vld4q_u8(rgba.as_ptr().add(i * 4));
            let lo = vmlal_u8(
                vmlal_u8(vmull_u8(vget_low_u8(v.0), wr), vget_low_u8(v.1), wg),
                vget_low_u8(v.2),
                wb,
            );
            let hi = vmlal_u8(
                vmlal_u8(vmull_u8(vget_high_u8(v.0), wr), vget_high_u8(v.1), wg),
                vget_high_u8(v.2),
                wb,
            );
            let y = vcombine_u8(vshrn_n_u16::<8>(lo), vshrn_n_u16::<8>(hi));
            vst1q_u8(out.as_mut_ptr().add(i), y);
            i += 16;
        }
        while i < pixels {
            let b = i * 4;
            out[i] =
                ((77 * u16::from(rgba[b]) + 150 * u16::from(rgba[b + 1]) + 29 * u16::from(rgba[b + 2])) >> 8) as u8;
            i += 1;
        }
    }
}

/// neon vertical convolution row (16 columns per loop, widening u8x8 into u16x8)
pub fn convolve_vertical_row(src: &[u8], src_w: usize, start_y: usize, weights: &[u16], dst_row: &mut [u8]) {
    // safety: target_feature = "neon" is enabled and callers bound slices to src_w
    unsafe {
        let half = vdupq_n_u16(128);
        let mut x = 0;
        while x + 16 <= src_w {
            let mut acc_lo = half;
            let mut acc_hi = half;
            for (k, &w) in weights.iter().enumerate() {
                if w == 0 {
                    continue;
                }
                let px = vld1q_u8(src.as_ptr().add((start_y + k) * src_w + x));
                if w <= 255 {
                    let wv = vdup_n_u8(w as u8);
                    acc_lo = vmlal_u8(acc_lo, vget_low_u8(px), wv);
                    acc_hi = vmlal_u8(acc_hi, vget_high_u8(px), wv);
                } else {
                    let wv = vdupq_n_u16(w);
                    acc_lo = vmlaq_u16(acc_lo, vmovl_u8(vget_low_u8(px)), wv);
                    acc_hi = vmlaq_u16(acc_hi, vmovl_u8(vget_high_u8(px)), wv);
                }
            }
            let out = vcombine_u8(vshrn_n_u16::<8>(acc_lo), vshrn_n_u16::<8>(acc_hi));
            vst1q_u8(dst_row.as_mut_ptr().add(x), out);
            x += 16;
        }
        while x < src_w {
            let mut acc = 128u32;
            for (k, &w) in weights.iter().enumerate() {
                acc += u32::from(src[(start_y + k) * src_w + x]) * u32::from(w);
            }
            dst_row[x] = (acc >> 8) as u8;
            x += 1;
        }
    }
}

/// 8 bit saturating neon 8x8 bayer dither over a strided rect (4 ops per 16 pixels)
pub fn bayer_dither_16(pixels: &mut [u8], stride: usize, width: usize, height: usize) {
    // split signed bayer offsets [-8..=7] into saturating add (pos) and sub (neg)
    const POS: [[u8; 8]; 8] = [
        [0, 0, 0, 2, 0, 0, 0, 2],
        [4, 0, 6, 0, 4, 0, 6, 0],
        [0, 3, 0, 1, 0, 3, 0, 1],
        [7, 0, 5, 0, 7, 0, 5, 0],
        [0, 1, 0, 3, 0, 0, 0, 2],
        [5, 0, 7, 0, 4, 0, 6, 0],
        [0, 2, 0, 0, 0, 3, 0, 1],
        [6, 0, 4, 0, 7, 0, 5, 0],
    ];
    const NEG: [[u8; 8]; 8] = [
        [8, 0, 6, 0, 8, 0, 6, 0],
        [0, 4, 0, 2, 0, 4, 0, 2],
        [5, 0, 7, 0, 5, 0, 7, 0],
        [0, 1, 0, 3, 0, 1, 0, 3],
        [7, 0, 5, 0, 8, 0, 6, 0],
        [0, 3, 0, 1, 0, 4, 0, 2],
        [6, 0, 8, 0, 5, 0, 7, 0],
        [0, 2, 0, 4, 0, 1, 0, 3],
    ];

    // safety: target_feature = "neon" is enabled for armv7 cortex-a7 builds
    unsafe {
        for y in 0..height {
            let p = POS[y & 7];
            let n = NEG[y & 7];
            let pos_arr = [
                p[0], p[1], p[2], p[3], p[4], p[5], p[6], p[7], p[0], p[1], p[2], p[3], p[4], p[5], p[6], p[7],
            ];
            let neg_arr = [
                n[0], n[1], n[2], n[3], n[4], n[5], n[6], n[7], n[0], n[1], n[2], n[3], n[4], n[5], n[6], n[7],
            ];
            let pos_v = vld1q_u8(pos_arr.as_ptr());
            let neg_v = vld1q_u8(neg_arr.as_ptr());

            let row = &mut pixels[y * stride..y * stride + width];
            let mut x = 0;
            while x + 16 <= width {
                let ptr = row.as_mut_ptr().add(x);
                let v = vld1q_u8(ptr);
                let d = vqsubq_u8(vqaddq_u8(v, pos_v), neg_v);
                // hi = d >> 4; vsliq_n_u8::<4>(hi, hi) computes (hi << 4) | hi in 1 op
                let hi = vshrq_n_u8::<4>(d);
                let q = vsliq_n_u8::<4>(hi, hi);
                vst1q_u8(ptr, q);
                x += 16;
            }
            while x < width {
                let v = row[x].saturating_add(p[x & 7]).saturating_sub(n[x & 7]);
                let hi = v >> 4;
                row[x] = (hi << 4) | hi;
                x += 1;
            }
        }
    }
}

/// neon translucent fill on 8 bit grayscale using vmull_u8 + vrshrn_n_u16
pub fn blend_slice(pixels: &mut [u8], src_luma: u8, alpha: u8) -> usize {
    let len = pixels.len();
    let mut i = 0;
    // safety: target_feature = "neon" is enabled for armv7 cortex-a7 builds
    unsafe {
        let src = vdup_n_u8(src_luma);
        let inv = vdup_n_u8(255 - alpha);
        while i + 16 <= len {
            let ptr = pixels.as_mut_ptr().add(i);
            let dst = vld1q_u8(ptr);
            let lo = vqadd_u8(src, vrshrn_n_u16::<8>(vmull_u8(vget_low_u8(dst), inv)));
            let hi = vqadd_u8(src, vrshrn_n_u16::<8>(vmull_u8(vget_high_u8(dst), inv)));
            vst1q_u8(ptr, vcombine_u8(lo, hi));
            i += 16;
        }
        while i + 8 <= len {
            let ptr = pixels.as_mut_ptr().add(i);
            let dst = vld1_u8(ptr);
            let out = vqadd_u8(src, vrshrn_n_u16::<8>(vmull_u8(dst, inv)));
            vst1_u8(ptr, out);
            i += 8;
        }
    }
    i
}

/// neon alpha coverage blend on 8 bit grayscale with zero/opaque skips and black text fast path
pub fn blend_alpha_slice(pixels: &mut [u8], fg_luma: u8, color_alpha: u8, coverage: &[u8]) -> usize {
    let len = pixels.len().min(coverage.len());
    let opaque = color_alpha == u8::MAX;
    let mut i = 0;
    // safety: target_feature = "neon" is enabled for armv7 cortex-a7 builds
    unsafe {
        let ca = vdup_n_u8(color_alpha);
        let fg = vdup_n_u8(fg_luma);

        if fg_luma == 0 {
            while i + 8 <= len {
                let bits = u64::from_ne_bytes(core::ptr::read_unaligned(coverage.as_ptr().add(i).cast()));
                if bits == 0 {
                    i += 8;
                    continue;
                }
                let ptr = pixels.as_mut_ptr().add(i);
                if opaque && bits == u64::MAX {
                    vst1_u8(ptr, fg);
                    i += 8;
                    continue;
                }
                let dst = vld1_u8(ptr);
                let cov = vld1_u8(coverage.as_ptr().add(i));
                let alpha = if opaque { cov } else { vrshrn_n_u16::<8>(vmull_u8(cov, ca)) };
                let inv = vmvn_u8(alpha);
                vst1_u8(ptr, vrshrn_n_u16::<8>(vmull_u8(dst, inv)));
                i += 8;
            }
            return i;
        }

        while i + 8 <= len {
            let bits = u64::from_ne_bytes(core::ptr::read_unaligned(coverage.as_ptr().add(i).cast()));
            if bits == 0 {
                i += 8;
                continue;
            }
            let ptr = pixels.as_mut_ptr().add(i);
            if opaque && bits == u64::MAX {
                vst1_u8(ptr, fg);
                i += 8;
                continue;
            }
            let dst = vld1_u8(ptr);
            let cov = vld1_u8(coverage.as_ptr().add(i));
            let alpha = if opaque { cov } else { vrshrn_n_u16::<8>(vmull_u8(cov, ca)) };
            let inv = vmvn_u8(alpha);
            let out = vrshrn_n_u16::<8>(vqaddq_u16(vmull_u8(dst, inv), vmull_u8(fg, alpha)));
            vst1_u8(ptr, out);
            i += 8;
        }
    }
    i
}
