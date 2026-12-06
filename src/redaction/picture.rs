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
    // A camera JPEG is often much more compressed than a quality-95 export.
    // Reuse decoded pixels for a lower-quality retry on high-entropy scenes.
    let mut quality = 85u8;
    loop {
        let mut output = Vec::new();
        let mut encoder = JpegEncoder::new_with_quality(&mut output, quality);
        if let Some(icc) = &icc {
            encoder
                .set_icc_profile(icc.clone())
                .map_err(io::Error::other)?;
        }
        encoder.encode_image(&rgb).map_err(io::Error::other)?;
        if output.len() <= input.len() || quality <= 55 {
            return super::capture_exif::restore_capture_exif(input, output, policy, true);
        }
        quality = quality.saturating_sub(10).max(55);
    }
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

/// A deployment is identified by its complete source directory. A narrower
/// directory can override a mixed-camera deployment without affecting siblings.
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct Templates {
    pub default: Picture,
    pub groups: Vec<GroupTemplate>,
}
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct GroupTemplate {
    pub folder: std::path::PathBuf,
    pub video: bool,
    pub picture: Picture,
}
impl Templates {
    pub fn picture_for(&self, file: &std::path::Path) -> Picture {
        self.groups
            .iter()
            .filter(|g| g.video == super::video::is_video(file) && file.starts_with(&g.folder))
            .max_by_key(|g| g.folder.components().count())
            .map_or(self.default, |g| g.picture)
    }
    pub fn set_group(&mut self, folder: std::path::PathBuf, video: bool, picture: Picture) {
        self.groups
            .retain(|g| g.folder != folder || g.video != video);
        self.groups.push(GroupTemplate {
            folder,
            video,
            picture,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    #[test]
    fn nested_deployment_and_media_type_select_the_most_specific_rule() {
        let mut t = Templates::default();
        let cut = Picture::Crop {
            top: 0,
            bottom: 300,
        };
        let mask = Picture::Mask {
            left: 10,
            top: 20,
            right: 30,
            bottom: 40,
        };
        t.set_group("task/A".into(), true, cut);
        t.set_group("task/A/night".into(), true, mask);
        assert_eq!(t.picture_for(Path::new("task/A/night/1.MP4")), mask);
        assert_eq!(
            t.picture_for(Path::new("task/A/night/1.jpg")),
            Picture::Unchanged
        );
        assert_eq!(
            t.picture_for(Path::new("task/AA/video.mp4")),
            Picture::Unchanged
        );
        assert_eq!(t.picture_for(Path::new("task/A/day/video.mp4")), cut);
    }
}
