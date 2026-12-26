//! 独立捕获 Independent captures: `serval capture` (board: questions.html, capture-ready). Every question Serval
//! asks is a field here; the table is read first, so the deployment level is chosen on a real path.

use super::Plan;
use super::form::{
    Tone, accept_drop, card, field, help_line, level_picker, output_field, segmented,
};
use crate::i18n::{Language, count, language, t};
use crate::output;
use crate::repair::TableCheck;
use crate::table::{CaptureTable, DEFAULT_EXCLUDED, PathLevels};
use crate::theme::TokensExt;
use crate::ui;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::path::{Path, PathBuf};

const DEFAULT_GAP: i64 = 30;
const ONE_WEEK_MINUTES: i64 = 10_080;

enum TableState {
    Nothing,
    Reading,
    Read(Box<CaptureTable>),
    Failed(String),
}

pub struct CaptureForm {
    csv: Entity<InputState>,
    csv_check: Entity<TableCheck>,
    gap: Entity<InputState>,
    table: TableState,
    from_last_independent: bool,
    by_individual: bool,
    event: bool,
    exclude: bool,
    camtrap_dp: bool,
    custom_output: Option<PathBuf>,
    show_deployments: bool,
    read_generation: usize,
    /// Its command is running: the inputs are disabled (the app also blocks the mouse).
    pub locked: bool,
    _subscriptions: Vec<Subscription>,
}

impl CaptureForm {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let csv = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t(
                "选择 tags.csv 或 Camtrap DP 的 observations.csv",
                "Choose tags.csv or a Camtrap DP observations.csv",
            ))
        });
        let gap = cx.new(|cx| InputState::new(window, cx).default_value(DEFAULT_GAP.to_string()));
        let subscriptions = vec![
            cx.subscribe_in(&csv, window, |this, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.csv_changed(cx);
                }
            }),
            cx.subscribe_in(&gap, window, |_, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
        ];
        CaptureForm {
            csv_check: cx.new(|cx| TableCheck::new(&csv, cx)),
            csv,
            gap,
            table: TableState::Nothing,
            from_last_independent: false,
            by_individual: false,
            event: false,
            exclude: true,
            camtrap_dp: false,
            custom_output: None,
            show_deployments: false,
            read_generation: 0,
            locked: false,
            _subscriptions: subscriptions,
        }
    }

    fn csv_path(&self, cx: &App) -> Option<PathBuf> {
        let value = self.csv.read(cx).value();
        let value = value.trim();
        (!value.is_empty()).then(|| PathBuf::from(value))
    }

    fn gap_minutes(&self, cx: &App) -> Option<i64> {
        self.gap
            .read(cx)
            .value()
            .trim()
            .parse::<i64>()
            .ok()
            .filter(|&g| g >= 1)
    }

    pub fn set_csv(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        self.csv
            .update(cx, |input, cx| input.set_value(path, window, cx));
        self.csv_changed(cx);
    }

    /// Read the table in the background once the path names a file.
    fn csv_changed(&mut self, cx: &mut Context<Self>) {
        self.read_generation += 1;
        let generation = self.read_generation;
        let Some(path) = self.csv_path(cx).filter(|p| p.is_file()) else {
            self.table = TableState::Nothing;
            cx.notify();
            return;
        };
        self.table = TableState::Reading;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let read = cx
                .background_executor()
                .spawn(async move { CaptureTable::read(&path) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.read_generation == generation {
                    this.table_read(read, cx);
                }
            });
        })
        .detach();
    }

    fn table_read(&mut self, read: Result<CaptureTable, String>, cx: &mut Context<Self>) {
        self.show_deployments = false;
        self.table = match read {
            Ok(table) => {
                self.camtrap_dp = table.camtrap_dp;
                TableState::Read(Box::new(table))
            }
            Err(err) => TableState::Failed(err),
        };
        cx.notify();
    }

    // A manual format override invalidates the inferred counts and folder picker.
    // Keep the original preview so switching back needs no second file read.
    fn preview_table(&self) -> Option<&CaptureTable> {
        match &self.table {
            TableState::Read(table) if table.camtrap_dp == self.camtrap_dp => Some(table),
            _ => None,
        }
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

    fn output_root(&self, csv: &Path) -> PathBuf {
        self.custom_output
            .clone()
            .unwrap_or_else(|| output::default_root(csv))
    }

    pub fn plan(&self, cx: &App) -> Plan {
        let csv = self.csv_path(cx);
        let gap = self.gap_minutes(cx);
        let mut args = vec!["capture".to_string()];
        args.extend(["--min-gap".into(), gap.unwrap_or(DEFAULT_GAP).to_string()]);
        let from = if self.from_last_independent {
            "last-independent"
        } else {
            "last-record"
        };
        args.extend(["--measure-from".into(), from.into()]);
        args.extend([
            "--by".into(),
            if self.by_individual {
                "individual"
            } else {
                "species"
            }
            .into(),
        ]);
        let paths = self.preview_table().and_then(|table| table.paths.as_ref());
        if self.camtrap_dp {
            args.push("--camtrap-dp".into());
        } else if let Some(level) = paths.and_then(|paths| paths.selected) {
            args.extend(["--deployment-level".into(), level.to_string()]);
        }
        if self.event {
            args.push("--event".into());
        }
        if !self.exclude {
            args.push("--no-exclude".into());
        }
        if let Some(csv) = &csv {
            args.push("-o".into());
            args.push(
                output::command_dir(&self.output_root(csv), "capture")
                    .to_string_lossy()
                    .into(),
            );
            args.push(csv.to_string_lossy().into());
        }
        let ready = match (&csv, &self.table) {
            (None, _) => Err(t("选择标签表", "choose the tags table").to_string()),
            (Some(path), TableState::Nothing) if !path.is_file() => {
                Err(t("找不到这个表格", "the table does not exist").to_string())
            }
            (_, TableState::Reading | TableState::Nothing) => {
                Err(t("正在读取表格…", "reading the table…").to_string())
            }
            (_, TableState::Failed(err)) => Err(format!(
                "{} {err}",
                t("表格无法读取：", "cannot read the table:")
            )),
            _ if gap.is_none() => Err(t(
                "时间间隔应为至少 1 分钟的整数",
                "the time interval must be a whole number of minutes, at least 1",
            )
            .to_string()),
            (_, TableState::Read(table)) if table.rows == 0 => {
                Err(t("表中没有可用记录", "no readable records").into())
            }
            _ if paths.is_some_and(|p| p.candidates.levels.is_empty()) => Err(t(
                "路径中没有可选择的布设层级",
                "no deployment folder level in the paths",
            )
            .into()),
            _ if paths.is_some_and(|p| p.selected.is_none()) => Err(t(
                "请在路径中选择布设所在的一层",
                "choose the deployment's level in the path",
            )
            .to_string()),
            _ if self.preview_table().is_none() => {
                Ok(t("已手动选择表格格式", "Input format selected manually").into())
            }
            (_, TableState::Read(table)) => Ok(match language() {
                Language::Chinese => format!(
                    "{} 个布设 · {} 分钟 · {}",
                    count(table.deployments.len()),
                    gap.unwrap_or(DEFAULT_GAP),
                    if self.by_individual {
                        "按个体"
                    } else {
                        "按物种"
                    }
                ),
                Language::English => format!(
                    "{} deployments · {} min · by {}",
                    count(table.deployments.len()),
                    gap.unwrap_or(DEFAULT_GAP),
                    if self.by_individual {
                        "individual"
                    } else {
                        "species"
                    }
                ),
            }),
        };
        let cwd = csv
            .as_ref()
            .map(|csv| self.output_root(csv))
            .and_then(|root| {
                root.ancestors()
                    .find(|dir| dir.is_dir())
                    .map(Path::to_path_buf)
            })
            .unwrap_or_else(std::env::temp_dir);
        Plan { args, cwd, ready }
    }

    /// The values remembered for the next launch.
    pub fn values(&self, cx: &App) -> Vec<(&'static str, String)> {
        let flag = |b: bool| if b { "1" } else { "0" }.to_string();
        vec![
            ("min_gap", self.gap.read(cx).value().to_string()),
            ("last_independent", flag(self.from_last_independent)),
            ("individual", flag(self.by_individual)),
            ("event", flag(self.event)),
            ("exclude", flag(self.exclude)),
        ]
    }

    pub fn restore(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let settings = cx.default_global::<crate::settings::Settings>().clone();
        let value = |field: &str| settings.form_value("capture", field);
        self.from_last_independent = value("last_independent") == Some("1");
        self.by_individual = value("individual") == Some("1");
        self.event = value("event") != Some("0");
        self.exclude = value("exclude") != Some("0");
        if let Some(gap) = value("min_gap").filter(|v| !v.is_empty()) {
            self.gap
                .update(cx, |input, cx| input.set_value(gap.to_string(), window, cx));
        }
    }

    /// Fill the form for the capture-ready design state, with a table like the board's.
    pub fn set_example(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let path = "/data/2024_spring_serval_output/serval_observe/tags_2024_spring.csv";
        self.csv.update(cx, |input, cx| {
            input.set_value(path.to_string(), window, cx)
        });
        self.event = true;
        self.read_generation += 1; // the example table is not read from disk
        self.table_read(Ok(example_table()), cx);
    }

    fn table_line(&self, cx: &App) -> Option<Div> {
        Some(match &self.table {
            TableState::Nothing => match self.csv_path(cx) {
                Some(path) if !path.is_file() => help_line(
                    t("找不到这个表格", "This table does not exist"),
                    Tone::Danger,
                    cx,
                ),
                _ => help_line(
                    t(
                        "也可选择 Camtrap DP 的 observations.csv",
                        "A Camtrap DP observations.csv works too",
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
                let rows = count(table.rows);
                if self.preview_table().is_none() {
                    let hint = if self.camtrap_dp {
                        t(
                            "将按 Camtrap DP 读取，请确认表中包含 deploymentID 和 eventStart。",
                            "Using Camtrap DP. Check that deploymentID and eventStart are present.",
                        )
                    } else {
                        t(
                            "将按普通标签表读取，请确认表中包含 path 和 datetime。",
                            "Using a tags table. Check that path and datetime are present.",
                        )
                    };
                    return Some(help_line(hint, Tone::Quiet, cx));
                }
                let text = match (language(), table.camtrap_dp) {
                    (Language::Chinese, false) if table.paths.is_none() => {
                        format!("{rows} 行 · 按 deploymentID 预览布设")
                    }
                    (Language::English, false) if table.paths.is_none() => {
                        format!("{rows} rows · deployments from deploymentID")
                    }
                    (Language::Chinese, false) => {
                        format!("{rows} 行 · 也可选择 Camtrap DP 的 observations.csv")
                    }
                    (Language::Chinese, true) => {
                        format!(
                            "{rows} 行 · Camtrap DP 观测表 · 按 deploymentID 预览布设，运行时再筛选记录"
                        )
                    }
                    (Language::English, false) => {
                        format!("{rows} rows · a Camtrap DP observations.csv works too")
                    }
                    (Language::English, true) => format!(
                        "{rows} rows · Camtrap DP · deployments from deploymentID before filtering"
                    ),
                };
                help_line(text, Tone::Quiet, cx)
            }
        })
    }

    fn render_level(&self, paths: &PathLevels, cx: &mut Context<Self>) -> Div {
        if paths.candidates.levels.is_empty() {
            return help_line(
                t(
                    "路径中没有可选择的布设层级",
                    "No deployment folder level in the paths",
                ),
                Tone::Danger,
                cx,
            );
        }
        let mut picker =
            field(t("布设所在的文件夹层级", "Deployment folder level"), cx).child(level_picker(
                &paths.sample,
                paths.selected,
                cx,
                |this: &mut Self, index, cx| {
                    if let TableState::Read(table) = &mut this.table {
                        table.select(index);
                        cx.notify();
                    }
                },
            ));
        let Some(level) = paths.level() else {
            return picker.child(help_line(
                if paths.mixed_depths {
                    t(
                        "路径深度不一致，请从较深的样例路径中选择布设层级。",
                        "Paths have different depths. Choose a level on the deepest sample.",
                    )
                } else {
                    t(
                        "请选择代表布设的文件夹层级。",
                        "Choose the deployment folder level.",
                    )
                },
                Tone::Quiet,
                cx,
            ));
        };
        let auto = paths.candidates.suggested == paths.selected;
        let n = count(level.directory_count());
        let note = match language() {
            Language::Chinese => format!(
                "已{}选择第 {} 层 · 表中 {n} 个布设",
                if auto { "自动" } else { "" },
                level.index
            ),
            Language::English => format!(
                "Level {} {} · {n} deployments in the table",
                level.index,
                if auto { "detected" } else { "selected" }
            ),
        };
        picker = picker.child(help_line(note, Tone::Quiet, cx));
        if let Some(examples) = level.collisions.values().next() {
            let pair = examples
                .iter()
                .take(2)
                .cloned()
                .collect::<Vec<_>>()
                .join(t("、", ", "));
            let warning = match language() {
                Language::Chinese => {
                    format!("发现同名布设，已按上级路径分开统计（{pair}）。请核对层级。")
                }
                Language::English => format!(
                    "Repeated names are counted separately by parent path ({pair}). Check the selected level."
                ),
            };
            picker = picker.child(
                help_line(warning, Tone::Quiet, cx).text_color(cx.tokens().color("warning")),
            );
        }
        picker
    }

    /// 查看布设: the deployment names the chosen level gives, with record counts, so a wrong level shows.
    fn render_deployments(&self, table: &CaptureTable, cx: &mut Context<Self>) -> Div {
        const SHOWN: usize = 300;
        let tokens = cx.tokens().clone();
        let toggle = div()
            .id("show-deployments")
            .cursor_pointer()
            .text_size(tokens.px("text-sm"))
            .text_color(tokens.color("accent"))
            .child(match (self.show_deployments, language()) {
                (false, Language::Chinese) => {
                    format!("▸ 查看布设（{}）", count(table.deployments.len()))
                }
                (false, Language::English) => {
                    format!(
                        "▸ Show the deployments ({})",
                        count(table.deployments.len())
                    )
                }
                (true, Language::Chinese) => "▾ 收起布设".to_string(),
                (true, Language::English) => "▾ Hide the deployments".to_string(),
            })
            .on_click(cx.listener(|this, _, _, cx| {
                this.show_deployments = !this.show_deployments;
                cx.notify();
            }));
        let mut list = v_flex().gap(tokens.px("space-2")).child(toggle);
        if self.show_deployments {
            let hidden = table.deployments.len().saturating_sub(SHOWN);
            list = list.child(
                h_flex()
                    .flex_wrap()
                    .gap(tokens.px("space-2"))
                    .text_size(tokens.px("text-sm"))
                    .children(table.deployments.iter().take(SHOWN).map(|(name, n)| {
                        h_flex()
                            .gap(tokens.px("space-1"))
                            .px(tokens.px("space-2"))
                            .py(px(2.))
                            .rounded(tokens.px("radius-sm"))
                            .bg(cx.theme().muted)
                            .child(name.clone())
                            .child(
                                div()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(count(*n)),
                            )
                    }))
                    .when(hidden > 0, |row| {
                        row.child(help_line(
                            match language() {
                                Language::Chinese => format!("… 另外 {} 个", count(hidden)),
                                Language::English => format!("… {} more", count(hidden)),
                            },
                            Tone::Quiet,
                            cx,
                        ))
                    }),
            );
        }
        list
    }
}

impl Render for CaptureForm {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = cx.tokens().clone();
        let csv = self.csv_path(cx);
        let output_root = csv.as_ref().map(|csv| self.output_root(csv));
        let gap = self.gap_minutes(cx);

        let table_card = card(cx)
            .child(accept_drop(
                field(t("标签表", "Tags table"), cx)
                    .child(
                        ui::field_row(cx)
                            .child(div().flex_1().min_w_0().child(ui::text_input(
                                &self.csv,
                                self.locked,
                                cx,
                            )))
                            .child(
                                ui::outline_button(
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
                    .children(self.table_line(cx))
                    .child(self.csv_check.clone()),
                &self.csv,
                cx,
            ))
            .when_some(self.preview_table(), |mut card, table| {
                if let Some(paths) = &table.paths {
                    card = card.child(self.render_level(paths, cx));
                }
                if table.skipped > 0 {
                    let n = count(table.skipped);
                    let note = match (language(), table.paths.is_some()) {
                        (Language::Chinese, true) => {
                            format!("{n} 行路径缺少所选层级，不参与统计。")
                        }
                        (Language::Chinese, false) => {
                            format!("{n} 行缺少 deploymentID，不参与统计。")
                        }
                        (Language::English, true) => {
                            format!("{n} rows lack the selected folder level and will be skipped.")
                        }
                        (Language::English, false) => {
                            format!("{n} rows without deploymentID will be skipped.")
                        }
                    };
                    card = card.child(
                        help_line(note, Tone::Quiet, cx).text_color(cx.tokens().color("warning")),
                    );
                }
                card.when(!table.deployments.is_empty(), |card| {
                    card.child(self.render_deployments(table, cx))
                })
            });

        let gap_field = field(t("时间间隔", "Time interval"), cx)
            .child(
                h_flex()
                    .items_center()
                    .gap(tokens.px("space-3"))
                    .child(
                        div().w(px(110.)).child(
                            ui::text_input(&self.gap, self.locked, cx)
                                .cleanable(false)
                                .suffix(
                                    div()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(t("分钟", "min")),
                                ),
                        ),
                    )
                    .child(help_line(
                        t(
                            "同一布设、同一物种的两条记录相隔不少于此时间，才算两次独立捕获。",
                            "Two records of one species at one deployment count as two captures only this far apart.",
                        ),
                        Tone::Quiet,
                        cx,
                    )),
            )
            .when(gap.is_none(), |f| {
                f.child(help_line(t("请输入至少 1 分钟的整数。", "Enter a whole number of minutes, at least 1."), Tone::Danger, cx))
            })
            .when(gap.is_some_and(|g| g > ONE_WEEK_MINUTES), |f| {
                f.child(help_line(t("间隔超过一周，异常值。", "Over a week: an unusual value."), Tone::Quiet, cx))
            });

        let measure_help = if self.from_last_independent {
            t(
                "只在已计为独立的记录处重新计时。",
                "Only records already counted as independent restart the clock.",
            )
        } else {
            t(
                "每条记录都重新计时（默认）。",
                "Every record restarts the clock (default).",
            )
        };
        let measure = field(t("间隔从哪条记录算起", "Measure the interval from"), cx)
            .child(h_flex().child(segmented(
                "capture-measure",
                &[
                    t("上一条记录", "Previous record"),
                    t("上一条独立记录", "Previous independent"),
                ],
                usize::from(self.from_last_independent),
                cx,
                {
                    let this = cx.entity().downgrade();
                    move |index, _, cx| {
                        let _ = this.update(cx, |this, cx| {
                            this.from_last_independent = index == 1;
                            cx.notify();
                        });
                    }
                },
            )))
            .child(help_line(measure_help, Tone::Quiet, cx));

        let by = field(t("分析对象", "Analyse by"), cx).child(h_flex().child(segmented(
            "capture-by",
            &[t("物种", "Species"), t("个体", "Individual")],
            self.by_individual as usize,
            cx,
            {
                let this = cx.entity().downgrade();
                move |index, _, cx| {
                    let _ = this.update(cx, |this, cx| {
                        this.by_individual = index == 1;
                        cx.notify();
                    });
                }
            },
        )));

        let excluded = DEFAULT_EXCLUDED.join(t("、", ", "));
        let options = field(t("其他选项", "Other options"), cx)
            .child(ui::checkbox(
                "event",
                t("生成事件编号", "Add event IDs"),
                self.event,
                false,
                cx,
                cx.listener(|this, _, _, cx| {
                    this.event = !this.event;
                    cx.notify();
                }),
            ))
            .child(
                v_flex()
                    .gap(px(0.))
                    .child(ui::checkbox(
                        "exclude",
                        t("排除默认标签", "Leave out the default tags"),
                        self.exclude,
                        false,
                        cx,
                        cx.listener(|this, _, _, cx| {
                            this.exclude = !this.exclude;
                            cx.notify();
                        }),
                    ))
                    .child(div().pl(px(22.)).child(help_line(
                        format!("{excluded} {}", t("不计入分析", "are not counted")),
                        Tone::Quiet,
                        cx,
                    ))),
            )
            .child(ui::checkbox(
                "camtrap-dp",
                t(
                    "输入是 Camtrap DP 的观测表",
                    "The input is a Camtrap DP observations table",
                ),
                self.camtrap_dp,
                self.locked,
                cx,
                cx.listener(|this, _, _, cx| {
                    this.camtrap_dp = !this.camtrap_dp;
                    cx.notify();
                }),
            ));

        let rule_card = card(cx)
            .child(gap_field)
            .child(measure)
            .child(by)
            .child(options);
        let output_card = card(cx).child(output_field(
            output_root.as_deref(),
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
            .child(rule_card)
            .child(output_card)
    }
}

/// A table like the board: 42 deployments and 14,106 rows.
fn example_table() -> CaptureTable {
    let paths: Vec<_> = (0..14_106)
        .map(|i| {
            let dep = i % 42;
            let col = ["a", "b", "c"][dep % 3];
            format!(
                "/data/2024_spring/col_{col}/dep{:02}_col_{col}/100MEDIA/IMG_{:04}.JPG",
                dep + 1,
                i / 42 + 1
            )
        })
        .collect();
    let rows = paths.len();
    CaptureTable::from_paths(paths, rows)
}
