use super::{check_stop, invalid};
use chrono::NaiveDateTime;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
    time::SystemTime,
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Stamp {
    pub bytes: u64,
    pub modified: SystemTime,
}
impl Stamp {
    pub fn read(path: &Path) -> io::Result<Self> {
        let meta = fs::symlink_metadata(path)?;
        if !meta.is_file() {
            return Err(invalid("Not a regular file"));
        }
        Ok(Self {
            bytes: meta.len(),
            modified: meta.modified()?,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Pair {
    pub src: PathBuf,
    pub dst: PathBuf,
    pub stamp: Stamp,
}
impl Pair {
    pub fn new(src: PathBuf, dst: PathBuf) -> io::Result<Self> {
        let stamp = Stamp::read(&src)?;
        Ok(Self { src, dst, stamp })
    }
    pub fn check(&self) -> io::Result<()> {
        if Stamp::read(&self.src)? != self.stamp {
            return Err(invalid("Source changed since inspection"));
        }
        Ok(())
    }
}

pub(super) fn exists(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

pub(super) fn backup_suffix(s: &str) -> bool {
    let Some(id) = s.strip_suffix(".backup") else {
        return false;
    };
    let id = if let Some((prefix, n)) = id.rsplit_once('_')
        && prefix.contains('_')
    {
        if n.is_empty() || n.starts_with('0') || !n.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
        prefix
    } else {
        id
    };
    let date = if let Some((date, ns)) = id.split_once('-') {
        if ns.len() != 9 || !ns.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
        date
    } else {
        id
    };
    date.len() == 15
        && date.as_bytes().get(8) == Some(&b'_')
        && date
            .bytes()
            .enumerate()
            .all(|(i, b)| i == 8 || b.is_ascii_digit())
        && NaiveDateTime::parse_from_str(date, "%Y%m%d_%H%M%S").is_ok()
}

// Index each directory once. Reserve case-folded MP4 names even on a
// case-sensitive source, since the destination may be a removable Windows disk.
#[derive(Default)]
pub(super) struct Directory {
    names: BTreeMap<String, Vec<String>>,
}
impl Directory {
    pub fn read(dir: &Path) -> io::Result<Self> {
        let mut index = Self::default();
        for entry in fs::read_dir(dir)? {
            index.insert(&entry?)?;
        }
        Ok(index)
    }
    fn insert(&mut self, entry: &fs::DirEntry) -> io::Result<()> {
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| invalid(format!("Non-Unicode name: {}", entry.path().display())))?;
        self.names
            .entry(name.to_lowercase())
            .or_default()
            .push(name);
        Ok(())
    }
    fn companions<'a>(&'a self, name: &str) -> impl Iterator<Item = &'a String> {
        let prefix = format!("{}.xmp", name.to_lowercase());
        self.names
            .range(prefix.clone()..)
            .take_while(move |(n, _)| n.starts_with(&prefix))
            .flat_map(|(_, names)| names)
    }
    pub fn group(&self, src: &Path, dst: &Path, replace: bool) -> io::Result<Vec<Pair>> {
        let mut pairs = vec![Pair::new(src.to_owned(), dst.to_owned())?];
        let name = src
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| invalid("Invalid name"))?;
        let mut sidecar = false;
        let mut destinations = BTreeSet::new();
        for other in self.companions(name) {
            if !destinations.insert(other.to_lowercase()) {
                return Err(invalid("Conflicting XMP filenames"));
            }
            let suffix = other
                .strip_prefix(name)
                .ok_or_else(|| invalid("Ambiguous XMP filename case"))?;
            let rest = suffix
                .strip_prefix(".xmp")
                .or_else(|| suffix.strip_prefix(".XMP"))
                .ok_or_else(|| invalid("Unknown XMP spelling"))?;
            if rest.is_empty() {
                if sidecar {
                    return Err(invalid("Both .xmp and .XMP exist"));
                }
                sidecar = true;
            } else if !replace {
                continue;
            } else if !rest.strip_prefix('.').is_some_and(backup_suffix) {
                return Err(invalid("Unrecognized XMP backup"));
            }
            let mut target = dst.as_os_str().to_owned();
            target.push(suffix);
            pairs.push(Pair::new(src.with_file_name(other), target.into())?);
        }
        Ok(pairs)
    }
}

pub(super) fn scan(
    root: &Path,
    output: &Path,
    replace: bool,
    stop: &AtomicBool,
    mut visit: impl FnMut(PathBuf, io::Result<Vec<Pair>>) -> io::Result<()>,
) -> io::Result<()> {
    let mut dirs = vec![root.to_owned()];
    while let Some(dir) = dirs.pop() {
        check_stop(stop)?;
        let out = output.join(dir.strip_prefix(root).map_err(invalid)?);
        let mut input = Directory::default();
        let existing = if replace {
            None
        } else if exists(&out)? {
            if out.canonicalize()? != out {
                return Err(invalid("Linked destination directory"));
            }
            Some(Directory::read(&out)?)
        } else {
            Some(Directory::default())
        };
        let mut videos = Vec::new();
        let mut reserved = BTreeSet::new();
        let mut duplicates = BTreeSet::new();
        for entry in fs::read_dir(&dir)? {
            check_stop(stop)?;
            let entry = entry?;
            input.insert(&entry)?;
            let path = entry.path();
            let ty = entry.file_type()?;
            if ty.is_dir() && !ty.is_symlink() {
                #[cfg(windows)]
                if path.canonicalize()? != path {
                    continue;
                }
                dirs.push(path);
            } else if path.extension().is_some_and(|ext| {
                ext.eq_ignore_ascii_case("avi") || ext.eq_ignore_ascii_case("mov")
            }) {
                let dst = out.join(entry.file_name()).with_extension("mp4");
                let key = dst.file_name().unwrap().to_string_lossy().to_lowercase();
                if !reserved.insert(key.clone()) {
                    duplicates.insert(key.clone());
                }
                videos.push((path, dst, key));
            }
        }
        let dest = existing.as_ref().unwrap_or(&input);
        videos.sort();
        for (src, dst, key) in videos {
            check_stop(stop)?;
            let group = if duplicates.contains(&key)
                || dest.names.contains_key(&key)
                || dest.companions(&key).next().is_some()
            {
                Err(invalid("Conflicting MP4 or XMP destination"))
            } else {
                input.group(&src, &dst, replace)
            };
            visit(src, group)?;
        }
    }
    Ok(())
}

#[cfg(unix)]
pub(super) fn sync_dir(path: &Path) -> io::Result<()> {
    fs::File::open(path)?.sync_all()
}
#[cfg(not(unix))]
pub(super) fn sync_dir(_: &Path) -> io::Result<()> {
    Ok(())
}

#[cfg(unix)]
pub fn available(path: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut info = std::mem::MaybeUninit::uninit();
    // SAFETY: the path is NUL terminated and statvfs initializes info on success.
    let info = unsafe {
        if libc::statvfs(path.as_ptr(), info.as_mut_ptr()) != 0 {
            return None;
        }
        info.assume_init()
    };
    u64::try_from(u128::from(info.f_bavail) * u128::from(info.f_frsize)).ok()
}
#[cfg(windows)]
pub fn available(path: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let wide: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut bytes = 0;
    // SAFETY: wide remains live and the optional totals can be null.
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut bytes,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    (ok != 0).then_some(bytes)
}
