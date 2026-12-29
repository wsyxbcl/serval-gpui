//! CSV readers for the capture, extraction, redaction and browsing previews.

use crate::i18n::t;
use serval_core::deployment::{self, Candidates, Level};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

/// Tags Serval leaves out of capture analysis unless `--no-exclude` is given.
pub const DEFAULT_EXCLUDED: &[&str] = &["Blank", "Useless data", "Unidentified", "Unknown", "Blur"];

/// One record: where it is (media or sidecar path), when, and what.
#[derive(Clone, Debug)]
pub struct Record {
    pub path: String,
    /// Seconds since 1970-01-01, local time as written in the table.
    pub time: Option<i64>,
    pub event_id: String,
    pub species: String,
    pub individual: String,
    pub rating: String,
}

#[derive(Clone, Debug, Default)]
pub struct TagTable {
    pub records: Vec<Record>,
    pub has_events: bool,
    pub relative_paths: bool,
    pub level: Option<usize>,
    pub deployments: usize,
    pub dates: Option<(i64, i64)>,
    pub species: HashSet<String>,
}

fn header_index(headers: &csv::StringRecord, name: &str) -> Option<usize> {
    // csv-core consumes a file BOM. A marker inside a quoted header is field data.
    headers
        .iter()
        .position(|h| h.trim_start_matches('\u{feff}') == name)
}

pub fn list_path_column(headers: &csv::StringRecord) -> Result<usize, String> {
    let mut seen = HashSet::new();
    for name in headers {
        if !seen.insert(name.trim_start_matches('\u{feff}')) {
            return Err(format!(
                "{}: {name}",
                t("清单列名重复", "Duplicate list column")
            ));
        }
    }
    header_index(headers, "path")
        .ok_or_else(|| t("清单缺少 path 列", "The list needs a path column").into())
}

pub fn list_path(record: &csv::StringRecord, column: usize, row: usize) -> Result<&str, String> {
    let file = record.get(column).unwrap_or_default();
    if file.trim().is_empty() {
        return Err(format!(
            "{} {row}",
            t("path 为空，行号", "Empty path at row")
        ));
    }
    Ok(file)
}

#[derive(Debug)]
pub struct RedactionList {
    // Keep the GPS matches first so changing scope never copies or rescans a large table.
    pub files: Vec<PathBuf>,
    pub gps_count: Option<usize>,
    pub failed: usize,
    pub unsupported: usize,
}

impl RedactionList {
    pub fn read(path: &Path) -> Result<Self, String> {
        let base = path.parent().unwrap_or(Path::new("."));
        let mut reader = csv::Reader::from_path(path).map_err(read_error)?;
        let headers = reader.headers().map_err(read_error)?;
        let column = list_path_column(headers)?;
        let status = header_index(headers, "read_status");
        let gps = header_index(headers, "latitude").zip(header_index(headers, "longitude"));
        let mut paths = BTreeMap::new();
        let mut failed = 0;
        let mut unsupported = 0;
        for (index, row) in reader.records().enumerate() {
            let row = row.map_err(read_error)?;
            if status.and_then(|i| row.get(i)) == Some("failed") {
                failed += 1;
                continue;
            }
            let file = base.join(list_path(&row, column, index + 2)?);
            if !maze_serval_gpui::redaction::export::supported(&file) {
                unsupported += 1;
                continue;
            }
            let has_gps = gps.is_some_and(|(lat, lon)| {
                let number = |i| row.get(i)?.trim().parse::<f64>().ok();
                let (Some(latitude), Some(longitude)) = (number(lat), number(lon)) else {
                    return false;
                };
                latitude.abs() <= 90.0
                    && longitude.abs() <= 180.0
                    && (latitude != 0.0 || longitude != 0.0)
            });
            *paths.entry(file).or_insert(false) |= has_gps;
        }
        let mut files = Vec::with_capacity(paths.len());
        let mut others = Vec::new();
        for (path, has_gps) in paths {
            if has_gps {
                files.push(path);
            } else {
                others.push(path);
            }
        }
        let gps_count = gps.map(|_| files.len());
        files.append(&mut others);
        Ok(Self {
            files,
            gps_count,
            failed,
            unsupported,
        })
    }

    pub fn selected(&self, gps_only: bool) -> &[PathBuf] {
        if gps_only {
            &self.files[..self.gps_count.unwrap_or(0)]
        } else {
            &self.files
        }
    }
}

impl TagTable {
    pub fn read(path: &Path) -> Result<TagTable, String> {
        let mut reader = csv::ReaderBuilder::new()
            .flexible(true)
            .from_path(path)
            .map_err(read_error)?;
        let headers = reader.headers().map_err(read_error)?;
        let column = |name: &str| header_index(headers, name);
        let read_status = column("read_status");
        let event_id = column("event_id");
        let rating = column("rating");
        // Extraction needs a file path. A Camtrap DP deploymentID cannot locate a file.
        let time = column("datetime").or_else(|| column("datetime_original"));
        let species = column("species");
        let individual = column("individual");
        let Some(path) = column("path") else {
            return Err("no path column".to_string());
        };
        let mut records = Vec::new();
        for row in reader.records() {
            let row = row.map_err(read_error)?;
            if read_status.and_then(|i| row.get(i)) == Some("failed") {
                continue;
            }
            let cell =
                |i: Option<usize>| i.and_then(|i| row.get(i)).unwrap_or("").trim().to_string();
            records.push(Record {
                path: cell(Some(path)),
                time: parse_time(&cell(time)),
                event_id: cell(event_id),
                species: cell(species),
                individual: cell(individual),
                rating: cell(rating),
            });
        }
        Ok(Self::new(records, event_id.is_some()))
    }

    // Compute table-wide facts once on the CSV worker, never while drawing a frame.
    pub fn new(records: Vec<Record>, has_events: bool) -> Self {
        // Files in the same folder contribute identical level names. Split one path per folder.
        let mut parents = HashSet::new();
        let sample: Vec<_> = records
            .iter()
            .filter(|r| parents.insert(r.path.rsplit_once(['/', '\\']).map(|(parent, _)| parent)))
            .collect();
        let level = detect_level(sample.iter().map(|r| r.path.as_str()));
        let deployments = level.map_or(0, |level| {
            sample
                .iter()
                .filter_map(|r| r.path.split(['/', '\\']).nth(level))
                .collect::<HashSet<_>>()
                .len()
        });
        let times = records.iter().filter_map(|r| r.time);
        let dates = times.clone().min().zip(times.max());
        let mut names = HashSet::new();
        let mut relative_paths = false;
        for row in &records {
            relative_paths =
                relative_paths || (!row.path.is_empty() && Path::new(&row.path).is_relative());
            if !row.species.is_empty() && !names.contains(&row.species) {
                names.insert(row.species.clone());
            }
        }
        Self {
            records,
            has_events,
            relative_paths,
            level,
            dates,
            species: names,
            deployments,
        }
    }

    pub fn sample_path(&self) -> Option<&str> {
        self.records.first().map(|r| r.path.as_str())
    }

    pub fn deployment<'a>(&self, record: &'a Record) -> Option<&'a str> {
        let (parent, _) = record.path.rsplit_once(['/', '\\'])?;
        parent.split(['/', '\\']).nth(self.level?)
    }
}

/// The capture preview needs only paths and deployment counts, not all tag fields.
#[derive(Debug)]
pub struct CaptureTable {
    pub rows: usize,
    pub camtrap_dp: bool,
    pub paths: Option<PathLevels>,
    pub deployments: BTreeMap<String, usize>,
    pub skipped: usize,
}

#[derive(Debug)]
pub struct PathLevels {
    pub candidates: Candidates,
    pub selected: Option<usize>,
    pub sample: String,
    pub mixed_depths: bool,
    paths: Vec<(String, usize)>,
}

impl PathLevels {
    pub fn level(&self) -> Option<&Level> {
        self.candidates
            .levels
            .iter()
            .find(|level| Some(level.index) == self.selected)
    }
}

// Keep the first example per parent in input order, weighted by the original row count.
#[derive(Default)]
struct Parents {
    indices: std::collections::HashMap<String, usize>,
    paths: Vec<(String, usize)>,
}
impl Parents {
    fn add(&mut self, path: &str) {
        let parent = path.rsplit_once(['/', '\\']).map_or("", |(dir, _)| dir);
        if let Some(&i) = self.indices.get(parent) {
            self.paths[i].1 += 1;
        } else {
            self.indices.insert(parent.to_owned(), self.paths.len());
            self.paths.push((path.to_owned(), 1));
        }
    }
}

impl CaptureTable {
    pub fn read(path: &Path) -> Result<Self, String> {
        let mut reader = csv::ReaderBuilder::new()
            .flexible(true)
            .from_path(path)
            .map_err(read_error)?;
        let headers = reader.headers().map_err(read_error)?;
        let column = |name: &str| header_index(headers, name);
        let path = column("path");
        let id = column("deploymentID");
        let camtrap_dp = id.is_some() && column("eventStart").is_some();
        if !camtrap_dp && path.is_none() {
            return Err("no path column".into());
        }
        let status = column("read_status");
        let mut paths = Parents::default();
        let mut deployments = BTreeMap::new();
        let mut rows = 0;
        let mut row = csv::StringRecord::new();
        while reader.read_record(&mut row).map_err(read_error)? {
            if !camtrap_dp && status.and_then(|i| row.get(i)) == Some("failed") {
                continue;
            }
            rows += 1;
            // IDs are opaque. Only trim to check for blanks.
            if let Some(value) = id.and_then(|i| row.get(i)).filter(|s| !s.trim().is_empty()) {
                if !camtrap_dp || !matches!(value, "NA" | "NaN" | "nan") {
                    *deployments.entry(value.to_owned()).or_default() += 1;
                }
            } else if !camtrap_dp
                && deployments.is_empty()
                && let Some(value) = path.and_then(|i| row.get(i)).filter(|s| !s.is_empty())
            {
                paths.add(value);
            }
        }
        // An empty deploymentID column falls back to paths. Once any ID is
        // supplied, Serval skips missing IDs instead of mixing the two sources.
        if !camtrap_dp && deployments.is_empty() {
            return Ok(Self::from_parents(paths.paths, rows));
        }
        Ok(Self {
            rows,
            camtrap_dp,
            paths: None,
            skipped: rows - deployments.values().sum::<usize>(),
            deployments,
        })
    }

    pub fn from_paths(paths: Vec<String>, rows: usize) -> Self {
        let mut parents = Parents::default();
        for path in paths {
            parents.add(&path);
        }
        Self::from_parents(parents.paths, rows)
    }

    fn from_parents(paths: Vec<(String, usize)>, rows: usize) -> Self {
        let candidates = deployment::analyze(paths.iter().map(|(path, _)| path));
        // The picker must expose every selectable level even if the first row is shallow.
        let depth = |path: &String| path.matches(['/', '\\']).count().saturating_sub(1);
        let max_depth = candidates.levels.len();
        let sample = paths
            .iter()
            .map(|(path, _)| path)
            .find(|path| depth(path) == max_depth)
            .cloned()
            .unwrap_or_default();
        let mixed_depths =
            candidates.suggested.is_none() && paths.iter().any(|(path, _)| depth(path) < max_depth);
        let suggested = candidates.suggested;
        let mut table = Self {
            rows,
            camtrap_dp: false,
            paths: Some(PathLevels {
                paths,
                sample,
                mixed_depths,
                candidates,
                selected: None,
            }),
            deployments: BTreeMap::new(),
            skipped: 0,
        };
        if let Some(level) = suggested {
            table.select(level);
        }
        table
    }

    pub fn select(&mut self, index: usize) {
        let Some(paths) = &mut self.paths else { return };
        let Some(level) = paths
            .candidates
            .levels
            .iter()
            .find(|level| level.index == index)
        else {
            return;
        };
        paths.selected = Some(index);
        let mut counts = BTreeMap::new();
        self.skipped = self.rows;
        for (path, weight) in &paths.paths {
            if let Some(resolved) = level.resolve(path) {
                *counts.entry(resolved.label).or_default() += weight;
                self.skipped -= weight;
            }
        }
        self.deployments = counts.into_iter().map(|(s, n)| (s.to_owned(), n)).collect();
    }
}

/// `yyyy-MM-dd` of a time from [`Record::time`].
pub fn date_of(time: i64) -> String {
    let (y, m, d) = civil_from_days(time.div_euclid(86_400));
    format!("{y:04}-{m:02}-{d:02}")
}

/// Folder hint for extraction and browsing. Skip the levels every path shares, then
/// take the first diverging level, or the next one if it has more distinct names.
pub fn detect_level<'a>(paths: impl IntoIterator<Item = &'a str>) -> Option<usize> {
    let mut level_names: Vec<HashSet<&str>> = Vec::new();
    let mut depth = None;
    for path in paths {
        let components: Vec<&str> = path.split(['/', '\\']).collect();
        if components.len() < 3 {
            return None;
        }
        match depth {
            None => {
                depth = Some(components.len());
                level_names = vec![HashSet::new(); components.len() - 2];
            }
            Some(depth) if depth != components.len() => return None,
            Some(_) => {}
        }
        for (level, name) in components[1..components.len() - 1].iter().enumerate() {
            level_names[level].insert(name);
        }
    }
    let diverge = level_names.iter().position(|names| names.len() > 1)?;
    let level = if diverge + 1 < level_names.len()
        && level_names[diverge + 1].len() > level_names[diverge].len()
    {
        diverge + 1
    } else {
        diverge
    };
    Some(level + 1)
}

/// `yyyy-MM-dd HH:mm:ss` (or with `T`, optionally with seconds fractions or an offset, which are ignored).
fn parse_time(text: &str) -> Option<i64> {
    let text = text.get(..19).unwrap_or(text);
    let number = |range: std::ops::Range<usize>| text.get(range)?.parse::<i64>().ok();
    let (y, m, d) = (number(0..4)?, number(5..7)?, number(8..10)?);
    let (h, min) = (number(11..13).unwrap_or(0), number(14..16).unwrap_or(0));
    let s = number(17..19).unwrap_or(0);
    Some(days_from_civil(y, m, d) * 86_400 + h * 3600 + min * 60 + s)
}

// Howard Hinnant's civil calendar algorithms.
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + if m <= 2 { 1 } else { 0 }, m, d)
}

/// A reading error, said plainly when the table is not UTF-8 (the check below the field offers a repaired copy).
pub(crate) fn read_error(err: csv::Error) -> String {
    match err.kind() {
        csv::ErrorKind::Utf8 { .. } => {
            crate::i18n::t("表格不是 UTF-8 编码", "the table is not UTF-8").to_string()
        }
        _ => err.to_string(),
    }
}

/// A CSV as text: its header and rows (row numbers count the header as line 1, as Serval reports them).
#[derive(Clone, Debug, Default)]
pub struct Csv {
    pub header: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

impl Csv {
    pub fn read(path: &Path) -> Result<Csv, String> {
        let mut reader = csv::ReaderBuilder::new()
            .flexible(true)
            .from_path(path)
            .map_err(read_error)?;
        let header = reader
            .headers()
            .map_err(read_error)?
            .iter()
            .map(|h| h.trim_start_matches('\u{feff}').trim().to_string())
            .collect();
        let rows = reader
            .records()
            .map(|row| row.map(|r| r.iter().map(|c| c.trim().to_string()).collect()))
            .collect::<Result<_, _>>()
            .map_err(read_error)?;
        Ok(Csv { header, rows })
    }

    pub fn readable_rows(&self) -> impl Iterator<Item = (usize, &Vec<String>)> {
        let status = self.column("read_status");
        self.rows
            .iter()
            .enumerate()
            .filter(move |(_, row)| self.cell(row, status) != "failed")
    }

    pub fn column(&self, name: &str) -> Option<usize> {
        self.header.iter().position(|h| h == name)
    }

    pub fn cell<'a>(&self, row: &'a [String], column: Option<usize>) -> &'a str {
        column
            .and_then(|c| row.get(c))
            .map(String::as_str)
            .unwrap_or("")
    }
}

#[cfg(test)]
mod tests {
    use super::{CaptureTable, detect_level, parse_time};

    fn preview(input: &str) -> CaptureTable {
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), input).unwrap();
        CaptureTable::read(file.path()).unwrap()
    }

    #[test]
    fn capture_keeps_repeated_camera_names_separate_across_quarters() {
        let mut table = preview(
            "\u{feff}path,deploymentID,read_status\n\
            data/Q1/A001/DCIM/a.jpg,,succeeded\n\
            data/Q1/A002/DCIM/b.jpg, ,succeeded\n\
            data/Q2/A001/DCIM/c.jpg,,succeeded\n\
            data/Q2/A002/DCIM/d.jpg,,succeeded\n\
            orphan.jpg,unused,failed\n",
        );
        assert_eq!(table.paths.as_ref().unwrap().selected, Some(2));
        assert_eq!(table.deployments.len(), 4);
        assert_eq!(table.deployments["Q1/A001"], 1);
        assert_eq!(table.deployments["Q2/A001"], 1);
        table.select(1);
        assert_eq!(table.deployments["Q1"], 2);
    }

    #[test]
    fn capture_exposes_deeper_folders_and_skips_short_rows() {
        let mut table =
            preview("\"\u{feff}path\"\norphan.jpg\ndata/Q1/A001/a.jpg\ndata/Q1/A001/b.jpg\n");
        let levels = table.paths.as_ref().unwrap();
        assert_eq!(levels.selected, None);
        assert_eq!(levels.sample, "data/Q1/A001/a.jpg");
        table.select(2);
        assert_eq!(table.skipped, 1);
        assert_eq!(table.deployments["A001"], 2);
    }

    #[test]
    fn ordinary_ids_take_precedence_without_enabling_camtrap_dp() {
        let table = preview("path,deploymentID\na.jpg, \nb.jpg,001\nc.jpg, 001 \nd.jpg,NA\n");
        assert!(!table.camtrap_dp);
        assert!(table.paths.is_none());
        assert_eq!(table.skipped, 1);
        assert_eq!(table.deployments.len(), 3);
        assert_eq!(table.deployments[" 001 "], 1);
    }

    #[test]
    fn folder_hint_for_extract_and_browse() {
        let paths = [
            "/data/2024_spring/col_a/dep01_col_a/100MEDIA/IMG_0001.JPG",
            "/data/2024_spring/col_a/dep02_col_a/100MEDIA/IMG_0001.JPG",
            "/data/2024_spring/col_b/dep03_col_b/100MEDIA/IMG_0001.JPG",
        ];
        assert_eq!(detect_level(paths), Some(4));
        assert_eq!(parse_time("1970-01-02 00:01:05"), Some(86_400 + 65));
    }
}

#[cfg(test)]
mod redaction_tests {
    use super::RedactionList;

    #[test]
    fn gps_selection_uses_valid_media_rows_and_deduplicates_labels() {
        let dir = tempfile::tempdir().unwrap();
        let csv = dir.path().join("tags.csv");
        std::fs::write(
            &csv,
            concat!(
                "\u{feff}path,latitude,longitude,read_status\n",
                "\"a,1.JPG\",,,succeeded\n",
                "\"a,1.JPG\",0,-73.25,succeeded\n",
                "b.mp4,0,0,succeeded\n",
                "c.jpeg,90,0,succeeded\n",
                "bad.jpg,3,4,failed\n",
                "d.jpg.xmp,3,4,succeeded\n",
                "e.jpg,NaN,4,\nf.jpg,4,181,\ng.jpg,91,1,\nh.jpg,1,,\n"
            ),
        )
        .unwrap();
        let list = RedactionList::read(&csv).unwrap();
        assert_eq!((list.failed, list.unsupported, list.files.len()), (1, 1, 7));
        assert_eq!(
            list.selected(true),
            [dir.path().join("a,1.JPG"), dir.path().join("c.jpeg")]
        );
        std::fs::write(&csv, "path\na.mp4\n").unwrap();
        let list = RedactionList::read(&csv).unwrap();
        assert_eq!(list.gps_count, None);
        assert!(list.selected(true).is_empty());
        assert_eq!(list.selected(false).len(), 1);
    }
}
