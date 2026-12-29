//! Browse records (Design/spec/browse.md §2–3): one record per media file, merged from the table's rows; filters
//! on species and ratings. The species counts respect the current ratings.

use crate::table::Csv;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    pub media: PathBuf,
    pub sidecar: PathBuf,
    pub species: Vec<String>,
    pub individuals: Vec<String>,
    /// 0 is no rating.
    pub rating: u8,
    pub datetime: String,
    pub deployment: String,
    pub video: bool,
    /// The table rows of this file (a file with two species has two), for writing a chosen subset.
    pub rows: Vec<usize>,
}

pub struct Records {
    pub all: Vec<Record>,
}

/// What the filters keep; an empty set keeps everything.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Filters {
    pub species: BTreeSet<String>,
    pub ratings: BTreeSet<u8>,
}

#[derive(Default)]
pub struct Selection {
    pub species: Vec<(String, usize)>,
    pub chosen: Vec<usize>,
    pub videos: usize,
}

impl Filters {
    pub fn active(&self) -> bool {
        !self.species.is_empty() || !self.ratings.is_empty()
    }
}

impl Records {
    /// Merge the rows of each file: species and individuals collected, rating and time from the first row that has
    /// them (Serval keeps them equal across a file's rows). `level` is the deployment's path level.
    pub fn from_csv(csv: &Csv, level: Option<usize>) -> Records {
        let (path, species, individual, rating, datetime) = (
            csv.column("path"),
            csv.column("species"),
            csv.column("individual"),
            csv.column("rating"),
            csv.column("datetime")
                .or_else(|| csv.column("datetime_original")),
        );
        let mut by_path: BTreeMap<&str, usize> = BTreeMap::new();
        let mut all: Vec<Record> = Vec::new();
        for (row_index, row) in csv.readable_rows() {
            let file = csv.cell(row, path);
            if file.is_empty() {
                continue;
            }
            let i = *by_path.entry(file).or_insert_with(|| {
                let given = PathBuf::from(file);
                let is_xmp = given
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("xmp"));
                let media = if is_xmp {
                    given.with_extension("")
                } else {
                    given.clone()
                };
                let sidecar = if is_xmp {
                    given
                } else {
                    media.with_added_extension("xmp")
                };
                let video = media.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                    matches!(e.to_ascii_lowercase().as_str(), "mp4" | "mov" | "avi")
                });
                let deployment = level
                    .and_then(|l| file.split(['/', '\\']).nth(l))
                    .unwrap_or("")
                    .to_string();
                all.push(Record {
                    media,
                    sidecar,
                    species: Vec::new(),
                    individuals: Vec::new(),
                    rating: 0,
                    datetime: String::new(),
                    deployment,
                    video,
                    rows: Vec::new(),
                });
                all.len() - 1
            });
            let record = &mut all[i];
            record.rows.push(row_index);
            let add = |list: &mut Vec<String>, value: &str| {
                if !value.is_empty() && !list.iter().any(|v| v == value) {
                    list.push(value.to_string());
                }
            };
            add(&mut record.species, csv.cell(row, species));
            add(&mut record.individuals, csv.cell(row, individual));
            if record.rating == 0 {
                record.rating = csv
                    .cell(row, rating)
                    .parse::<f64>()
                    .map(|r| r.clamp(0.0, 5.0).round() as u8)
                    .unwrap_or(0);
            }
            if record.datetime.is_empty() {
                record.datetime = csv.cell(row, datetime).to_string();
            }
        }
        all.sort_by(|a, b| {
            a.datetime
                .cmp(&b.datetime)
                .then_with(|| a.media.cmp(&b.media))
        });
        Records { all }
    }

    pub fn dates(&self) -> Option<(String, String)> {
        // Records are sorted. A non-ISO date cannot safely be truncated at a byte offset.
        let mut dates = self.all.iter().filter_map(|record| {
            let date = record.datetime.get(..10)?;
            chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d").ok()?;
            Some(date)
        });
        let first = dates.next()?;
        Some((
            first.to_owned(),
            dates.next_back().unwrap_or(first).to_owned(),
        ))
    }

    pub fn select(&self, filters: &Filters) -> Selection {
        let mut counts = BTreeMap::<&str, usize>::new();
        let mut selection = Selection::default();
        for (index, record) in self.all.iter().enumerate() {
            if !filters.ratings.is_empty() && !filters.ratings.contains(&record.rating) {
                continue;
            }
            for name in &record.species {
                *counts.entry(name).or_default() += 1;
            }
            if filters.active()
                && (filters.species.is_empty()
                    || record
                        .species
                        .iter()
                        .any(|name| filters.species.contains(name)))
            {
                selection.chosen.push(index);
                selection.videos += usize::from(record.video);
            }
        }
        // A selected species stays available to uncheck when a rating excludes it.
        for name in &filters.species {
            counts.entry(name).or_default();
        }
        selection.species = counts.into_iter().map(|(s, n)| (s.to_owned(), n)).collect();
        selection
            .species
            .sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        selection
    }
}

#[cfg(test)]
mod tests {
    use super::{Filters, Records};
    use crate::table::Csv;

    #[test]
    fn rows_merge_per_file_and_counts_are_faceted() {
        let csv = Csv {
            header: ["path", "species", "individual", "rating"]
                .map(String::from)
                .to_vec(),
            rows: [
                ["/d/DQ01/a.jpg", "Snow leopard", "SL01", "5"],
                ["/d/DQ01/a.jpg", "Blue sheep", "", "5"],
                ["/d/DQ02/b.jpg", "Snow leopard", "", ""],
                ["/d/DQ02/c.jpg.xmp", "", "", "3"],
            ]
            .iter()
            .map(|r| r.map(String::from).to_vec())
            .collect(),
        };
        let records = Records::from_csv(&csv, Some(2));
        assert_eq!(records.all.len(), 3);
        let a = records
            .all
            .iter()
            .find(|r| r.media.ends_with("a.jpg"))
            .unwrap();
        assert_eq!(
            (a.species.len(), a.rating, a.deployment.as_str()),
            (2, 5, "DQ01")
        );
        assert!(
            records
                .all
                .iter()
                .any(|r| r.media.ends_with("c.jpg") && r.sidecar.ends_with("c.jpg.xmp"))
        );

        let mut filters = Filters {
            species: ["Snow leopard".to_string()].into(),
            ..Default::default()
        };
        let counts = records.select(&filters);
        assert_eq!(counts.chosen.len(), 2);
        // The species list still counts every species (its own filter is not applied to it) …
        assert!(
            counts
                .species
                .iter()
                .any(|(s, n)| s == "Blue sheep" && *n == 1)
        );
        filters.ratings.insert(3);
        let empty = records.select(&filters);
        assert!(empty.chosen.is_empty());
        assert_eq!(empty.species, [("Snow leopard".into(), 0)]);
    }
}
