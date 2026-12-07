//! An opened table authorizes a fixed set of existing sidecars. Serval receives a private
//! per-file CSV containing every submitted observation and only its editable columns.
use crate::bridge::Handoff;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Submission {
    csv: String,
    fields: BTreeMap<String, Vec<String>>,
}

#[derive(Clone, PartialEq)]
struct Stamp {
    canonical: PathBuf,
    modified: SystemTime,
    len: u64,
}

fn stamp(path: &Path) -> Option<Stamp> {
    let metadata = fs::symlink_metadata(path).ok()?;
    if !metadata.is_file() {
        return None;
    }
    Some(Stamp {
        canonical: path.canonicalize().ok()?,
        modified: metadata.modified().ok()?,
        len: metadata.len(),
    })
}

struct File {
    path: PathBuf,
    stamp: Option<Stamp>,
}

struct View {
    opened: SystemTime,
    id: String,
    files: HashMap<String, File>,
}

pub struct Writer {
    table: PathBuf,
    program: PathBuf,
    confirm: Arc<dyn Fn(String) -> bool + Send + Sync>,
    view: Mutex<Option<View>>,
}

// Serialize confirmations and writes across all windows and sessions.
static WRITING: Mutex<()> = Mutex::new(());

impl Writer {
    pub fn new(
        table: &Path,
        program: PathBuf,
        confirm: impl Fn(String) -> bool + Send + Sync + 'static,
    ) -> Self {
        Self {
            table: std::path::absolute(table).unwrap_or_else(|_| table.to_owned()),
            program,
            confirm: Arc::new(confirm),
            view: Mutex::new(None),
        }
    }
}

fn media(path: &str) -> &str {
    path.get(path.len().saturating_sub(4)..)
        .filter(|suffix| suffix.eq_ignore_ascii_case(".xmp"))
        .map_or(path, |_| &path[..path.len() - 4])
}

fn resolve(table: &Path, path: &str) -> Option<(String, PathBuf)> {
    let name = media(path);
    let ext = Path::new(name).extension()?.to_str()?.to_ascii_lowercase();
    if !matches!(
        ext.as_str(),
        "jpg"
            | "jpeg"
            | "png"
            | "tif"
            | "tiff"
            | "heic"
            | "webp"
            | "bmp"
            | "gif"
            | "mp4"
            | "m4v"
            | "mov"
            | "avi"
            | "mkv"
    ) {
        return None;
    }
    Some((name.to_owned(), table.parent()?.join(path)))
}

// Resolve only files that are submitted. Routine table loads perform no media filesystem I/O.
fn sidecar(path: &Path) -> PathBuf {
    if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("xmp"))
    {
        return path.to_owned();
    }
    [
        path.with_added_extension("xmp"),
        path.with_added_extension("XMP"),
    ]
    .into_iter()
    .find(|p| p.is_file())
    .unwrap_or_else(|| path.with_added_extension("xmp"))
}

struct Plan {
    key: String,
    fields: Vec<String>,
    csv: tempfile::TempPath,
    description: String,
}

fn plan(sub: &Submission, files: &HashMap<String, File>) -> Result<Vec<Plan>, String> {
    let mut reader = csv::ReaderBuilder::new()
        .flexible(true)
        .from_reader(sub.csv.trim_start_matches('\u{feff}').as_bytes());
    let header = reader.headers().map_err(|e| e.to_string())?.clone();
    let column = |name: &str| {
        let mut matches = header.iter().enumerate().filter(|(_, h)| h.trim() == name);
        let index = matches.next().map(|(i, _)| i);
        index
            .filter(|_| matches.next().is_none())
            .ok_or_else(|| format!("Missing or duplicate column {name}"))
    };
    let path_at = column("path")?;
    let mut rows = HashMap::<String, Vec<csv::StringRecord>>::new();
    for row in reader.records() {
        let row = row.map_err(|e| e.to_string())?;
        let key = media(row.get(path_at).unwrap_or("").trim());
        if !files.contains_key(key) || !sub.fields.contains_key(key) {
            return Err(format!("File outside this table or edit: {key}"));
        }
        rows.entry(key.to_owned()).or_default().push(row);
    }
    let mut plans = Vec::new();
    for (key, fields) in &sub.fields {
        let file = files
            .get(key)
            .ok_or_else(|| format!("File outside this table: {key}"))?;
        if fields.is_empty()
            || fields.len() > 3
            || fields.iter().collect::<HashSet<_>>().len() != fields.len()
            || fields
                .iter()
                .any(|f| !matches!(f.as_str(), "rating" | "species" | "individual"))
        {
            return Err("Invalid editable fields".into());
        }
        let indices = fields
            .iter()
            .map(|f| column(f))
            .collect::<Result<Vec<_>, _>>()?;
        let mut csv = tempfile::Builder::new()
            .suffix(".csv")
            .tempfile()
            .map_err(|e| e.to_string())?;
        let mut values = vec![Vec::<String>::new(); fields.len()];
        {
            let mut writer = csv::Writer::from_writer(csv.as_file_mut());
            writer
                .write_record(std::iter::once("path").chain(fields.iter().map(String::as_str)))
                .map_err(|e| e.to_string())?;
            let target_path = sidecar(&file.path);
            let target = target_path.to_str().ok_or("Path is not UTF-8")?;
            for row in rows.get(key).ok_or("No observation rows for file")? {
                let cells: Vec<_> = indices
                    .iter()
                    .map(|&i| row.get(i).unwrap_or("").trim())
                    .collect();
                for (list, cell) in values.iter_mut().zip(&cells) {
                    if !cell.is_empty() && !list.iter().any(|v| v == cell) {
                        list.push((*cell).into());
                    }
                }
                writer
                    .write_record(std::iter::once(target).chain(cells))
                    .map_err(|e| e.to_string())?;
            }
            writer.flush().map_err(|e| e.to_string())?;
        }
        if values.iter().any(Vec::is_empty) {
            return Err(format!(
                "{key}: Serval cannot clear a field using empty cells"
            ));
        }
        let changes: BTreeMap<_, _> = fields.iter().zip(values).collect();
        plans.push(Plan {
            key: key.clone(),
            fields: fields.clone(),
            csv: csv.into_temp_path(),
            description: format!("{}  {}", sidecar(&file.path).display(), json!(changes)),
        });
    }
    Ok(plans)
}

impl Writer {
    fn serval(&self, plan: &Plan, dry: bool) -> Result<String, String> {
        let mut cmd = crate::runner::background_command(&self.program);
        cmd.args([
            "xmp",
            "write",
            "--progress",
            "json",
            "--fields",
            &plan.fields.join(","),
        ]);
        if dry {
            cmd.arg("--dry-run");
        }
        let output = cmd
            .arg(&plan.csv)
            .current_dir(plan.csv.parent().unwrap())
            .stdin(std::process::Stdio::null())
            .output()
            .map_err(|e| e.to_string())?;
        let mut report = None;
        let mut errors = Vec::new();
        for line in String::from_utf8_lossy(&output.stderr).lines() {
            if let Ok(v) = serde_json::from_str::<Value>(line) {
                match v["serval"].as_str() {
                    Some("summary")
                        if v["failed"] == 0
                            && (v["changed"].as_u64().unwrap_or(0)
                                + v["already"].as_u64().unwrap_or(0))
                                == 1 =>
                    {
                        report = Some(v)
                    }
                    Some("error") => errors.push(v["message"].as_str().unwrap_or(line).to_string()),
                    _ => {}
                }
            }
        }
        if output.status.success()
            && errors.is_empty()
            && let Some(report) = report
        {
            return Ok(format!(
                "changed={} · already={} · removed_values={}",
                report["changed"], report["already"], report["removed_values"]
            ));
        }
        if errors.is_empty() {
            errors.push(
                String::from_utf8_lossy(&output.stderr)
                    .chars()
                    .take(1200)
                    .collect(),
            );
        }
        Err(errors.join("\n"))
    }
}

impl Handoff for Writer {
    fn open_table(&self, text: &str) -> Option<String> {
        let opened = SystemTime::now();
        let mut reader = csv::ReaderBuilder::new()
            .flexible(true)
            .from_reader(text.trim_start_matches('\u{feff}').as_bytes());
        let header = reader.headers().ok()?.clone();
        let path_at = header.iter().position(|s| s.trim() == "path")?;
        let failed: Vec<_> = header
            .iter()
            .enumerate()
            .filter_map(|(i, c)| matches!(c.trim(), "read_status" | "xmp_status").then_some(i))
            .collect();
        let mut files = HashMap::new();
        let mut blocked = HashSet::new();
        for row in reader.records() {
            let row = row.ok()?;
            let Some((key, path)) = resolve(&self.table, row.get(path_at).unwrap_or("").trim())
            else {
                continue;
            };
            if failed.iter().any(|&i| {
                row.get(i)
                    .unwrap_or("")
                    .trim()
                    .eq_ignore_ascii_case("failed")
            }) {
                blocked.insert(key);
                continue;
            }
            let file = files.entry(key.clone()).or_insert_with(|| File {
                stamp: None,
                path: path.clone(),
            });
            if file.path != path {
                // A media and an explicit sidecar row can describe the same file.
                if media(file.path.to_str()?) == media(path.to_str()?) {
                    if path
                        .extension()
                        .is_some_and(|x| x.eq_ignore_ascii_case("xmp"))
                    {
                        if file
                            .path
                            .extension()
                            .is_some_and(|x| x.eq_ignore_ascii_case("xmp"))
                        {
                            blocked.insert(key);
                        } else {
                            file.path = path;
                        }
                    }
                } else {
                    blocked.insert(key);
                }
            }
        }
        files.retain(|k, _| !blocked.contains(k));
        let mut bytes = [0; 16];
        getrandom::fill(&mut bytes).ok()?;
        let id: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        *self.view.lock().ok()? = Some(View {
            id: id.clone(),
            opened,
            files,
        });
        Some(id)
    }

    fn submit(&self, id: &str, body: &[u8], active: &dyn Fn() -> bool) -> Result<Value, String> {
        let _writing = WRITING
            .try_lock()
            .map_err(|_| "Another Waxbill preview is open")?;
        let mut guard = self.view.lock().map_err(|_| "Session closed")?;
        let view = guard
            .as_mut()
            .filter(|v| v.id == id)
            .ok_or("Table reopened; reload Caracal")?;
        let sub: Submission = serde_json::from_slice(body).map_err(|e| e.to_string())?;
        let plans = plan(&sub, &view.files)?;
        let mut results = Vec::new();
        let mut ready = Vec::new();
        let conflict = "XMP sidecar missing or changed since browsing; reopen the table and review";
        let valid = |f: &File| f.stamp.is_some() && stamp(&sidecar(&f.path)) == f.stamp;

        for p in plans {
            let f = view.files.get_mut(&p.key).unwrap();
            if f.stamp.is_none() {
                f.stamp = stamp(&sidecar(&f.path)).filter(|s| s.modified <= view.opened);
            }
            let preview = if valid(f) {
                self.serval(&p, true)
            } else {
                Err(conflict.into())
            };
            match preview {
                Ok(summary) => {
                    let detail = format!(
                        "{}\n{} xmp write --fields {} {}\n{}",
                        p.description,
                        self.program.display(),
                        p.fields.join(","),
                        p.csv.display(),
                        summary
                    );
                    ready.push((p, detail));
                }
                Err(reason) => {
                    results.push(json!({"path":p.key,"status":"retry","detail":reason}));
                }
            }
        }
        let mut cancelled = false;
        let total = ready.len();
        for (i, batch) in ready.chunks(8).enumerate() {
            if !cancelled {
                let lines = batch
                    .iter()
                    .map(|(_, detail)| detail.as_str())
                    .collect::<Vec<_>>()
                    .join("\n\n");
                let title = format!("{}–{} / {total}\n\n{lines}", i * 8 + 1, i * 8 + batch.len());
                cancelled = !active() || !(self.confirm)(title);
            }
            for (p, _) in batch {
                let f = view.files.get_mut(&p.key).unwrap();
                let result = if cancelled || !active() {
                    Err("Cancelled in Waxbill".into())
                } else if !valid(f) {
                    Err(conflict.into())
                } else {
                    self.serval(p, false)
                };
                match result {
                    Ok(detail) => {
                        f.stamp = stamp(&sidecar(&f.path));
                        results.push(json!({"path":p.key,"status":"applied","detail":detail}));
                    }
                    Err(reason) => {
                        results.push(json!({"path":p.key,"status":"retry","detail":reason}))
                    }
                }
            }
        }
        Ok(json!({"results":results}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const XML: &str = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description rdf:about="" xmlns:lr="http://ns.adobe.com/lightroom/1.0/"><lr:hierarchicalSubject><rdf:Bag><rdf:li>Species|Fox</rdf:li></rdf:Bag></lr:hierarchicalSubject></rdf:Description></rdf:RDF></x:xmpmeta>"#;

    #[test]
    #[ignore = "set SERVAL_BIN to Serval with xmp write"]
    fn native_preview_cancel_conflict_and_partial_retry() {
        let dir = tempfile::tempdir().unwrap();
        let table = dir.path().join("tags.csv");
        let first = dir.path().join("a.jpg.XMP");
        let second = dir.path().join("b.jpg.xmp");
        fs::write(&first, XML).unwrap();
        fs::write(&second, XML).unwrap();
        let text = "path,species,rating\na.jpg,Fox,\nb.jpg,Fox,\n";
        let program = PathBuf::from(std::env::var_os("SERVAL_BIN").unwrap());
        let target = second.clone();
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = calls.clone();
        let writer = Writer::new(&table, program.clone(), move |detail| {
            assert!(detail.contains("xmp write --fields rating"));
            match count.fetch_add(1, std::sync::atomic::Ordering::SeqCst) {
                0 => false,
                1 => {
                    fs::write(&target, format!("{XML}\n")).unwrap();
                    true
                }
                _ => true,
            }
        });
        fs::write(&table, text).unwrap();
        let bridge = crate::bridge::Bridge::start().unwrap();
        let base = bridge.share_session(&table, Some(Arc::new(writer)));
        let (address, token) = base
            .strip_prefix("http://")
            .unwrap()
            .split_once('/')
            .unwrap();
        let request = |method: &str, endpoint: &str, headers: &str, body: &[u8]| {
            use std::io::{Read, Write};
            let mut stream = std::net::TcpStream::connect(address).unwrap();
            write!(stream,"{method} /{token}{endpoint} HTTP/1.0\r\nHost: {address}\r\nOrigin: http://localhost:8000\r\nContent-Length: {}\r\n{headers}\r\n",body.len()).unwrap();
            stream.write_all(body).unwrap();
            let mut response = String::new();
            stream.read_to_string(&mut response).unwrap();
            let (head, body) = response.split_once("\r\n\r\n").unwrap();
            assert_eq!(&head[9..12], "200", "{response}");
            (head.to_owned(), body.to_owned())
        };
        let open = || {
            let (head, rows) = request("GET", "table", "", &[]);
            assert_eq!(rows, text);
            head.lines()
                .find_map(|line| {
                    line.split_once(": ")
                        .filter(|(k, _)| k.eq_ignore_ascii_case("X-Caracal-View"))
                        .map(|(_, v)| v.to_string())
                })
                .unwrap()
        };
        let submit = |view: &str, body: &[u8]| {
            let (_, response) = request(
                "POST",
                "apply",
                &format!("Content-Type: application/json\r\nX-Caracal-View: {view}\r\n"),
                body,
            );
            serde_json::from_str::<Value>(&response).unwrap()
        };
        let view = open();
        let body=serde_json::to_vec(&json!({"csv":"path,species,rating\na.jpg,Wolf,4\na.jpg,Hare,4\nb.jpg,Fox,5\n","fields":{"a.jpg":["rating"],"b.jpg":["rating"]}})).unwrap();
        let denied = submit(&view, &body);
        assert!(
            denied["results"]
                .as_array()
                .unwrap()
                .iter()
                .all(|v| v["status"] == "retry"),
            "{denied}"
        );
        assert_eq!(fs::read_to_string(&first).unwrap(), XML);
        let result = submit(&view, &body);
        assert_eq!(result["results"][0]["status"], "applied", "{result}");
        assert_eq!(result["results"][1]["status"], "retry");
        let check = |path: &Path| {
            let out = std::process::Command::new(&program)
                .args(["xmp", "get"])
                .arg(path)
                .current_dir(dir.path())
                .output()
                .unwrap();
            assert!(out.status.success(), "{:?}", out);
            serde_json::from_slice::<Value>(&out.stdout).unwrap()
        };
        let first_labels = check(&first);
        assert_eq!(first_labels["labels"]["rating"], 4);
        assert_eq!(first_labels["labels"]["species"], json!(["Fox"]));
        assert_eq!(fs::read_to_string(&second).unwrap(), format!("{XML}\n"));
        let view = open();
        let retry = serde_json::to_vec(
            &json!({"csv":"path,species,rating\nb.jpg,Fox,5\n","fields":{"b.jpg":["rating"]}}),
        )
        .unwrap();
        assert_eq!(submit(&view, &retry)["results"][0]["status"], "applied");
        assert_eq!(check(&second)["labels"]["rating"], 5);
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 3);
    }
}
