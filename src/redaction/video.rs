//! Local MP4 export for the qualified H.264/AAC camera profile.
use super::{
    geometry::{crop_rows, mask_interval},
    picture::Picture,
};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    io::{self, Read, Seek},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

pub fn is_video(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("mp4"))
}

pub struct Tools {
    ffmpeg: PathBuf,
    ffprobe: PathBuf,
}

fn command(path: &Path) -> Command {
    let mut cmd = Command::new(path);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd.stdin(Stdio::null());
    cmd
}

impl Tools {
    pub fn find(chosen: Option<&Path>) -> io::Result<Self> {
        let sibling = std::env::current_exe()?.parent().map(Path::to_owned);
        let path = std::env::var_os("PATH").unwrap_or_default();
        for dir in chosen
            .map(Path::to_owned)
            .into_iter()
            .chain(sibling)
            .chain(std::env::split_paths(&path))
        {
            let resolve = |name: &str| dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
            let tools = Self {
                ffmpeg: resolve("ffmpeg"),
                ffprobe: resolve("ffprobe"),
            };
            if [&tools.ffmpeg, &tools.ffprobe].into_iter().all(|p| {
                p.is_file()
                    && command(p)
                        .arg("-version")
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .status()
                        .is_ok_and(|s| s.success())
            }) {
                return Ok(tools);
            }
        }
        Err(io::Error::other(
            "Choose a folder containing working ffmpeg and ffprobe executables",
        ))
    }
}

#[derive(Deserialize)]
struct Stream {
    index: u32,
    codec_type: String,
    codec_name: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    pix_fmt: Option<String>,
    bit_rate: Option<String>,
    #[serde(default)]
    disposition: BTreeMap<String, i32>,
    #[serde(default)]
    side_data_list: Vec<serde_json::Value>,
}
#[derive(Deserialize)]
struct Format {
    #[serde(default)]
    tags: BTreeMap<String, String>,
    duration: Option<String>,
}
#[derive(Deserialize)]
struct Probe {
    streams: Vec<Stream>,
    format: Format,
}

impl Format {
    fn seconds(&self) -> Option<f64> {
        self.duration
            .as_deref()?
            .parse::<f64>()
            .ok()
            .filter(|s| s.is_finite() && *s > 0.)
    }
}

// A zero rotation alone can hide a mirror transform. FFprobe renders three
// indexed rows with 16.16 scale factors and a 2.30 homogeneous coordinate.
fn changes_display(data: &serde_json::Value) -> bool {
    if data["side_data_type"] != "Display Matrix" {
        return false;
    }
    if data["rotation"]
        .as_f64()
        .is_some_and(|degrees| degrees != 0.)
    {
        return true;
    }
    let Some(matrix) = data["displaymatrix"].as_str() else {
        return true;
    };
    let values = matrix
        .lines()
        .filter_map(|row| row.split_once(':'))
        .flat_map(|(_, row)| row.split_whitespace())
        .map(|value| value.parse::<i32>().ok());
    !values.eq([65536, 0, 0, 0, 65536, 0, 0, 0, 1 << 30].map(Some))
}

fn run(mut cmd: Command, stop: &AtomicBool) -> io::Result<Vec<u8>> {
    let mut output = tempfile::tempfile()?;
    let mut errors = tempfile::tempfile()?;
    let mut child = cmd
        .stdout(output.try_clone()?)
        .stderr(errors.try_clone()?)
        .spawn()?;
    let status = loop {
        if stop.load(Ordering::Relaxed) {
            let _ = child.kill();
            child.wait()?;
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "Export cancelled",
            ));
        }
        if let Some(status) = child.try_wait()? {
            break status;
        }
        std::thread::sleep(Duration::from_millis(40));
    };
    if !status.success() {
        errors.rewind()?;
        let mut text = String::new();
        errors.take(8192).read_to_string(&mut text)?;
        return Err(io::Error::other(format!("{}: {}", status, text.trim())));
    }
    output.rewind()?;
    let mut bytes = Vec::new();
    output.read_to_end(&mut bytes)?;
    Ok(bytes)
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
    let mut probe = command(&tools.ffprobe);
    probe
        .args([
            "-v",
            "error",
            "-show_streams",
            "-show_format",
            "-of",
            "json",
        ])
        .arg(source);
    let probe: Probe = serde_json::from_slice(&run(probe, stop)?).map_err(io::Error::other)?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_handles_missing_duration_and_distinguishes_mirrors_from_identity() {
        for json in [r#"{}"#, r#"{"duration":"0"}"#, r#"{"duration":"NaN"}"#] {
            assert_eq!(
                serde_json::from_str::<Format>(json).unwrap().seconds(),
                None
            );
        }
        let mut data = serde_json::json!({
            "side_data_type":"Display Matrix", "rotation":0,
            "displaymatrix":"00000000: 65536 0 0\n00000001: 0 65536 0\n00000002: 0 0 1073741824"
        });
        assert!(!changes_display(&data));
        data["displaymatrix"] = data["displaymatrix"]
            .as_str()
            .unwrap()
            .replacen("65536", "-65536", 1)
            .into();
        assert!(changes_display(&data));
        data["rotation"] = 90.into();
        assert!(changes_display(&data));
    }
}
