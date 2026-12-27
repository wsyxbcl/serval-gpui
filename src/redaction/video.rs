//! Local MP4 export for the qualified H.264/AAC camera profile.
use super::{
    geometry::{crop_rows, mask_interval},
    picture::Picture,
};
pub use crate::media::ffmpeg::Tools;
use crate::media::ffmpeg::{changes_display, command, probe, run};
use std::{io, path::Path, sync::atomic::AtomicBool};

pub fn is_video(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("mp4"))
}

fn filter(w: u32, h: u32, picture: Picture) -> io::Result<Option<String>> {
    let invalid = || io::Error::other("Invalid video edit bounds");
    match picture {
        Picture::Unchanged => Ok(None),
        Picture::Crop { top, bottom } => {
            let (width, y, height) = crop_rows(w, h, top, bottom, true).ok_or_else(invalid)?;
            Ok(Some(format!("crop={width}:{height}:0:{y}")))
        }
        Picture::Mask {
            left,
            top,
            right,
            bottom,
        } => {
            let (x, end_x) = mask_interval(w, left, right).ok_or_else(invalid)?;
            let (y, end_y) = mask_interval(h, top, bottom).ok_or_else(invalid)?;
            Ok(Some(format!(
                "drawbox=x={x}:y={y}:w={}:h={}:color=black:t=fill",
                end_x - x,
                end_y - y
            )))
        }
    }
}

// A preview reads a representative frame through the same selection and filter.
// A full export decodes video even with no picture edits, dropping private SEI.
#[derive(Clone, Copy, Default, PartialEq)]
pub enum Moment {
    Start,
    #[default]
    Middle,
    End,
}
pub enum Output<'a> {
    File(&'a Path),
    Preview(Moment),
}
pub fn process(
    tools: &Tools,
    source: &Path,
    destination: Output,
    picture: Picture,
    metadata: super::labels::Metadata,
    stop: &AtomicBool,
) -> io::Result<Vec<u8>> {
    let probe = probe(tools, source, stop)?;
    let mut videos = probe
        .streams
        .iter()
        .filter(|s| s.codec_type == "video" && s.disposition.get("attached_pic") != Some(&1));
    let video = videos
        .next()
        .ok_or_else(|| io::Error::other("No camera video track"))?;
    let (Some(w), Some(h)) = (video.width, video.height) else {
        return Err(io::Error::other("Unknown video dimensions"));
    };
    if videos.next().is_some()
        || video.codec_name.as_deref() != Some("h264")
        || !matches!(video.pix_fmt.as_deref(), Some("yuv420p" | "yuvj420p"))
        || w % 2 != 0
        || h % 2 != 0
        || video.side_data_list.iter().any(changes_display)
    {
        return Err(io::Error::other(
            "Unsupported video layout; expected an unrotated H.264 4:2:0 camera recording",
        ));
    }
    let mut cmd = command(&tools.ffmpeg);
    cmd.args(["-nostdin", "-v", "error", "-y"]);
    cmd.arg("-i").arg(source);
    // Some camera MP4 indexes point to undecodable frames near the end.
    // Output-side seeking decodes from the previous frames for an accurate preview.
    if let Output::Preview(moment) = destination {
        // Without a valid duration only the first frame can be located.
        let seconds = probe.format.seconds().unwrap_or_default();
        cmd.arg("-ss").arg(format!(
            "{:.3}",
            match moment {
                Moment::Start => 0.,
                Moment::Middle => seconds / 2.,
                Moment::End => (seconds - 0.25).max(0.),
            }
        ));
    }
    cmd.arg("-map").arg(format!("0:{}", video.index));
    let mut filters = filter(w, h, picture)?.into_iter().collect::<Vec<_>>();
    if let Output::File(out) = destination {
        for audio in probe.streams.iter().filter(|s| s.codec_type == "audio") {
            if audio.codec_name.as_deref() != Some("aac") {
                return Err(io::Error::other("Unsupported audio codec; expected AAC"));
            }
            cmd.arg("-map").arg(format!("0:{}", audio.index));
        }
        // Leave headroom for the decoder and the UI on higher-core machines.
        let threads = std::thread::available_parallelism()
            .map_or(4, |n| n.get().clamp(1, 8))
            .to_string();
        cmd.args([
            "-map_metadata",
            "-1",
            "-map_metadata:s",
            "-1",
            "-map_chapters",
            "-1",
            "-c:v",
            "libx264",
            "-preset",
            "veryfast",
            "-crf",
            "23",
            "-threads",
            &threads,
            "-pix_fmt",
            "yuv420p",
            "-bsf:v",
            "filter_units=remove_types=6",
            "-c:a",
            "copy",
        ]);
        let rate = video
            .bit_rate
            .as_deref()
            .and_then(|v| v.parse::<u64>().ok())
            .filter(|&r| r > 0)
            .or_else(|| {
                let seconds = probe.format.seconds()?;
                let bits = std::fs::metadata(source).ok()?.len() as f64 * 8.;
                let estimate = bits / seconds;
                (1.0..u64::MAX as f64)
                    .contains(&estimate)
                    .then_some(estimate as u64)
            });
        if let Some(rate) = rate {
            cmd.arg("-maxrate")
                .arg(rate.to_string())
                .arg("-bufsize")
                .arg(rate.to_string());
        }
        if metadata.advanced {
            for (key, value) in &probe.format.tags {
                if key == "creation_time"
                    || [
                        "major_brand",
                        "minor_version",
                        "compatible_brands",
                        "encoder",
                    ]
                    .contains(&key.as_str())
                    || metadata.remove_name(key)
                {
                    continue;
                }
                cmd.arg("-metadata").arg(format!("{key}={value}"));
            }
        }
        if (metadata.time || metadata.advanced)
            && let Some(date) = probe.format.tags.get("creation_time")
        {
            let time = chrono::DateTime::parse_from_rfc3339(date).map_err(io::Error::other)?;
            cmd.arg("-metadata")
                .arg(format!("creation_time={}", time.to_rfc3339()));
        }
        if !filters.is_empty() {
            cmd.arg("-vf").arg(filters.join(","));
        }
        cmd.args(["-f", "mp4"]).arg(out);
    } else {
        filters.push("scale=960:720:force_original_aspect_ratio=decrease".into());
        cmd.arg("-vf").arg(filters.join(",")).args([
            "-frames:v",
            "1",
            "-c:v",
            "mjpeg",
            "-pix_fmt",
            "yuvj420p",
            "-f",
            "image2pipe",
            "pipe:1",
        ]);
    }
    run(cmd, stop)
}
