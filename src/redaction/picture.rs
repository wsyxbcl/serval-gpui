//! Picture coordinates refer to the display-oriented image.
use super::{
    capture_exif::keep_capture_exif,
    geometry::{crop_rows, mask_interval},
};
use image::{
    DynamicImage, ImageDecoder, ImageEncoder,
    codecs::jpeg::{JpegDecoder, JpegEncoder},
};
use std::io::{self, Cursor};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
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

pub fn export_jpeg(input: &[u8], keep_time: bool, picture: Picture) -> io::Result<Vec<u8>> {
    if matches!(picture, Picture::Unchanged) {
        return keep_capture_exif(input, keep_time);
    }
    let mut decoder = JpegDecoder::new(Cursor::new(input)).map_err(io::Error::other)?;
    let icc = decoder.icc_profile().map_err(io::Error::other)?;
    let orientation = decoder.orientation().map_err(io::Error::other)?;
    let mut frame = DynamicImage::from_decoder(decoder).map_err(io::Error::other)?;
    frame.apply_orientation(orientation);
    let (w, h) = (frame.width(), frame.height());
    let invalid = || io::Error::other("Empty or invalid picture region");
    let rgb = match picture {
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
        Picture::Unchanged => unreachable!(),
    };
    let mut output = Vec::new();
    let mut encoder = JpegEncoder::new_with_quality(&mut output, 95);
    if let Some(icc) = icc {
        encoder.set_icc_profile(icc).map_err(io::Error::other)?;
    }
    encoder.encode_image(&rgb).map_err(io::Error::other)?;
    super::capture_exif::restore_capture_exif(input, output, keep_time, true)
}
