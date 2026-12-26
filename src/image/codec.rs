use crate::core::errors::JtpError;

/// Name reported in verbose mode.
pub const CODEC_ID: &str = "image";

/// Encodes an RGBA page as a lossless 8-bit PNG.
pub fn encode_png(
    data: &[u8],
    width: u32,
    height: u32,
    compression_level: u8,
) -> Result<Vec<u8>, JtpError> {
    let cannot_encode = |error: &dyn std::fmt::Display| {
        JtpError::output(format!(
            "Cannot encode atlas page {width}x{height}: {error}"
        ))
    };

    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(match compression_level {
            0 => png::Compression::NoCompression,
            1..=3 => png::Compression::Fast,
            4..=6 => png::Compression::Balanced,
            _ => png::Compression::High,
        });
        let mut writer = encoder
            .write_header()
            .map_err(|error| cannot_encode(&error))?;
        writer
            .write_image_data(data)
            .map_err(|error| cannot_encode(&error))?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_a_png_that_decodes_back_to_the_same_pixels() {
        let (width, height) = (5u32, 3u32);
        let data: Vec<u8> = (0..width * height * 4).map(|value| value as u8).collect();
        for level in [0u8, 3, 6, 9] {
            let encoded = encode_png(&data, width, height, level).expect("encodes");
            let decoded = image::load_from_memory_with_format(&encoded, image::ImageFormat::Png)
                .expect("decodes")
                .to_rgba8();
            assert_eq!(decoded.into_raw(), data, "level {level}");
        }
    }
}
