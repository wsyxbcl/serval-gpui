//! Only the background worker walks records and checks file sizes.
use super::{Matched, Unit, file_name_part};
use crate::table::{Record, TagTable};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) struct Choice {
    pub unit: Unit,
    pub all: bool,
    pub species_folders: bool,
    pub selected: BTreeSet<String>,
    pub ratings: BTreeSet<u8>,
}

#[derive(Default)]
pub(super) struct Preview {
    pub labels: Vec<(String, usize)>,
    pub untagged: usize,
    pub matched: Matched,
    // Index into the shared table, once per copy. Avoid cloning hundreds of thousands of paths.
    pub files: Vec<usize>,
}

impl Choice {
    fn rating_matches(&self, record: &Record) -> bool {
        self.all
            || self.ratings.is_empty()
            || record
                .rating
                .parse::<f64>()
                .is_ok_and(|r| self.ratings.iter().any(|&chosen| r == f64::from(chosen)))
    }

    pub fn preview(&self, table: &TagTable, stop: &AtomicBool) -> Option<Preview> {
        let mut preview = Preview::default();
        let mut counts = HashMap::<&str, usize>::new();
        let mut events = HashSet::new();
        let mut seen = HashSet::new();
        let mut folders = HashMap::new();
        let mut deployments = HashSet::new();
        let choosing = self.all || !self.selected.is_empty() || !self.ratings.is_empty();
        let matched = &mut preview.matched;
        for (index, record) in table.records.iter().enumerate() {
            if stop.load(Ordering::Relaxed) {
                return None;
            }
            if record.path.is_empty() || !self.rating_matches(record) {
                continue;
            }
            if self.unit != Unit::Media && record.event_id.is_empty() {
                continue;
            }
            let label = if self.unit == Unit::EventIds {
                &record.event_id
            } else {
                &record.species
            };
            if !self.all {
                if label.is_empty() {
                    preview.untagged += 1;
                } else {
                    *counts.entry(label).or_default() += 1;
                }
            }
            if !choosing
                || (!self.all && !self.selected.is_empty() && !self.selected.contains(label))
            {
                continue;
            }
            if self.unit != Unit::Media {
                events.insert(record.event_id.as_str());
                continue;
            }
            matched.records += 1;
            let folder = if self.species_folders {
                // Several tags can map to the same sanitised Serval directory.
                let name = file_name_part(label);
                let name = if name.is_empty() {
                    "untagged_species".to_owned()
                } else {
                    name
                };
                if preview.files.is_empty() {
                    matched.sample_folder = name.clone();
                }
                let next = folders.len() + 1;
                *folders.entry(name).or_insert(next)
            } else {
                0
            };
            if seen.insert((folder, record.path.as_str())) {
                preview.files.push(index);
                if !self.all
                    && let Some(name) = table.deployment(record)
                {
                    deployments.insert(name);
                }
            }
        }
        if !self.all {
            for label in &self.selected {
                counts.entry(label).or_default();
            }
            preview.labels = counts.into_iter().map(|(s, n)| (s.to_owned(), n)).collect();
            preview
                .labels
                .sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        }
        // A species can select a whole event. Include its other rows, even earlier ones.
        if !events.is_empty() {
            matched.events = events.len();
            let mut seen = HashSet::new();
            for (index, record) in table.records.iter().enumerate() {
                if stop.load(Ordering::Relaxed) {
                    return None;
                }
                if record.path.is_empty() || !events.contains(record.event_id.as_str()) {
                    continue;
                }
                matched.records += 1;
                if seen.insert((&record.event_id, &record.path)) {
                    preview.files.push(index);
                }
            }
        }
        matched.files = preview.files.len();
        matched.deployments = if self.all {
            table.deployments
        } else {
            deployments.len()
        };
        if let Some(&index) = preview.files.first() {
            let first = &table.records[index];
            matched.first_event = first.event_id.clone();
            // Serval builds the prefix from all tags for this path, even those filtered out.
            let mut species = BTreeSet::new();
            let mut individuals = BTreeSet::new();
            for record in &table.records {
                if record.path == first.path {
                    if !record.species.is_empty() {
                        species.insert(record.species.as_str());
                    }
                    if !record.individual.is_empty() {
                        individuals.insert(record.individual.as_str());
                    }
                }
            }
            if species.is_empty() {
                species.insert("untagged");
            }
            let mut prefix = species.into_iter().collect::<Vec<_>>().join("+");
            if !individuals.is_empty() {
                prefix.push_str("__");
                prefix.push_str(&individuals.into_iter().collect::<Vec<_>>().join("+"));
            }
            matched.sample = Some((first.path.clone(), format!("{}__", file_name_part(&prefix))));
        }
        Some(preview)
    }
}

pub(super) fn size_of(
    table: &TagTable,
    base: &Path,
    files: &[usize],
    stop: &AtomicBool,
) -> Option<u64> {
    let mut bytes = 0;
    for &i in files {
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        let path = base.join(&table.records[i].path);
        let is_xmp = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("xmp"));
        let media = if is_xmp {
            path.with_extension("")
        } else {
            path.to_owned()
        };
        // An inaccessible drive is not a zero-byte selection.
        bytes += media.metadata().ok()?.len();
        let sidecar = if is_xmp {
            path.metadata()
        } else {
            media
                .with_added_extension("xmp")
                .metadata()
                .or_else(|_| media.with_added_extension("XMP").metadata())
        };
        bytes += sidecar.map_or(0, |m| m.len());
    }
    Some(bytes)
}
