//! 媒体提取 Extract media: `serval extract` (boards: data.html extract-from-data, questions.html extract-keep-dirs,
//! run-states.html extract-*). The table is read first: species are chosen from the real values with counts, the
//! match is counted and sized before the run, and the kept folders are picked on a real path.

mod preview;
use super::Plan;
use super::form::{
    Tone, accept_drop, card, field, help_line, output_field, rating_picker, segmented,
};
use crate::i18n::{Language, count, language, t};
use crate::output;
use crate::repair::TableCheck;
use crate::table::{Record, TagTable, date_of};
use crate::theme::TokensExt;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use preview::{Choice, size_of};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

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
    sample_folder: String,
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
    all: bool,
    advanced: bool,
    calculating: bool,
    cancel: Arc<AtomicBool>,
    expression: Entity<InputState>,
    search_hits: Option<Vec<usize>>,
    list_scroll: UniformListScrollHandle,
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
    locked: bool,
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
            cx.subscribe_in(&csv, window, |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.csv_changed(window, cx);
                }
            }),
            cx.subscribe_in(&search, window, |this, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.update_search(cx);
                    this.list_scroll.scroll_to_item(0, ScrollStrategy::Top);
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
            all: false,
            advanced: false,
            calculating: false,
            cancel: Arc::default(),
            expression,
            search_hits: None,
            list_scroll: UniformListScrollHandle::new(),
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
        (!value.is_empty())
            .then(|| std::path::absolute(value).ok())
            .flatten()
    }

    pub fn set_csv(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        self.csv
            .update(cx, |input, cx| input.set_value(path, window, cx));
        self.csv_changed(window, cx);
    }

    fn csv_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.generation += 1;
        self.cancel.store(true, Ordering::Relaxed);
        self.all = false;
        let generation = self.generation;
        let Some(path) = self.csv_path(cx) else {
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
                self.level = table.level;
                self.list_scroll.scroll_to_item(0, ScrollStrategy::Top);
                self.search_hits = None;
                self.species.clear();
                self.untagged = 0;
                // Keep from the deployment folder down, as the board suggests; the user can change it.
                let depth = table
                    .sample_path()
                    .map(|p| p.split(['/', '\\']).count())
                    .unwrap_or(0);
                self.keep_dirs = self.level.map(|level| depth.saturating_sub(level + 1));
                self.selected.retain(|s| table.species.contains(s));
                self.table = TableState::Read(Arc::new(table));
            }
            Err(err) => self.table = TableState::Failed(err),
        }
        self.refresh(cx);
    }

    pub fn set_locked(&mut self, locked: bool, cx: &mut Context<Self>) {
        self.locked = locked;
        if locked {
            // Do not compete with the copy job for access to the media drive.
            self.cancel.store(true, Ordering::Relaxed);
        }
        cx.notify();
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.cancel.store(true, Ordering::Relaxed);
        self.matched = Matched::default();
        self.bytes = None;
        self.calculating = false;
        cx.notify();
        let TableState::Read(table) = &self.table else {
            return;
        };
        if self.advanced {
            return;
        }
        let table = table.clone();
        let base = self
            .csv_path(cx)
            .and_then(|p| p.parent().map(Path::to_owned))
            .unwrap_or_default();
        let choice = Choice {
            species_folders: self.species_folders,
            unit: self.unit,
            all: self.all,
            selected: self.selected.clone(),
            ratings: self.ratings.clone(),
        };
        self.calculating = true;
        self.cancel = Arc::default();
        let stop = self.cancel.clone();
        cx.spawn(async move |this, cx| {
            let worker_stop = stop.clone();
            let input = table.clone();
            let Some(preview) = cx
                .background_executor()
                .spawn(async move { choice.preview(&input, &worker_stop) })
                .await
            else {
                return;
            };
            if stop.load(Ordering::Relaxed) {
                return;
            }
            let files = preview.files;
            if this
                .update(cx, |this, cx| {
                    this.species = preview.labels;
                    this.update_search(cx);
                    this.untagged = preview.untagged;
                    this.matched = preview.matched;
                    this.calculating = false;
                    cx.notify();
                })
                .is_err()
                || files.is_empty()
            {
                return;
            }
            // Wait out rapid changes before touching the media drive. Counts already enable Run.
            cx.background_executor()
                .timer(std::time::Duration::from_millis(180))
                .await;
            if stop.load(Ordering::Relaxed) {
                return;
            }
            let worker_stop = stop.clone();
            let bytes = cx
                .background_executor()
                .spawn(async move { size_of(&table, &base, &files, &worker_stop) })
                .await;
            if !stop.load(Ordering::Relaxed) {
                let _ = this.update(cx, |this, cx| {
                    this.bytes = bytes;
                    cx.notify();
                });
            }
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
        if self.all {
            return Some((
                if self.unit == Unit::Media {
                    "path"
                } else {
                    "event"
                },
                "ALL_VALUES".into(),
            ));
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
        } else if self.all {
            name = "all".into();
        } else if !self.ratings.is_empty() {
            if !name.is_empty() {
                name.push('_');
            }
            name.push_str("rating");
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
            if !self.all {
                for value in self.selected.iter().skip(1) {
                    args.extend(["-v".into(), value.clone()]);
                }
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
            _ if self.calculating => Err(t("正在统计匹配项…", "Counting matches…").into()),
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
        // Serval interprets relative media paths from its working directory.
        let cwd = csv
            .as_deref()
            .and_then(Path::parent)
            .map(Path::to_owned)
            .unwrap_or_else(std::env::temp_dir);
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
        self.table_read(Ok(example_table()), cx);
    }

    fn table_line(&self, cx: &App) -> Div {
        match &self.table {
            TableState::Nothing => help_line(
                t(
                    "标签读取生成的标签表，或独立捕获生成的事件表",
                    "A tags table from Read tags or an events table from Capture",
                ),
                Tone::Quiet,
                cx,
            ),
            TableState::Reading => help_line(t("正在读取…", "Reading…"), Tone::Quiet, cx),
            TableState::Failed(err) => help_line(
                format!("{} {err}", t("无法读取：", "Cannot read:")),
                Tone::Danger,
                cx,
            ),
            TableState::Read(table) => {
                let range = table.dates;
                let species = table.species.len();
                let deployments = table.deployments;
                let mut parts = vec![match language() {
                    Language::Chinese => format!("{} 行", count(table.records.len())),
                    Language::English => format!("{} rows", count(table.records.len())),
                }];
                if self.unit == Unit::EventIds && !self.all && !self.calculating {
                    parts.push(format!(
                        "{} {}",
                        count(self.species.len()),
                        t("个事件", "events")
                    ));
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

    fn update_search(&mut self, cx: &App) {
        let query = self.search.read(cx).value().trim().to_lowercase();
        self.search_hits = (!query.is_empty()).then(|| {
            self.species
                .iter()
                .enumerate()
                .filter_map(|(i, (name, _))| name.to_lowercase().contains(&query).then_some(i))
                .collect()
        });
    }

    fn label_row(&self, i: usize, cx: &mut Context<Self>) -> Div {
        let tokens = cx.tokens().clone();
        let index = |i| self.search_hits.as_ref().map_or(i, |hits| hits[i]);
        let max = self.species[index(0)].1.max(1);
        let (name, n) = &self.species[index(i)];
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
                .w_full()
                .h(tokens.px("field-h"))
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
        row(checkbox.into_any_element(), *n, cx)
    }

    fn render_species(&self, cx: &mut Context<Self>) -> Div {
        let tokens = cx.tokens().clone();
        let total = self
            .search_hits
            .as_ref()
            .map_or(self.species.len(), Vec::len);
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
        if total != 0 {
            let rows = uniform_list(
                "extract-labels",
                total,
                cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                    range.map(|i| this.label_row(i, cx)).collect::<Vec<_>>()
                }),
            )
            .track_scroll(&self.list_scroll)
            .h(tokens.px("field-h") * total.min(VISIBLE_SPECIES) as f32);
            // Scrolling a long list must not move the entire form underneath the pointer.
            list = list.child(
                div()
                    .when(total > VISIBLE_SPECIES, |container| {
                        container.on_scroll(|_, _, cx| cx.stop_propagation())
                    })
                    .child(rows),
            );
        }
        if total > VISIBLE_SPECIES {
            list = list.child(help_line(
                format!(
                    "{} {}",
                    count(total),
                    t("项，滚动查看更多", "items, scroll for more")
                ),
                Tone::Quiet,
                cx,
            ));
        }
        if self.untagged > 0 && self.search_hits.is_none() {
            list = list.child(help_line(
                format!(
                    "{} · {}",
                    t("无物种标签", "No species tag"),
                    count(self.untagged)
                ),
                Tone::Quiet,
                cx,
            ));
        }
        list
    }

    fn render_summary(&self, cx: &App) -> Option<Div> {
        if self.calculating {
            return Some(help_line(
                t("正在统计匹配项…", "Counting matches…"),
                Tone::Quiet,
                cx,
            ));
        }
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
                self.matched.sample_folder.clone()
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
                .when(matches!(&self.table, TableState::Read(t) if t.relative_paths), |f| {
                    f.child(help_line(t("表中含相对路径。复制命令后，请在标签表所在的文件夹运行。",
                        "This table uses relative paths. Run the copied command from the table’s folder.").to_owned(),
                        Tone::Quiet,cx))
                })
                .child(self.csv_check.clone()),
            &self.csv,
            cx,
        ));

        let choose_card = table_read.then(|| {
            let this = cx.entity().downgrade();
            let rating = rating_picker("extract-rating", &self.ratings, self.locked, cx, move |ratings, cx| {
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
            let mode = segmented("extract-unit", &modes, active, cx, move |index, window, cx| {
                if index == active { return; }
                let _ = this.update(cx, |this, cx| {
                    let next = [Unit::Media, Unit::Media, Unit::SpeciesEvents, Unit::EventIds][index];
                    if this.unit != next {
                        this.search.update(cx, |input, cx| input.set_value("", window, cx));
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
                    this.all = false;
                    this.list_scroll.scroll_to_item(0, ScrollStrategy::Top);
                    this.search_hits = None;
                    this.species.clear();
                    this.untagged = 0;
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
            let filters = filters.child(crate::ui::checkbox(
                "extract-all",
                if self.unit == Unit::Media {
                    t("提取全部媒体（含未标注）", "Extract all media, including untagged files")
                } else {
                    t("提取全部事件（有事件编号的记录）", "Extract all numbered events")
                },
                self.all,
                self.locked,
                cx,
                cx.listener(|this, _, _, cx| {
                    this.all = !this.all;
                    this.refresh(cx);
                }),
            ));
            if self.all {
                return filters.children(self.render_summary(cx));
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
                                    self.locked,
                                    cx,
                                    cx.listener(|this, _, _, cx| {
                                        this.species_folders = !this.species_folders;
                                        this.refresh(cx);
                                    }),
                                ))
                            })
                            .child(crate::ui::checkbox(
                                "rename",
                                t("文件名加上标签", "Add the tags to file names"),
                                self.rename,
                                self.locked,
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
        .filter(|c| *c != '.')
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
    TagTable::new(records, false)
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
    fn all_includes_untagged_media_and_separates_numbered_events(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(ThemeMode::Light, cx);
        });
        let (form, cx) = cx.add_window_view(ExtractForm::new);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tags.csv");
        std::fs::write(&path, "path,species,rating,event_id,read_status\na/a.jpg,Fox,3,1,succeeded\na/a.jpg,Pika,3,2,succeeded\nb/b.jpg,,,,succeeded\nb/bad.jpg,Fox,5,3,failed\n").unwrap();
        form.update_in(cx, |form, window, cx| {
            form.custom_output = Some(dir.path().join("custom"));
            form.set_csv(path.display().to_string(), window, cx)
        });
        cx.run_until_parked();
        form.update_in(cx, |form, _, cx| {
            form.keep_dirs = Some(0);
            assert!(form.plan(cx).ready.is_err());
            form.ratings.insert(5);
            form.refresh(cx);
            form.all = true;
            form.refresh(cx);
            assert!(form.plan(cx).ready.is_err());
        });
        cx.run_until_parked();
        form.update_in(cx, |form, _, cx| {
            assert_eq!((form.matched.records, form.matched.files), (3, 2));
            assert_eq!(form.plan(cx).cwd, dir.path());
            let plan = form.plan(cx);
            assert!(plan.ready.is_ok());
            assert!(
                plan.args
                    .windows(4)
                    .any(|a| a == ["-f", "path", "-v", "ALL_VALUES"])
            );
            form.species_folders = true;
            form.refresh(cx);
        });
        cx.run_until_parked();
        form.update_in(cx, |form, _, cx| {
            assert_eq!(form.matched.files, 3);
            assert_eq!(form.matched.sample_folder, "Fox");
            form.unit = Unit::SpeciesEvents;
            form.supports_events = true;
            form.ratings.clear();
            form.selected = ["Fox".to_string(), "Pika".to_string()].into();
            form.refresh(cx);
        });
        cx.run_until_parked();
        form.update_in(cx, |form, _, cx| {
            assert_eq!((form.matched.events, form.matched.files), (2, 2));
            let plan = form.plan(cx);
            assert!(
                plan.args
                    .windows(6)
                    .any(|a| a == ["-f", "event", "-v", "ALL_VALUES", "--unit", "event"])
            );
            assert_eq!(plan.args.iter().filter(|arg| *arg == "-v").count(), 1);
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
        });
        cx.run_until_parked();
        form.update_in(cx, |form, _, cx| {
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
            assert_eq!(selected.cwd, plan.cwd);
            form.unit = Unit::EventIds;
            form.selected = ["1".to_string()].into();
            form.refresh(cx);
        });
        cx.run_until_parked();
        form.update_in(cx, |form, _, cx| {
            assert_eq!((form.matched.events, form.matched.files), (1, 2));
            assert!(form.plan(cx).args.windows(2).any(|a| a == ["-f", "event"]));
            form.supports_events = false;
            assert!(form.plan(cx).ready.is_err());
        });
    }
}
