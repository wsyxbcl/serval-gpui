//! One inspected batch, one confirmation and at most one staged video.
mod codec;
mod files;
mod replace;
use super::ffmpeg::Tools;
use codec::Profile;
use files::{Pair, exists};
use replace::Receipt;
use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};
use tempfile::NamedTempFile;

fn invalid(reason: impl ToString) -> io::Error {
    io::Error::other(reason.to_string())
}
fn check_stop(stop: &AtomicBool) -> io::Result<()> {
    if stop.load(Ordering::Relaxed) {
        Err(io::Error::new(io::ErrorKind::Interrupted, "Cancelled"))
    } else {
        Ok(())
    }
}

struct Job {
    pairs: Vec<Pair>,
    profile: Profile,
}

pub enum SaveMode {
    ExportTo(PathBuf),
    ReplaceInPlace,
}

pub struct Plan {
    root: PathBuf,
    output: PathBuf,
    state: PathBuf,
    tools: Tools,
    jobs: Vec<Job>,
    resume: Option<Receipt>,
    pub skipped: Vec<(PathBuf, String)>,
    pub bytes: u64,
    pub copy_video: usize,
    pub free: Option<u64>,
}

#[derive(Default, Clone, Copy)]
pub struct Inspection {
    pub candidates: usize,
    pub bytes: u64,
    pub free: Option<u64>,
    pub skipped: usize,
    /// None while walking directories, then the number of completed probes.
    pub checked: Option<usize>,
}

#[derive(Default, Clone)]
pub struct Progress {
    pub current: PathBuf,
    pub done: usize,
    pub written: usize,
    pub before: u64,
    pub after: u64,
}
#[derive(Default)]
pub struct Report {
    pub progress: Progress,
    pub cancelled: bool,
    pub errors: Vec<(PathBuf, String)>,
    pub pending: bool,
    pub interrupted: bool,
    pub log: PathBuf,
}

impl Plan {
    pub fn total(&self) -> usize {
        self.jobs.len() + usize::from(self.resume.is_some())
    }
    pub fn replacing(&self) -> bool {
        self.output == self.root
    }
    pub fn recovery(&self) -> bool {
        self.resume.is_some()
    }
    pub fn reencode(&self) -> usize {
        self.jobs.len() - self.copy_video
    }

    /// A separate output folder must be disjoint from the source tree.
    pub fn inspect(
        root: &Path,
        mode: SaveMode,
        state: &Path,
        tools_dir: Option<&Path>,
        stop: &AtomicBool,
        mut progress: impl FnMut(&Path, Inspection),
    ) -> io::Result<Self> {
        let root = root.canonicalize()?;
        let (output, replace) = match mode {
            SaveMode::ReplaceInPlace => (root.clone(), true),
            SaveMode::ExportTo(path) => (path.canonicalize()?, false),
        };
        if !root.is_dir()
            || !output.is_dir()
            || (!replace && (output.starts_with(&root) || root.starts_with(&output)))
        {
            return Err(invalid("Choose separate source and output folders"));
        }
        let tools = Tools::find(tools_dir)?;
        let journal = replace::journal_path(state, &root);
        let resume = if replace {
            replace::load(&journal, &root)?
        } else {
            None
        };
        let mut plan = Self {
            free: files::available(&output),
            bytes: resume.as_ref().map_or(0, |r| r.pairs[0].stamp.bytes),
            root: root.clone(),
            output: output.clone(),
            state: state.to_owned(),
            tools,
            jobs: vec![],
            resume,
            skipped: vec![],
            copy_video: 0,
        };
        // Show the size of the batch before starting a process per file.
        // Recovery probes the published MP4 only after confirmation.
        let mut candidates = Vec::new();
        let mut summary = Inspection {
            free: plan.free,
            ..Default::default()
        };
        files::scan(&root, &output, replace, stop, |path, group| {
            if plan.resume.as_ref().is_some_and(|r| r.pairs[0].src == path) {
                return Ok(());
            }
            match group {
                Ok(pairs) => {
                    summary.bytes += pairs[0].stamp.bytes;
                    summary.candidates += 1;
                    candidates.push(pairs);
                }
                Err(e) => {
                    plan.skipped.push((path.clone(), e.to_string()));
                    summary.skipped += 1;
                }
            }
            // Avoid queuing a GUI message for every directory entry.
            if (summary.candidates + summary.skipped) % 128 == 1 {
                progress(&path, summary);
            }
            Ok(())
        })?;
        for (checked, pairs) in candidates.into_iter().enumerate() {
            check_stop(stop)?;
            let video = &pairs[0];
            summary.checked = Some(checked);
            progress(&video.src, summary);
            match Profile::read(&plan.tools, &video.src, stop) {
                Ok(profile) => {
                    plan.bytes += video.stamp.bytes;
                    plan.copy_video += usize::from(profile.copy_video);
                    plan.jobs.push(Job { profile, pairs });
                }
                Err(e) => {
                    check_stop(stop)?;
                    plan.skipped.push((video.src.clone(), e.to_string()));
                    summary.skipped += 1;
                }
            }
        }
        check_stop(stop)?;
        Ok(plan)
    }

    fn convert(&self, job: &Job, journal: &Path, stop: &AtomicBool) -> io::Result<u64> {
        let video = &job.pairs[0];
        let parent = video.dst.parent().unwrap();
        if !self.replacing() {
            let mut dir = self.output.clone();
            for part in parent.strip_prefix(&self.output).map_err(invalid)? {
                dir.push(part);
                if !exists(&dir)? {
                    fs::create_dir(&dir)?;
                }
                if !fs::symlink_metadata(&dir)?.is_dir() {
                    return Err(invalid("Unsafe output path"));
                }
            }
        }
        let source_dir = video.src.parent().unwrap();
        if parent.canonicalize()? != parent
            || (source_dir != parent && source_dir.canonicalize()? != source_dir)
        {
            return Err(invalid("Directory changed"));
        }
        for p in &job.pairs {
            p.check()?;
            if exists(&p.dst)? {
                return Err(invalid("Destination appeared after inspection"));
            }
        }
        for ext in ["xmp", "XMP"] {
            if exists(&video.dst.with_added_extension(ext))? {
                return Err(invalid("Destination sidecar appeared"));
            }
        }
        // Release the handle before FFmpeg opens the temporary path on Windows.
        let temp = NamedTempFile::new_in(parent)?.into_temp_path();
        job.profile
            .convert(&self.tools, &video.src, &temp, self.replacing(), stop)?;
        let file = File::options().write(true).open(&temp)?;
        let bytes = file.metadata()?.len();
        if bytes == 0 {
            return Err(invalid("Empty MP4"));
        }
        file.set_modified(video.stamp.modified)?;
        if self.replacing() {
            file.sync_all()?;
        }
        drop(file);
        for p in &job.pairs {
            p.check()?;
        }
        check_stop(stop)?;
        if self.replacing() {
            let receipt = Receipt::save(&job.pairs, &temp, journal)?;
            temp.persist_noclobber(&video.dst).map_err(|e| e.error)?;
            receipt.finish(journal, stop, None)
        } else {
            let companion = job.pairs.get(1).map(replace::prepare_sidecar).transpose()?;
            check_stop(stop)?;
            temp.persist_noclobber(&video.dst).map_err(|e| e.error)?;
            if let Some(file) = companion {
                file.persist_noclobber(&job.pairs[1].dst)?;
            }
            Ok(bytes)
        }
    }

    pub fn execute(
        self,
        stop: &AtomicBool,
        mut notify: impl FnMut(&Progress),
    ) -> io::Result<Report> {
        fs::create_dir_all(&self.state)?;
        let journal = replace::journal_path(&self.state, &self.root);
        let lock = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(journal.with_extension("lock"))?;
        lock.try_lock()
            .map_err(|_| invalid("Another conversion is active for this folder"))?;
        if self.replacing() {
            if replace::load(&journal, &self.root)? != self.resume {
                return Err(invalid("Recovery state changed. Inspect again"));
            }
            // With the lock held, load has verified that a pre-publication
            // receipt has no MP4 and all originals are intact.
            if self.resume.is_none() && exists(&journal)? {
                fs::remove_file(&journal)?;
            }
        }
        let (file, log) = tempfile::Builder::new()
            .prefix("conversion-")
            .suffix(".csv")
            .tempfile_in(&self.state)?
            .keep()?;
        let mut csv = csv::Writer::from_writer(file);
        csv.write_record(["source", "target", "status", "message"])?;
        for (path, reason) in &self.skipped {
            csv.serialize((path, "", "skipped", reason))?;
        }
        csv.flush()?;
        let mut report = Report {
            log,
            ..Default::default()
        };
        // Re-index once per directory after the user reviews the plan. This
        // catches new sidecars and backup batches without a walk per video.
        let mut current_dir = None;
        let mut index = files::Directory::default();
        let recovery = self.resume.iter().map(|r| (&r.pairs[0], None));
        for (p, job) in recovery.chain(self.jobs.iter().map(|j| (&j.pairs[0], Some(j)))) {
            if stop.load(Ordering::Relaxed) {
                break;
            }
            report.progress.current = p.src.clone();
            notify(&report.progress);
            let parent = p.src.parent().unwrap();
            if job.is_some() && current_dir != Some(parent) {
                index = files::Directory::read(parent)?;
                current_dir = Some(parent);
            }
            let result = match job {
                Some(j) => index
                    .group(&p.src, &p.dst, self.replacing())
                    .and_then(|now| {
                        if now != j.pairs {
                            return Err(invalid("Source group changed. Inspect again"));
                        }
                        self.convert(j, &journal, stop)
                    }),
                None => self
                    .resume
                    .as_ref()
                    .unwrap()
                    .finish(&journal, stop, Some(&self.tools)),
            };
            let (status, reason) = match result {
                Ok(bytes) => {
                    report.progress.written += 1;
                    report.progress.before += p.stamp.bytes;
                    report.progress.after += bytes;
                    (
                        if self.replacing() {
                            "replaced"
                        } else {
                            "exported"
                        },
                        String::new(),
                    )
                }
                Err(error) => {
                    report.interrupted = matches!(
                        error.kind(),
                        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded
                    );
                    report.pending = self.replacing() && journal.try_exists().unwrap_or(true);
                    if stop.load(Ordering::Relaxed) {
                        break;
                    }
                    report.errors.push((p.src.clone(), error.to_string()));
                    (
                        if report.pending { "pending" } else { "failed" },
                        error.to_string(),
                    )
                }
            };
            csv.serialize((&p.src, &p.dst, status, reason))?;
            csv.flush()?;
            report.progress.done += 1;
            notify(&report.progress);
            if report.pending
                || report.interrupted
                || !self.root.is_dir()
                || !self.output.is_dir()
                || files::available(&self.output) == Some(0)
            {
                report.interrupted = report.progress.done < self.total();
                break;
            }
        }
        report.cancelled = stop.load(Ordering::Relaxed);
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn reserves_names_and_checks_both_sidecar_spellings() {
        let root = tempfile::tempdir().unwrap();
        for f in [
            "a.MOV",
            "a.avi",
            "b.avi",
            "b.mp4.XMP",
            "c.mov",
            "c.mov.xmp",
            "c.mov.XMP",
            "d.avi",
            "d.avi.XMP",
            "d.avi.XMP.20260201_120000-123456789.backup",
        ] {
            fs::write(root.path().join(f), "fixture").unwrap();
        }
        let mut accepted = Vec::new();
        let mut rejected = 0;
        files::scan(
            root.path(),
            root.path(),
            true,
            &AtomicBool::new(false),
            |_, group| {
                match group {
                    Ok(g) => accepted.push(g),
                    Err(_) => rejected += 1,
                }
                Ok(())
            },
        )
        .unwrap();
        let distinct_case = fs::read_dir(root.path()).unwrap().count() == 10;
        assert_eq!(rejected, if distinct_case { 4 } else { 3 });
        let last = accepted.last().unwrap();
        assert_eq!(last.len(), 3);
        assert!(last[1].dst.ends_with("d.mp4.XMP"));
    }

    #[test]
    fn interrupted_publish_keeps_originals_until_the_group_is_ready() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().canonicalize().unwrap();
        let root = base.join("media");
        fs::create_dir(&root).unwrap();
        let journal = base.join("receipt");
        let stop = AtomicBool::new(false);
        let mut pairs = Vec::new();
        for ext in ["", ".xmp"] {
            let src = root.join(format!("a.avi{ext}"));
            fs::write(&src, "original").unwrap();
            pairs.push(Pair::new(src, root.join(format!("a.mp4{ext}"))).unwrap());
        }
        let movie = &pairs[0];
        fs::write(&movie.dst, "converted").unwrap();
        Receipt::save(&pairs, &movie.dst, &journal).unwrap();
        let record = replace::load(&journal, &root).unwrap().unwrap();
        // The local receipt survives loss of access to the media tree.
        let offline = base.join("offline");
        fs::rename(&root, &offline).unwrap();
        assert!(record.finish(&journal, &stop, None).is_err());
        assert!(journal.exists());
        fs::rename(&offline, &root).unwrap();

        // A different published size must block cleanup even before probing.
        fs::write(&movie.dst, "truncated MP4").unwrap();
        assert!(record.finish(&journal, &stop, None).is_err());
        assert!(!pairs[1].dst.exists() && movie.src.exists());
        fs::write(&movie.dst, "converted").unwrap();
        let record = Receipt::save(&pairs, &movie.dst, &journal).unwrap();

        // The MP4 has been published, but a directory blocks sidecar migration.
        fs::create_dir(&pairs[1].dst).unwrap();
        assert!(record.finish(&journal, &stop, None).is_err());
        assert!(movie.src.exists() && pairs[1].src.exists() && journal.exists());
        fs::remove_dir(&pairs[1].dst).unwrap();
        assert!(
            record
                .finish(&journal, &AtomicBool::new(true), None)
                .is_err()
        );
        assert!(movie.src.exists());
        record.finish(&journal, &stop, None).unwrap();
        assert!(!journal.exists() && !movie.src.exists() && !pairs[1].src.exists());
        assert_eq!(fs::read(&pairs[1].dst).unwrap(), b"original");
    }

    #[test]
    #[ignore = "requires FFmpeg and FFprobe"]
    fn camera_files_convert_in_both_modes() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("input");
        let out = tmp.path().join("out");
        let state = tmp.path().join("state");
        fs::create_dir_all(src.join("相机 A")).unwrap();
        fs::create_dir(&out).unwrap();
        let avi = src.join("相机 A/a.avi");
        let mov = src.join("b.MOV");
        let generate = |dst: &Path, args: &[&str]| {
            assert!(
                Command::new("ffmpeg")
                    .args([
                        "-nostdin",
                        "-v",
                        "error",
                        "-f",
                        "lavfi",
                        "-i",
                        "testsrc2=size=320x240:rate=5:duration=2"
                    ])
                    .args(args)
                    .arg(dst)
                    .status()
                    .unwrap()
                    .success()
            );
        };
        // A low-rate AVI with audio extending 40 ms past its last video frame.
        generate(
            &avi,
            &[
                "-f",
                "lavfi",
                "-i",
                "anullsrc=channel_layout=mono:sample_rate=48000:duration=2.04",
                "-c:v",
                "mjpeg",
                "-c:a",
                "pcm_s16le",
            ],
        );
        let mut bytes = fs::read(&avi).unwrap();
        // At 5 fps two extra frames in the AVI headers account for 400 ms.
        for (chunk, offset) in [(b"avih", 16), (b"strh", 32)] {
            let pos = bytes.windows(4).position(|w| w == chunk).unwrap() + 8 + offset;
            bytes[pos..pos + 4].copy_from_slice(&12_u32.to_le_bytes());
        }
        fs::write(&avi, &bytes).unwrap();
        generate(
            &mov,
            &[
                "-f",
                "lavfi",
                "-i",
                "anullsrc=channel_layout=mono:sample_rate=48000:duration=2",
                "-c:v",
                "libx264",
                "-c:a",
                "pcm_s16le",
                "-metadata",
                "creation_time=2024-10-11T12:34:56.123Z",
                "-timecode",
                "12:14:05:01",
                "-movflags",
                "use_metadata_tags",
            ],
        );
        let backup = "b.MOV.xmp.20241011_123456.backup";
        fs::write(src.join(backup), "old").unwrap();
        fs::write(src.join("b.MOV.xmp"), "new").unwrap();
        let stop = AtomicBool::new(false);
        let mut probes = Vec::new();
        let stale = Plan::inspect(
            &src,
            SaveMode::ReplaceInPlace,
            &state,
            None,
            &stop,
            |_, status| {
                if let Some(done) = status.checked {
                    probes.push((done, status.candidates, status.bytes));
                }
            },
        )
        .unwrap();
        assert_eq!(probes, [(0, 2, stale.bytes), (1, 2, stale.bytes)]);
        // Simulate interruption after journaling, before publishing the AVI.
        fs::create_dir_all(&state).unwrap();
        let journal = replace::journal_path(&state, &stale.root);
        let pairs = &stale
            .jobs
            .iter()
            .find(|job| job.pairs[0].src.ends_with("a.avi"))
            .unwrap()
            .pairs;
        Receipt::save(pairs, &avi, &journal).unwrap();
        fs::write(src.join("b.MOV.xmp"), "updated after inspection").unwrap();
        let report = stale
            .execute(&stop, |p| {
                if p.done > 0 {
                    stop.store(true, Ordering::Relaxed)
                }
            })
            .unwrap();
        assert!(report.cancelled && report.errors.len() == 1 && mov.exists() && avi.exists());
        assert!(!src.join("b.mp4").exists());
        assert!(!report.pending && !journal.exists());
        stop.store(false, Ordering::Relaxed);
        let original_time = mov.metadata().unwrap().modified().unwrap();
        for output in [Some(out.as_path()), None] {
            let mode = match output {
                Some(path) => SaveMode::ExportTo(path.to_owned()),
                None => SaveMode::ReplaceInPlace,
            };
            let plan = Plan::inspect(&src, mode, &state, None, &stop, |_, _| {}).unwrap();
            assert_eq!(
                (plan.copy_video, plan.reencode()),
                (1, 1),
                "{:?}",
                plan.skipped
            );
            let report = plan.execute(&stop, |_| {}).unwrap();
            assert_eq!(report.progress.written, 2, "{:?}", report.errors);
            let dest = output.unwrap_or(&src);
            assert_eq!(
                fs::read(dest.join("b.mp4.xmp")).unwrap(),
                b"updated after inspection"
            );
            assert_eq!(
                dest.join("b.mp4").metadata().unwrap().modified().unwrap(),
                original_time
            );
            assert_eq!(avi.exists(), output.is_some());
            assert_eq!(mov.exists(), output.is_some());
            assert_eq!(
                dest.join("b.mp4.xmp.20241011_123456.backup").exists(),
                output.is_none()
            );
        }
        assert!(!src.join(backup).exists());

        // Simulate a crash after publication. Even with a matching receipt,
        // an unreadable MP4 must stop recovery before the sidecar is migrated.
        let source = src.canonicalize().unwrap().join("retry.MOV");
        let published = source.with_extension("mp4");
        fs::copy(src.join("b.mp4"), &source).unwrap();
        fs::write(source.with_added_extension("xmp"), "labels").unwrap();
        let pairs = files::Directory::read(source.parent().unwrap())
            .unwrap()
            .group(&source, &published, true)
            .unwrap();
        for readable in [false, true] {
            if readable {
                fs::copy(&source, &published).unwrap();
            } else {
                fs::write(&published, "bad MP4").unwrap();
            }
            Receipt::save(&pairs, &published, &journal).unwrap();
            let plan = Plan::inspect(
                &src,
                SaveMode::ReplaceInPlace,
                &state,
                None,
                &stop,
                |_, _| {},
            )
            .unwrap();
            assert!(plan.recovery());
            let report = plan.execute(&stop, |_| {}).unwrap();
            assert_eq!(report.pending, !readable);
            assert_eq!(source.exists(), !readable);
            assert_eq!(pairs[1].dst.exists(), readable);
        }

        // Remove the tail of a real AVI, retaining the video but truncating its index.
        // A short file must never qualify for the header discrepancy exception.
        let broken = src.join("truncated.avi");
        fs::write(&broken, &bytes[..bytes.len() - 16]).unwrap();
        let plan = Plan::inspect(
            &src,
            SaveMode::ReplaceInPlace,
            &state,
            None,
            &stop,
            |_, _| {},
        )
        .unwrap();
        let report = plan.execute(&stop, |_| {}).unwrap();
        assert_eq!(report.progress.written, 0);
        assert!(broken.exists() && !src.join("truncated.mp4").exists());
    }
}
