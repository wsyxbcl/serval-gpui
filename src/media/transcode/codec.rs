//! Conversion is allowed to preserve streams. Redaction has stricter rules.
use super::{check_stop, invalid};
use crate::media::ffmpeg::{self, Tools, changes_display, command, run};
use chrono::{DateTime, NaiveDateTime, Utc};
use std::{
    fs::File,
    io::{self, Read},
    path::Path,
    sync::atomic::AtomicBool,
};

#[derive(Debug, PartialEq)]
pub(super) struct Profile {
    pub copy_video: bool,
    pub copy_audio: bool,
    channels: Option<u32>,
    size: (u32, u32),
    duration: f64,
    frames: Option<u64>,
    frame_seconds: Option<f64>,
    time: Option<DateTime<Utc>>,
    timecode: Option<String>,
}

// MP4 headers store whole seconds. Keep an unzoned camera clock literal
// independent of the computer's timezone. Never pick between conflicting clocks.
fn creation_time(raw: &str) -> io::Result<DateTime<Utc>> {
    let seconds = if let Ok(t) = DateTime::parse_from_rfc3339(raw)
        .or_else(|_| DateTime::parse_from_str(raw, "%Y-%m-%dT%H:%M:%S%.f%z"))
        .or_else(|_| DateTime::parse_from_str(raw, "%Y-%m-%d %H:%M:%S%.f%z"))
    {
        t.timestamp()
    } else {
        [
            "%Y-%m-%d %H:%M:%S%.f",
            "%Y-%m-%dT%H:%M:%S%.f",
            "%Y:%m:%d %H:%M:%S%.f",
        ]
        .into_iter()
        .find_map(|fmt| NaiveDateTime::parse_from_str(raw, fmt).ok())
        .ok_or_else(|| invalid(format!("Unsupported creation time: {raw}")))?
        .and_utc()
        .timestamp()
    };
    DateTime::from_timestamp(seconds, 0).ok_or_else(|| invalid("Invalid creation time"))
}

// Treat the rate as fixed only when the nominal and average rates agree.
fn frame_seconds(stream: &ffmpeg::Stream) -> Option<f64> {
    let rate = stream.avg_frame_rate.as_deref()?;
    if rate != stream.r_frame_rate.as_deref()? {
        return None;
    }
    let (frames, seconds) = rate.split_once('/')?;
    let frames = frames.parse::<u32>().ok()?;
    let seconds = seconds.parse::<u32>().ok()?;
    (frames > 0 && seconds > 0).then(|| f64::from(seconds) / f64::from(frames))
}

impl Profile {
    pub fn read(tools: &Tools, path: &Path, stop: &AtomicBool) -> io::Result<Self> {
        check_stop(stop)?;
        let probe = ffmpeg::probe(tools, path, stop)?;
        let video = probe
            .streams
            .iter()
            .find(|s| s.codec_type == "video")
            .ok_or_else(|| invalid("Missing video"))?;
        let audio = probe.streams.iter().find(|s| s.codec_type == "audio");
        // FFmpeg can regenerate a single, continuous QuickTime timecode
        // track from its start code. Discontinuous or unknown tracks are unsafe.
        let track = probe.streams.iter().find(|s| {
            s.codec_type == "data"
                && s.codec_tag_string.as_deref() == Some("tmcd")
                && s.nb_frames.as_deref() == Some("1")
        });
        let timecode = track
            .map(|s| {
                s.tags
                    .get("timecode")
                    .filter(|code| {
                        !code.is_empty() && video.tags.get("timecode").is_none_or(|v| v == *code)
                    })
                    .cloned()
                    .ok_or_else(|| invalid("Missing or conflicting timecode"))
            })
            .transpose()?;
        if probe.streams.len() != 1 + usize::from(audio.is_some()) + usize::from(track.is_some())
            || video.disposition.get("attached_pic") == Some(&1)
            || video.side_data_list.iter().any(changes_display)
        {
            return Err(invalid(
                "Multiple, auxiliary or rotated tracks require manual review",
            ));
        }
        let size = video
            .width
            .zip(video.height)
            .filter(|(w, h)| *w > 0 && *h > 0 && w % 2 == 0 && h % 2 == 0)
            .ok_or_else(|| invalid("Unknown or odd video dimensions"))?;
        let channels = audio
            .map(|s| {
                s.channels
                    .filter(|n| matches!(n, 1 | 2))
                    .ok_or_else(|| invalid("Expected mono or stereo audio"))
            })
            .transpose()?;
        // QuickTime may expose the same timestamp twice in one tag. Preserve
        // a known instant, never infer a timezone or fall back to file mtime.
        let mut time = None;
        for raw in [
            probe.format.tags.get("creation_time"),
            video.tags.get("creation_time"),
        ]
        .into_iter()
        .flatten()
        {
            for part in raw.split(';') {
                let value = creation_time(part.trim())?;
                if time.is_some_and(|t| t != value) {
                    return Err(invalid("Conflicting creation times"));
                }
                time = Some(value);
            }
        }
        Ok(Self {
            copy_video: video.codec_name.as_deref() == Some("h264")
                && matches!(video.pix_fmt.as_deref(), Some("yuv420p" | "yuvj420p")),
            copy_audio: audio.is_some_and(|s| s.codec_name.as_deref() == Some("aac")),
            channels,
            size,
            time,
            timecode,
            frame_seconds: frame_seconds(video),
            frames: video.nb_frames.as_deref().and_then(|v| v.parse().ok()),
            duration: probe
                .format
                .seconds()
                .ok_or_else(|| invalid("Unknown duration"))?,
        })
    }

    fn timing_matches(&self, src: &Path, out: &Self, frames: u64) -> io::Result<bool> {
        let close = (self.duration - out.duration).abs() <= 0.25;
        if out.frames != Some(frames) {
            return Ok(false);
        }
        let Some(declared) = self.frames.filter(|&n| n != frames) else {
            return Ok(close);
        };
        if declared.abs_diff(frames) > 2
            || !src
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("avi"))
        {
            return Ok(false);
        }

        // A cut-off AVI can look like an overreported frame count. Check the
        // RIFF length before accepting a discrepancy, even at high frame rates.
        let mut file = File::open(src)?;
        let mut header = [0; 12];
        file.read_exact(&mut header)?;
        let length = u32::from_le_bytes(header[4..8].try_into().unwrap());
        if &header[..4] != b"RIFF"
            || &header[8..] != b"AVI "
            || u64::from(length) + 8 > file.metadata()?.len()
        {
            return Ok(false);
        }
        // For slow cameras require both durations to match their respective
        // frame counts at the same rate. Container duration can include
        // a short audio tail, including AAC padding after conversion.
        let tolerance = if self.channels.is_some() { 0.06 } else { 0.01 };
        Ok(close
            || self.frame_seconds.is_some_and(|period| {
                (self.duration - declared as f64 * period).abs() <= tolerance
                    && (out.duration - frames as f64 * period).abs() <= tolerance
            }))
    }

    pub fn convert(
        &self,
        tools: &Tools,
        src: &Path,
        dst: &Path,
        replace: bool,
        stop: &AtomicBool,
    ) -> io::Result<()> {
        check_stop(stop)?;
        let mut cmd = command(&tools.ffmpeg);
        cmd.args(["-nostdin", "-v", "error", "-xerror", "-y", "-i"])
            .arg(src)
            .args(["-map", "0:v:0", "-map", "0:a:0?", "-map_metadata", "0"]);
        if self.copy_video {
            cmd.args(["-c:v", "copy"]);
        } else {
            cmd.args([
                "-c:v",
                "libx264",
                "-preset",
                "veryfast",
                "-crf",
                "23",
                "-pix_fmt",
                "yuv420p",
                "-fps_mode",
                "passthrough",
                "-threads",
            ])
            .arg(
                std::thread::available_parallelism()
                    .map_or(4, |n| n.get().min(8))
                    .to_string(),
            );
        }
        if self.channels.is_none() {
            cmd.arg("-an");
        } else if self.copy_audio {
            cmd.args(["-c:a", "copy"]);
        } else {
            cmd.args(["-c:a", "aac", "-b:a", "96k"]);
        }
        if let Some(t) = self.time {
            cmd.arg("-metadata")
                .arg(format!("creation_time={}", t.to_rfc3339()));
        }
        if let Some(code) = &self.timecode {
            cmd.arg("-timecode").arg(code);
        }
        cmd.args([
            "-progress",
            "pipe:1",
            "-movflags",
            "+faststart",
            "-f",
            "mp4",
        ])
        .arg(dst);
        let progress = run(cmd, stop)?;
        // Trust the actual muxed frame count over an imprecise AVI header.
        // This needs no additional scan of the input on a removable disk.
        let frames = std::str::from_utf8(&progress)
            .map_err(invalid)?
            .lines()
            .rev()
            .find_map(|line| line.strip_prefix("frame="))
            .and_then(|count| count.trim().parse::<u64>().ok())
            .filter(|n| *n > 0)
            .ok_or_else(|| invalid("No video frames written"))?;
        let out = Self::read(tools, dst, stop)?;
        if !out.copy_video
            || out.channels != self.channels
            || out.channels.is_some() && !out.copy_audio
            || out.size != self.size
            || out.time != self.time
            || self.timecode != out.timecode
            || !self.timing_matches(src, &out, frames)?
        {
            return Err(invalid(
                "MP4 stream, frame count, duration or time mismatch",
            ));
        }
        if replace && (self.copy_video || self.copy_audio) {
            // A successful mux can still contain an undecodable copied stream.
            let mut decode = command(&tools.ffmpeg);
            decode
                .args(["-nostdin", "-v", "error", "-xerror", "-i"])
                .arg(dst)
                .args(["-map", "0:v:0", "-map", "0:a:0?", "-f", "null", "-"]);
            run(decode, stop)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creation_time_preserves_compact_offsets_and_unzoned_clocks() {
        let instant = creation_time("2024-10-11T12:34:56+08:00").unwrap();
        for t in [
            "2024-10-11T12:34:56+0800",
            "2024-10-11 12:34:56.123+0800",
            "2024-10-11 04:34:56",
        ] {
            assert_eq!(creation_time(t).unwrap(), instant);
        }
        assert!(creation_time("2024-10-11T12:34:56+0999").is_err());
    }
}
