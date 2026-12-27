//! A single in-flight group per source tree. The journal lives in the user's
//! config folder, never on the input disk. A matching name alone proves nothing.
use super::{
    check_stop,
    files::{Pair, Stamp, exists, sync_dir},
    invalid,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};
use tempfile::NamedTempFile;

fn digest(path: &Path, stop: &AtomicBool) -> io::Result<[u8; 32]> {
    let mut hash = Sha256::new();
    let mut file = File::open(path)?;
    let mut buf = vec![0; 256 * 1024];
    loop {
        check_stop(stop)?;
        let n = file.read(&mut buf)?;
        if n == 0 {
            return Ok(hash.finalize().into());
        }
        hash.update(&buf[..n]);
    }
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Receipt {
    pub pairs: Vec<Pair>,
    originals: Vec<[u8; 32]>,
    result: [u8; 32],
}

pub(super) fn journal_path(base: &Path, root: &Path) -> PathBuf {
    let key = Sha256::digest(root.as_os_str().as_encoded_bytes());
    base.join(format!("{key:x}.json"))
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
        || pairs.len() != receipt.originals.len()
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

pub(super) fn hashes(pairs: &[Pair], stop: &AtomicBool) -> io::Result<Vec<[u8; 32]>> {
    pairs
        .iter()
        .map(|p| {
            p.check()?;
            digest(&p.src, stop)
        })
        .collect()
}

pub(super) fn prepare_sidecar(pair: &Pair) -> io::Result<NamedTempFile> {
    pair.check()?;
    let mut file = NamedTempFile::new_in(pair.dst.parent().unwrap())?;
    io::copy(&mut File::open(&pair.src)?, &mut file)?;
    file.as_file().set_modified(pair.stamp.modified)?;
    Ok(file)
}

impl Receipt {
    pub fn save(
        pairs: &[Pair],
        originals: Vec<[u8; 32]>,
        video: &Path,
        journal: &Path,
        stop: &AtomicBool,
    ) -> io::Result<Self> {
        let receipt = Self {
            pairs: pairs.to_vec(),
            originals,
            result: digest(video, stop)?,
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

    pub fn finish(&self, journal: &Path, stop: &AtomicBool) -> io::Result<u64> {
        let video = &self.pairs[0];
        let dir = video.src.parent().unwrap();
        if dir.canonicalize()? != dir {
            return Err(invalid("Source directory changed"));
        }
        let cleaning = !exists(&video.src)?;
        let mut stamps = Vec::new();
        for (i, (p, hash)) in self.pairs.iter().zip(&self.originals).enumerate() {
            check_stop(stop)?;
            if !cleaning || exists(&p.src)? {
                p.check()?;
                if digest(&p.src, stop)? != *hash {
                    return Err(invalid("Original changed after conversion"));
                }
            }
            if i != 0 && !exists(&p.dst)? {
                if cleaning {
                    return Err(invalid("Missing migrated XMP during cleanup"));
                }
                let sidecar = prepare_sidecar(p)?;
                sidecar.as_file().sync_all()?;
                sidecar.persist_noclobber(&p.dst)?;
            }
            let stamp = Stamp::read(&p.dst)?;
            let expected = if i == 0 { self.result } else { *hash };
            if digest(&p.dst, stop)? != expected {
                return Err(invalid("Published file changed. Originals kept"));
            }
            stamps.push(stamp);
        }
        sync_dir(dir)?;
        for (p, stamp) in self.pairs.iter().zip(&stamps) {
            if Stamp::read(&p.dst)? != *stamp {
                return Err(invalid("Published file changed"));
            }
            if !cleaning || exists(&p.src)? {
                p.check()?;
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
        Ok(stamps[0].bytes)
    }
}
