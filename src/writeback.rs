//! One native approval per Caracal submission. Table opening indexes paths only.
//! Only the approved fields reach Serval, as one JSON line per existing sidecar.
use crate::bridge::Handoff;
use crate::i18n::t;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Mutex, mpsc};
use std::time::{Duration, Instant};

pub struct Request {
    pub table: PathBuf,
    pub total: usize,
    pub answer: mpsc::Sender<Decision>,
    pub updates: async_channel::Receiver<Update>,
}

pub enum Decision {
    Begin,
    Approve,
    Cancel,
    Busy,
}
pub enum Update {
    Checking(usize),
    Preview {
        edits: Vec<(PathBuf, Map<String, Value>)>,
        issues: Vec<String>,
    },
    Writing(usize, usize),
    Finished {
        written: usize,
        already: usize,
        issues: Vec<String>,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Submission {
    csv: String,
    fields: BTreeMap<String, Vec<String>>,
}

#[derive(Clone)]
struct File {
    path: PathBuf,
}

struct View {
    id: String,
    files: HashMap<String, File>,
}

pub struct Writer {
    table: PathBuf,
    program: PathBuf,
    request: async_channel::Sender<Request>,
    view: Mutex<Option<View>>,
    generation: std::sync::atomic::AtomicU64,
}

// Serialize confirmations and writes across all windows and sessions.
static WRITING: Mutex<()> = Mutex::new(());

impl Writer {
    pub fn new(table: &Path, program: PathBuf, request: async_channel::Sender<Request>) -> Self {
        Self {
            table: std::path::absolute(table).unwrap_or_else(|_| table.to_owned()),
            program,
            request,
            view: Mutex::new(None),
            generation: 0.into(),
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

// Prefer an existing lower-case sidecar when the table lists the media path.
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
    path: PathBuf,
    set: Map<String, Value>,
}

fn retry(key: &str, code: &str, detail: impl ToString) -> Value {
    json!({"path":key,"status":"retry","code":code,"detail":detail.to_string()})
}

fn issues(results: &[Value]) -> Vec<String> {
    results
        .iter()
        .filter(|r| r["status"] == "retry")
        .map(|r| {
            let reason = match r["code"].as_str() {
                Some("missing") => t(
                    "附属文件缺失或路径已变化",
                    "Sidecar missing or target changed",
                ),
                Some("invalid") => t(
                    "请检查空值或评分冲突",
                    "Check empty values or conflicting ratings",
                ),
                Some("unverified") => t(
                    "写入未核实，请先重新读取 XMP",
                    "Write unverified. Read the XMP before retrying.",
                ),
                _ => r["detail"].as_str().unwrap_or_default(),
            };
            format!("{} · {reason}", r["path"].as_str().unwrap_or_default())
        })
        .collect()
}

fn target(path: &Path) -> io::Result<PathBuf> {
    let sidecar = sidecar(path);
    if !fs::symlink_metadata(&sidecar)?.is_file() {
        return Err(io::Error::other("Expected a regular XMP sidecar"));
    }
    sidecar.canonicalize()
}

// A malformed JSON edit would abort Serval before any writes. Isolate invalid
// values per media file, while rejecting structural or scope errors as a unit.
fn values(
    rows: &[csv::StringRecord],
    columns: &[(&str, usize)],
) -> Result<Map<String, Value>, &'static str> {
    let mut set = Map::new();
    for &(field, index) in columns {
        let mut values = Vec::new();
        let mut seen = HashSet::new();
        for cell in rows.iter().filter_map(|r| r.get(index)).map(str::trim) {
            if !cell.is_empty() && seen.insert(cell) {
                values.push(cell);
            }
        }
        if values.is_empty() {
            return Err("Empty edits cannot clear a field");
        }
        if field == "rating" {
            let mut rating = None;
            for value in values {
                let number = value.parse::<f64>().map_err(|_| "Invalid rating")?;
                if number.fract() != 0. || !(-1.0..=5.0).contains(&number) {
                    return Err("Invalid rating");
                }
                let n = number as i8;
                if rating.replace(n).is_some_and(|old| old != n) {
                    return Err("Conflicting ratings");
                }
            }
            set.insert("rating".into(), json!(rating));
        } else {
            let name = if field == "individual" {
                "individuals"
            } else {
                "species"
            };
            set.insert(name.into(), json!(values));
        }
    }
    Ok(set)
}

struct Edit {
    key: String,
    source: PathBuf,
    set: Result<Map<String, Value>, &'static str>,
}
fn plan(sub: &Submission, files: &HashMap<String, File>) -> Result<Vec<Edit>, String> {
    let mut reader =
        csv::ReaderBuilder::new().from_reader(sub.csv.trim_start_matches('\u{feff}').as_bytes());
    let header = reader.headers().map_err(|e| e.to_string())?.clone();
    let column = |name: &str| {
        let mut matches = header.iter().enumerate().filter(|(_, h)| h.trim() == name);
        let index = matches.next().map(|(i, _)| i);
        index
            .filter(|_| matches.next().is_none())
            .ok_or_else(|| format!("Missing or duplicate column {name}"))
    };
    let path_at = column("path")?;
    let mut requested = BTreeMap::new();
    for (raw_key, fields) in &sub.fields {
        let key = media(raw_key.trim()).to_owned();
        if requested.insert(key, (raw_key, fields)).is_some() {
            return Err("Duplicate edits for the same media path".into());
        }
    }
    let mut rows = HashMap::<String, Vec<csv::StringRecord>>::new();
    for row in reader.records() {
        let row = row.map_err(|e| e.to_string())?;
        let key = media(row.get(path_at).unwrap_or("").trim());
        if !files.contains_key(key) || !requested.contains_key(key) {
            return Err(format!("File outside this table or edit: {key}"));
        }
        rows.entry(key.to_owned()).or_default().push(row);
    }
    let mut plans = Vec::new();
    for (key, (raw_key, fields)) in requested {
        let file = files
            .get(&key)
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
        let columns = fields
            .iter()
            .map(|f| Ok((f.as_str(), column(f)?)))
            .collect::<Result<Vec<_>, String>>()?;
        let rows = rows.get(&key).ok_or("No observation rows for file")?;
        plans.push(Edit {
            key: raw_key.clone(),
            source: file.path.clone(),
            set: values(rows, &columns),
        });
    }
    Ok(plans)
}

#[derive(Deserialize)]
struct Receipt {
    path: PathBuf,
    result: String,
    message: Option<String>,
}

fn receipts(output: &[u8], plans: &[Plan]) -> Vec<Value> {
    let mut by_path = HashMap::new();
    for line in output.split(|b| *b == b'\n').filter(|l| !l.is_empty()) {
        if let Ok(state) = serde_json::from_slice::<Receipt>(line) {
            by_path
                .entry(state.path.clone())
                .and_modify(|v| *v = None)
                .or_insert(Some(state));
        }
    }
    plans
        .iter()
        .map(|p| {
            let unknown = || {
                retry(
                    &p.key,
                    "unverified",
                    "No unique Serval receipt. Check the XMP before retrying.",
                )
            };
            let Some(state) = by_path.remove(&p.path).flatten() else {
                return unknown();
            };
            match state.result.as_str() {
                "written" | "unchanged" => {
                    let code = if state.result == "written" {
                        "written"
                    } else {
                        "already"
                    };
                    json!({
                        "path": p.key,
                        "status": "applied",
                        "code": code,
                        "detail": state.result
                    })
                }
                "error" | "conflict" => {
                    let code = if state.result == "conflict" {
                        "conflict"
                    } else {
                        "failed"
                    };
                    retry(&p.key, code, state.message.unwrap_or(state.result))
                }
                _ => unknown(),
            }
        })
        .collect()
}

fn execute(
    program: &Path,
    plans: &[Plan],
    updates: &async_channel::Sender<Update>,
) -> io::Result<Vec<Value>> {
    let mut input = Vec::new();
    for p in plans {
        serde_json::to_writer(&mut input, &json!({"path":p.path,"set":p.set}))?;
        input.push(b'\n');
    }
    let work = tempfile::tempdir()?;
    let mut cmd = crate::runner::background_command(&std::path::absolute(program)?);
    cmd.args(["xmp", "set", "--progress", "json", "--backup", "each"])
        .current_dir(work.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    crate::runner::bound_to_waxbill(&mut cmd);
    let mut child = cmd.spawn()?;
    #[cfg(windows)]
    let _job = crate::runner::job::Job::holding(&child);
    let mut stdin = child.stdin.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let started = Instant::now();
    // Drain both pipes while sending edits. A large set can fill any of them.
    let output = std::thread::scope(|scope| {
        scope.spawn(move || {
            let _ = stdin.write_all(&input);
        });
        scope.spawn(|| {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                if let Ok(crate::runner::Event::Progress { done, .. }) = serde_json::from_str(&line)
                {
                    let _ = updates.try_send(Update::Writing(done as usize, plans.len()));
                }
            }
        });
        child.wait_with_output()
    })?;
    crate::log::line(format!(
        "Caracal xmp set: {} files, 1 process, {:?}, {}",
        plans.len(),
        started.elapsed(),
        output.status
    ));
    Ok(receipts(&output.stdout, plans))
}

impl Handoff for Writer {
    fn open_table(&self, text: &str) -> Option<String> {
        // Revoke the previous view before indexing the next table.
        let generation = {
            let mut guard = self.view.lock().ok()?;
            *guard = None;
            self.generation
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
                + 1
        };
        let started = Instant::now();
        let mut reader = csv::ReaderBuilder::new()
            .flexible(true)
            .from_reader(text.trim_start_matches('\u{feff}').as_bytes());
        let header = reader.headers().ok()?.clone();
        if header.iter().filter(|name| name.trim() == "path").count() != 1 {
            return None;
        }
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
            let file = files
                .entry(key.clone())
                .or_insert_with(|| File { path: path.clone() });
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
        crate::log::line(format!(
            "Caracal table index: {} paths in {:?}",
            files.len(),
            started.elapsed()
        ));
        let mut guard = self.view.lock().ok()?;
        if generation != self.generation.load(std::sync::atomic::Ordering::SeqCst) {
            return None;
        }
        *guard = Some(View {
            id: id.clone(),
            files,
        });
        Some(id)
    }

    fn submit(&self, id: &str, body: &[u8], active: &dyn Fn() -> bool) -> Result<Value, String> {
        let _writing = WRITING
            .try_lock()
            .map_err(|_| "Another Waxbill preview is open")?;
        let sub: Submission = serde_json::from_slice(body).map_err(|e| e.to_string())?;
        let files = {
            let guard = self.view.lock().map_err(|_| "Session closed")?;
            let view = guard
                .as_ref()
                .filter(|v| v.id == id)
                .ok_or("Table reopened; reload Caracal")?;
            sub.fields
                .keys()
                .filter_map(|key| {
                    let key = media(key.trim());
                    Some((key.to_owned(), view.files.get(key)?.clone()))
                })
                .collect()
        };
        let edits = plan(&sub, &files)?;
        let current = || {
            active()
                && self
                    .view
                    .lock()
                    .is_ok_and(|v| v.as_ref().is_some_and(|v| v.id == id))
        };
        if edits.is_empty() || !current() {
            return Err("No edits or inactive view".into());
        }
        let started = Instant::now();
        let (answer, decision) = mpsc::channel();
        let (updates, receive) = async_channel::unbounded();
        let total = edits.len();
        self.request
            .try_send(Request {
                table: self.table.clone(),
                total,
                answer,
                updates: receive,
            })
            .map_err(|_| "Waxbill preview unavailable")?;
        // Let the window reject a busy handoff before probing any network files.
        match decision.recv_timeout(Duration::from_secs(10)) {
            Ok(Decision::Begin) => (),
            Ok(Decision::Busy) => return Err("Waxbill is busy".into()),
            _ => return Ok(cancelled(&sub, "Waxbill unavailable")),
        }
        let mut results = Vec::new();
        let mut ready = Vec::new();
        let mut targets = HashSet::new();
        let mut last = Instant::now();
        for (i, edit) in edits.into_iter().enumerate() {
            if !current() || decision.try_recv().is_ok() || updates.is_closed() {
                return Ok(cancelled(&sub, "Preview stopped or unavailable"));
            }
            if last.elapsed() >= Duration::from_millis(100) {
                let _ = updates.try_send(Update::Checking(i));
                last = Instant::now();
            }
            let set = match edit.set {
                Ok(set) => set,
                Err(reason) => {
                    results.push(retry(&edit.key, "invalid", reason));
                    continue;
                }
            };
            match target(&edit.source) {
                Ok(path) if path.to_str().is_some() => {
                    if !targets.insert(path.clone()) {
                        return Err("Multiple edits resolve to the same sidecar".into());
                    }
                    ready.push(Plan {
                        key: edit.key,
                        path,
                        set,
                    });
                }
                Ok(_) => results.push(retry(&edit.key, "invalid", "Invalid XMP path")),
                Err(e) => results.push(retry(
                    &edit.key,
                    if e.kind() == io::ErrorKind::NotFound {
                        "missing"
                    } else {
                        "failed"
                    },
                    e,
                )),
            }
        }
        crate::log::line(format!(
            "Caracal preview: {total} files, {} eligible in {:?}",
            ready.len(),
            started.elapsed()
        ));
        if !ready.is_empty() {
            let _ = updates.try_send(Update::Preview {
                edits: ready
                    .iter()
                    .map(|p| (p.path.clone(), p.set.clone()))
                    .collect(),
                issues: issues(&results),
            });
            let deadline = Instant::now() + Duration::from_secs(300);
            loop {
                if !current() || Instant::now() >= deadline {
                    return Ok(cancelled(&sub, "Preview expired; reopen the table"));
                }
                match decision.recv_timeout(Duration::from_millis(200)) {
                    Ok(Decision::Approve) => break,
                    Ok(Decision::Busy) => return Err("Waxbill is busy".into()),
                    Err(mpsc::RecvTimeoutError::Timeout) => continue,
                    _ => return Ok(cancelled(&sub, "Cancelled in Waxbill")),
                }
            }
            let _ = updates.try_send(Update::Writing(0, ready.len()));
            // Re-resolve only the submitted sidecars. No content or timestamp comparison.
            ready.retain(|p| {
                let source = &files[media(p.key.trim())].path;
                if target(source).is_ok_and(|path| path == p.path) {
                    return true;
                }
                results.push(retry(
                    &p.key,
                    "missing",
                    "Sidecar missing or target changed",
                ));
                false
            });
            if !current() || updates.is_closed() || Instant::now() >= deadline {
                return Ok(cancelled(&sub, "Preview expired; reopen the table"));
            }
            if !ready.is_empty() {
                match execute(&self.program, &ready, &updates) {
                    Ok(states) => results.extend(states),
                    Err(err) => {
                        results.extend(ready.iter().map(|p| retry(&p.key, "unverified", &err)))
                    }
                }
            }
        }
        let count = |code: &str| results.iter().filter(|r| r["code"] == code).count();
        let _ = updates.try_send(Update::Finished {
            written: count("written"),
            already: count("already"),
            issues: issues(&results),
        });
        Ok(json!({"results":results}))
    }
}
fn cancelled(sub: &Submission, reason: &str) -> Value {
    let results: Vec<_> = sub
        .fields
        .keys()
        .map(|key| retry(key, "cancelled", reason))
        .collect();
    json!({"results": results})
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    const XML: &str = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description rdf:about="" xmlns:lr="http://ns.adobe.com/lightroom/1.0/"><lr:hierarchicalSubject><rdf:Bag><rdf:li>Species|Fox</rdf:li></rdf:Bag></lr:hierarchicalSubject></rdf:Description></rdf:RDF></x:xmpmeta>"#;

    #[test]
    fn table_index_authorizes_only_eligible_media_and_normalizes_sidecar_keys() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.jpg.XMP");

        let (send, _) = async_channel::bounded(1);
        let writer = Writer::new(&dir.path().join("tags.csv"), "serval".into(), send);
        writer
            .open_table("path,read_status\na.jpg.XMP,succeeded\nb.jpg,failed\n")
            .unwrap();
        let view = writer.view.lock().unwrap();
        let files = &view.as_ref().unwrap().files;
        assert_eq!(files.len(), 1);
        assert_eq!(files["a.jpg"].path, path);
        let mut submission = Submission {
            csv: "path,rating\na.jpg,4\n".into(),
            fields: BTreeMap::from([("a.jpg.XMP".into(), vec!["rating".into()])]),
        };
        assert_eq!(plan(&submission, files).unwrap()[0].key, "a.jpg.XMP");
        submission
            .fields
            .insert("a.jpg".into(), vec!["rating".into()]);
        assert!(plan(&submission, files).is_err());
        for (path, field) in [("a.jpg", "datetime"), ("../other.jpg", "rating")] {
            submission.fields = BTreeMap::from([(path.into(), vec![field.into()])]);
            assert!(plan(&submission, files).is_err());
        }
    }

    #[test]
    fn malformed_or_missing_receipts_never_imply_success() {
        let plans = ["a", "b", "c"].map(|key| Plan {
            key: key.into(),
            path: key.into(),
            set: Map::new(),
        });
        let results = receipts(
            br#"{"path":"c","result":"unchanged"}
{"path":"a","result":"written"}
{"path":"a","result":"written"}
broken"#,
            &plans,
        );
        assert_eq!(results[0]["code"], "unverified");
        assert_eq!(results[1]["code"], "unverified");
        assert_eq!(results[2]["code"], "already");
    }

    #[test]
    #[ignore = "set SERVAL_BIN to Serval with xmp set"]
    fn one_confirmation_per_batch_and_individual_receipts() {
        let dir = tempfile::tempdir().unwrap();
        let table = dir.path().join("tags.csv");
        let program = PathBuf::from(std::env::var_os("SERVAL_BIN").unwrap());
        let (send, requests) = async_channel::bounded(1);
        let writer = Arc::new(Writer::new(&table, program.clone(), send));
        let mut text = String::from("path,species,rating,individual\n");
        for i in 0..41573 {
            text.push_str(&format!("{i}.jpg,Fox,3,A\n"));
            if i < 156 {
                fs::write(dir.path().join(format!("{i}.jpg.xmp")), XML).unwrap();
            }
        }
        fs::write(&table, &text).unwrap();
        let bridge = crate::bridge::Bridge::start().unwrap();
        let base = bridge.share_session(&table, Some(writer.clone()));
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
        let (_, info) = request("GET", "info", "", &[]);
        assert_eq!(
            serde_json::from_str::<Value>(&info).unwrap()["capabilities"]["batchWriteback"],
            true
        );
        let started = Instant::now();
        let view = open();
        eprintln!("41573 rows (HTTP + index): {:?}", started.elapsed());
        let apply = |view: &str, n: usize, action: Decision, reload: bool| {
            let mut csv = String::from("path,species,rating,individual\n");
            let mut fields = Map::new();
            for i in 0..n {
                csv.push_str(&format!("{i}.jpg,Wolf,4.0,B\n{i}.jpg,Hare,4,C\n"));
                fields.insert(
                    format!("{i}.jpg"),
                    json!([(["rating", "species", "individual"][i % 3])]),
                );
            }
            let body = serde_json::to_vec(&json!({"csv":csv,"fields":fields})).unwrap();
            let started = Instant::now();
            let result = std::thread::scope(|scope| {
                let worker = scope.spawn(|| submit(view, &body));
                let req = requests.recv_blocking().unwrap();
                req.answer.send(Decision::Begin).unwrap();
                assert_eq!(req.total, n);
                while let Ok(update) = req.updates.recv_blocking() {
                    if let Update::Preview { edits, .. } = update {
                        assert_eq!(edits.len(), n);
                        assert!(writer.submit(view, &body, &|| true).is_err());
                        if reload {
                            writer.open_table(&text).unwrap();
                        }
                        let _ = req.answer.send(action);
                        break;
                    }
                }
                worker.join().unwrap()
            });
            eprintln!("{n} files: {:?}", started.elapsed());
            let rows = result["results"].as_array().unwrap();
            assert_eq!(rows.len(), n);
            rows.clone()
        };
        let first = dir.path().join("0.jpg.xmp");
        assert_eq!(
            apply(&view, 9, Decision::Cancel, false)[0]["code"],
            "cancelled"
        );
        assert_eq!(fs::read_to_string(&first).unwrap(), XML);
        assert_eq!(
            apply(&view, 1, Decision::Approve, true)[0]["status"],
            "retry"
        );
        assert_eq!(fs::read_to_string(&first).unwrap(), XML);
        let view = open();
        for n in [1, 8, 9, 156] {
            let results = apply(&view, n, Decision::Approve, false);
            assert!(
                results.iter().all(|v| v["status"] == "applied"),
                "{results:?}"
            );
        }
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

        let a = check(&first);
        assert_eq!(a["labels"]["rating"], 4);
        assert_eq!(a["labels"]["species"], json!(["Fox"]));
        let b = check(&dir.path().join("1.jpg.xmp"));
        assert_eq!(b["labels"]["species"], json!(["Wolf", "Hare"]));
        assert_eq!(b["labels"]["rating"], 0);
        assert_eq!(
            check(&dir.path().join("2.jpg.xmp"))["labels"]["individuals"],
            json!(["B", "C"])
        );
        assert_eq!(fs::read_to_string(&table).unwrap(), text);
        assert_eq!(
            fs::read_dir(dir.path())
                .unwrap()
                .flatten()
                .filter(|e| e.path().extension().is_some_and(|v| v == "backup"))
                .count(),
            156
        );
        // A bad row or missing sidecar must not abort unrelated edits.
        let body = serde_json::to_vec(&json!({
            "csv":"path,rating\n1.jpg,3\n1.jpg,5\n2.jpg,0\n200.jpg,4\n",
            "fields":{"1.jpg":["rating"],"2.jpg":["rating"],"200.jpg":["rating"]}
        }))
        .unwrap();
        let mixed = std::thread::scope(|scope| {
            let worker = scope.spawn(|| submit(&view, &body));
            let req = requests.recv_blocking().unwrap();
            req.answer.send(Decision::Begin).unwrap();
            while let Ok(update) = req.updates.recv_blocking() {
                if let Update::Preview { edits, issues } = update {
                    assert_eq!((edits.len(), issues.len()), (1, 2));
                    req.answer.send(Decision::Approve).unwrap();
                    break;
                }
            }
            worker.join().unwrap()
        });
        let codes: HashMap<_, _> = mixed["results"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| (v["path"].as_str().unwrap(), v["code"].as_str().unwrap()))
            .collect();
        assert_eq!(codes["1.jpg"], "invalid");
        assert_eq!(codes["2.jpg"], "already");
        assert_eq!(codes["200.jpg"], "missing");
        fs::write(&first, "<broken>").unwrap();
        let results = apply(&view, 9, Decision::Approve, false);
        assert_eq!(results.iter().filter(|v| v["code"] == "already").count(), 8);
        assert_eq!(results.iter().filter(|v| v["code"] == "failed").count(), 1);
    }
}
