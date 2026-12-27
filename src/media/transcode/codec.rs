//! Conversion is allowed to preserve streams. Redaction has stricter rules.
use super::{check_stop, invalid};
use crate::media::ffmpeg::{self, Tools, changes_display, command, run};
use chrono::{DateTime, FixedOffset};
use std::{io, path::Path, sync::atomic::AtomicBool};

#[derive(Debug, PartialEq)]
pub(super) struct Profile {
    pub copy_video: bool,
    pub copy_audio: bool,
    channels: Option<u32>,
    size: (u32, u32),
    duration: f64,
    frames: Option<u64>,
    time: Option<DateTime<FixedOffset>>,
}

impl Profile {
    pub fn read(tools: &Tools, path: &Path, stop: &AtomicBool) -> io::Result<Self> {
        check_stop(stop)?;
        let probe = ffmpeg::probe(tools, path, stop)?;
        let mut videos = probe.streams.iter().filter(|s| s.codec_type == "video");
        let video = videos.next().ok_or_else(|| invalid("Missing video"))?;
        let audio = probe.streams.iter().find(|s| s.codec_type == "audio");
        if probe.streams.len() != 1 + usize::from(audio.is_some())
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
                let value = DateTime::parse_from_rfc3339(part.trim()).map_err(invalid)?;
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
            frames: video.nb_frames.as_deref().and_then(|v| v.parse().ok()),
            duration: probe
                .format
                .seconds()
                .ok_or_else(|| invalid("Unknown duration"))?,
        })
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
        cmd.args(["-movflags", "+faststart", "-f", "mp4"]).arg(dst);
        run(cmd, stop)?;
        let out = Self::read(tools, dst, stop)?;
        if !out.copy_video
            || out.channels != self.channels
            || out.channels.is_some() && !out.copy_audio
            || out.size != self.size
            || out.time != self.time
            || (out.duration - self.duration).abs() > 0.25
            || self.frames.is_some() && self.frames != out.frames
        {
            return Err(invalid(
                "MP4 stream, frame count, duration or time mismatch",
            ));
        }
        if replace {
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
