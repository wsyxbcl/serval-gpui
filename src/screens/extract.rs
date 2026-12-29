//! 媒体提取 Extract media: `serval extract` (boards: data.html extract-from-data, questions.html extract-keep-dirs,
//! run-states.html extract-*). The table is read first: species are chosen from the real values with counts, the
//! match is counted and sized before the run, and the kept folders are picked on a real path.

use super::Plan;
use super::form::{
    Tone, accept_drop, card, field, help_line, output_field, rating_picker, segmented,
};
use crate::i18n::{Language, count, language, t};
use crate::output;
use crate::repair::TableCheck;
use crate::table::{Record, TagTable, date_of, detect_level};
use crate::theme::TokensExt;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const VISIBLE_SPECIES: usize = 8;
#[derive(Clone, Copy, PartialEq, Eq)]
enum Unit {
    Media,
    SpeciesEvents,
    EventIds,
}

enum TableState {
    Nothing,
    Reading,
    Read(Arc<TagTable>),
    Failed(String),
}

/// What the current choice matches.
#[derive(Default)]
struct Matched {
    events: usize,
    first_event: String,
    records: usize,
    files: usize,
    deployments: usize,
    /// A matching file, its tags joined as `--rename` names it ("雪豹__SL01__").
    sample: Option<(String, String)>,
}

pub struct ExtractForm {
    csv: Entity<InputState>,
    csv_check: Entity<TableCheck>,
    search: Entity<InputState>,
    pub supports_events: bool,
    unit: Unit,
    table: TableState,
    /// Species with their record counts under the rating choice, most first; untagged records counted apart.
    species: Vec<(String, usize)>,
    untagged: usize,
    selected: BTreeSet<String>,
    ratings: BTreeSet<u8>,
    advanced: bool,
    expression: Entity<InputState>,
    show_all: bool,
    level: Option<usize>,
    keep_dirs: Option<usize>,
    media_keep_dirs: Option<usize>,
    species_folders: bool,
    rename: bool,
    custom_output: Option<PathBuf>,
    matched: Matched,
    bytes: Option<u64>,
    generation: usize,
    /// Its command is running: the inputs are disabled (the app also blocks the mouse).
    pub locked: bool,
    _subscriptions: Vec<Subscription>,
}

impl ExtractForm {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let csv = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("选择标签表或事件表", "Choose a tags or events table"))
        });
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(t("搜索", "Search")));
        let expression =
            cx.new(|cx| InputState::new(window, cx).placeholder("individual:F01 and rating:3-5"));
        let subscriptions = vec![
            cx.subscribe(&expression, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            cx.subscribe_in(&csv, window, |this, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.csv_changed(cx);
                }
            }),
            cx.subscribe_in(&search, window, |_, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
        ];
        ExtractForm {
            csv_check: cx.new(|cx| TableCheck::new(&csv, cx)),
            csv,
            search,
            supports_events: false,
            unit: Unit::Media,
            table: TableState::Nothing,
            species: Vec::new(),
            untagged: 0,
            selected: BTreeSet::new(),
            ratings: BTreeSet::new(),
            advanced: false,
            expression,
            show_all: false,
            level: None,
            keep_dirs: None,
            media_keep_dirs: None,
            species_folders: false,
            rename: false,
            custom_output: None,
            matched: Matched::default(),
            bytes: None,
            generation: 0,
            locked: false,
            _subscriptions: subscriptions,
        }
    }

    fn csv_path(&self, cx: &App) -> Option<PathBuf> {
        let value = self.csv.read(cx).value();
        let value = value.trim();
        (!value.is_empty()).then(|| PathBuf::from(value))
    }

    pub fn set_csv(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        self.csv
            .update(cx, |input, cx| input.set_value(path, window, cx));
        self.csv_changed(cx);
    }

    fn csv_changed(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        let generation = self.generation;
        let Some(path) = self.csv_path(cx).filter(|p| p.is_file()) else {
            self.table = TableState::Nothing;
            self.refresh(cx);
            return;
        };
        self.table = TableState::Reading;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let read = cx
                .background_executor()
                .spawn(async move { TagTable::read(&path) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.generation == generation {
                    this.table_read(read, cx);
                }
            });
        })
        .detach();
    }

    fn table_read(&mut self, read: Result<TagTable, String>, cx: &mut Context<Self>) {
        match read {
            Ok(table) => {
                self.unit = Unit::Media;
                self.level = detect_level(table.records.iter().map(|r| r.path.as_str()));
                // Keep from the deployment folder down, as the board suggests; the user can change it.
                let depth = table
                    .sample_path()
                    .map(|p| p.split(['/', '\\']).count())
                    .unwrap_or(0);
                self.keep_dirs = self.level.map(|level| depth.saturating_sub(level + 1));
                let names: HashSet<&str> =
                    table.records.iter().map(|r| r.species.as_str()).collect();
                self.selected.retain(|s| names.contains(s.as_str()));
                self.table = TableState::Read(Arc::new(table));
            }
            Err(err) => self.table = TableState::Failed(err),
        }
        self.refresh(cx);
    }

    fn rating_matches(&self, record: &Record) -> bool {
        self.ratings.is_empty()
            || record
                .rating
                .parse::<f64>()
                .is_ok_and(|r| self.ratings.iter().any(|&chosen| r == f64::from(chosen)))
    }

    fn record_matches(&self, record: &Record) -> bool {
        self.rating_matches(record)
            && (self.selected.is_empty() || self.selected.contains(&record.species))
    }

    /// Recount species under the rating choice, and what the whole choice matches; then size it in the background.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        let TableState::Read(table) = &self.table else {
            self.species.clear();
            self.matched = Matched::default();
            self.bytes = None;
            cx.notify();
            return;
        };
        let table = table.clone();
        let mut counts: HashMap<&str, usize> = HashMap::new();
        let mut untagged = 0;
        for record in table
            .records
            .iter()
            .filter(|r| self.advanced || self.rating_matches(r))
        {
            if self.unit != Unit::Media && record.event_id.is_empty() {
                continue;
            }
            let label = if self.unit == Unit::EventIds {
                &record.event_id
            } else {
                &record.species
            };
            if label.is_empty() {
                untagged += 1;
            } else {
                *counts.entry(label.as_str()).or_default() += 1;
            }
        }
        let mut species: Vec<(String, usize)> = counts
            .into_iter()
            .map(|(s, n)| (s.to_string(), n))
            .collect();
        // Chosen species stay listed even when the rating leaves none of them.
        for chosen in self.selected.iter().filter(|_| !self.advanced) {
            if !species.iter().any(|(s, _)| s == chosen) {
                species.push((chosen.clone(), 0));
            }
        }
        species.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        self.species = species;
        self.untagged = untagged;

        let mut matched = Matched::default();
        let mut paths: Vec<&str> = Vec::new();
        let mut seen = HashSet::new();
        let mut deployments: HashSet<&str> = HashSet::new();
        let mut tags: HashMap<&str, (BTreeSet<&str>, BTreeSet<&str>)> = HashMap::new();
        let nothing_chosen = self.selected.is_empty() && self.ratings.is_empty();
        if !nothing_chosen && !self.advanced {
            let events: HashSet<&str> = table
                .records
                .iter()
                .filter(|r| {
                    self.unit != Unit::Media
                        && !r.event_id.is_empty()
                        && self.selected.contains(if self.unit == Unit::EventIds {
                            &r.event_id
                        } else {
                            &r.species
                        })
                })
                .map(|r| r.event_id.as_str())
                .collect();
            matched.events = events.len();
            for record in table.records.iter().filter(|r| {
                if self.unit == Unit::Media {
                    self.record_matches(r)
                } else {
                    events.contains(r.event_id.as_str())
                }
            }) {
                matched.records += 1;
                let group = if self.unit == Unit::Media {
                    ""
                } else {
                    record.event_id.as_str()
                };
                if seen.insert((group, record.path.as_str())) {
                    if paths.is_empty() {
                        matched.first_event = group.to_string();
                    }
                    paths.push(&record.path);
                }
                if let Some(deployment) = table.deployment(record, self.level) {
                    deployments.insert(deployment);
                }
                if paths.first() == Some(&record.path.as_str()) || tags.is_empty() {
                    let entry = tags.entry(record.path.as_str()).or_default();
                    if !record.species.is_empty() {
                        entry.0.insert(&record.species);
                    }
                    if !record.individual.is_empty() {
                        entry.1.insert(&record.individual);
                    }
                }
            }
        }
        matched.files = paths.len();
        matched.deployments = deployments.len();
        matched.sample = paths.first().map(|path| {
            let (species, individuals) = tags.get(path).cloned().unwrap_or_default();
            let mut prefix = if species.is_empty() {
                "untagged".to_string()
            } else {
                species.into_iter().collect::<Vec<_>>().join("+")
            };
            if !individuals.is_empty() {
                prefix.push_str("__");
                prefix.push_str(&individuals.into_iter().collect::<Vec<_>>().join("+"));
            }
            (path.to_string(), format!("{}__", file_name_part(&prefix)))
        });
        let files: Vec<String> = paths.iter().map(|p| p.to_string()).collect();
        self.matched = matched;
        self.bytes = None;
        cx.notify();
        if files.is_empty() {
            return;
        }
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            let bytes = cx
                .background_executor()
                .spawn(async move { size_of(&files) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.generation == generation {
                    this.bytes = Some(bytes);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn choose_csv(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = paths.await
                && let Some(path) = paths.into_iter().next()
            {
                let _ = this.update_in(cx, |this, window, cx| {
                    this.set_csv(path.to_string_lossy().to_string(), window, cx)
                });
            }
        })
        .detach();
    }

    fn output_dir(&self, input: Option<&Path>, cx: &App) -> Option<PathBuf> {
        output::destination(input, "extract", self.custom_output.as_deref()).map(|mut dir| {
            if self.custom_output.is_none() {
                dir.push(self.run_folder(cx));
            }
            dir
        })
    }

    fn filter(&self, cx: &App) -> Option<(&'static str, String)> {
        if self.advanced {
            let input = self.expression.read(cx).value();
            let value = input.trim();
            return (!value.is_empty()).then(|| ("advanced", value.to_owned()));
        }
        if self.unit != Unit::Media {
            return self.selected.first().map(|value| {
                (
                    if self.unit == Unit::EventIds {
                        "event"
                    } else {
                        "species"
                    },
                    value.clone(),
                )
            });
        }
        // Numeric ranges also match decimal spellings such as 3.0.
        let mut ranges: Vec<(u8, u8)> = Vec::new();
        for &r in &self.ratings {
            match ranges.last_mut() {
                Some(last) if last.1 + 1 == r => last.1 = r,
                _ => ranges.push((r, r)),
            }
        }
        let species = self
            .selected
            .iter()
            .map(|s| format!("sp:{}", filter_value(s)))
            .collect::<Vec<_>>()
            .join(" or ");
        let rating = ranges
            .iter()
            .map(|(min, max)| format!("r:{min}-{max}"))
            .collect::<Vec<_>>()
            .join(" or ");
        match (self.selected.len(), ranges.as_slice()) {
            (0, []) => None,
            (1, []) => Some(("species", self.selected.first().unwrap().clone())),
            (0, [(min, max)]) => Some(("rating", format!("{min}-{max}"))),
            (_, []) => Some(("advanced", species)),
            (0, _) => Some(("advanced", rating)),
            _ => Some(("advanced", format!("({species}) and ({rating})"))),
        }
    }

    /// The default folder this choice is copied into: dated and named after the choice, so running the same choice again
    /// continues it (finished files are skipped) instead of starting a new copy.
    fn run_folder(&self, cx: &App) -> String {
        let mut name: Vec<String> = self.selected.iter().take(3).cloned().collect();
        if self.selected.len() > 3 {
            name.push(match language() {
                Language::Chinese => format!("等{}种", self.selected.len()),
                Language::English => format!("and{}more", self.selected.len() - 3),
            });
        }
        let mut name = name.join("+");
        if self.advanced {
            // Keep different queries separate without putting user expressions in paths.
            use std::hash::{DefaultHasher, Hash, Hasher};
            let mut hash = DefaultHasher::new();
            self.expression.read(cx).value().trim().hash(&mut hash);
            name = format!("advanced_{:016x}", hash.finish());
        } else if !self.ratings.is_empty() {
            name.push_str("_rating");
            name.extend(self.ratings.iter().map(u8::to_string));
        }
        let today = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        if self.unit != Unit::Media {
            name = format!("events_{name}");
        }
        format!(
            "{}_{}",
            date_of(today).replace('-', ""),
            file_name_part(&name).replace('.', "")
        )
    }

    pub fn plan(&self, cx: &App) -> Plan {
        let csv = self.csv_path(cx);
        let mut args = vec!["extract".to_string()];
        let filter = self.filter(cx);
        let has_filter = filter.is_some();
        if let Some((kind, value)) = filter {
            args.extend(["-f".into(), kind.into(), "-v".into(), value]);
        }
        if self.unit != Unit::Media {
            args.extend(["--unit".into(), "event".into()]);
            for value in self.selected.iter().skip(1) {
                args.extend(["-v".into(), value.clone()]);
            }
        }
        if let Some(keep) = self.keep_dirs {
            args.extend(["--keep-dirs".into(), keep.to_string()]);
        }
        if self.rename {
            args.push("--rename".into());
        }
        if self.species_folders && self.unit == Unit::Media {
            args.extend([
                "--use-subdir".into(),
                "--subdir-type".into(),
                "species".into(),
            ]);
        }
        if let (Some(csv), Some(dir)) = (&csv, self.output_dir(csv.as_deref(), cx)) {
            args.extend([
                "-o".into(),
                dir.to_string_lossy().into(),
                csv.to_string_lossy().into(),
            ]);
        }
        let ready = match (&csv, &self.table) {
            (None, _) => Err(t("选择标签表", "choose the tags table").to_string()),
            (_, TableState::Failed(err)) => Err(format!(
                "{} {err}",
                t("表格无法读取：", "cannot read the table:")
            )),
            (Some(path), TableState::Nothing) if !path.is_file() => {
                Err(t("找不到这个表格", "the table does not exist").to_string())
            }
            (_, TableState::Reading | TableState::Nothing) => {
                Err(t("正在读取表格…", "reading the table…").to_string())
            }
            _ if self.unit != Unit::Media && !self.supports_events => Err(t(
                "请在设置中选择支持事件提取的 Serval",
                "Choose a Serval with event extraction in Settings",
            )
            .into()),
            _ if self.advanced && !has_filter => {
                Err(t("输入筛选表达式", "enter a filter expression").into())
            }
            _ if !has_filter => Err(t("选择提取条件", "choose a filter").to_string()),
            _ if !self.advanced && self.matched.records == 0 => {
                Err(t("没有符合条件的记录", "nothing matches").to_string())
            }
            _ if self.keep_dirs.is_none() => {
                Err(t("选择保留的文件夹", "choose the folders to keep").to_string())
            }
            _ if self.advanced => Ok(t(
                "由 Serval 在运行时计算匹配结果",
                "Serval evaluates the filter at run time",
            )
            .into()),
            _ => Ok(self.match_line()),
        };
        let cwd = output::working_dir(csv.as_deref(), self.custom_output.as_deref());
        Plan { args, cwd, ready }
    }

    /// "1,412 个文件，约 8.3 GB"
    fn match_line(&self) -> String {
        let files = count(self.matched.files);
        if self.unit != Unit::Media {
            return format!(
                "{} {} · {} {}",
                count(self.matched.events),
                t("个事件", "events"),
                files,
                t("个文件", "files")
            );
        }
        match (language(), self.bytes) {
            (Language::Chinese, Some(bytes)) => format!("{files} 个文件，约 {}", size_text(bytes)),
            (Language::Chinese, None) => format!("{files} 个文件"),
            (Language::English, Some(bytes)) => {
                format!("{files} files, about {}", size_text(bytes))
            }
            (Language::English, None) => format!("{files} files"),
        }
    }

    pub fn values(&self, _cx: &App) -> Vec<(&'static str, String)> {
        let flag = |b: bool| if b { "1" } else { "0" }.to_string();
        vec![
            ("ratings", self.ratings.iter().map(u8::to_string).collect()),
            ("rename", flag(self.rename)),
            ("species_folders", flag(self.species_folders)),
        ]
    }

    pub fn restore(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let settings = cx.default_global::<crate::settings::Settings>().clone();
        let value = |field: &str| settings.form_value("extract", field);
        self.rename = value("rename") == Some("1");
        self.species_folders = value("species_folders") == Some("1");
        let digits = value("ratings").unwrap_or_else(|| match value("rating") {
            Some("1") => "345",
            Some("2") => "45",
            Some("3") => "5",
            _ => "",
        });
        self.ratings = digits
            .bytes()
            .filter(|r| (b'1'..=b'5').contains(r))
            .map(|r| r - b'0')
            .collect();
    }

    /// The choice made in 查看媒体, to copy with extract.
    pub fn set_selection(
        &mut self,
        csv: String,
        species: std::collections::BTreeSet<String>,
        ratings: BTreeSet<u8>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected = species;
        self.ratings = ratings;
        self.advanced = false;
        self.set_csv(csv, window, cx);
    }

    /// Fill the form like the boards (extract-from-data, extract-keep-dirs).
    pub fn set_event_example(&mut self, file: String, window: &mut Window, cx: &mut Context<Self>) {
        self.csv
            .update(cx, |input, cx| input.set_value(file.clone(), window, cx));
        self.table_read(TagTable::read(Path::new(&file)), cx);
        self.unit = Unit::SpeciesEvents;
        self.selected = ["雪豹".to_string()].into();
        self.keep_dirs = Some(0);
        self.supports_events = true;
        self.refresh(cx);
    }
    pub fn set_example(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let path = "/data/2024_spring_serval_output/serval_observe/tags_2024_spring.csv";
        self.csv.update(cx, |input, cx| {
            input.set_value(path.to_string(), window, cx)
        });
        self.selected = ["雪豹".to_string(), "兔狲".to_string()].into();
        self.rename = true;
        self.generation += 1; // the example table is not read from disk
        self.table_read(Ok(example_table()), cx);
        self.generation += 1; // nor sized
        self.bytes = Some(8_300_000_000);
    }

    fn table_line(&self, cx: &App) -> Div {
        match &self.table {
            TableState::Nothing => match self.csv_path(cx) {
                Some(path) if !path.is_file() => help_line(
                    t("找不到这个表格", "This table does not exist"),
                    Tone::Danger,
                    cx,
                ),
                _ => help_line(
                    t(
                        "标签读取生成的标签表，或独立捕获生成的事件表",
                        "A tags table from Read tags or an events table from Capture",
                    ),
                    Tone::Quiet,
                    cx,
                ),
            },
            TableState::Reading => help_line(t("正在读取…", "Reading…"), Tone::Quiet, cx),
            TableState::Failed(err) => help_line(
                format!("{} {err}", t("无法读取：", "Cannot read:")),
                Tone::Danger,
                cx,
            ),
            TableState::Read(table) => {
                let times = table.records.iter().filter_map(|r| r.time);
                let range = times.clone().min().zip(times.max());
                let species = self.species.len();
                let deployments = table.deployment_count(self.level);
                let mut parts = vec![match language() {
                    Language::Chinese => format!("{} 行", count(table.records.len())),
                    Language::English => format!("{} rows", count(table.records.len())),
                }];
                if self.unit == Unit::EventIds {
                    parts.push(format!("{} {}", count(species), t("个事件", "events")));
                } else {
                    parts.push(match language() {
                        Language::Chinese => format!("{} 个物种", count(species)),
                        Language::English => format!("{} species", count(species)),
                    });
                }
                if self.unit == Unit::Media && self.level.is_some() {
                    parts.push(match language() {
                        Language::Chinese => format!("{} 个布设", count(deployments)),
                        Language::English => format!("{} deployments", count(deployments)),
                    });
                }
                if let Some((first, last)) = range {
                    parts.push(format!(
                        "{} {} {}",
                        date_of(first),
                        t("至", "to"),
                        date_of(last)
                    ));
                }
                help_line(parts.join(" · "), Tone::Quiet, cx)
            }
        }
    }

    fn render_species(&self, cx: &mut Context<Self>) -> Div {
        let tokens = cx.tokens().clone();
        let query = self.search.read(cx).value().trim().to_lowercase();
        let listed: Vec<&(String, usize)> = self
            .species
            .iter()
            .filter(|(name, _)| query.is_empty() || name.to_lowercase().contains(&query))
            .collect();
        let max = listed
            .iter()
            .map(|(_, n)| *n)
            .max()
            .unwrap_or(1)
            .max(self.untagged)
            .max(1);
        let visible = if self.show_all || !query.is_empty() {
            listed.len()
        } else {
            VISIBLE_SPECIES.min(listed.len())
        };
        let hidden = listed.len() - visible;
        let bar = |n: usize, cx: &App| {
            div()
                .w(px(80.))
                .h(px(4.))
                .rounded_full()
                .bg(cx.theme().muted)
                .child(
                    div()
                        .h_full()
                        .rounded_full()
                        .w(relative(n as f32 / max as f32))
                        .bg(tokens.color("primary").opacity(0.55)),
                )
        };
        let row = |content: AnyElement, n: usize, cx: &App| {
            h_flex()
                .gap(tokens.px("space-3"))
                .px(tokens.px("space-3"))
                .py(px(5.))
                .child(div().flex_1().min_w_0().child(content))
                .child(
                    div()
                        .w(px(56.))
                        .text_right()
                        .text_size(tokens.px("text-sm"))
                        .child(count(n)),
                )
                .child(bar(n, cx))
        };
        let mut list = v_flex()
            .border_1()
            .border_color(cx.theme().border)
            .rounded(tokens.px("radius-sm"))
            .bg(tokens.color("surface"))
            .child(
                div()
                    .p(tokens.px("space-1"))
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(Input::new(&self.search).appearance(false)),
            );
        for (i, (name, n)) in listed.into_iter().take(visible).enumerate() {
            let name = name.clone();
            let checked = self.selected.contains(&name);
            let checkbox = Checkbox::new(("species", i))
                .label(name.clone())
                .checked(checked)
                .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                    if *checked {
                        this.selected.insert(name.clone());
                    } else {
                        this.selected.remove(&name);
                    }
                    this.refresh(cx);
                }));
            list = list.child(row(checkbox.into_any_element(), *n, cx));
        }
        if self.untagged > 0 && query.is_empty() {
            let label = div()
                .pl(px(24.))
                .text_color(cx.theme().muted_foreground)
                .child(t("（无物种标签）", "(no species tag)"));
            list = list.child(row(label.into_any_element(), self.untagged, cx));
        }
        if hidden > 0 {
            list = list.child(
                div()
                    .id("more-species")
                    .px(tokens.px("space-3"))
                    .py(tokens.px("space-2"))
                    .cursor_pointer()
                    .text_size(tokens.px("text-sm"))
                    .text_color(cx.theme().muted_foreground)
                    .child(match language() {
                        Language::Chinese => format!("… 另外 {hidden} 个"),
                        Language::English => format!("… {hidden} more"),
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.show_all = true;
                        cx.notify();
                    })),
            );
        }
        list
    }

    fn render_summary(&self, cx: &App) -> Option<Div> {
        self.filter(cx)?;
        let tokens = cx.tokens();
        let figure = |value: String, unit: &'static str| {
            h_flex()
                .gap(tokens.px("space-1"))
                .items_baseline()
                .child(
                    div()
                        .text_size(tokens.px("text-lg"))
                        .font_semibold()
                        .child(value),
                )
                .child(div().text_color(cx.theme().muted_foreground).child(unit))
        };
        let mut row = h_flex()
            .gap(tokens.px("space-5"))
            .px(tokens.px("space-4"))
            .py(tokens.px("space-3"))
            .rounded(tokens.px("radius-sm"))
            .bg(tokens.color("info-soft"))
            .child(figure(count(self.matched.files), t("个文件", "files")))
            .child(figure(count(self.matched.records), t("条记录", "records")));
        if self.unit != Unit::Media {
            row = row.child(figure(count(self.matched.events), t("个事件", "events")));
        }
        if let Some(bytes) = self.bytes {
            let text = size_text(bytes);
            let (value, unit) = text.split_once(' ').unwrap_or((&text, ""));
            row = row.child(
                h_flex()
                    .gap(tokens.px("space-1"))
                    .items_baseline()
                    .child(
                        div()
                            .text_size(tokens.px("text-lg"))
                            .font_semibold()
                            .child(value.to_string()),
                    )
                    .child(
                        div()
                            .text_color(cx.theme().muted_foreground)
                            .child(unit.to_string()),
                    ),
            );
        }
        if self.unit == Unit::Media && self.level.is_some() {
            row = row.child(div().text_color(cx.theme().muted_foreground).child(
                match language() {
                    Language::Chinese => format!("来自 {} 个布设", count(self.matched.deployments)),
                    Language::English => {
                        format!("from {} deployments", count(self.matched.deployments))
                    }
                },
            ));
        }
        Some(row)
    }

    fn render_keep(&self, destination: Option<&Path>, cx: &mut Context<Self>) -> Option<Div> {
        let (sample, prefix) = self.matched.sample.clone().or_else(|| match &self.table {
            TableState::Read(table) => table.sample_path().map(|p| (p.to_string(), String::new())),
            _ => None,
        })?;
        let tokens = cx.tokens().clone();
        let components: Vec<&str> = sample.split(['/', '\\']).collect();
        let last = components.len() - 1;
        let top = self.keep_dirs.map(|k| last - k.min(last));
        let mono = cx.theme().mono_font_family.clone();
        let chip = |id: usize, label: String| {
            div()
                .id(("keep", id))
                .px(tokens.px("space-2"))
                .py(px(3.))
                .rounded(tokens.px("radius-sm"))
                .font_medium()
                .child(label)
        };
        let mut row = h_flex()
            .flex_wrap()
            .gap(tokens.px("space-1"))
            .p(tokens.px("space-2"))
            .rounded(tokens.px("radius-sm"))
            .bg(cx.theme().muted)
            .font_family(mono.clone())
            .text_size(tokens.px("text-sm"));
        let file_only = self.keep_dirs == Some(0);
        row = row.child(
            chip(0, t("只要文件", "File only").to_string())
                .map(|c| {
                    if file_only {
                        c.bg(tokens.color("segmented-active-bg"))
                            .border_1()
                            .border_color(tokens.color("accent"))
                            .text_color(tokens.color("segmented-active-fg"))
                    } else {
                        c.bg(tokens.color("surface"))
                            .border_1()
                            .border_color(tokens.color("input-border"))
                    }
                })
                .cursor_pointer()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.keep_dirs = Some(0);
                    cx.notify();
                })),
        );
        row = row.child(div().text_color(cx.theme().border).child("|"));
        for (level, name) in components.iter().enumerate() {
            if level == 0 && name.is_empty() {
                continue;
            }
            if level > 1 || (level == 1 && !components[0].is_empty()) {
                row = row.child(div().text_color(cx.theme().muted_foreground).child("/"));
            }
            let c = chip(level + 1, name.to_string());
            row = row.child(if level == 0 || level == last {
                c.text_color(cx.theme().muted_foreground)
            } else {
                let keep = last - level;
                let c = if top == Some(level) {
                    c.bg(tokens.color("segmented-active-bg"))
                        .border_1()
                        .border_color(tokens.color("accent"))
                        .text_color(tokens.color("segmented-active-fg"))
                } else if top.is_some_and(|top| level > top) {
                    c.bg(tokens.color("segmented-active-bg"))
                        .border_1()
                        .border_color(tokens.color("accent").opacity(0.35))
                } else {
                    c.bg(tokens.color("surface"))
                        .border_1()
                        .border_color(tokens.color("input-border"))
                };
                c.cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.keep_dirs = Some(keep);
                        cx.notify();
                    }))
            });
        }
        let note = match (top, language()) {
            (None, Language::Chinese) => "点选要保留的最上层文件夹。".to_string(),
            (None, Language::English) => "Click the top folder to keep.".to_string(),
            (Some(top), lang) if top == last => match lang {
                Language::Chinese => {
                    "只复制文件，不保留文件夹（同名文件会被识别为冲突）。".to_string()
                }
                Language::English => {
                    "Files only, no folders (files with the same name are reported as conflicts)."
                        .to_string()
                }
            },
            (Some(top), Language::Chinese) => format!(
                "从 {} 开始保留 {} 层。输出示例：",
                components[top],
                last - top
            ),
            (Some(top), Language::English) => format!(
                "Keeps {} folders from {}. Example:",
                last - top,
                components[top]
            ),
        };
        if self.advanced {
            return Some(field(t("保留的文件夹", "Folders to keep"), cx).child(row).child(help_line(
                t("用表中首条路径示意层级，实际文件由筛选表达式决定。", "The first input path illustrates the levels. The filter determines the actual files."),
                Tone::Quiet, cx)));
        }
        let example = top.zip(destination).map(|(top, dir)| {
            let kept = components[top..last].join("/");
            let subdir = if self.unit == Unit::Media && self.species_folders {
                self.selected
                    .first()
                    .cloned()
                    .unwrap_or_else(|| "species".into())
            } else {
                String::new()
            };
            let name = format!(
                "{}{}",
                if self.rename { prefix.as_str() } else { "" },
                components[last]
            );
            let event_dir = if self.unit == Unit::Media {
                String::new()
            } else {
                format!("event_{}", self.matched.first_event)
            };
            let parts: Vec<&str> = [
                event_dir.as_str(),
                kept.as_str(),
                subdir.as_str(),
                name.as_str(),
            ]
            .into_iter()
            .filter(|p| !p.is_empty())
            .collect();
            let mut example = dir.to_path_buf();
            example.extend(parts);
            example.display().to_string()
        });
        Some(
            field(t("保留的文件夹", "Folders to keep"), cx)
                .child(row)
                .child(help_line(note, Tone::Quiet, cx))
                .when_some(example, |f, example| {
                    f.child(
                        div()
                            .font_family(mono)
                            .text_size(tokens.px("text-xs"))
                            .text_color(cx.theme().muted_foreground)
                            .child(example),
                    )
                }),
        )
    }
}

impl Render for ExtractForm {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = cx.tokens().clone();
        let csv = self.csv_path(cx);
        let output_dir = self.output_dir(csv.as_deref(), cx);
        let table_read = matches!(self.table, TableState::Read(_));

        let table_card = card(cx).child(accept_drop(
            field(t("标签表", "Tags table"), cx)
                .child(
                    crate::ui::field_row(cx)
                        .child(div().flex_1().min_w_0().child(crate::ui::text_input(
                            &self.csv,
                            self.locked,
                            cx,
                        )))
                        .child(
                            crate::ui::outline_button(
                                "choose-csv",
                                t("选择…", "Choose…"),
                                self.locked,
                                cx,
                            )
                            .on_click(
                                cx.listener(|this, _, window, cx| this.choose_csv(window, cx)),
                            ),
                        ),
                )
                .child(self.table_line(cx))
                .child(self.csv_check.clone()),
            &self.csv,
            cx,
        ));

        let choose_card = table_read.then(|| {
            let this = cx.entity().downgrade();
            let rating = rating_picker("extract-rating", &self.ratings, cx, move |ratings, cx| {
                let _ = this.update(cx, |this, cx| {
                    this.ratings = ratings;
                    this.refresh(cx);
                });
            });
            let mut modes = vec![t("物种与评分", "Species & ratings"), t("高级筛选", "Advanced")];
            if matches!(&self.table, TableState::Read(table) if table.has_events) {
                modes.extend([t("按物种选事件", "Events by species"), t("按编号选事件", "Events by ID")]);
            }
            let active = match self.unit {
                Unit::Media => usize::from(self.advanced),
                Unit::SpeciesEvents => 2,
                Unit::EventIds => 3,
            };
            let this = cx.entity().downgrade();
            let mode = segmented("extract-unit", &modes, active, cx, move |index, _, cx| {
                if index == active { return; }
                let _ = this.update(cx, |this, cx| {
                    let next = [Unit::Media, Unit::Media, Unit::SpeciesEvents, Unit::EventIds][index];
                    if this.unit != next {
                        if this.unit == Unit::Media {
                            this.media_keep_dirs = this.keep_dirs;
                            this.keep_dirs = Some(0);
                        } else if next == Unit::Media {
                            this.keep_dirs = this.media_keep_dirs;
                        }
                        this.selected.clear();
                        this.ratings.clear();
                    }
                    this.unit = next;
                    this.advanced = index == 1;
                    this.refresh(cx);
                });
            });
            let filters = card(cx).child(h_flex().child(mode));
            if self.advanced {
                return filters.child(field(t("筛选表达式", "Filter expression"), cx)
                    .child(crate::ui::text_input(&self.expression, self.locked, cx))
                    .child(help_line(t("可用 species、individual、rating、path、event、custom。用 and、or 和括号组合，运行时由 Serval 判断。",
                    "Combine species, individual, rating, path, event and custom with and, or and parentheses. Serval checks the expression at run time."), Tone::Quiet, cx)));
            }
            filters
                .child(
                    h_flex()
                        .items_start()
                        .gap(tokens.px("space-5"))
                        .child(div().flex_1().child(self.render_species(cx)))
                        .when(self.unit == Unit::Media, |row| {
                            row.child(div().w(px(260.)).child(rating))
                        }),
                )
                .children(self.render_summary(cx))
        });

        let keep_card = table_read.then(|| {
            card(cx).children(self.render_keep(output_dir.as_deref(), cx)).child(
                field(t("整理方式", "Organise"), cx)
                    .child(
                        h_flex()
                            .flex_wrap()
                            .gap(px(18.))
                            .when(self.unit == Unit::Media, |row| {
                                row.child(crate::ui::checkbox(
                                    "species-folders",
                                    t("按物种分子文件夹", "A folder per species"),
                                    self.species_folders,
                                    false,
                                    cx,
                                    cx.listener(|this, _, _, cx| {
                                        this.species_folders = !this.species_folders;
                                        cx.notify();
                                    }),
                                ))
                            })
                            .child(crate::ui::checkbox(
                                "rename",
                                t("文件名加上标签", "Add the tags to file names"),
                                self.rename,
                                false,
                                cx,
                                cx.listener(|this, _, _, cx| {
                                    this.rename = !this.rename;
                                    cx.notify();
                                }),
                            )),
                    )
                    .when(self.rename, |f| {
                        f.child(help_line(
                            t(
                                "文件名格式：物种__个体__原文件名，多个值用 + 连接，例如 雪豹+岩羊__SL01__IMG_0001.JPG",
                                "Names: species__individuals__original name, values joined by +, e.g. Snow leopard+Blue sheep__SL01__IMG_0001.JPG",
                            ),
                            Tone::Quiet,
                            cx,
                        ))
                    }),
            )
        });

        let output_card = card(cx).child(output_field(
            output_dir.as_deref(),
            self.custom_output.is_some(),
            cx,
            |this: &mut Self, path, cx| {
                this.custom_output = path;
                cx.notify();
            },
        ));
        v_flex()
            .gap(tokens.px("space-4"))
            .child(table_card)
            .children(choose_card)
            .children(keep_card)
            .child(output_card)
    }
}

/// A value in Serval's filter grammar: unquoted unless it would end the value early (`)`, ` and `, ` or `).
fn filter_value(value: &str) -> String {
    let lower = value.to_lowercase();
    if value.contains([')', '(', '"', '\'']) || lower.contains(" and ") || lower.contains(" or ") {
        if value.contains('"') {
            format!("'{value}'")
        } else {
            format!("\"{value}\"")
        }
    } else {
        value.to_string()
    }
}

/// A tag as part of a file or folder name: no path separators or characters some file systems reject (as Serval).
fn file_name_part(text: &str) -> String {
    text.chars()
        .map(|c| {
            if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            }
        })
        .collect::<String>()
        .trim()
        .to_string()
}

/// Media files plus their sidecars, as extract copies them.
fn size_of(paths: &[String]) -> u64 {
    paths
        .iter()
        .map(|path| {
            let path = Path::new(path);
            let media = if path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("xmp"))
            {
                path.with_extension("")
            } else {
                path.to_path_buf()
            };
            let sidecar = media.with_added_extension("xmp");
            [media, sidecar]
                .iter()
                .filter_map(|p| std::fs::metadata(p).ok())
                .map(|m| m.len())
                .sum::<u64>()
        })
        .sum()
}

fn size_text(bytes: u64) -> String {
    let units = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1000.0 && unit < units.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", units[unit])
    }
}

/// A table like the boards': 14,106 rows over 42 deployments, 2024-03-02 to 2024-06-28.
fn example_table() -> TagTable {
    let species: Vec<(String, usize)> = [
        ("雪豹", 1_212),
        ("兔狲", 288),
        ("岩羊", 2_031),
        ("赤狐", 644),
        ("", 5_880),
    ]
    .iter()
    .map(|(s, n)| (s.to_string(), *n))
    .chain((0..26).map(|i| {
        (
            format!("物种 {:02}", i + 1),
            155 + if i < 22 { 2 } else { 1 },
        )
    }))
    .collect();
    let start = 19_784; // 2024-03-02
    let mut records = Vec::new();
    let mut i = 0usize;
    for (name, n) in species {
        for _ in 0..n {
            let dep = i % 42;
            let col = ["a", "b", "c"][dep % 3];
            records.push(Record {
                event_id: String::new(),
                path: format!(
                    "/data/2024_spring/col_{col}/dep{:02}_col_{col}/100MEDIA/IMG_{:04}.JPG",
                    dep + 1,
                    i / 42 + 1
                ),
                time: Some((start + (i % 119) as i64) * 86_400 + 3600 * 7),
                species: name.clone(),
                individual: if name == "雪豹" && i.is_multiple_of(5) {
                    "SL01".into()
                } else {
                    String::new()
                },
                rating: ["", "3", "4", "5"][i % 4].into(),
            });
            i += 1;
        }
    }
    records.truncate(14_106);
    TagTable {
        records,
        camtrap_dp: false,
        has_events: false,
    }
}

#[cfg(test)]
mod tests {
    use super::{ExtractForm, Unit};
    use gpui_kit::TestAppContext;
    use gpui_kit::component::theme::ThemeMode;
    use std::path::Path;
    #[gpui_kit::test]
    fn media_filters_keep_disjoint_ratings_and_pass_expressions_as_one_argument(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(ThemeMode::Light, cx);
        });
        let (form, cx) = cx.add_window_view(ExtractForm::new);
        form.update_in(cx, |form, window, cx| {
            form.set_example(window, cx);
            form.keep_dirs = Some(0);
            form.selected = ["Fox".into()].into();
            form.ratings = [2, 4, 5].into();
            assert_eq!(
                form.filter(cx),
                Some(("advanced", "(sp:Fox) and (r:2-2 or r:4-5)".into()))
            );
            form.advanced = true;
            form.refresh(cx);
            assert!(form.plan(cx).ready.is_err());
            let query = "individual:F01 and rating:3-5";
            form.expression
                .update(cx, |input, cx| input.set_value(query, window, cx));
            let plan = form.plan(cx);
            assert!(plan.ready.is_ok());
            assert!(
                plan.args
                    .windows(4)
                    .any(|a| a == ["-f", "advanced", "-v", query])
            );
        });
    }

    #[gpui_kit::test]
    fn selected_event_copies_and_command_agree(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(ThemeMode::Light, cx);
        });
        let (form, cx) = cx.add_window_view(ExtractForm::new);
        form.update_in(cx, |form, window, cx| {
            let file =
                Path::new(env!("CARGO_MANIFEST_DIR")).join("Design/examples/events_species.csv");
            form.set_event_example(file.to_string_lossy().into_owned(), window, cx);
            assert_eq!((form.matched.events, form.matched.files), (2, 3));
            let plan = form.plan(cx);
            assert!(plan.ready.is_ok());
            assert!(plan.args.windows(2).any(|a| a == ["--unit", "event"]));
            assert!(!plan.args.iter().any(|s| s == "--progress"));
            let custom = Path::new("/exports/serval_extract");
            form.custom_output = Some(custom.to_path_buf());
            let selected = form.plan(cx);
            assert!(
                selected
                    .args
                    .windows(2)
                    .any(|a| a == ["-o", "/exports/serval_extract"])
            );
            form.custom_output = None;
            assert_eq!(form.plan(cx).args, plan.args);
            form.unit = Unit::EventIds;
            form.selected = ["1".to_string()].into();
            form.refresh(cx);
            assert_eq!((form.matched.events, form.matched.files), (1, 2));
            assert!(form.plan(cx).args.windows(2).any(|a| a == ["-f", "event"]));
            form.supports_events = false;
            assert!(form.plan(cx).ready.is_err());
        });
    }
}
