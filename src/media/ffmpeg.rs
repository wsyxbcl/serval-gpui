//! Process control and camera stream inspection shared by export tools.
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    io::{self, Read, Seek},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

pub struct Tools {
    pub(crate) ffmpeg: PathBuf,
    pub(crate) ffprobe: PathBuf,
}

pub(crate) fn command(path: &Path) -> Command {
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
pub(crate) struct Stream {
    pub(crate) index: u32,
    pub(crate) codec_type: String,
    pub(crate) codec_name: Option<String>,
    pub(crate) codec_tag_string: Option<String>,
    pub(crate) width: Option<u32>,
    pub(crate) height: Option<u32>,
    pub(crate) pix_fmt: Option<String>,
    pub(crate) bit_rate: Option<String>,
    pub(crate) channels: Option<u32>,
    pub(crate) nb_frames: Option<String>,
    pub(crate) avg_frame_rate: Option<String>,
    pub(crate) r_frame_rate: Option<String>,
    #[serde(default)]
    pub(crate) tags: BTreeMap<String, String>,
    #[serde(default)]
    pub(crate) disposition: BTreeMap<String, i32>,
    #[serde(default)]
    pub(crate) side_data_list: Vec<serde_json::Value>,
}
#[derive(Deserialize)]
pub(crate) struct Format {
    #[serde(default)]
    pub(crate) tags: BTreeMap<String, String>,
    pub(crate) duration: Option<String>,
}
#[derive(Deserialize)]
pub(crate) struct Probe {
    pub(crate) streams: Vec<Stream>,
    pub(crate) format: Format,
}

impl Format {
    pub(crate) fn seconds(&self) -> Option<f64> {
        self.duration
            .as_deref()?
            .parse::<f64>()
            .ok()
            .filter(|s| s.is_finite() && *s > 0.)
    }
}

// A zero rotation alone can hide a mirror transform. FFprobe renders three
// indexed rows with 16.16 scale factors and a 2.30 homogeneous coordinate.
pub(crate) fn changes_display(data: &serde_json::Value) -> bool {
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

pub(crate) fn run(mut cmd: Command, stop: &AtomicBool) -> io::Result<Vec<u8>> {
    let mut output = tempfile::tempfile()?;
    let mut errors = tempfile::tempfile()?;
    let mut child = cmd
        .stdout(output.try_clone()?)
        .stderr(errors.try_clone()?)
        .spawn()?;
    let mut delay = 5;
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
        std::thread::sleep(Duration::from_millis(delay));
        delay = (delay * 2).min(40);
    };
    if !status.success() {
        errors.rewind()?;
        let mut text = String::new();
        errors.take(8192).read_to_string(&mut text)?;
        let kind =
            if text.contains("No space left on device") || text.contains("Disk quota exceeded") {
                io::ErrorKind::StorageFull
            } else {
                io::ErrorKind::Other
            };
        return Err(io::Error::new(kind, format!("{}: {}", status, text.trim())));
    }
    output.rewind()?;
    let mut bytes = Vec::new();
    output.read_to_end(&mut bytes)?;
    Ok(bytes)
}

pub(crate) fn probe(tools: &Tools, source: &Path, stop: &AtomicBool) -> io::Result<Probe> {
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
    serde_json::from_slice(&run(probe, stop)?).map_err(io::Error::other)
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
