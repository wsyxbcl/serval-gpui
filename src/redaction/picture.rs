//! Picture coordinates refer to the display-oriented image.
use super::geometry::{crop_rows, mask_interval};
use image::{
    DynamicImage, ImageDecoder, ImageEncoder,
    codecs::jpeg::{JpegDecoder, JpegEncoder},
};
use std::io::{self, Cursor};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Picture {
    #[default]
    Unchanged,
    Crop {
        top: u16,
        bottom: u16,
    },
    Mask {
        left: u16,
        top: u16,
        right: u16,
        bottom: u16,
    },
}

pub fn export_jpeg(
    input: &[u8],
    metadata: super::labels::Metadata,
    picture: Picture,
) -> io::Result<Vec<u8>> {
    let mut out = export_pixels(input, metadata, picture)?;
    super::labels::restore(input, &mut out, metadata, picture != Picture::Unchanged)?;
    Ok(out)
}

fn export_pixels(
    input: &[u8],
    policy: super::labels::Metadata,
    picture: Picture,
) -> io::Result<Vec<u8>> {
    if matches!(picture, Picture::Unchanged) {
        let clean = super::jpeg::filter_segments(
            input,
            policy.advanced && !policy.remove_comments && !policy.remove_gps,
        )?;
        return super::capture_exif::restore_capture_exif(input, clean, policy, false);
    }
    let mut decoder = JpegDecoder::new(Cursor::new(input)).map_err(io::Error::other)?;
    let icc = decoder.icc_profile().map_err(io::Error::other)?;
    let orientation = decoder.orientation().map_err(io::Error::other)?;
    let mut frame = DynamicImage::from_decoder(decoder).map_err(io::Error::other)?;
    frame.apply_orientation(orientation);
    let rgb = edit(frame, picture)?;
    let mut quality = starting_quality(&rgb, input.len())?;
    let mut output = Vec::with_capacity(input.len().min(rgb.as_raw().len()));
    loop {
        output.clear();
        let mut encoder = JpegEncoder::new_with_quality(&mut output, quality);
        if let Some(icc) = &icc {
            encoder
                .set_icc_profile(icc.clone())
                .map_err(io::Error::other)?;
        }
        encoder.encode_image(&rgb).map_err(io::Error::other)?;
        // A small increase is preferable to another lossy quality step.
        if output.len() <= input.len().saturating_add(input.len() / 10) || quality <= 55 {
            return super::capture_exif::restore_capture_exif(input, output, policy, true);
        }
        quality = quality.saturating_sub(10).max(55);
    }
}

/// Estimate compressed size with strips from the edited image. Keep the
/// original 8x8 block boundaries so the probe sees the same detail as the
/// full encode. Resizing a thumbnail would erase noise and fine textures.
fn starting_quality(rgb: &image::RgbImage, source_bytes: usize) -> io::Result<u8> {
    const ROWS: usize = 8;
    let height = rgb.height() as usize;
    if height < 512 || rgb.width() < 512 {
        return Ok(85);
    }
    // Probe at most 1/16 of the rows, even on smaller images.
    let strips = (height / (16 * ROWS)).min(32);
    let stride = rgb.width() as usize * 3;
    let mut sample = Vec::with_capacity(strips * ROWS * stride);
    for strip in 0..strips {
        let block = (2 * strip + 1) * (height / ROWS) / (2 * strips);
        let start = block * ROWS * stride;
        sample.extend_from_slice(&rgb.as_raw()[start..start + ROWS * stride]);
    }

    let budget = source_bytes as f64 * 1.05 * (strips * ROWS) as f64 / height as f64;
    let mut probe = Vec::new();
    for quality in [85, 75] {
        probe.clear();
        JpegEncoder::new_with_quality(&mut probe, quality)
            .encode(
                &sample,
                rgb.width(),
                (strips * ROWS) as u32,
                image::ExtendedColorType::Rgb8,
            )
            .map_err(io::Error::other)?;
        if probe.len() as f64 <= budget {
            return Ok(quality);
        }
    }
    Ok(65)
}

pub fn edit(frame: DynamicImage, picture: Picture) -> io::Result<image::RgbImage> {
    let (w, h) = (frame.width(), frame.height());
    let invalid = || io::Error::other("Empty or invalid picture region");
    Ok(match picture {
        Picture::Crop { top, bottom } => {
            let (width, y, height) = crop_rows(w, h, top, bottom, false).ok_or_else(invalid)?;
            frame.crop_imm(0, y, width, height).into_rgb8()
        }
        Picture::Mask {
            left,
            top,
            right,
            bottom,
        } => {
            let (x, end_x) = mask_interval(w, left, right).ok_or_else(invalid)?;
            let (y, end_y) = mask_interval(h, top, bottom).ok_or_else(invalid)?;
            let mut rgb = frame.into_rgb8();
            for row in rgb.rows_mut().skip(y as usize).take((end_y - y) as usize) {
                for pixel in row.skip(x as usize).take((end_x - x) as usize) {
                    pixel.0 = [0; 3];
                }
            }
            rgb
        }
        Picture::Unchanged => frame.into_rgb8(),
    })
}
