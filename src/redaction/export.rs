//! Export JPEG and MP4 sharing copies into a separate, user-selected directory.
use super::picture::{Picture, export_jpeg};
use super::video::{self, Tools};
use std::collections::{HashSet, VecDeque};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, ScopedJoinHandle};
use tempfile::{NamedTempFile, TempPath};

#[derive(Default, Debug)]
pub struct Report {
    pub written: usize,
    pub existing: usize,
    pub errors: Vec<(PathBuf, String)>,
    pub cancelled: bool,
}

fn jpeg(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("jpg") || e.eq_ignore_ascii_case("jpeg"))
}

pub fn supported(path: &Path) -> bool {
    jpeg(path) || video::is_video(path)
}

pub enum Inputs<'a> {
    Picked(&'a [PathBuf]),
    ListedFiles(&'a [PathBuf]),
}

pub fn export(
    inputs: &[PathBuf],
    destination: &Path,
    metadata: super::labels::Metadata,
    picture: Picture,
    tool_directory: Option<&Path>,
    stop: &AtomicBool,
) -> io::Result<Report> {
    export_with_progress(
        Inputs::Picked(inputs),
        destination,
        metadata,
        picture,
        tool_directory,
        stop,
        |_, _| {},
    )
}

pub fn export_with_progress(
    inputs: Inputs<'_>,
    destination: &Path,
    metadata: super::labels::Metadata,
    picture: Picture,
    tool_directory: Option<&Path>,
    stop: &AtomicBool,
    mut progress: impl FnMut(&Path, usize),
) -> io::Result<Report> {
    let (inputs, recursive) = match inputs {
        Inputs::Picked(paths) => (paths, true),
        Inputs::ListedFiles(paths) => (paths, false),
    };
    let dest = destination.canonicalize()?;
    if inputs.is_empty() || !dest.is_dir() {
        return Err(io::Error::other(
            "Choose source media and an output directory",
        ));
    }
    let mut pending = Vec::new();
    let mut report = Report::default();
    let mut tools = None;
    for path in inputs {
        if stop.load(Ordering::Relaxed) {
            report.cancelled = true;
            return Ok(report);
        }
        let input = match path.canonicalize() {
            Ok(input) if (recursive && input.is_dir()) || supported(&input) => input,
            Ok(_) => {
                report
                    .errors
                    .push((path.clone(), "Expected a JPEG or MP4 file".into()));
                continue;
            }
            Err(e) => {
                report.errors.push((path.clone(), e.to_string()));
                continue;
            }
        };
        let folder = if input.is_dir() {
            input.as_path()
        } else {
            input
                .parent()
                .ok_or_else(|| io::Error::other("Missing source directory"))?
        };
        if dest.starts_with(folder) {
            return Err(io::Error::other(
                "Choose an output directory outside the source directory",
            ));
        }
        pending.push(input);
    }
    // Give each selected root a stable name without disclosing parent directories.
    pending.sort();
    pending.dedup();
    let mut names = HashSet::new();
    let mut queue = Vec::new();
    for input in pending {
        let target = if input.is_dir() && inputs.len() == 1 {
            dest.clone()
        } else {
            let name = input
                .file_name()
                .ok_or_else(|| io::Error::other("Missing source name"))?;
            let mut candidate = PathBuf::from(name);
            let mut suffix = 2;
            while !names.insert(candidate.to_string_lossy().to_lowercase()) {
                let mut stem = input.file_stem().unwrap().to_owned();
                stem.push(format!(" ({suffix})"));
                if let Some(ext) = input.extension() {
                    stem.push(".");
                    stem.push(ext);
                }
                candidate = PathBuf::from(stem);
                suffix += 1;
            }
            dest.join(candidate)
        };
        queue.push((input, target));
    }
    // Bound decoded frames, not just active CPU time. Each UVL7 photo can
    // need two 68 MiB RGB buffers during a crop. Videos already use FFmpeg threads.
    let limit = thread::available_parallelism().map_or(1, |n| n.get().min(4));
    thread::scope(|scope| {
        let mut photos: VecDeque<PendingPhoto> = VecDeque::new();
        while let Some((source, target)) = queue.pop() {
            while photos.len() == limit || photos.front().is_some_and(|p| p.worker.is_finished()) {
                if let Some(first) = photos.pop_front() {
                    first.finish(&mut report, stop);
                }
            }
            if stop.load(Ordering::Relaxed) {
                break;
            }
            let result = (|| -> io::Result<()> {
                let ty = fs::symlink_metadata(&source)?.file_type();
                if ty.is_dir() {
                    if !recursive {
                        return Err(io::Error::other(
                            "Expected a listed file, found a directory",
                        ));
                    }
                    for child in fs::read_dir(&source)? {
                        if stop.load(Ordering::Relaxed) {
                            break;
                        }
                        let child = child?;
                        queue.push((child.path(), target.join(child.file_name())));
                    }
                    return Ok(());
                }
                if !ty.is_file() || !supported(&source) {
                    return Ok(());
                }
                progress(
                    &source,
                    report.written + report.existing + report.errors.len(),
                );
                if stop.load(Ordering::Relaxed) {
                    return Ok(());
                }
                let Some(staged) = prepare(&dest, &target)? else {
                    report.existing += 1;
                    return Ok(());
                };
                let staged = if video::is_video(&source) {
                    // Close the Windows handle before FFmpeg opens the file for writing.
                    let path = staged.into_temp_path();
                    let tools = tools
                        .get_or_insert_with(|| {
                            Tools::find(tool_directory).map_err(|e| e.to_string())
                        })
                        .as_ref()
                        .map_err(|e| io::Error::other(e.clone()))?;
                    video::process(
                        tools,
                        &source,
                        video::Output::File(&path),
                        picture,
                        metadata,
                        stop,
                    )?;
                    fs::OpenOptions::new().write(true).open(&path)?.sync_all()?;
                    path
                } else if limit > 1 && picture != Picture::Unchanged {
                    let input = source.clone();
                    let worker = thread::Builder::new().spawn_scoped(scope, move || {
                        stage_jpeg(&input, staged, metadata, picture)
                    })?;
                    photos.push_back(PendingPhoto {
                        source: source.clone(),
                        target: target.clone(),
                        worker,
                    });
                    return Ok(());
                } else {
                    stage_jpeg(&source, staged, metadata, picture)?
                };
                report.publish(staged, &target, stop)
            })();
            if let Err(e) = result
                && !stop.load(Ordering::Relaxed)
            {
                report.errors.push((source, e.to_string()));
            }
        }
        for photo in photos {
            photo.finish(&mut report, stop);
        }
    });
    report.cancelled = stop.load(Ordering::Relaxed);
    Ok(report)
}

fn prepare(dest: &Path, target: &Path) -> io::Result<Option<NamedTempFile>> {
    let parent = target
        .parent()
        .ok_or_else(|| io::Error::other("Missing destination directory"))?;
    // Never follow a pre-existing directory link in the output tree.
    let mut current = dest.to_path_buf();
    for part in parent
        .strip_prefix(dest)
        .map_err(io::Error::other)?
        .components()
    {
        current.push(part);
        match fs::create_dir(&current) {
            Ok(()) => (),
            Err(e)
                if e.kind() == io::ErrorKind::AlreadyExists
                    && fs::symlink_metadata(&current)?.is_dir() => {}
            Err(e) => return Err(e),
        }
    }
    if target.try_exists()? {
        return Ok(None);
    }
    NamedTempFile::new_in(parent).map(Some)
}

fn stage_jpeg(
    source: &Path,
    mut staged: NamedTempFile,
    metadata: super::labels::Metadata,
    picture: Picture,
) -> io::Result<TempPath> {
    staged.write_all(&export_jpeg(&fs::read(source)?, metadata, picture)?)?;
    staged.as_file().sync_all()?;
    Ok(staged.into_temp_path())
}

struct PendingPhoto<'scope> {
    source: PathBuf,
    target: PathBuf,
    worker: ScopedJoinHandle<'scope, io::Result<TempPath>>,
}

impl PendingPhoto<'_> {
    fn finish(self, report: &mut Report, stop: &AtomicBool) {
        let result = self
            .worker
            .join()
            .unwrap_or_else(|_| Err(io::Error::other("JPEG worker panicked")))
            .and_then(|file| report.publish(file, &self.target, stop));
        if let Err(error) = result {
            report.errors.push((self.source, error.to_string()));
        }
    }
}

impl Report {
    // Publish only on the coordinator, in queue order for concurrently edited photos.
    fn publish(&mut self, staged: TempPath, target: &Path, stop: &AtomicBool) -> io::Result<()> {
        if stop.load(Ordering::Relaxed) {
            return Ok(());
        }
        match staged.persist_noclobber(target) {
            Ok(()) => self.written += 1,
            Err(e) if e.error.kind() == io::ErrorKind::AlreadyExists => self.existing += 1,
            Err(e) => return Err(e.error),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn listed_directories_cannot_add_unlisted_media() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("camera.jpg");
        let dest = dir.path().join("share");
        fs::create_dir(&folder).unwrap();
        fs::create_dir(&dest).unwrap();
        image::RgbImage::new(4, 4)
            .save(folder.join("private.jpg"))
            .unwrap();
        let report = export_with_progress(
            Inputs::ListedFiles(&[folder]),
            &dest,
            Default::default(),
            Picture::Unchanged,
            None,
            &AtomicBool::new(false),
            |_, _| {},
        )
        .unwrap();
        assert_eq!((report.written, report.errors.len()), (0, 1));
    }

    #[test]
    fn edited_photos_publish_successes_only_and_discard_pending_copies_on_cancel() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("src");
        let dst = tmp.path().join("out");
        fs::create_dir(&src).unwrap();
        fs::create_dir(&dst).unwrap();
        let good = src.join("a.jpg");
        image::RgbImage::new(16, 16).save(&good).unwrap();
        let bad = src.join("b.jpg");
        fs::write(&bad, b"broken").unwrap();
        let inputs = [good.clone(), bad.clone(), src.join("c.jpg")];
        fs::copy(&good, &inputs[2]).unwrap();
        let run = |cancel| {
            let stop = AtomicBool::new(false);
            export_with_progress(
                Inputs::ListedFiles(&inputs),
                &dst,
                Default::default(),
                Picture::Crop {
                    top: 0,
                    bottom: 2500,
                },
                None,
                &stop,
                |path, _| {
                    if cancel && path == bad {
                        stop.store(true, Ordering::Relaxed);
                    }
                },
            )
            .unwrap()
        };
        let cancelled = run(true);
        assert!(cancelled.cancelled);
        assert_eq!(fs::read_dir(&dst).unwrap().count(), cancelled.written);
        let report = run(false);
        assert_eq!(report.written + report.existing, 2);
        assert_eq!(report.errors.len(), 1);
        assert_eq!(report.errors[0].0, bad);
        assert_eq!(
            image::image_dimensions(dst.join("a.jpg")).unwrap(),
            (16, 12)
        );
        assert_eq!(fs::read_dir(dst).unwrap().count(), 2);
    }

    #[test]
    fn duplicate_names_from_different_cameras_are_stable_on_retry() {
        let tmp = tempfile::tempdir().unwrap();
        let dst = tmp.path().join("share");
        fs::create_dir(&dst).unwrap();
        let mut sources = Vec::new();
        for (folder, width) in [("B", 12), ("A", 8)] {
            let dir = tmp.path().join(folder);
            fs::create_dir(&dir).unwrap();
            let path = dir.join("frame.jpg");
            image::RgbImage::new(width, 4).save(&path).unwrap();
            sources.push(path);
        }
        let run = |paths: &[PathBuf]| {
            export(
                paths,
                &dst,
                Default::default(),
                Picture::Unchanged,
                None,
                &AtomicBool::new(false),
            )
            .unwrap()
        };
        assert_eq!(run(&sources).written, 2);
        assert_eq!(
            image::image_dimensions(dst.join("frame.jpg")).unwrap(),
            (8, 4)
        );
        assert_eq!(
            image::image_dimensions(dst.join("frame (2).jpg")).unwrap(),
            (12, 4)
        );
        sources.reverse();
        assert_eq!(run(&sources).existing, 2);
    }

    #[test]
    fn export_skips_collisions_and_continues_after_bad_input() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("camera");
        let dst = tmp.path().join("share");
        fs::create_dir_all(src.join("site")).unwrap();
        fs::create_dir(&dst).unwrap();
        fs::write(src.join("site/a.jpg"), b"bad jpeg").unwrap();
        fs::write(src.join("b.jpg"), b"source").unwrap();
        fs::write(dst.join("b.jpg"), b"existing").unwrap();
        let stop = AtomicBool::new(false);
        assert!(
            export(
                std::slice::from_ref(&src),
                &src.join("site"),
                Default::default(),
                Picture::Unchanged,
                None,
                &stop
            )
            .is_err()
        );
        let report = export(
            &[src],
            &dst,
            Default::default(),
            Picture::Unchanged,
            None,
            &stop,
        )
        .unwrap();
        assert_eq!((report.existing, report.errors.len()), (1, 1));
        assert_eq!(fs::read(dst.join("b.jpg")).unwrap(), b"existing");
        assert!(!dst.join("site/a.jpg").exists());
    }
}
