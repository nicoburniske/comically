#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PanelRect {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
}

/// detect the manga panel containing normalized point (u, v) in a luma8 page
pub fn detect_panel(luma: &[u8], w: usize, h: usize, u: f32, v: f32) -> PanelRect {
    if w < 64 || h < 64 || luma.len() < w * h {
        return PanelRect { x: 0, y: 0, w, h };
    }

    // trim black pillarbox or letterbox bars so they do not pollute gutters or block cuts
    let is_dark_col = |x: usize| {
        let mut dark = 0usize;
        let mut total = 0usize;
        for y in (0..h).step_by(4) {
            if luma[y * w + x] < 25 {
                dark += 1;
            }
            total += 1;
        }
        dark * 50 >= total * 49
    };
    let is_dark_row = |y: usize| {
        let row = y * w;
        let mut dark = 0usize;
        let mut total = 0usize;
        for x in (0..w).step_by(4) {
            if luma[row + x] < 25 {
                dark += 1;
            }
            total += 1;
        }
        dark * 50 >= total * 49
    };
    let max_tx = w * 3 / 10;
    let max_ty = h * 3 / 10;
    let mut tx0 = 0usize;
    let mut tx1 = w;
    while tx0 < max_tx && is_dark_col(tx0) {
        tx0 += 1;
    }
    while tx1 > w - max_tx && is_dark_col(tx1 - 1) {
        tx1 -= 1;
    }
    let mut ty0 = 0usize;
    let mut ty1 = h;
    while ty0 < max_ty && is_dark_row(ty0) {
        ty0 += 1;
    }
    while ty1 > h - max_ty && is_dark_row(ty1 - 1) {
        ty1 -= 1;
    }
    let h_bars = tx0 >= 4 || w - tx1 >= 4;
    let v_bars = ty0 >= 4 || h - ty1 >= 4;
    let (px0, py0, px1, py1) = match (h_bars, v_bars) {
        (true, false) => (tx0, 0, tx1, h),
        (false, true) => (0, ty0, w, ty1),
        _ => (0, 0, w, h),
    };
    let pw = px1 - px0;
    let ph = py1 - py0;
    if pw < 64 || ph < 64 {
        return PanelRect { x: 0, y: 0, w, h };
    }

    // estimate gutter polarity and luma from active page edges via histogram
    let mut hist = [0u32; 256];
    let mut border_total = 0u32;
    for y in [py0, py0 + 1, py1 - 2, py1 - 1] {
        let row = y * w;
        for x in (px0..px1).step_by(4) {
            hist[usize::from(luma[row + x])] += 1;
            border_total += 1;
        }
    }
    for y in (py0..py1).step_by(4) {
        let row = y * w;
        for x in [px0, px0 + 1, px1 - 2, px1 - 1] {
            hist[usize::from(luma[row + x])] += 1;
            border_total += 1;
        }
    }
    let dark_border: u32 = hist[..35].iter().sum();
    let dark_gutter = dark_border * 4 >= border_total * 3;
    let threshold = if dark_gutter {
        let mut acc = 0u32;
        let mut med = 0u8;
        let half = dark_border / 2;
        for (val, &count) in hist[..35].iter().enumerate() {
            acc += count;
            if acc >= half {
                med = val as u8;
                break;
            }
        }
        med.saturating_add(24)
    } else {
        let light_border: u32 = hist[160..].iter().sum();
        let mut gutter_luma = 250u8;
        if light_border * 5 >= border_total {
            let mut acc = 0u32;
            let half = light_border / 2;
            for (i, &count) in hist[160..].iter().enumerate() {
                acc += count;
                if acc >= half {
                    gutter_luma = (160 + i) as u8;
                    break;
                }
            }
        }
        gutter_luma.saturating_sub(24)
    };

    // downsample to a compact binary grid where 1 is content and 0 is gutter
    let scale = (pw.max(ph) / 550).max(1);
    let gw = (pw / scale).max(1);
    let gh = (ph / scale).max(1);
    let min_hits = (scale * scale / 3).max(1);
    let mut grid = vec![0u8; gw * gh];
    for gy in 0..gh {
        let sy0 = py0 + gy * scale;
        let grow = gy * gw;
        for gx in 0..gw {
            let sx0 = px0 + gx * scale;
            let mut hits = 0usize;
            'cell: for dy in 0..scale {
                let row = (sy0 + dy) * w + sx0;
                for dx in 0..scale {
                    let px = luma[row + dx];
                    let is_content = if dark_gutter { px > threshold } else { px < threshold };
                    if is_content {
                        hits += 1;
                        if hits >= min_hits {
                            grid[grow + gx] = 1;
                            break 'cell;
                        }
                    }
                }
            }
        }
    }

    let abs_x = (u.clamp(0.0, 1.0) * w as f32) as usize;
    let abs_y = (v.clamp(0.0, 1.0) * h as f32) as usize;
    let tx = (abs_x.saturating_sub(px0) / scale).min(gw - 1);
    let ty = (abs_y.saturating_sub(py0) / scale).min(gh - 1);
    let page_area = gw * gh;
    let min_dim_x = (gw / 10).max(6);
    let min_dim_y = (gh / 10).max(6);
    let min_gap = (gw.min(gh) / 160).max(1);

    // stage 1: iterative xy cut following only the branch containing (tx, ty)
    let (mut rx0, mut ry0, mut rx1, mut ry1) = (0usize, 0usize, gw, gh);
    let (mut cur_tx, mut cur_ty) = (tx, ty);
    loop {
        while ry0 + 1 < ry1 && (rx0..rx1).all(|x| grid[ry0 * gw + x] == 0) {
            ry0 += 1;
        }
        while ry1 > ry0 + 1 && (rx0..rx1).all(|x| grid[(ry1 - 1) * gw + x] == 0) {
            ry1 -= 1;
        }
        while rx0 + 1 < rx1 && (ry0..ry1).all(|y| grid[y * gw + rx0] == 0) {
            rx0 += 1;
        }
        while rx1 > rx0 + 1 && (ry0..ry1).all(|y| grid[y * gw + rx1 - 1] == 0) {
            rx1 -= 1;
        }
        cur_tx = cur_tx.clamp(rx0, rx1.saturating_sub(1));
        cur_ty = cur_ty.clamp(ry0, ry1.saturating_sub(1));

        // check that a half has real content spanning at least 55% along the cut axis
        let valid_half = |ax0: usize, ay0: usize, ax1: usize, ay1: usize, horizontal_cut: bool| -> bool {
            let area = (ax1 - ax0) * (ay1 - ay0);
            let need = (area / 40).max(4);
            let mut count = 0usize;
            let (mut smin, mut smax) = (usize::MAX, 0usize);
            for y in ay0..ay1 {
                let row = y * gw;
                for x in ax0..ax1 {
                    if grid[row + x] != 0 {
                        count += 1;
                        let coord = if horizontal_cut { x } else { y };
                        smin = smin.min(coord);
                        smax = smax.max(coord + 1);
                    }
                }
            }
            if count < need || smin >= smax {
                return false;
            }
            let cut_len = if horizontal_cut { ax1 - ax0 } else { ay1 - ay0 };
            (smax - smin) * 100 >= cut_len * 55
        };

        let mut best_h: Option<(usize, usize, usize)> = None;
        let mut best_v: Option<(usize, usize, usize)> = None;
        for soft in [false, true] {
            if best_h.is_some() || best_v.is_some() {
                break;
            }
            let is_gutter_line = |pos: usize, horizontal: bool| -> bool {
                let (a0, a1) = if horizontal { (rx0, rx1) } else { (ry0, ry1) };
                let len = a1 - a0;
                let max_bridge = if soft { len / 6 } else { 0 };
                let cell = |i: usize| if horizontal { grid[pos * gw + i] } else { grid[i * gw + pos] };
                if soft {
                    let edge = 3.min(len / 4);
                    if (a0..a0 + edge).any(|i| cell(i) != 0) || (a1 - edge..a1).any(|i| cell(i) != 0) {
                        return false;
                    }
                }
                let mut hits = 0usize;
                for i in a0..a1 {
                    if cell(i) != 0 {
                        hits += 1;
                        if hits > max_bridge {
                            return false;
                        }
                    }
                }
                true
            };

            if ry1 - ry0 >= min_dim_y * 2 + min_gap {
                let mut y = ry0 + min_dim_y;
                let limit = ry1 - min_dim_y;
                while y < limit {
                    if is_gutter_line(y, true) {
                        let start = y;
                        while y < limit && is_gutter_line(y, true) {
                            y += 1;
                        }
                        let len = y - start;
                        if len >= min_gap
                            && best_h.is_none_or(|(bl, _, _)| len > bl)
                            && valid_half(rx0, ry0, rx1, start, true)
                            && valid_half(rx0, y, rx1, ry1, true)
                        {
                            best_h = Some((len, start, y));
                        }
                    } else {
                        y += 1;
                    }
                }
            }

            if rx1 - rx0 >= min_dim_x * 2 + min_gap {
                let mut x = rx0 + min_dim_x;
                let limit = rx1 - min_dim_x;
                while x < limit {
                    if is_gutter_line(x, false) {
                        let start = x;
                        while x < limit && is_gutter_line(x, false) {
                            x += 1;
                        }
                        let len = x - start;
                        if len >= min_gap
                            && best_v.is_none_or(|(bl, _, _)| len > bl)
                            && valid_half(rx0, ry0, start, ry1, false)
                            && valid_half(x, ry0, rx1, ry1, false)
                        {
                            best_v = Some((len, start, x));
                        }
                    } else {
                        x += 1;
                    }
                }
            }
        }

        let pick_h = match (best_h, best_v) {
            (Some((hl, _, _)), Some((vl, _, _))) => Some(hl >= vl),
            (Some(_), None) => Some(true),
            (None, Some(_)) => Some(false),
            (None, None) => None,
        };
        match pick_h {
            Some(true) => {
                let (_, s, e) = best_h.unwrap();
                if cur_ty < (s + e) / 2 {
                    ry1 = s;
                } else {
                    ry0 = e;
                }
            }
            Some(false) => {
                let (_, s, e) = best_v.unwrap();
                if cur_tx < (s + e) / 2 {
                    rx1 = s;
                } else {
                    rx0 = e;
                }
            }
            None => break,
        }
        cur_tx = cur_tx.clamp(rx0, rx1.saturating_sub(1));
        cur_ty = cur_ty.clamp(ry0, ry1.saturating_sub(1));
    }

    let r_area = (rx1 - rx0) * (ry1 - ry0);

    // stage 2: 8 connected edge seeded gutter flood to separate slanted panels
    let mut stack = Vec::with_capacity((rx1 - rx0) + (ry1 - ry0));
    for x in rx0..rx1 {
        for y in [ry0, ry1 - 1] {
            let idx = y * gw + x;
            if grid[idx] == 0 {
                grid[idx] = 2;
                stack.push((x, y));
            }
        }
    }
    for y in ry0 + 1..ry1.saturating_sub(1) {
        for x in [rx0, rx1 - 1] {
            let idx = y * gw + x;
            if grid[idx] == 0 {
                grid[idx] = 2;
                stack.push((x, y));
            }
        }
    }
    while let Some((x, y)) = stack.pop() {
        for dy in [-1isize, 0, 1] {
            let ny = y as isize + dy;
            if ny < ry0 as isize || ny >= ry1 as isize {
                continue;
            }
            for dx in [-1isize, 0, 1] {
                if dx == 0 && dy == 0 {
                    continue;
                }
                let nx = x as isize + dx;
                if nx >= rx0 as isize && nx < rx1 as isize {
                    let idx = ny as usize * gw + nx as usize;
                    if grid[idx] == 0 {
                        grid[idx] = 2;
                        stack.push((nx as usize, ny as usize));
                    }
                }
            }
        }
    }

    // collect all 4 connected panel components inside the xy region
    let ltx = tx.clamp(rx0, rx1 - 1);
    let lty = ty.clamp(ry0, ry1 - 1);
    let min_pw = (gw / 16).max(6);
    let min_ph = (gh / 18).max(6);
    let mut panels: Vec<(usize, usize, usize, usize, bool)> = Vec::new();
    for sy in ry0..ry1 {
        let row = sy * gw;
        for sx in rx0..rx1 {
            if grid[row + sx] >= 2 {
                continue;
            }
            grid[row + sx] = 3;
            stack.push((sx, sy));
            let (mut cx0, mut cy0, mut cx1, mut cy1) = (sx, sy, sx + 1, sy + 1);
            let mut c_pixels = 0usize;
            let mut hit_tap = false;
            while let Some((x, y)) = stack.pop() {
                c_pixels += 1;
                if x == ltx && y == lty {
                    hit_tap = true;
                }
                cx0 = cx0.min(x);
                cy0 = cy0.min(y);
                cx1 = cx1.max(x + 1);
                cy1 = cy1.max(y + 1);
                for (nx, ny) in [
                    (x.wrapping_sub(1), y),
                    (x + 1, y),
                    (x, y.wrapping_sub(1)),
                    (x, y + 1),
                ] {
                    if nx >= rx0 && nx < rx1 && ny >= ry0 && ny < ry1 {
                        let idx = ny * gw + nx;
                        if grid[idx] < 2 {
                            grid[idx] = 3;
                            stack.push((nx, ny));
                        }
                    }
                }
            }
            let cw = cx1 - cx0;
            let ch = cy1 - cy0;
            let c_area = cw * ch;
            let solid = c_pixels * 100 >= c_area * 68;
            if cw >= min_pw
                && ch >= min_ph
                && c_area * 55 >= page_area
                && (solid || c_area * 100 >= r_area * 20)
            {
                panels.push((cx0, cy0, cx1, cy1, hit_tap));
            }
        }
    }

    // drop boxes mostly contained inside a larger panel box
    let mut i = 0;
    while i < panels.len() {
        let (ax0, ay0, ax1, ay1, _) = panels[i];
        let a_area = (ax1 - ax0) * (ay1 - ay0);
        let nested = panels.iter().enumerate().any(|(j, &(bx0, by0, bx1, by1, _))| {
            if i == j {
                return false;
            }
            let b_area = (bx1 - bx0) * (by1 - by0);
            if b_area <= a_area {
                return false;
            }
            let ix = ax1.min(bx1).saturating_sub(ax0.max(bx0));
            let iy = ay1.min(by1).saturating_sub(ay0.max(by0));
            ix * iy * 100 >= a_area * 85
        });
        if nested {
            panels.swap_remove(i);
        } else {
            i += 1;
        }
    }

    let mut chosen = (rx0, ry0, rx1, ry1);
    if panels.len() >= 2 || (panels.len() == 1 && r_area * 100 > page_area * 55) {
        if let Some(&(x0, y0, x1, y1, _)) = panels.iter().find(|&&(_, _, _, _, hit)| hit) {
            chosen = (x0, y0, x1, y1);
        } else if let Some(&(x0, y0, x1, y1, _)) = panels
            .iter()
            .filter(|&&(x0, y0, x1, y1, _)| ltx >= x0 && ltx < x1 && lty >= y0 && lty < y1)
            .min_by_key(|&&(x0, y0, x1, y1, _)| (x1 - x0) * (y1 - y0))
        {
            chosen = (x0, y0, x1, y1);
        } else if let Some(&(x0, y0, x1, y1, _)) = panels.iter().min_by_key(|&&(x0, y0, x1, y1, _)| {
            let dx = if ltx < x0 {
                x0 - ltx
            } else if ltx >= x1 {
                ltx + 1 - x1
            } else {
                0
            };
            let dy = if lty < y0 {
                y0 - lty
            } else if lty >= y1 {
                lty + 1 - y1
            } else {
                0
            };
            dx * dx + dy * dy
        }) {
            chosen = (x0, y0, x1, y1);
        }
    }

    // stage 3: fallback window centered on tap point when detection is degenerate
    let (mut bx0, mut by0, mut bx1, mut by1) = chosen;
    let b_area = (bx1 - bx0) * (by1 - by0);
    if b_area * 100 > page_area * 75 || b_area * 55 < page_area {
        let fw = (gw * 55 / 100).max(16);
        let fh = (gh * 55 / 100).max(16);
        bx0 = tx.saturating_sub(fw / 2).min(gw.saturating_sub(fw));
        by0 = ty.saturating_sub(fh / 2).min(gh.saturating_sub(fh));
        bx1 = (bx0 + fw).min(gw);
        by1 = (by0 + fh).min(gh);
    }

    // map back to source coordinates with one grid cell of margin
    let pad = scale;
    let x0 = px0 + (bx0 * scale).saturating_sub(pad);
    let y0 = py0 + (by0 * scale).saturating_sub(pad);
    let x1 = (px0 + bx1 * scale + pad).min(px1);
    let y1 = (py0 + by1 * scale + pad).min(py1);
    PanelRect {
        x: x0,
        y: y0,
        w: x1.saturating_sub(x0).max(1),
        h: y1.saturating_sub(y0).max(1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fill_rect(buf: &mut [u8], w: usize, x0: usize, y0: usize, x1: usize, y1: usize, val: u8) {
        for y in y0..y1 {
            buf[y * w + x0..y * w + x1].fill(val);
        }
    }

    fn draw_panel(buf: &mut [u8], w: usize, x0: usize, y0: usize, x1: usize, y1: usize, border: u8, fill: u8) {
        fill_rect(buf, w, x0, y0, x1, y1, border);
        fill_rect(buf, w, x0 + 5, y0 + 5, x1 - 5, y1 - 5, fill);
    }

    #[test]
    fn detects_grid_on_offwhite_paper_and_dark_gutters() {
        let (w, h) = (1200, 1800);
        // cream scanned paper at luma 220
        let mut page = vec![220u8; w * h];
        draw_panel(&mut page, w, 60, 60, 1140, 560, 15, 160);
        draw_panel(&mut page, w, 60, 600, 580, 1740, 15, 140);
        draw_panel(&mut page, w, 620, 600, 1140, 1740, 15, 170);

        let top = detect_panel(&page, w, h, 0.5, 0.16);
        assert!(top.x <= 70 && top.y <= 70 && top.w >= 1040 && top.h >= 480 && top.h <= 540);

        let left = detect_panel(&page, w, h, 0.25, 0.65);
        assert!(left.x <= 70 && left.y >= 580 && left.w >= 500 && left.w <= 560 && left.h >= 1100);

        // dark gutter flashback page
        let mut dark = vec![14u8; w * h];
        draw_panel(&mut dark, w, 60, 60, 1140, 860, 240, 170);
        draw_panel(&mut dark, w, 60, 920, 1140, 1740, 240, 190);
        let d_top = detect_panel(&dark, w, h, 0.5, 0.25);
        assert!(d_top.y <= 70 && d_top.h >= 780 && d_top.h <= 840);

        // pillarboxed black bars on left and right must not block horizontal cuts
        let mut boxed = vec![245u8; w * h];
        fill_rect(&mut boxed, w, 0, 0, 120, h, 0);
        fill_rect(&mut boxed, w, w - 120, 0, w, h, 0);
        draw_panel(&mut boxed, w, 160, 60, 1040, 840, 15, 160);
        draw_panel(&mut boxed, w, 160, 900, 1040, 1740, 15, 150);
        let b_top = detect_panel(&boxed, w, h, 0.5, 0.25);
        assert!(b_top.x >= 145 && b_top.w <= 910 && b_top.y <= 70 && b_top.h >= 760 && b_top.h <= 820);
    }

    #[test]
    fn handles_slanted_bridged_and_white_sky_panels() {
        let (w, h) = (1200, 1800);

        // slanted panels including a smaller corner sub panel
        let mut slanted = vec![250u8; w * h];
        for y in 70..860 {
            let split = 480 + ((y - 70) * 260) / 790;
            for x in 70..1130 {
                if x < split - 18 {
                    if y < 560 {
                        slanted[y * w + x] = 170;
                    } else if y > 600 {
                        slanted[y * w + x] = 150;
                    }
                } else if x > split + 18 {
                    slanted[y * w + x] = 130;
                }
            }
        }
        draw_panel(&mut slanted, w, 70, 910, 1130, 1730, 10, 180);
        let s_left = detect_panel(&slanted, w, h, 0.22, 0.20);
        let s_mid = detect_panel(&slanted, w, h, 0.25, 0.41);
        let s_right = detect_panel(&slanted, w, h, 0.78, 0.25);
        // tapping whitespace right above the slanted right panel must still pick it
        let s_right_ws = detect_panel(&slanted, w, h, 0.78, 0.03);
        assert!(s_left.x <= 80 && s_left.w < 700 && s_left.h < 530);
        assert!(s_mid.x <= 80 && s_mid.y >= 580 && s_mid.w < 750 && s_mid.h < 300);
        assert!(s_right.x >= 450 && s_right.w < 750 && s_right.h < 840);
        assert_eq!(s_right_ws, s_right);

        // speech bubble bridging horizontal gutter
        let mut bridged = vec![250u8; w * h];
        draw_panel(&mut bridged, w, 70, 70, 1130, 840, 10, 170);
        draw_panel(&mut bridged, w, 70, 890, 1130, 1730, 10, 150);
        fill_rect(&mut bridged, w, 560, 790, 640, 940, 20);
        let b_top = detect_panel(&bridged, w, h, 0.3, 0.25);
        assert!(b_top.y <= 80 && b_top.h >= 740 && b_top.h <= 830);

        // bordered panel with wide white sky band must not split
        let mut sky = vec![250u8; w * h];
        draw_panel(&mut sky, w, 70, 70, 1130, 1100, 10, 250);
        fill_rect(&mut sky, w, 75, 75, 1125, 280, 150);
        fill_rect(&mut sky, w, 75, 820, 1125, 1095, 130);
        draw_panel(&mut sky, w, 70, 1150, 1130, 1730, 10, 170);
        let sky_top = detect_panel(&sky, w, h, 0.5, 0.3);
        assert!(sky_top.y <= 80 && sky_top.h >= 1000 && sky_top.h <= 1080);
    }

    #[test]
    fn full_bleed_falls_back_to_window() {
        let (w, h) = (1200, 1800);
        let bleed = vec![120u8; w * h];
        let rect = detect_panel(&bleed, w, h, 0.5, 0.5);
        assert!(rect.w >= 600 && rect.w <= 720 && rect.h >= 900 && rect.h <= 1060);
    }
}
