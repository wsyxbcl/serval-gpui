//! JPEG marker filtering for a metadata-only Keep export. The caller must
//! restore selected metadata (including orientation) before publishing.
use std::io::{Error, ErrorKind, Result};

fn invalid() -> Error {
    Error::new(
        ErrorKind::InvalidData,
        "Invalid or unsupported JPEG marker stream",
    )
}

/// Insert APP1 after the optional APP0 segment, whose length includes its size field.
pub(super) fn metadata_offset(jpeg: &[u8]) -> Result<usize> {
    if !jpeg.starts_with(&[0xff, 0xd8]) {
        return Err(invalid());
    }
    if jpeg.get(2..4) != Some(&[0xff, 0xe0]) {
        return Ok(2);
    }
    let size = jpeg.get(4..6).ok_or_else(invalid)?;
    let length = usize::from(u16::from_be_bytes([size[0], size[1]]));
    if length < 2 || jpeg.get(4 + length) != Some(&0xff) {
        return Err(invalid());
    }
    Ok(4 + length)
}

pub fn clean_segments(input: &[u8]) -> Result<Vec<u8>> {
    filter_segments(input, false)
}

pub(super) fn filter_segments(input: &[u8], keep_comments: bool) -> Result<Vec<u8>> {
    if !input.starts_with(&[0xff, 0xd8]) {
        return Err(invalid());
    }
    let mut output = Vec::with_capacity(input.len());
    output.extend([0xff, 0xd8]);
    let mut pos = 2;
    let mut saw_scan = false;
    loop {
        if input.get(pos) != Some(&0xff) {
            return Err(invalid());
        }
        while input.get(pos) == Some(&0xff) {
            pos += 1;
        }
        let marker = *input.get(pos).ok_or_else(invalid)?;
        pos += 1;
        if marker == 0xd9 && saw_scan {
            output.extend([0xff, marker]);
            return Ok(output);
        }
        let size = input.get(pos..pos + 2).ok_or_else(invalid)?;
        let length = u16::from_be_bytes([size[0], size[1]]) as usize;
        let end = pos + length;
        let payload = input.get(pos + 2..end).ok_or_else(invalid)?;
        match marker {
            0xe0 if payload.starts_with(b"JFIF\0") => {
                let header = payload.get(..14).ok_or_else(invalid)?;
                output.extend([0xff, marker, 0, 16]);
                output.extend(&header[..12]);
                output.extend([0, 0]); // No source thumbnail.
            }
            0xe2 if payload.starts_with(b"ICC_PROFILE\0") && payload.len() >= 14 => {
                output.extend([0xff, marker]);
                output.extend(&input[pos..end]);
            }
            0xfe if keep_comments => {
                output.extend([0xff, marker]);
                output.extend(&input[pos..end]);
            }
            0xe0..=0xef | 0xfe => {}
            // Baseline, extended sequential and progressive Huffman frames,
            // Huffman and quantization tables, scan header and restart interval.
            0xc0..=0xc2 | 0xc4 | 0xda | 0xdb | 0xdd => {
                output.extend([0xff, marker]);
                output.extend(&input[pos..end]);
            }
            _ => return Err(invalid()),
        }
        pos = end;
        if marker == 0xda {
            saw_scan = true;
            let scan_start = pos;
            loop {
                let offset = input[pos..]
                    .iter()
                    .position(|&b| b == 0xff)
                    .ok_or_else(invalid)?;
                let prefix = pos + offset;
                pos = prefix + 1;
                while input.get(pos) == Some(&0xff) {
                    pos += 1;
                }
                match input.get(pos) {
                    Some(0 | 0xd0..=0xd7) => pos += 1,
                    Some(_) => {
                        output.extend(&input[scan_start..prefix]);
                        pos = prefix;
                        break;
                    }
                    None => return Err(invalid()),
                }
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn segment(out: &mut Vec<u8>, marker: u8, payload: &[u8]) {
        out.extend([0xff, marker]);
        out.extend(((payload.len() + 2) as u16).to_be_bytes());
        out.extend(payload);
    }
    #[test]
    fn removes_thumbnail_inter_scan_comments_and_trailer() {
        let mut src = vec![0xff, 0xd8];
        segment(&mut src, 0xe0, b"JFIF\0\x01\x01\0\0\x01\0\x01\x01\x01GPS");
        segment(&mut src, 0xda, &[1, 1, 0, 0, 63, 0]);
        src.extend([23, 0xff, 0, 17, 0xff, 0xd0]);
        segment(&mut src, 0xfe, b"location");
        segment(&mut src, 0xda, &[1, 1, 0, 0, 63, 0]);
        src.extend([31, 0xff, 0xd9, 42]);
        let out = clean_segments(&src).unwrap();
        assert_eq!(&out[4..6], &[0, 16]);
        assert_eq!(&out[18..20], &[0, 0]);
        assert!(!out.windows(3).any(|w| w == b"GPS"));
        assert!(!out.windows(8).any(|w| w == b"location"));
        assert!(out.windows(6).any(|w| w == [23, 0xff, 0, 17, 0xff, 0xd0]));
        assert!(out.ends_with(&[31, 0xff, 0xd9]));
        assert!(clean_segments(&src[..src.len() - 2]).is_err());
    }
}
