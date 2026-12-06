//! Export JPEG sharing copies into a separate, user-selected directory.
use super::picture::{Templates, export_jpeg};
use super::video::{self, Tools};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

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

pub fn export(
    inputs: &[PathBuf],
    destination: &Path,
    metadata: super::labels::Metadata,
    templates: &Templates,
    tool_directory: Option<&Path>,
    stop: &AtomicBool,
) -> io::Result<Report> {
    export_with_progress(
        (inputs, None),
        destination,
        metadata,
        templates,
        tool_directory,
        stop,
        |_, _| {},
    )
}

pub fn export_with_progress(
    (inputs, selection_root): (&[PathBuf], Option<&Path>),
    destination: &Path,
    metadata: super::labels::Metadata,
    templates: &Templates,
    tool_directory: Option<&Path>,
    stop: &AtomicBool,
    mut progress: impl FnMut(&Path, usize),
) -> io::Result<Report> {
    let dest = destination.canonicalize()?;
    if inputs.is_empty() || !dest.is_dir() {
        return Err(io::Error::other(
            "Choose source media and an output directory",
        ));
    }
    let root = selection_root.map(Path::canonicalize).transpose()?;
    if root.as_ref().is_some_and(|r| dest.starts_with(r)) {
        return Err(io::Error::other(
            "Choose an output directory outside the source directory",
        ));
    }
    let mut pending = Vec::new();
    let mut report = Report::default();
    let mut tools = None;
    for path in inputs {
        let input = match path.canonicalize() {
            Ok(input) if input.is_dir() || jpeg(&input) || video::is_video(&input) => input,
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
        let output = if let Some(root) = &root {
            if !input.is_file() {
                return Err(io::Error::other("Selected media is no longer a file"));
            }
            dest.join(input.strip_prefix(root).map_err(io::Error::other)?)
        } else if input.is_dir() {
            dest.clone()
        } else {
            dest.join(
                input
                    .file_name()
                    .ok_or_else(|| io::Error::other("Missing file name"))?,
            )
        };
        pending.push((input, output));
    }
    while let Some((source, target)) = pending.pop() {
        if stop.load(Ordering::Relaxed) {
            report.cancelled = true;
            break;
        }
        let result = (|| -> io::Result<()> {
            let ty = fs::symlink_metadata(&source)?.file_type();
            if ty.is_dir() {
                for child in fs::read_dir(&source)? {
                    let child = child?;
                    pending.push((child.path(), target.join(child.file_name())));
                }
            } else if ty.is_file() && (jpeg(&source) || video::is_video(&source)) {
                progress(
                    &source,
                    report.written + report.existing + report.errors.len(),
                );
                let parent = target
                    .parent()
                    .ok_or_else(|| io::Error::other("Missing destination directory"))?;
                // Never follow a pre-existing directory link in the output tree.
                let mut current = dest.clone();
                for part in parent
                    .strip_prefix(&dest)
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
                    report.existing += 1;
                    return Ok(());
                }
                let picture = templates.picture_for(&source);
                let mut staged = tempfile::NamedTempFile::new_in(parent)?;
                if video::is_video(&source) {
                    let tools = tools
                        .get_or_insert_with(|| {
                            Tools::find(tool_directory).map_err(|e| e.to_string())
                        })
                        .as_ref()
                        .map_err(|e| io::Error::other(e.clone()))?;
                    video::process(
                        tools,
                        &source,
                        video::Output::File(staged.path()),
                        picture,
                        metadata,
                        stop,
                    )?;
                } else {
                    staged.write_all(&export_jpeg(&fs::read(&source)?, metadata, picture)?)?;
                }
                staged.as_file().sync_all()?;
                if stop.load(Ordering::Relaxed) {
                    report.cancelled = true;
                    return Ok(());
                }
                match staged.persist_noclobber(&target) {
                    Ok(_) => report.written += 1,
                    Err(e) if e.error.kind() == io::ErrorKind::AlreadyExists => {
                        report.existing += 1
                    }
                    Err(e) => return Err(e.error),
                }
            }
            Ok(())
        })();
        if stop.load(Ordering::Relaxed) {
            report.cancelled = true;
            break;
        }
        if let Err(e) = result {
            report.errors.push((source, e.to_string()));
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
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
                &Templates::default(),
                None,
                &stop
            )
            .is_err()
        );
        let report = export(
            &[src],
            &dst,
            Default::default(),
            &Templates::default(),
            None,
            &stop,
        )
        .unwrap();
        assert_eq!((report.existing, report.errors.len()), (1, 1));
        assert_eq!(fs::read(dst.join("b.jpg")).unwrap(), b"existing");
        assert!(!dst.join("site/a.jpg").exists());
    }
}
