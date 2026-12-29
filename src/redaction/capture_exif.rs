//! Rebuild the EXIF subset used by the metadata-only sharing preset.
use std::io::{self, Cursor, ErrorKind};

use exif::{In, Reader, Tag, experimental::Writer};

use super::jpeg::clean_segments;

/// Preserve display orientation, and optionally the original capture timestamp.
/// The caller selects this path only for an export that omits embedded XMP.
pub fn keep_capture_exif(input: &[u8], keep_time: bool) -> io::Result<Vec<u8>> {
    restore_capture_exif(
        input,
        clean_segments(input)?,
        super::labels::Metadata {
            time: keep_time,
            ..Default::default()
        },
        false,
    )
}

pub(super) fn restore_capture_exif(
    input: &[u8],
    mut clean: Vec<u8>,
    policy: super::labels::Metadata,
    oriented: bool,
) -> io::Result<Vec<u8>> {
    let keep_time = policy.time || policy.advanced;
    let metadata = match Reader::new()
        .continue_on_error(true)
        .read_from_container(&mut Cursor::new(input))
    {
        Ok(metadata) => metadata,
        Err(exif::Error::PartialResult(partial)) => {
            let (parsed, warnings) = partial.into_inner();
            // The UVL7 reuses an IFD pointer. Only recover its independently
            // decoded primary fields when this is the sole parse warning.
            if !matches!(
                warnings.as_slice(),
                [exif::Error::InvalidFormat("Already visited IFD detected")]
            ) || parsed.get_field(Tag::Orientation, In::PRIMARY).is_none()
                || (keep_time
                    && parsed
                        .get_field(Tag::DateTimeOriginal, In::PRIMARY)
                        .is_none())
            {
                return Err(io::Error::new(
                    ErrorKind::InvalidData,
                    format!("Incomplete EXIF: {warnings:?}"),
                ));
            }
            parsed
        }
        Err(exif::Error::NotFound(_)) => return Ok(clean),
        Err(error) => return Err(io::Error::new(ErrorKind::InvalidData, error)),
    };
    let mut fields = Vec::new();
    if let Some(field) = metadata.get_field(Tag::Orientation, In::PRIMARY) {
        if !matches!(&field.value, exif::Value::Short(v) if matches!(v.as_slice(), [1..=8])) {
            return Err(io::Error::new(
                ErrorKind::InvalidData,
                "Invalid EXIF orientation",
            ));
        }
        if !oriented {
            fields.push(field);
        }
    }
    if keep_time {
        for tag in [
            Tag::DateTimeOriginal,
            Tag::SubSecTimeOriginal,
            Tag::OffsetTimeOriginal,
        ] {
            if let Some(field) = metadata.get_field(tag, In::PRIMARY) {
                let exif::Value::Ascii(parts) = &field.value else {
                    return Err(io::Error::new(ErrorKind::InvalidData, "Invalid EXIF time"));
                };
                let valid = match parts.as_slice() {
                    [s] if tag == Tag::DateTimeOriginal => {
                        s.len() == 19
                            && s.iter().enumerate().all(|(i, b)| match i {
                                4 | 7 | 13 | 16 => *b == b':',
                                10 => *b == b' ',
                                _ => b.is_ascii_digit(),
                            })
                    }
                    [s] if tag == Tag::SubSecTimeOriginal => {
                        !s.is_empty() && s.iter().all(u8::is_ascii_digit)
                    }
                    [s] => {
                        s.len() == 6
                            && matches!(s[0], b'+' | b'-')
                            && s[3] == b':'
                            && s[1..3].iter().chain(&s[4..]).all(u8::is_ascii_digit)
                    }
                    _ => false,
                };
                if !valid {
                    return Err(io::Error::new(
                        ErrorKind::InvalidData,
                        "Malformed EXIF capture time",
                    ));
                }
                fields.push(field);
            }
        }
    }
    if policy.advanced {
        for field in metadata.fields().filter(|f| f.ifd_num == In::PRIMARY) {
            let name = field.tag.to_string();
            // Rebuilding primary fields omits thumbnail IFDs. Maker notes and
            // opaque blocks can contain private previews or stale offsets.
            if fields.iter().any(|f| f.tag == field.tag)
                || field.tag == Tag::Orientation
                || field.tag.description().is_none()
                || matches!(
                    name.as_str(),
                    "MakerNote"
                        | "XMLPacket"
                        | "ApplicationNotes"
                        | "IPTCNAA"
                        | "PhotoshopSettings"
                        | "PrintImageMatching"
                )
                || policy.remove_name(&name)
                || (policy.remove_gps && field.tag.context() == exif::Context::Gps)
                || (oriented
                    && matches!(
                        name.as_str(),
                        "ImageWidth"
                            | "ImageLength"
                            | "PixelXDimension"
                            | "PixelYDimension"
                            | "SubjectArea"
                            | "SubjectLocation"
                    ))
            {
                continue;
            }
            fields.push(field);
        }
    }
    if fields.is_empty() {
        return Ok(clean);
    }
    let mut writer = Writer::new();
    for field in fields {
        writer.push_field(field);
    }
    let mut tiff = Cursor::new(Vec::new());
    writer
        .write(&mut tiff, metadata.little_endian())
        .map_err(|e| io::Error::new(ErrorKind::InvalidData, e))?;
    let tiff = tiff.into_inner();
    let size = u16::try_from(tiff.len() + 8)
        .map_err(|_| io::Error::new(ErrorKind::InvalidData, "EXIF segment too large"))?;
    let insertion = super::jpeg::metadata_offset(&clean)?;
    clean.splice(
        insertion..insertion,
        [0xff, 0xe1]
            .into_iter()
            .chain(size.to_be_bytes())
            .chain(*b"Exif\0\0")
            .chain(tiff),
    );
    Ok(clean)
}

#[cfg(test)]
mod tests {
    use super::*;
    use exif::{Field, Value};

    #[test]
    fn rotated_pixels_are_not_rotated_twice_and_reused_ifds_are_handled() {
        use crate::redaction::picture::{Picture, export_jpeg};
        // Big-endian TIFF, one orientation field (6), then the next IFD pointer.
        let mut tiff = vec![
            0x4d, 0x4d, 0, 42, 0, 0, 0, 8, 0, 1, 1, 0x12, 0, 3, 0, 0, 0, 1, 0, 6, 0, 0, 0, 0, 0, 0,
        ];
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut jpeg)
            .encode_image(&image::RgbImage::new(8, 12))
            .unwrap();
        let at = super::super::jpeg::metadata_offset(&jpeg).unwrap();
        let insert = |tiff: &[u8]| {
            let mut src = jpeg.clone();
            src.splice(
                at..at,
                [0xff, 0xe1, 0, 34]
                    .into_iter()
                    .chain(*b"Exif\0\0")
                    .chain(tiff.iter().copied()),
            );
            src
        };
        let out = export_jpeg(
            &insert(&tiff),
            Default::default(),
            Picture::Crop {
                top: 0,
                bottom: 2500,
            },
        )
        .unwrap();
        let frame = image::load_from_memory(&out).unwrap();
        assert_eq!((frame.width(), frame.height()), (12, 6));
        assert!(matches!(
            Reader::new().read_from_container(&mut Cursor::new(out)),
            Err(exif::Error::NotFound(_))
        ));

        // UVL7 points back to an already visited IFD. Do not invent a missing time.
        *tiff.last_mut().unwrap() = 8;
        let reused = insert(&tiff);
        assert!(keep_capture_exif(&reused, false).is_ok());
        assert!(keep_capture_exif(&reused, true).is_err());
    }

    #[test]
    fn a_private_comment_is_removed_while_orientation_survives_both_time_choices() {
        let fields = [
            Field {
                tag: Tag::DateTimeOriginal,
                ifd_num: In::PRIMARY,
                value: Value::Ascii(vec![b"2025:12:30 10:59:24".to_vec()]),
            },
            Field {
                tag: Tag::Orientation,
                ifd_num: In::PRIMARY,
                value: Value::Short(vec![6]),
            },
            Field {
                tag: Tag::ImageDescription,
                ifd_num: In::PRIMARY,
                value: Value::Ascii(vec![b"private location".to_vec()]),
            },
        ];
        let mut writer = Writer::new();
        for field in &fields {
            writer.push_field(field);
        }
        let mut tiff = Cursor::new(Vec::new());
        writer.write(&mut tiff, false).unwrap();
        let data = tiff.into_inner();
        let mut jpeg = vec![0xff, 0xd8, 0xff, 0xe1];
        jpeg.extend(((data.len() + 8) as u16).to_be_bytes());
        jpeg.extend(b"Exif\0\0");
        jpeg.extend(data);
        jpeg.extend([0xff, 0xda, 0, 8, 1, 1, 0, 0, 63, 0, 17, 0xff, 0xd9]);
        for keep_time in [true, false] {
            let out = keep_capture_exif(&jpeg, keep_time).unwrap();
            let exif = Reader::new()
                .read_from_container(&mut Cursor::new(out))
                .unwrap();
            assert_eq!(
                exif.get_field(Tag::Orientation, In::PRIMARY)
                    .unwrap()
                    .value
                    .get_uint(0),
                Some(6)
            );
            assert_eq!(
                exif.get_field(Tag::DateTimeOriginal, In::PRIMARY).is_some(),
                keep_time
            );
            assert!(exif.get_field(Tag::ImageDescription, In::PRIMARY).is_none());
        }
    }
}
