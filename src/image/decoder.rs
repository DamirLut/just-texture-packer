use std::io::Cursor;
use std::path::Path;

use image::codecs::gif::GifDecoder;
use image::codecs::webp::WebPDecoder;
use image::{AnimationDecoder, ImageDecoder, ImageFormat, RgbaImage};

use crate::core::errors::JtpError;
use crate::core::types::{RawFrame, RawSource, SourceKind};

/// Guard against decompression bombs and accidental 8K+ sheets.
const MAX_PIXELS: u64 = 64 * 1024 * 1024;

/// Decodes one file into RGBA frames; multi-frame files (GIF, animated WebP) yield
/// coalesced frames, which is exactly what an animation needs. `input` is the root the
/// file was found under (see [`RawSource::input`]).
pub fn decode_source(abs_path: &Path, rel: &str, input: usize) -> Result<RawSource, JtpError> {
    let cannot_read =
        |error: &dyn std::fmt::Display| JtpError::image(format!("Cannot read {rel}: {error}"));
    let cannot_decode =
        |error: &dyn std::fmt::Display| JtpError::image(format!("Cannot decode {rel}: {error}"));

    let bytes = std::fs::read(abs_path).map_err(|error| cannot_read(&error))?;
    let format = image::guess_format(&bytes).map_err(|error| cannot_read(&error))?;
    let frames = match format {
        ImageFormat::Png => decode_png(&bytes, rel)?,
        ImageFormat::Jpeg => {
            let image = image::load_from_memory_with_format(&bytes, format)
                .map_err(|error| cannot_decode(&error))?;
            check_size(rel, image.width(), image.height(), 1)?;
            vec![(image.to_rgba8(), 0.0)]
        }
        ImageFormat::Gif => {
            let decoder =
                GifDecoder::new(Cursor::new(&bytes)).map_err(|error| cannot_read(&error))?;
            animated_frames(decoder, rel)?
        }
        ImageFormat::WebP => {
            let decoder =
                WebPDecoder::new(Cursor::new(&bytes)).map_err(|error| cannot_read(&error))?;
            if decoder.has_animation() {
                animated_frames(decoder, rel)?
            } else {
                let image = image::load_from_memory_with_format(&bytes, format)
                    .map_err(|error| cannot_decode(&error))?;
                check_size(rel, image.width(), image.height(), 1)?;
                vec![(image.to_rgba8(), 0.0)]
            }
        }
        other => {
            return Err(JtpError::image(format!(
                "{rel}: {} images are not supported",
                format!("{other:?}").to_lowercase()
            )));
        }
    };

    let (width, height) = frames
        .first()
        .map_or((0, 0), |(image, _)| (image.width(), image.height()));
    if width == 0 || height == 0 {
        return Err(JtpError::image(format!(
            "{rel}: unsupported or empty image"
        )));
    }

    Ok(RawSource {
        rel: rel.to_string(),
        input,
        kind: if frames.len() > 1 {
            SourceKind::Animated
        } else {
            SourceKind::Static
        },
        frames: frames
            .into_iter()
            .map(|(image, duration)| RawFrame {
                width: image.width(),
                height: image.height(),
                data: image.into_raw(),
                duration,
            })
            .collect(),
    })
}

/// Decodes a PNG into one RGBA8 frame. 16-bit samples drop their low byte, which is how
/// libvips reduced them, so the pixels stay identical to the TypeScript implementation.
fn decode_png(bytes: &[u8], rel: &str) -> Result<Vec<(RgbaImage, f64)>, JtpError> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder
        .read_info()
        .map_err(|error| JtpError::image(format!("Cannot read {rel}: {error}")))?;
    let info = reader.info();
    check_size(rel, info.width, info.height, 1)?;

    let Some(size) = reader.output_buffer_size() else {
        return Err(JtpError::image(format!(
            "{rel}: unsupported or empty image"
        )));
    };
    let mut buffer = vec![0; size];
    let frame = reader
        .next_frame(&mut buffer)
        .map_err(|error| JtpError::image(format!("Cannot decode {rel}: {error}")))?;
    let (width, height) = (frame.width, frame.height);
    let (color, _) = reader.output_color_type();
    let data = &buffer[..frame.buffer_size()];
    let pixels = width as usize * height as usize;
    let expanded = match color {
        png::ColorType::Rgba => data.to_vec(),
        png::ColorType::Rgb => expand(data, pixels, 3, |pixel, out| {
            out[..3].copy_from_slice(pixel);
            out[3] = 255;
        }),
        png::ColorType::Grayscale => expand(data, pixels, 1, |pixel, out| {
            out[0] = pixel[0];
            out[1] = pixel[0];
            out[2] = pixel[0];
            out[3] = 255;
        }),
        png::ColorType::GrayscaleAlpha => expand(data, pixels, 2, |pixel, out| {
            out[0] = pixel[0];
            out[1] = pixel[0];
            out[2] = pixel[0];
            out[3] = pixel[1];
        }),
        png::ColorType::Indexed => {
            return Err(JtpError::image(format!(
                "{rel}: unsupported or empty image"
            )));
        }
    };
    let Some(image) = RgbaImage::from_raw(width, height, expanded) else {
        return Err(JtpError::image(format!(
            "{rel}: unsupported or empty image"
        )));
    };
    Ok(vec![(image, 0.0)])
}

/// Reinterprets packed rows as `pixels` pixels of `channels` bytes each, filling RGBA through `fill`.
fn expand(data: &[u8], pixels: usize, channels: usize, fill: impl Fn(&[u8], &mut [u8])) -> Vec<u8> {
    let mut out = vec![0; pixels * 4];
    for (index, pixel) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        fill(&data[index * channels..(index + 1) * channels], pixel);
    }
    out
}

/// Every frame of a multi-frame file, refusing more pixels in total than `MAX_PIXELS`.
fn animated_frames<'a, D: AnimationDecoder<'a> + ImageDecoder>(
    decoder: D,
    rel: &str,
) -> Result<Vec<(RgbaImage, f64)>, JtpError> {
    let (width, height) = decoder.dimensions();
    check_size(rel, width, height, 1)?;

    let mut total_pixels = 0u64;
    let mut frames = Vec::new();
    for frame in decoder.into_frames() {
        let frame =
            frame.map_err(|error| JtpError::image(format!("Cannot decode {rel}: {error}")))?;
        total_pixels += u64::from(frame.buffer().width()) * u64::from(frame.buffer().height());
        if total_pixels > MAX_PIXELS {
            return Err(JtpError::image_with_hint(
                format!(
                    "{rel}: image is too large ({width}x{})",
                    total_pixels / u64::from(width)
                ),
                "Split the source into smaller files.",
            ));
        }
        let (numerator, denominator) = frame.delay().numer_denom_ms();
        let duration = f64::from(numerator) / f64::from(denominator.max(1));
        frames.push((frame.into_buffer(), duration));
    }
    Ok(frames)
}

fn check_size(rel: &str, width: u32, height: u32, pages: u64) -> Result<(), JtpError> {
    if width == 0 || height == 0 {
        return Err(JtpError::image(format!(
            "{rel}: unsupported or empty image"
        )));
    }
    let pixels = u64::from(width) * u64::from(height) * pages;
    if pixels > MAX_PIXELS {
        return Err(JtpError::image_with_hint(
            format!(
                "{rel}: image is too large ({width}x{})",
                pixels / u64::from(width)
            ),
            "Split the source into smaller files.",
        ));
    }
    Ok(())
}
