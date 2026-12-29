//! A single in-flight group per source tree. The journal lives in the user's
//! config folder, never on the input disk. A matching name alone proves nothing.
use super::{
    Profile, Tools, check_stop,
    files::{Pair, Stamp, exists, sync_dir},
    invalid,
};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};
use tempfile::NamedTempFile;

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Receipt {
    pub pairs: Vec<Pair>,
    result: Stamp,
}

pub(super) fn journal_path(base: &Path, root: &Path) -> PathBuf {
    // FNV-1a is only a stable lookup key. load() checks the recorded paths.
    let mut key = 0x6c62272e07bb014262b821756295c58d_u128;
    for &byte in root.as_os_str().as_encoded_bytes() {
        key ^= u128::from(byte);
        key = key.wrapping_mul(0x0000000001000000000000000000013b);
    }
    base.join(format!("{key:032x}.json"))
}

// Even locally stored recovery data may be stale or edited. Only allow the
// original camera filename plus a recognized sidecar or backup suffix.
fn associated(video: &Pair, pair: &Pair) -> bool {
    let suffix = |base: &Path, path: &Path| -> Option<String> {
        Some(
            path.file_name()?
                .to_str()?
                .strip_prefix(base.file_name()?.to_str()?)?
                .to_owned(),
        )
    };
    let Some(ext) = suffix(&video.src, &pair.src) else {
        return false;
    };
    suffix(&video.dst, &pair.dst).as_ref() == Some(&ext)
        && ext
            .strip_prefix(".xmp")
            .or_else(|| ext.strip_prefix(".XMP"))
            .is_some_and(|rest| {
                rest.is_empty()
                    || rest
                        .strip_prefix('.')
                        .is_some_and(super::files::backup_suffix)
            })
}

pub(super) fn load(path: &Path, root: &Path) -> io::Result<Option<Receipt>> {
    if !exists(path)? {
        return Ok(None);
    }
    let receipt: Receipt = serde_json::from_reader(File::open(path)?)?;
    let pairs = &receipt.pairs;
    if pairs.is_empty()
        || !pairs[0].src.starts_with(root)
        || !pairs[0]
            .src
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("avi") || s.eq_ignore_ascii_case("mov"))
        || pairs[0]
            .src
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
        || pairs[1..].iter().any(|p| !associated(&pairs[0], p))
        || pairs[0].dst != pairs[0].src.with_extension("mp4")
        || pairs.iter().any(|p| {
            p.src.parent() != pairs[0].src.parent() || p.dst.parent() != pairs[0].src.parent()
        })
    {
        return Err(invalid("Invalid recovery record"));
    }
    if !exists(&pairs[0].dst)? {
        // A crash between journal creation and the first publish left no
        // completed MP4. A normal new inspection can plan the intact group.
        for pair in pairs {
            pair.check()?;
        }
        return Ok(None);
    }
    Ok(Some(receipt))
}

pub(super) fn prepare_sidecar(pair: &Pair) -> io::Result<NamedTempFile> {
    pair.check()?;
    let mut file = NamedTempFile::new_in(pair.dst.parent().unwrap())?;
    io::copy(&mut File::open(&pair.src)?, &mut file)?;
    file.as_file().set_modified(pair.stamp.modified)?;
    Ok(file)
}

impl Receipt {
    pub fn save(pairs: &[Pair], video: &Path, journal: &Path) -> io::Result<Self> {
        let receipt = Self {
            pairs: pairs.to_vec(),
            result: Stamp::read(video)?,
        };
        let parent = journal.parent().unwrap();
        let mut file = NamedTempFile::new_in(parent)?;
        serde_json::to_writer(&mut file, &receipt)?;
        file.flush()?;
        file.as_file().sync_all()?;
        file.persist(journal)?;
        sync_dir(parent)?;
        Ok(receipt)
    }

    fn check_video(&self) -> io::Result<()> {
        if Stamp::read(&self.pairs[0].dst)? != self.result {
            return Err(invalid("Published MP4 changed. Originals kept"));
        }
        Ok(())
    }

    pub fn finish(
        &self,
        journal: &Path,
        stop: &AtomicBool,
        probe_on_resume: Option<&Tools>,
    ) -> io::Result<u64> {
        let video = &self.pairs[0];
        let dir = video.src.parent().unwrap();
        if dir.canonicalize()? != dir {
            return Err(invalid("Source directory changed"));
        }
        let cleaning = !exists(&video.src)?;
        check_stop(stop)?;
        if !cleaning {
            video.check()?;
        }
        self.check_video()?;
        if let Some(tools) = probe_on_resume {
            Profile::read(tools, &video.dst, stop)?;
        }

        for pair in &self.pairs[1..] {
            check_stop(stop)?;
            if !exists(&pair.dst)? {
                if cleaning {
                    return Err(invalid("Missing migrated XMP during cleanup"));
                }
                let sidecar = prepare_sidecar(pair)?;
                sidecar.as_file().sync_all()?;
                sidecar.persist_noclobber(&pair.dst)?;
            }
        }
        sync_dir(dir)?;
        // Check the complete group before deleting its first member. Sidecars
        // and backups retain the original byte count and modification time.
        self.check_video()?;
        for pair in &self.pairs[1..] {
            if !cleaning || exists(&pair.src)? {
                pair.check()?;
            }
            if Stamp::read(&pair.dst)? != pair.stamp {
                return Err(invalid("Published XMP changed. Originals kept"));
            }
        }
        for base in [&video.src, &video.dst] {
            for ext in ["xmp", "XMP"] {
                let path = base.with_added_extension(ext);
                if !exists(&path)? {
                    continue;
                }
                let known = self.pairs[1..].iter().any(|pair| {
                    let expected = if base == &video.src {
                        &pair.src
                    } else {
                        &pair.dst
                    };
                    if expected == &path {
                        return true;
                    }
                    // Only the alternate spelling can alias a planned sidecar.
                    if !expected.as_os_str().eq_ignore_ascii_case(path.as_os_str()) {
                        return false;
                    }
                    matches!((expected.canonicalize(), path.canonicalize()), (Ok(a), Ok(b)) if a == b)
                });
                if !known {
                    return Err(invalid("Unexpected sidecar. Review before cleanup"));
                }
            }
        }
        // Cancellation before this point retains the source. Once cleanup
        // starts, finish this group or leave the receipt for the next review.
        check_stop(stop)?;
        for p in &self.pairs {
            if !cleaning || exists(&p.src)? {
                p.check()?;
                fs::remove_file(&p.src)?;
            }
        }
        sync_dir(dir)?;
        fs::remove_file(journal)?;
        sync_dir(journal.parent().unwrap())?;
        Ok(self.result.bytes)
    }
}
