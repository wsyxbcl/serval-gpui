//! Read embedded-media observations from the configured Serval executable.
use std::{
    collections::BTreeMap,
    io,
    path::{Path, PathBuf},
};

pub(super) struct Row {
    pub path: PathBuf,
    pub gps: bool,
    pub failed: bool,
    pub selected: bool,
}

pub(super) fn scan(program: &Path, root: &Path) -> io::Result<Vec<Row>> {
    let temp = tempfile::tempdir()?;
    let output = crate::runner::background_command(program)
        .arg("observe")
        .arg(root)
        .arg("-o")
        .arg(temp.path())
        .output()?;
    if !output.status.success() {
        return Err(io::Error::other(
            String::from_utf8_lossy(&output.stderr).into_owned(),
        ));
    }
    let table = temp
        .path()
        .read_dir()?
        .filter_map(Result::ok)
        .find(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            name.starts_with("tags_") && name.ends_with(".csv")
        })
        .ok_or_else(|| io::Error::other("Serval did not produce a tags.csv"))?;
    let mut reader = csv::Reader::from_path(table.path())?;
    let headers = reader.headers()?;
    let col = |name| {
        headers
            .iter()
            .position(|h| h == name)
            .ok_or_else(|| io::Error::other(format!("Missing Serval column {name}")))
    };
    let (path, lat, lon, status) = (
        col("path")?,
        col("latitude")?,
        col("longitude")?,
        col("read_status")?,
    );
    let mut rows = BTreeMap::new();
    for record in reader.records() {
        let r = record?;
        let file = root.join(&r[path]);
        if !file
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|ext| matches!(ext.to_ascii_lowercase().as_str(), "jpeg" | "jpg" | "mp4"))
        {
            continue;
        }
        let valid = |field: usize, max: f64| r[field].parse::<f64>().is_ok_and(|n| n.abs() <= max);
        let row = rows.entry(file.clone()).or_insert(Row {
            path: file,
            gps: false,
            failed: false,
            selected: true,
        });
        row.failed |= &r[status] == "failed";
        row.gps |= valid(lat, 90.) && valid(lon, 180.);
    }
    Ok(rows.into_values().collect())
}
