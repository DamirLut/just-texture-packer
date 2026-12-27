use crate::config::schema::{CropAnimations, CropMode, CropOptions};
use crate::core::types::{RawFrame, Rect, TrimmedFrame};

/// Bounding box of the pixels whose alpha is above `threshold`.
pub fn alpha_bbox(data: &[u8], width: u32, height: u32, threshold: u32) -> Option<Rect> {
    let (mut min_x, mut min_y) = (width as i64, height as i64);
    let (mut max_x, mut max_y) = (-1, -1);
    for y in 0..height {
        let row_start = (y * width * 4) as usize;
        for x in 0..width {
            if data[row_start + x as usize * 4 + 3] > threshold as u8 {
                min_x = min_x.min(x as i64);
                max_x = max_x.max(x as i64);
                min_y = min_y.min(y as i64);
                max_y = max_y.max(y as i64);
            }
        }
    }
    (max_x >= 0).then(|| Rect {
        x: min_x as u32,
        y: min_y as u32,
        w: (max_x - min_x + 1) as u32,
        h: (max_y - min_y + 1) as u32,
    })
}

/// Crops the frames of one source; animations can share a single rect so the frames stay aligned.
pub fn crop_frames(
    frames: &[RawFrame],
    crop: &CropOptions,
    is_animation: bool,
) -> Vec<TrimmedFrame> {
    if crop.mode == CropMode::None {
        return frames.iter().map(full_frame).collect();
    }

    let boxes = frames
        .iter()
        .map(|frame| alpha_bbox(&frame.data, frame.width, frame.height, crop.threshold))
        .collect::<Vec<_>>();

    if is_animation && crop.animations == CropAnimations::Union {
        let union = union_rect(&boxes);
        return frames
            .iter()
            .map(|frame| match union {
                Some(rect) => crop_frame(frame, rect),
                None => full_frame(frame),
            })
            .collect();
    }

    frames
        .iter()
        .zip(boxes)
        .map(|(frame, rect)| match rect {
            Some(rect) => crop_frame(frame, rect),
            None => full_frame(frame),
        })
        .collect()
}

pub fn crop_frame(frame: &RawFrame, rect: Rect) -> TrimmedFrame {
    let width = frame.width as usize;
    let row_bytes = rect.w as usize * 4;
    let mut out = vec![0; rect.w as usize * rect.h as usize * 4];
    for y in 0..rect.h as usize {
        let src_start = ((rect.y as usize + y) * width + rect.x as usize) * 4;
        out[y * row_bytes..(y + 1) * row_bytes]
            .copy_from_slice(&frame.data[src_start..src_start + row_bytes]);
    }
    TrimmedFrame {
        data: out,
        width: rect.w,
        height: rect.h,
        offset_x: rect.x,
        offset_y: rect.y,
        source_width: frame.width,
        source_height: frame.height,
        trimmed: rect.x != 0 || rect.y != 0 || rect.w != frame.width || rect.h != frame.height,
        file: frame.file.clone(),
    }
}

fn full_frame(frame: &RawFrame) -> TrimmedFrame {
    TrimmedFrame {
        data: frame.data.clone(),
        width: frame.width,
        height: frame.height,
        offset_x: 0,
        offset_y: 0,
        source_width: frame.width,
        source_height: frame.height,
        trimmed: false,
        file: frame.file.clone(),
    }
}

fn union_rect(rects: &[Option<Rect>]) -> Option<Rect> {
    let mut bounds: Option<(u32, u32, u32, u32)> = None;
    for rect in rects.iter().flatten() {
        bounds = Some(match bounds {
            None => (rect.x, rect.y, rect.x + rect.w, rect.y + rect.h),
            Some((min_x, min_y, max_x, max_y)) => (
                min_x.min(rect.x),
                min_y.min(rect.y),
                max_x.max(rect.x + rect.w),
                max_y.max(rect.y + rect.h),
            ),
        });
    }
    bounds.map(|(min_x, min_y, max_x, max_y)| Rect {
        x: min_x,
        y: min_y,
        w: max_x - min_x,
        h: max_y - min_y,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(width: u32, height: u32, fill: impl Fn(u32, u32) -> u8) -> RawFrame {
        let mut data = vec![0; width as usize * height as usize * 4];
        for y in 0..height {
            for x in 0..width {
                let offset = ((y * width + x) * 4) as usize;
                data[offset] = (x % 256) as u8;
                data[offset + 1] = (y % 256) as u8;
                data[offset + 2] = 7;
                data[offset + 3] = fill(x, y);
            }
        }
        RawFrame {
            width,
            height,
            data,
            duration: 0.0,
            file: String::new(),
        }
    }

    const AUTO: CropOptions = CropOptions {
        mode: CropMode::Auto,
        threshold: 1,
        animations: CropAnimations::Union,
    };

    #[test]
    fn finds_the_opaque_rect() {
        let source = frame(10, 10, |x, y| {
            if (2..=5).contains(&x) && (3..=8).contains(&y) {
                255
            } else {
                0
            }
        });
        assert_eq!(
            alpha_bbox(&source.data, 10, 10, 1),
            Some(Rect {
                x: 2,
                y: 3,
                w: 4,
                h: 6
            })
        );
        assert_eq!(alpha_bbox(&frame(4, 4, |_, _| 0).data, 4, 4, 1), None);
    }

    #[test]
    fn crops_static_frames_tightly_and_records_offsets() {
        let source = frame(10, 10, |x, y| {
            if (2..=5).contains(&x) && (3..=8).contains(&y) {
                255
            } else {
                0
            }
        });
        let cropped = &crop_frames(&[source], &AUTO, false)[0];
        assert_eq!(
            (
                cropped.width,
                cropped.height,
                cropped.offset_x,
                cropped.offset_y,
                cropped.source_width,
                cropped.source_height,
                cropped.trimmed
            ),
            (4, 6, 2, 3, 10, 10, true)
        );
        assert_eq!(cropped.data.len(), 4 * 6 * 4);
    }

    #[test]
    fn union_mode_keeps_animation_frames_aligned() {
        let a = frame(10, 10, |x, y| {
            if (2..=5).contains(&x) && (3..=8).contains(&y) {
                255
            } else {
                0
            }
        });
        let b = frame(10, 10, |x, y| if x <= 3 && y <= 3 { 255 } else { 0 });
        let cropped = crop_frames(&[a, b], &AUTO, true);
        assert_eq!(
            (
                cropped[0].width,
                cropped[0].height,
                cropped[0].offset_x,
                cropped[0].offset_y
            ),
            (6, 9, 0, 0)
        );
        assert_eq!((cropped[1].width, cropped[1].height), (6, 9));
    }

    #[test]
    fn per_frame_mode_crops_every_frame_independently() {
        let a = frame(10, 10, |x, y| {
            if (2..=5).contains(&x) && (3..=8).contains(&y) {
                255
            } else {
                0
            }
        });
        let b = frame(10, 10, |x, y| if x <= 3 && y <= 3 { 255 } else { 0 });
        let cropped = crop_frames(
            &[a, b],
            &CropOptions {
                animations: CropAnimations::PerFrame,
                ..AUTO
            },
            true,
        );
        assert_eq!(
            (
                cropped[0].width,
                cropped[0].height,
                cropped[0].offset_x,
                cropped[0].offset_y
            ),
            (4, 6, 2, 3)
        );
        assert_eq!((cropped[1].width, cropped[1].height), (4, 4));
    }

    #[test]
    fn mode_none_keeps_the_original_frame() {
        let source = frame(10, 10, |_, _| 0);
        let cropped = &crop_frames(
            &[source],
            &CropOptions {
                mode: CropMode::None,
                ..AUTO
            },
            false,
        )[0];
        assert_eq!(
            (
                cropped.width,
                cropped.height,
                cropped.trimmed,
                cropped.offset_x
            ),
            (10, 10, false, 0)
        );
    }
}
