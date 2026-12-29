//! 物种名替换 Translate species: `serval translate` (board: data.html translate-coverage). The columns come from the
//! taglist's header, and before Run every species in the table is checked against the taglist the way Serval
//! checks it, so a missing translation is fixed before the run instead of failing it.

use super::Plan;
use super::form::{Tone, accept_drop, card, field, help_line, output_field};
use crate::i18n::{Language, count, language, t};
use crate::output;
use crate::repair::TableCheck;
use crate::table::Csv;
use crate::theme::TokensExt;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

/// How the table's species meet the taglist (Serval's rules in `tags_csv_translate`).
#[derive(Debug, Default, PartialEq)]
pub struct Coverage {
    pub species: usize,
    /// Species not in the taglist's `from` column, with their row counts.
    pub missing: Vec<(String, usize)>,
    /// Species whose `to` value is empty.
    pub untranslated: Vec<(String, usize)>,
    /// `from` values listed more than once in the taglist.
    pub repeated: Vec<String>,
}

impl Coverage {
    pub fn ok(&self) -> bool {
        self.missing.is_empty() && self.untranslated.is_empty() && self.repeated.is_empty()
    }
}

#[derive(Default)]
struct Species {
    rows: usize,
    counts: BTreeMap<String, usize>,
}

impl Species {
    fn read(path: &Path) -> Result<Self, String> {
        use crate::table::read_error;
        let mut reader = csv::ReaderBuilder::new()
            .flexible(true)
            .from_path(path)
            .map_err(read_error)?;
        let column = reader
            .headers()
            .map_err(read_error)?
            .iter()
            .position(|s| s.trim_start_matches('\u{feff}').trim() == "species")
            .ok_or_else(|| t("表中没有 species 列", "Missing species column").to_string())?;
        let mut row = csv::StringRecord::new();
        let mut table = Self::default();
        while reader.read_record(&mut row).map_err(read_error)? {
            table.rows += 1;
            let name = row.get(column).unwrap_or_default().trim();
            if !name.is_empty() {
                if let Some(n) = table.counts.get_mut(name) {
                    *n += 1;
                } else {
                    table.counts.insert(name.to_owned(), 1);
                }
            }
        }
        Ok(table)
    }
}

fn coverage(table: &Species, taglist: &Csv, from: &str, to: &str) -> Coverage {
    let species = &table.counts;
    let (from_column, to_column) = (taglist.column(from), taglist.column(to));
    let mut translations: HashMap<&str, &str> = HashMap::new();
    let mut repeated = Vec::new();
    for row in &taglist.rows {
        let key = taglist.cell(row, from_column);
        if key.is_empty() {
            continue;
        }
        if translations
            .insert(key, taglist.cell(row, to_column))
            .is_some()
            && !repeated.contains(&key.to_string())
        {
            repeated.push(key.to_string());
        }
    }
    let mut coverage = Coverage {
        species: species.len(),
        repeated,
        ..Default::default()
    };
    for (name, rows) in species {
        match translations.get(name.as_str()) {
            None => coverage.missing.push((name.clone(), *rows)),
            Some(&"") => coverage.untranslated.push((name.clone(), *rows)),
            Some(_) => {}
        }
    }
    coverage
}

enum Files {
    Nothing,
    Read(Species, Box<Csv>),
    Failed(String),
}

pub struct TranslateForm {
    table: Entity<InputState>,
    taglist: Entity<InputState>,
    checks: [Entity<TableCheck>; 2],
    files: Files,
    loading: Option<Task<()>>,
    coverage: Option<Coverage>,
    from: Option<String>,
    to: Option<String>,
    custom_output: Option<PathBuf>,
    /// Its command is running: the inputs are disabled (the app also blocks the mouse).
    pub locked: bool,
    _subscriptions: Vec<Subscription>,
}

impl TranslateForm {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let table = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("选择或拖入 tags.csv", "Choose or drop tags.csv"))
        });
        let taglist = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t(
                "选择物种名录（例如 taglist_maze.csv）",
                "Choose the species list (e.g. taglist_maze.csv)",
            ))
        });
        let subscriptions = [&table, &taglist]
            .into_iter()
            .map(|input| {
                cx.subscribe_in(input, window, |this, _, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::Change) {
                        this.check(cx);
                    }
                })
            })
            .collect();
        TranslateForm {
            checks: [
                cx.new(|cx| TableCheck::new(&table, cx)),
                cx.new(|cx| TableCheck::new(&taglist, cx)),
            ],
            table,
            taglist,
            files: Files::Nothing,
            loading: None,
            coverage: None,
            from: None,
            to: None,
            custom_output: None,
            locked: false,
            _subscriptions: subscriptions,
        }
    }

    fn path(input: &Entity<InputState>, cx: &App) -> Option<PathBuf> {
        let value = input.read(cx).value();
        let value = value.trim();
        (!value.is_empty())
            .then(|| std::path::absolute(value).ok())
            .flatten()
    }

    fn check(&mut self, cx: &mut Context<Self>) {
        self.loading = None;
        self.files = Files::Nothing;
        self.coverage = None;
        cx.notify();
        let (Some(table), Some(taglist)) =
            (Self::path(&self.table, cx), Self::path(&self.taglist, cx))
        else {
            return;
        };
        self.loading = Some(cx.spawn(async move |this, cx| {
            let files = cx
                .background_executor()
                .spawn(async move { Ok((Species::read(&table)?, Csv::read(&taglist)?)) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.loading = None;
                this.files = match files {
                    Ok((table, taglist)) => {
                        let has = |name: &Option<String>| {
                            name.as_ref().is_some_and(|n| taglist.header.contains(n))
                        };
                        if !has(&this.from) {
                            this.from = ["tag"]
                                .iter()
                                .map(|s| s.to_string())
                                .find(|s| taglist.header.contains(s))
                                .or_else(|| taglist.header.first().cloned());
                        }
                        if !has(&this.to) {
                            this.to = ["tagCN"]
                                .iter()
                                .map(|s| s.to_string())
                                .find(|s| taglist.header.contains(s))
                                .or_else(|| taglist.header.get(1).cloned());
                        }
                        Files::Read(table, Box::new(taglist))
                    }
                    Err(err) => Files::Failed(err),
                };
                this.coverage = this.calculate_coverage();
                cx.notify();
            });
        }));
    }

    fn calculate_coverage(&self) -> Option<Coverage> {
        let Files::Read(table, taglist) = &self.files else {
            return None;
        };
        Some(coverage(
            table,
            taglist,
            self.from.as_deref()?,
            self.to.as_deref()?,
        ))
    }

    fn output_dir(&self, input: Option<&Path>) -> Option<PathBuf> {
        output::destination(input, "translate", self.custom_output.as_deref())
    }

    pub fn plan(&self, cx: &App) -> Plan {
        let table = Self::path(&self.table, cx);
        let taglist = Self::path(&self.taglist, cx);
        let mut args = vec!["translate".to_string()];
        if let Some(taglist) = &taglist {
            args.extend(["-t".into(), taglist.to_string_lossy().into()]);
        }
        if let (Some(from), Some(to)) = (&self.from, &self.to) {
            args.extend(["--from".into(), from.clone(), "--to".into(), to.clone()]);
        }
        if let (Some(table), Some(dir)) = (&table, self.output_dir(table.as_deref())) {
            args.extend([
                "-o".into(),
                dir.to_string_lossy().into(),
                table.to_string_lossy().into(),
            ]);
        }
        let coverage = self.coverage.as_ref();
        let ready = match (&table, &taglist, &self.files) {
            (None, _, _) => Err(t("选择要替换的表", "choose the table to translate").to_string()),
            (_, None, _) => Err(t("选择物种名录", "choose the species list").to_string()),
            (_, _, Files::Failed(err)) => {
                Err(format!("{} {err}", t("表格无法读取：", "cannot read:")))
            }
            _ if self.loading.is_some() => Err(t("正在读取…", "Reading…").into()),
            (_, _, Files::Nothing) => Err(t("表格不存在", "a table does not exist").to_string()),
            _ if self.from == self.to => {
                Err(t("选择两个不同的列", "choose two different columns").to_string())
            }
            _ => match coverage {
                Some(c) if !c.ok() => Err(match language() {
                    Language::Chinese => format!(
                        "{} 个物种无法替换",
                        c.missing.len() + c.untranslated.len() + c.repeated.len()
                    ),
                    Language::English => format!(
                        "{} species cannot be replaced",
                        c.missing.len() + c.untranslated.len() + c.repeated.len()
                    ),
                }),
                Some(c) => Ok(match language() {
                    Language::Chinese => format!("{} 个物种都能替换", count(c.species)),
                    Language::English => {
                        format!("all {} species can be replaced", count(c.species))
                    }
                }),
                None => Err(t("选择列", "choose the columns").to_string()),
            },
        };
        let cwd = output::working_dir(table.as_deref(), self.custom_output.as_deref());
        Plan { args, cwd, ready }
    }

    pub fn values(&self, cx: &App) -> Vec<(&'static str, String)> {
        vec![
            ("taglist", self.taglist.read(cx).value().to_string()),
            ("from", self.from.clone().unwrap_or_default()),
            ("to", self.to.clone().unwrap_or_default()),
        ]
    }

    pub fn restore(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let settings = cx.default_global::<crate::settings::Settings>().clone();
        let value = |field: &str| {
            settings
                .form_value("translate", field)
                .filter(|v| !v.is_empty())
                .map(str::to_string)
        };
        self.from = value("from");
        self.to = value("to");
        // The taglist is a reference file, usually the same for every table: the one path remembered.
        if let Some(path) = value("taglist") {
            self.taglist
                .update(cx, |input, cx| input.set_value(path, window, cx));
        }
        self.check(cx);
    }

    fn column_chips(
        &self,
        id: &'static str,
        chosen: Option<&String>,
        cx: &mut Context<Self>,
    ) -> Div {
        let tokens = cx.tokens().clone();
        let Files::Read(_, taglist) = &self.files else {
            return div();
        };
        let mut row = h_flex().flex_wrap().gap(tokens.px("space-1"));
        for (i, name) in taglist.header.iter().enumerate() {
            let selected = chosen == Some(name);
            let name = name.clone();
            row = row.child(
                div()
                    .id((id, i))
                    .px(tokens.px("space-2"))
                    .py(px(3.))
                    .rounded(tokens.px("radius-sm"))
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_size(tokens.px("text-sm"))
                    .font_medium()
                    .cursor_pointer()
                    .map(|chip| {
                        if selected {
                            chip.bg(tokens.color("segmented-active-bg"))
                                .border_1()
                                .border_color(tokens.color("accent"))
                                .text_color(tokens.color("segmented-active-fg"))
                        } else {
                            chip.bg(tokens.color("surface"))
                                .border_1()
                                .border_color(tokens.color("input-border"))
                        }
                    })
                    .child(name.clone())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if id == "from" {
                            this.from = Some(name.clone());
                        } else {
                            this.to = Some(name.clone());
                        }
                        this.coverage = this.calculate_coverage();
                        cx.notify();
                    })),
            );
        }
        row
    }

    fn coverage_notice(&self, cx: &mut Context<Self>) -> Option<Div> {
        let coverage = self.coverage.as_ref()?;
        let tokens = cx.tokens().clone();
        if coverage.ok() {
            return Some(help_line(
                match language() {
                    Language::Chinese => {
                        format!("表中 {} 个物种都在物种名录。", count(coverage.species))
                    }
                    Language::English => format!(
                        "All {} species in the table are in the species list.",
                        count(coverage.species)
                    ),
                },
                Tone::Quiet,
                cx,
            ));
        }
        let list = |items: &[(String, usize)]| {
            items
                .iter()
                .take(30)
                .map(|(name, rows)| match language() {
                    Language::Chinese => format!("{name}（{} 行）", count(*rows)),
                    Language::English => format!("{name} ({} rows)", count(*rows)),
                })
                .collect::<Vec<_>>()
                .join(t("、", ", "))
        };
        let mut lines = Vec::new();
        if !coverage.missing.is_empty() {
            lines.push(match language() {
                Language::Chinese => format!(
                    "{} 个物种中有 {} 个不在物种名录里：{}",
                    count(coverage.species),
                    coverage.missing.len(),
                    list(&coverage.missing)
                ),
                Language::English => format!(
                    "{} of {} species are not in the species list: {}",
                    coverage.missing.len(),
                    count(coverage.species),
                    list(&coverage.missing)
                ),
            });
        }
        if !coverage.untranslated.is_empty() {
            lines.push(match language() {
                Language::Chinese => format!(
                    "{} 个物种的目标值为空：{}",
                    coverage.untranslated.len(),
                    list(&coverage.untranslated)
                ),
                Language::English => format!(
                    "{} species have an empty target: {}",
                    coverage.untranslated.len(),
                    list(&coverage.untranslated)
                ),
            });
        }
        if !coverage.repeated.is_empty() {
            lines.push(match language() {
                Language::Chinese => {
                    format!("物种名录里重复出现：{}", coverage.repeated.join("、"))
                }
                Language::English => format!(
                    "Listed more than once in the species list: {}",
                    coverage.repeated.join(", ")
                ),
            });
        }
        Some(
            v_flex()
                .gap(tokens.px("space-2"))
                .p(tokens.px("space-4"))
                .rounded(tokens.px("radius-sm"))
                .bg(tokens.color("warning-soft"))
                .children(
                    lines
                        .into_iter()
                        .map(|line| div().text_size(tokens.px("text-sm")).child(line)),
                )
                .child(
                    h_flex()
                        .gap(tokens.px("space-2"))
                        .child(help_line(
                            t(
                                "可在物种名录里补充后重新检查。",
                                "Add them to the species list, then check again.",
                            ),
                            Tone::Quiet,
                            cx,
                        ))
                        .child(
                            Button::new("recheck")
                                .outline()
                                .compact()
                                .label(t("重新检查", "Check again"))
                                .on_click(cx.listener(|this, _, _, cx| this.check(cx))),
                        ),
                ),
        )
    }
}

impl Render for TranslateForm {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = cx.tokens().clone();
        let table = Self::path(&self.table, cx);
        let output_dir = self.output_dir(table.as_deref());
        let locked = self.locked;
        let path_row =
            |input: &Entity<InputState>, id: &'static str, which: usize, cx: &mut Context<Self>| {
                crate::ui::field_row(cx)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(crate::ui::text_input(input, locked, cx)),
                    )
                    .child(
                        crate::ui::outline_button(id, t("选择…", "Choose…"), locked, cx).on_click(
                            cx.listener(move |this, _, window, cx| {
                                let input = if which == 0 {
                                    this.table.clone()
                                } else {
                                    this.taglist.clone()
                                };
                                let paths = cx.prompt_for_paths(PathPromptOptions {
                                    files: true,
                                    directories: false,
                                    multiple: false,
                                    prompt: None,
                                });
                                cx.spawn_in(window, async move |_, cx| {
                                    if let Ok(Ok(Some(paths))) = paths.await
                                        && let Some(path) = paths.into_iter().next()
                                    {
                                        let _ = input.update_in(cx, |input, window, cx| {
                                            input.set_value(
                                                path.to_string_lossy().to_string(),
                                                window,
                                                cx,
                                            );
                                            cx.emit(InputEvent::Change);
                                        });
                                    }
                                })
                                .detach();
                            }),
                        ),
                    )
            };
        let read = match &self.files {
            Files::Read(table, taglist) => Some((table.rows, taglist.rows.len())),
            _ => None,
        };
        let mut files = card(cx)
            .child(accept_drop(
                field(t("要替换的表", "Table to translate"), cx)
                    .child(path_row(&self.table, "choose-table", 0, cx))
                    .child(self.checks[0].clone())
                    .when_some(read, |f, (rows, _)| {
                        f.child(help_line(
                            match language() {
                                Language::Chinese => format!("{} 行", count(rows)),
                                Language::English => format!("{} rows", count(rows)),
                            },
                            Tone::Quiet,
                            cx,
                        ))
                    }),
                &self.table,
                cx,
            ))
            .child(accept_drop(
                field(t("物种名录", "Species list"), cx)
                    .child(path_row(&self.taglist, "choose-taglist", 1, cx))
                    .child(self.checks[1].clone())
                    .when_some(read, |f, (_, tags)| {
                        f.child(help_line(
                            match language() {
                                Language::Chinese => format!("{} 个标签", count(tags)),
                                Language::English => format!("{} tags", count(tags)),
                            },
                            Tone::Quiet,
                            cx,
                        ))
                    }),
                &self.taglist,
                cx,
            ));
        if let Files::Failed(err) = &self.files {
            files = files.child(help_line(
                format!("{} {err}", t("无法读取：", "Cannot read:")),
                Tone::Danger,
                cx,
            ));
        }
        let columns = matches!(self.files, Files::Read(..)).then(|| {
            let (from, to) = (self.from.clone(), self.to.clone());
            card(cx)
                .child(
                    field(t("从这一列", "From the column"), cx).child(self.column_chips(
                        "from",
                        from.as_ref(),
                        cx,
                    )),
                )
                .child(
                    field(t("换成这一列", "To the column"), cx).child(self.column_chips(
                        "to",
                        to.as_ref(),
                        cx,
                    )),
                )
                .children(self.coverage_notice(cx))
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
            .child(files)
            .children(columns)
            .child(output_card)
    }
}

#[cfg(test)]
mod tests {
    use super::{Coverage, coverage};
    use crate::table::Csv;

    #[test]
    fn coverage_finds_what_serval_would_refuse() {
        let csv = |header: &[&str], rows: &[&[&str]]| Csv {
            header: header.iter().map(|s| s.to_string()).collect(),
            rows: rows
                .iter()
                .map(|r| r.iter().map(|s| s.to_string()).collect())
                .collect(),
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tags.csv");
        std::fs::write(
            &path,
            "\u{feff}path,species\na,Fox\nb,Fox\nc,Wolf\nd,Pika\ne,\n",
        )
        .unwrap();
        let table = super::Species::read(&path).unwrap();
        let taglist = csv(
            &["tag", "tagCN"],
            &[
                &["Fox", "赤狐"],
                &["Pika", ""],
                &["Deer", "鹿"],
                &["Deer", "马鹿"],
            ],
        );
        assert_eq!(
            coverage(&table, &taglist, "tag", "tagCN"),
            Coverage {
                species: 3,
                missing: vec![("Wolf".into(), 1)],
                untranslated: vec![("Pika".into(), 1)],
                repeated: vec!["Deer".into()],
            }
        );
    }
}
