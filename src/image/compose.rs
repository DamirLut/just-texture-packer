use crate::core::types::{PlacedFrame, Rect};

/// Rotates RGBA data 90° clockwise.
pub fn rotate_cw(data: &[u8], width: u32, height: u32) -> Vec<u8> {
    let (width, height) = (width as usize, height as usize);
    let mut out = vec![0u8; width * height * 4];
    for y in 0..width {
        for x in 0..height {
            let src = ((height - 1 - x) * width + y) * 4;
            let dst = (y * height + x) * 4;
            out[dst..dst + 4].copy_from_slice(&data[src..src + 4]);
        }
    }
    out
}

/// Draws every placed frame into one RGBA page buffer and replicates the edge pixels
/// (`extrude`), so sampling never bleeds into neighbouring sprites.
pub fn compose_page(width: u32, height: u32, placed: &[PlacedFrame<'_>], extrude: u32) -> Vec<u8> {
    let mut page = vec![0u8; width as usize * height as usize * 4];
    for item in placed {
        let frame = &item.frame.trimmed;
        let rotated;
        let data: &[u8] = if item.rotated {
            rotated = rotate_cw(&frame.data, frame.width, frame.height);
            &rotated
        } else {
            &frame.data
        };
        blit(&mut page, width, height, data, item.rect);
    }
    if extrude > 0 {
        for item in placed {
            extrude_rect(&mut page, width, height, item.rect, extrude);
        }
    }
    page
}

fn blit(page: &mut [u8], page_width: u32, page_height: u32, data: &[u8], rect: Rect) {
    let row_bytes = rect.w as usize * 4;
    for y in 0..rect.h {
        let dy = rect.y + y;
        if dy >= page_height {
            continue;
        }
        let src_start = y as usize * row_bytes;
        let dst_start = (dy * page_width + rect.x) as usize * 4;
        let copy = row_bytes.min(page.len().saturating_sub(dst_start));
        page[dst_start..dst_start + copy].copy_from_slice(&data[src_start..src_start + copy]);
    }
}

/// Fills the border around `rect` with the nearest edge pixels (clamped to the page).
fn extrude_rect(page: &mut [u8], page_width: u32, page_height: u32, rect: Rect, extrude: u32) {
    let left = rect.x.saturating_sub(extrude);
    let right = (rect.x + rect.w + extrude).min(page_width);
    let top = rect.y.saturating_sub(extrude);
    let bottom = (rect.y + rect.h + extrude).min(page_height);

    // The horizontal pass extends the top and bottom rows across the full extruded width,
    // so the vertical pass below also fixes the corners.
    for d in 1..=extrude {
        let above = rect.y as i64 - d as i64;
        if above >= top as i64 {
            copy_row(page, page_width, rect.y, above as u32, left, right);
        }
        let below = rect.y + rect.h - 1 + d;
        if below < bottom {
            copy_row(page, page_width, rect.y + rect.h - 1, below, left, right);
        }
    }

    for d in 1..=extrude {
        let left_col = rect.x as i64 - d as i64;
        if left_col >= left as i64 {
            copy_column(page, page_width, rect.x, left_col as u32, top, bottom);
        }
        let right_col = rect.x + rect.w - 1 + d;
        if right_col < right {
            copy_column(
                page,
                page_width,
                rect.x + rect.w - 1,
                right_col,
                top,
                bottom,
            );
        }
    }
}

fn copy_row(page: &mut [u8], page_width: u32, src_row: u32, dst_row: u32, from_x: u32, to_x: u32) {
    let src_start = (src_row * page_width + from_x) as usize * 4;
    let dst_start = (dst_row * page_width + from_x) as usize * 4;
    let len = (to_x - from_x) as usize * 4;
    page.copy_within(src_start..src_start + len, dst_start);
}

fn copy_column(
    page: &mut [u8],
    page_width: u32,
    src_col: u32,
    dst_col: u32,
    from_y: u32,
    to_y: u32,
) {
    for y in from_y..to_y {
        let src = (y * page_width + src_col) as usize * 4;
        let dst = (y * page_width + dst_col) as usize * 4;
        page.copy_within(src..src + 4, dst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::types::{Frame, TrimmedFrame};

    fn placed<'a>(frame: &'a Frame, page: usize, rect: Rect, rotated: bool) -> PlacedFrame<'a> {
        PlacedFrame {
            frame,
            page,
            rect,
            rotated,
        }
    }

    fn sprite(width: u32, height: u32, fill: impl Fn(usize) -> u8) -> Frame {
        let mut data = vec![0; width as usize * height as usize * 4];
        for i in 0..width as usize * height as usize {
            data[i * 4] = fill(i);
            data[i * 4 + 3] = 255;
        }
        Frame {
            trimmed: TrimmedFrame {
                data,
                width,
                height,
                offset_x: 0,
                offset_y: 0,
                source_width: width,
                source_height: height,
                trimmed: false,
                file: String::new(),
            },
            name: "r".to_string(),
            index: 0,
            animation: None,
            duration: 0.0,
            source: "r".to_string(),
        }
    }

    #[test]
    fn rotate_cw_maps_src_x_y_to_h_minus_1_y_x() {
        let src: Vec<u8> = (1..=6u8).flat_map(|red| [red, 0, 0, 255]).collect();
        let rotated = rotate_cw(&src, 3, 2);
        let pixel = |x: usize, y: usize| rotated[(y * 2 + x) * 4];
        assert_eq!(
            [
                pixel(0, 0),
                pixel(1, 0),
                pixel(0, 1),
                pixel(1, 1),
                pixel(0, 2),
                pixel(1, 2)
            ],
            [4, 1, 5, 2, 6, 3]
        );
    }

    #[test]
    fn rotated_frames_follow_pixi_rotate_2_sampling() {
        // Pixi maps sprite pixel (sx, sy) of a rotated frame to atlas (x + h - 1 - sy, y + sx).
        let sprite = sprite(2, 3, |i| i as u8 + 1);
        let page = compose_page(
            8,
            8,
            &[placed(
                &sprite,
                0,
                Rect {
                    x: 1,
                    y: 1,
                    w: 3,
                    h: 2,
                },
                true,
            )],
            0,
        );
        for sy in 0..3 {
            for sx in 0..2 {
                let (ax, ay) = ((1 + 3 - 1 - sy) as usize, (1 + sx) as usize);
                assert_eq!(page[(ay * 8 + ax) * 4], (sy * 2 + sx + 1) as u8);
            }
        }
    }

    #[test]
    fn blits_sprites_and_extrudes_their_edges() {
        let sprite = sprite(2, 2, |_| 255);
        let page = compose_page(
            8,
            8,
            &[placed(
                &sprite,
                0,
                Rect {
                    x: 3,
                    y: 3,
                    w: 2,
                    h: 2,
                },
                false,
            )],
            1,
        );
        let alpha = |x: usize, y: usize| page[(y * 8 + x) * 4 + 3];
        for (x, y) in [(3, 3), (4, 4), (2, 3), (5, 4), (3, 2), (4, 5), (2, 2)] {
            assert_eq!(alpha(x, y), 255);
        }
        assert_eq!(alpha(1, 3), 0);
    }
}
