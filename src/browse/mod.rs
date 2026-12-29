//! 查看媒体 View media (formerly 浏览与精选) (Design/spec/browse.md, W16): Waxbill chooses, other tools show. A tags table is
//! opened and narrowed by species and rating; the choice is then looked at in Caracal (in the browser, where it can
//! also be edited and exported), in the file manager (a review folder of hard links), or copied with extract; an
//! edited table comes back through 应用表格到文件 (`xmp write`).

pub mod records;
pub(crate) mod review;

use crate::i18n::{Language, count, language, t};
use crate::output;
use crate::repair::TableCheck;
use crate::screens::form::{Tone, accept_drop, card, field, help_line, rating_picker};
use crate::table::{Csv, date_of, detect_level};
use crate::theme::TokensExt;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, Disableable as _, StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use records::{Filters, Records, Selection};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const LISTED: usize = 10;
/// What the shell does for this screen.
pub enum BrowseEvent {
    /// Open the table in XMP 更新, writing the whole table.
    ApplyTable(PathBuf),
    /// Copy the choice with 媒体提取.
    Extract {
        csv: PathBuf,
        species: BTreeSet<String>,
        ratings: BTreeSet<u8>,
    },
}

impl EventEmitter<BrowseEvent> for Browse {}

enum Review {
    None,
    Making,
    /// The folder, the files linked, and the listed files not found.
    Made(PathBuf, usize, usize),
    /// None of the chosen media exist; the first one.
    NotFound(PathBuf),
    CannotLink(review::NoLinks),
    Failed(String),
}

pub struct Browse {
    csv: Entity<InputState>,
    csv_check: Entity<TableCheck>,
    table: Option<Result<Arc<Csv>, String>>,
    records: Arc<Records>,
    dates: Option<(String, String)>,
    species_count: usize,
    selection: Arc<Selection>,
    loading: Option<Task<()>>,
    filtering: Option<Task<()>>,
    saving: Option<Task<()>>,
    linking: Option<Task<()>>,
    species: BTreeSet<String>,
    ratings: BTreeSet<u8>,
    review: Review,
    /// The chosen rows saved for Caracal, and how many files they are; or why they could not be saved.
    caracal: Option<Result<(PathBuf, usize), String>>,
    _subscriptions: Vec<Subscription>,
}

impl Browse {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let csv = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("选择或拖入 tags.csv", "Choose or drop tags.csv"))
        });
        let subscription = cx.subscribe_in(&csv, window, |this, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::Change) {
                this.read(cx);
            }
        });
        Browse {
            csv_check: cx.new(|cx| TableCheck::new(&csv, cx)),
            csv,
            table: None,
            records: Arc::new(Records { all: Vec::new() }),
            dates: None,
            species_count: 0,
            selection: Arc::default(),
            loading: None,
            filtering: None,
            saving: None,
            linking: None,
            species: BTreeSet::new(),
            ratings: BTreeSet::new(),
            review: Review::None,
            caracal: None,
            _subscriptions: vec![subscription],
        }
    }

    fn csv_path(&self, cx: &App) -> Option<PathBuf> {
        let value = self.csv.read(cx).value();
        let value = value.trim();
        (!value.is_empty()).then(|| PathBuf::from(value))
    }

    /// Open a table here (a next step from 标签读取's result).
    pub fn set_table(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        self.csv
            .update(cx, |input, cx| input.set_value(path, window, cx));
        self.read(cx);
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        // Dropping a previous task prevents late results from replacing the current view.
        self.loading = None;
        self.filtering = None;
        self.table = None;
        self.selection = Arc::default();
        self.records = Arc::new(Records { all: Vec::new() });
        self.reset_actions();
        cx.notify();
        let Some(path) = self.csv_path(cx) else {
            return;
        };
        self.loading = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let csv = Csv::read(&path)?;
                    let column = csv.column("path");
                    let mut parents = BTreeSet::new();
                    let level = detect_level(
                        csv.readable_rows()
                            .map(|(_, r)| csv.cell(r, column))
                            .filter(|p| parents.insert(p.rsplit_once(['/', '\\']).map(|(d, _)| d))),
                    );
                    let mut records = Records::from_csv(&csv, level);
                    let dates = records.dates();
                    let names = records
                        .all
                        .iter()
                        .flat_map(|r| &r.species)
                        .collect::<BTreeSet<_>>()
                        .into_iter()
                        .cloned()
                        .collect::<BTreeSet<_>>();
                    if let Some(base) = path.parent() {
                        for r in &mut records.all {
                            if r.media.is_relative() {
                                r.media = base.join(&r.media);
                                r.sidecar = base.join(&r.sidecar);
                            }
                        }
                    }
                    Ok((csv, records, dates, names))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.loading = None;
                match result {
                    Ok((csv, records, dates, names)) => {
                        this.dates = dates;
                        this.species_count = names.len();
                        this.species.retain(|s| names.contains(s));
                        this.records = Arc::new(records);
                        this.table = Some(Ok(Arc::new(csv)));
                        this.refresh(cx);
                    }
                    Err(err) => this.table = Some(Err(err)),
                }
                cx.notify();
            });
        }));
    }

    fn reset_actions(&mut self) {
        self.review = Review::None;
        self.caracal = None;
        self.saving = None;
        self.linking = None;
    }

    fn filtered(&self) -> bool {
        !self.species.is_empty() || !self.ratings.is_empty()
    }

    fn can_open(&self) -> bool {
        self.filtering.is_none()
            && self.saving.is_none()
            && (!self.filtered() || !self.selection.chosen.is_empty())
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.reset_actions();
        let filters = Filters {
            species: self.species.clone(),
            ratings: self.ratings.clone(),
        };
        let records = self.records.clone();
        self.filtering = Some(cx.spawn(async move |this, cx| {
            let selection = cx
                .background_executor()
                .spawn(async move { records.select(&filters) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.selection = Arc::new(selection);
                this.filtering = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// The choice's name: `<date>_<species>` (up to three), or `<date>_review` for a rating alone.
    fn choice_name(&self) -> String {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let label = self
            .species
            .iter()
            .take(3)
            .cloned()
            .collect::<Vec<_>>()
            .join("+");
        format!(
            "{}_{}",
            date_of(stamp).replace('-', ""),
            if label.is_empty() {
                "review".to_string()
            } else {
                safe(&label)
            }
        )
    }

    /// The review folder for the choice: in `serval_review` next to the data.
    fn choice_target(first: &records::Record, name: &str) -> PathBuf {
        let data = first
            .media
            .parent()
            .and_then(Path::parent)
            .unwrap_or(Path::new("."))
            .to_path_buf();
        output::command_dir(&output::default_root(&data), "review").join(name)
    }

    /// Build the review folder next to the data and open it in the file manager.
    fn make_review(&mut self, cx: &mut Context<Self>) {
        if self.filtering.is_some() || self.selection.chosen.is_empty() {
            return;
        }
        let selection = self.selection.clone();
        let records = self.records.clone();
        let name = self.choice_name();
        self.review = Review::Making;
        cx.notify();
        self.linking = Some(cx.spawn(async move |this, cx| {
            let outcome = cx
                .background_executor()
                .spawn(async move {
                    let folder = Self::choice_target(&records.all[selection.chosen[0]], &name);
                    let files: Vec<_> = selection
                        .chosen
                        .iter()
                        .map(|&i| {
                            let r = &records.all[i];
                            let prefix = review::prefix(&r.species, &r.individuals, &r.deployment);
                            (r.media.clone(), r.sidecar.clone(), prefix)
                        })
                        .collect();
                    review::make(&folder, &files)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                crate::log::line(match &outcome {
                    review::Outcome::Made {
                        folder,
                        files,
                        missing,
                    } => format!(
                        "Review folder {}: {files} linked, {missing} not found",
                        folder.display()
                    ),
                    review::Outcome::NotFound(first) => {
                        format!("Review folder: no media found, e.g. {}", first.display())
                    }
                    review::Outcome::CannotLink(why, err) => {
                        format!("Review folder: cannot link ({why:?}): {err}")
                    }
                    review::Outcome::Failed(err) => format!("Review folder failed: {err}"),
                });
                this.review = match outcome {
                    review::Outcome::Made {
                        folder,
                        files,
                        missing,
                    } => {
                        cx.open_with_system(&folder);
                        Review::Made(folder, files, missing)
                    }
                    review::Outcome::NotFound(first) => Review::NotFound(first),
                    review::Outcome::CannotLink(why, _) => Review::CannotLink(why),
                    review::Outcome::Failed(err) => Review::Failed(err),
                };
                cx.notify();
            });
        }));
    }

    /// Open Caracal on the choice (its rows saved as a table next to this one), or on the whole table when
    /// nothing is chosen.
    fn open_caracal(&mut self, table: &Path, cx: &mut Context<Self>) {
        use crate::caracal::{Mode, open};
        if !self.can_open() {
            return;
        }
        let Some(Ok(csv)) = &self.table else {
            return;
        };
        if !self.filtered() {
            open(Mode::Review, table, cx);
            return;
        }
        let name = table.file_stem().unwrap_or_default().to_string_lossy();
        let stem = table.with_file_name(format!("{name}_{}", self.choice_name()));
        let csv = csv.clone();
        let records = self.records.clone();
        let selection = self.selection.clone();
        let n = selection.chosen.len();
        self.caracal = None;
        self.saving = Some(cx.spawn(async move |this, cx| {
            let saved = cx
                .background_executor()
                .spawn(async move {
                    let mut rows: Vec<_> = selection
                        .chosen
                        .iter()
                        .flat_map(|&i| records.all[i].rows.iter().copied())
                        .collect();
                    rows.sort_unstable();
                    review::subset(&csv, &rows, &stem)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.saving = None;
                if let Ok(subset) = &saved {
                    open(Mode::Review, subset, cx);
                }
                this.caracal = Some(saved.map(|path| (path, n)));
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn species_row(&self, i: usize, cx: &mut Context<Self>) -> Div {
        let tokens = cx.tokens().clone();
        let (name, n) = &self.selection.species[i];
        let checked = self.species.contains(name);
        let value = name.clone();
        h_flex()
            .h(tokens.px("field-h"))
            .justify_between()
            .gap(tokens.px("space-2"))
            .px(tokens.px("space-2"))
            .py(px(3.))
            .rounded(tokens.px("radius-sm"))
            .when(checked, |row| row.bg(cx.theme().muted))
            .child(
                div().flex_1().min_w_0().overflow_hidden().child(
                    Checkbox::new(("species", i))
                        .label(name.clone())
                        .checked(checked)
                        .on_click(cx.listener(move |this, on: &bool, _, cx| {
                            if *on {
                                this.species.insert(value.clone());
                            } else {
                                this.species.remove(&value);
                            }
                            this.refresh(cx);
                        })),
                ),
            )
            .child(
                div()
                    .text_size(tokens.px("text-sm"))
                    .text_color(cx.theme().muted_foreground)
                    .child(count(*n)),
            )
    }

    fn render_choice(&self, cx: &mut Context<Self>) -> Div {
        let tokens = cx.tokens().clone();
        let n = self.selection.species.len();
        let list = div()
            .when(n > LISTED, |d| {
                d.on_scroll(|_, _, cx| cx.stop_propagation())
            })
            .when(n > 0, |d| {
                d.child(
                    uniform_list(
                        "browse-list",
                        n,
                        cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                            range.map(|i| this.species_row(i, cx)).collect::<Vec<_>>()
                        }),
                    )
                    .h(tokens.px("field-h") * n.min(LISTED) as f32),
                )
            });
        let this = cx.entity().downgrade();
        let rating = rating_picker(
            "browse-rating",
            &self.ratings,
            false,
            cx,
            move |ratings, cx| {
                let _ = this.update(cx, |this, cx| {
                    this.ratings = ratings;
                    this.refresh(cx);
                });
            },
        );
        let chosen = &self.selection.chosen;
        let videos = self.selection.videos;
        v_flex()
            .gap(tokens.px("space-3"))
            .child(
                h_flex()
                    .items_start()
                    .gap(tokens.px("space-5"))
                    .child(
                        v_flex()
                            .flex_1()
                            .gap(tokens.px("space-2"))
                            .child(
                                h_flex()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_size(tokens.px("text-md"))
                                            .font_medium()
                                            .child(t("物种", "Species")),
                                    )
                                    .child(
                                        h_flex()
                                            .gap(tokens.px("space-3"))
                                            .px(tokens.px("space-2"))
                                            .child(choice_link(
                                                "invert-species",
                                                t("反选", "Invert"),
                                                {
                                                    move |this| {
                                                        let all: BTreeSet<_> = this
                                                            .selection
                                                            .species
                                                            .iter()
                                                            .map(|(s, _)| s.clone())
                                                            .collect();
                                                        this.species = all
                                                            .difference(&this.species)
                                                            .cloned()
                                                            .collect();
                                                    }
                                                },
                                                cx,
                                            ))
                                            .child(choice_link(
                                                "clear-species",
                                                t("清空", "Clear"),
                                                |this| {
                                                    this.species.clear();
                                                },
                                                cx,
                                            )),
                                    ),
                            )
                            .child(list),
                    )
                    .child(rating.w(px(240.))),
            )
            .child(help_line(
                if self.filtering.is_some() {
                    t("正在统计匹配项…", "Counting matches…").into()
                } else if self.filtered() && chosen.is_empty() {
                    t("没有符合条件的文件", "No matching files").into()
                } else if chosen.is_empty() {
                    t("选择物种或评分。", "Choose species or a rating.").to_string()
                } else {
                    match language() {
                        Language::Chinese => format!(
                            "已选 {} 个文件（其中 {} 个视频）",
                            count(chosen.len()),
                            count(videos)
                        ),
                        Language::English => format!(
                            "{} files chosen ({} videos)",
                            count(chosen.len()),
                            count(videos)
                        ),
                    }
                },
                Tone::Quiet,
                cx,
            ))
    }

    fn action(
        &self,
        title: &'static str,
        body: &'static str,
        button: AnyElement,
        extra: Option<Div>,
        cx: &App,
    ) -> Div {
        let tokens = cx.tokens();
        card(cx)
            .gap(tokens.px("space-2"))
            .child(
                h_flex()
                    .justify_between()
                    .gap(tokens.px("space-4"))
                    .child(
                        v_flex()
                            .gap(tokens.px("space-1"))
                            .flex_1()
                            .min_w_0()
                            .child(div().font_semibold().child(title))
                            .child(help_line(body, Tone::Quiet, cx)),
                    )
                    .child(div().flex_shrink_0().child(button)),
            )
            .children(extra)
    }
}

/// A small text button above the species list (反选, 清空).
fn choice_link(
    id: &'static str,
    label: &'static str,
    change: impl Fn(&mut Browse) + 'static,
    cx: &mut Context<Browse>,
) -> Stateful<Div> {
    div()
        .id(id)
        .cursor_pointer()
        .text_size(cx.tokens().px("text-sm"))
        .text_color(cx.theme().muted_foreground)
        .hover(|style| style.text_color(cx.theme().foreground))
        .child(label)
        .on_click(cx.listener(move |this, _, _, cx| {
            change(this);
            this.refresh(cx);
        }))
}

/// A tag as part of a file name.
fn safe(text: &str) -> String {
    text.chars()
        .map(|c| {
            if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            }
        })
        .collect()
}

impl Render for Browse {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = cx.tokens().clone();
        let csv = self.csv_path(cx);
        let summary = match &self.table {
            None if self.loading.is_some() => {
                help_line(t("正在读取…", "Reading…"), Tone::Quiet, cx)
            }
            None if csv.is_some() => help_line(
                t("找不到这个表格", "This table does not exist"),
                Tone::Danger,
                cx,
            ),
            None => help_line(
                t("标签读取生成的 tags.csv", "A tags.csv from Read tags"),
                Tone::Quiet,
                cx,
            ),
            Some(Err(err)) => help_line(
                format!("{} {err}", t("无法读取：", "Cannot read:")),
                Tone::Danger,
                cx,
            ),
            Some(Ok(table)) => {
                let mut text = match language() {
                    Language::Chinese => format!(
                        "{} 行 · {} 个文件 · {} 个物种",
                        count(table.rows.len()),
                        count(self.records.all.len()),
                        count(self.species_count)
                    ),
                    Language::English => format!(
                        "{} rows · {} files · {} species",
                        count(table.rows.len()),
                        count(self.records.all.len()),
                        count(self.species_count)
                    ),
                };
                if let Some((first, last)) = &self.dates {
                    text.push_str(&format!(" · {} {} {}", first, t("至", "to"), last));
                }
                help_line(text, Tone::Quiet, cx)
            }
        };
        let table_card = card(cx).child(accept_drop(
            field(t("标签表", "Tags table"), cx)
                .child(
                    crate::ui::field_row(cx)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(crate::ui::text_input(&self.csv, false, cx)),
                        )
                        .child(
                            crate::ui::outline_button(
                                "choose-csv",
                                t("选择…", "Choose…"),
                                false,
                                cx,
                            )
                            .on_click(cx.listener(
                                |this, _, window, cx| {
                                    let paths = cx.prompt_for_paths(PathPromptOptions {
                                        files: true,
                                        directories: false,
                                        multiple: false,
                                        prompt: None,
                                    });
                                    let input = this.csv.clone();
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
                                },
                            )),
                        ),
                )
                .child(summary)
                .child(self.csv_check.clone()),
            &self.csv,
            cx,
        ));
        // An edited table is usually another file (Caracal's export), so 应用表格到文件 asks for it.
        let apply = self.action(
            t("应用表格到文件", "Write a table into the files"),
            t(
                "选择编辑后的标签表（例如从 Caracal 导出的），检查改动后写回 XMP 文件。",
                "Choose an edited tags table (for example one exported from Caracal), check the changes, and write it into the XMP files.",
            ),
            Button::new("apply-table")
                .outline()
                .label(t("选择表格…", "Choose a table…"))
                .on_click(cx.listener(|_, _, window, cx| {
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
                            let _ = this.update(cx, |_, cx| cx.emit(BrowseEvent::ApplyTable(path)));
                        }
                    })
                    .detach();
                }))
                .into_any_element(),
            None,
            cx,
        );
        let Some(path) = csv.filter(|_| matches!(self.table, Some(Ok(_)))) else {
            return v_flex()
                .gap(tokens.px("space-4"))
                .child(table_card)
                .child(apply);
        };
        let chosen = self.selection.chosen.len();

        let review_status: Option<Div> = match &self.review {
            Review::None => None,
            Review::Making => Some(help_line(t("正在建立…", "Making it…"), Tone::Quiet, cx)),
            Review::Made(folder, n, missing) => {
                let folder = folder.clone();
                Some(
                    h_flex()
                        .gap(tokens.px("space-2"))
                        .child(help_line(
                            match language() {
                                Language::Chinese if *missing > 0 => format!(
                                    "已建立 {} 个文件的查看文件夹，已在资源管理器中打开；另有 {} 个文件找不到。",
                                    count(*n),
                                    count(*missing)
                                ),
                                Language::Chinese => {
                                    format!("已建立 {} 个文件的查看文件夹，已在资源管理器中打开。", count(*n))
                                }
                                Language::English if *missing > 0 => format!(
                                    "Made a review folder of {} files and opened it; {} files were not found.",
                                    count(*n),
                                    count(*missing)
                                ),
                                Language::English => format!("Made a review folder of {} files and opened it.", count(*n)),
                            },
                            Tone::Quiet,
                            cx,
                        ))
                        .child(
                            Button::new("open-review")
                                .ghost()
                                .compact()
                                .label(t("再次打开", "Open again"))
                                .on_click(move |_, _, cx| cx.open_with_system(&folder)),
                        ),
                )
            }
            Review::CannotLink(why) => Some(
                h_flex()
                    .gap(tokens.px("space-2"))
                    .child(div().flex_1().min_w_0().child(help_line(
                        match (language(), why) {
                            (Language::Chinese, review::NoLinks::FileSystem(fs)) => format!(
                                "这块磁盘是 {fs} 格式，不支持硬链接（NTFS 磁盘才可以）。可以在 Caracal 中查看所选，或用媒体提取复制出来。"
                            ),
                            (Language::Chinese, review::NoLinks::Network) => {
                                "这个网络位置不支持硬链接（取决于 NAS 的设置）。可以在 Caracal 中查看所选，或用媒体提取复制出来。".to_string()
                            }
                            (Language::Chinese, review::NoLinks::Other(err)) => {
                                format!("无法建立链接（{err}）。可以在 Caracal 中查看所选，或用媒体提取复制出来。")
                            }
                            (Language::English, review::NoLinks::FileSystem(fs)) => format!(
                                "This disk is {fs}, which has no hard links (NTFS disks do). View the choice in Caracal, or copy it with Copy media."
                            ),
                            (Language::English, review::NoLinks::Network) => {
                                "This network location does not allow hard links (it depends on the server). View the choice in Caracal, or copy it with Copy media.".to_string()
                            }
                            (Language::English, review::NoLinks::Other(err)) => format!(
                                "Links cannot be made ({err}). View the choice in Caracal, or copy it with Copy media."
                            ),
                        },
                        Tone::Danger,
                        cx,
                    )))
                    .child({
                        let (csv, species, ratings) = (path.clone(), self.species.clone(), self.ratings.clone());
                        Button::new("to-extract").outline().compact().label(t("用媒体提取复制", "Copy them instead")).on_click(
                            cx.listener(move |_, _, _, cx| {
                                cx.emit(BrowseEvent::Extract { csv: csv.clone(), species: species.clone(), ratings: ratings.clone() })
                            }),
                        )
                    }),
            ),
            Review::NotFound(first) => Some(help_line(
                match language() {
                    Language::Chinese => format!(
                        "找不到表中的媒体文件，例如 {}。表格是否来自另一台电脑，或移动硬盘的盘符变了？",
                        first.display()
                    ),
                    Language::English => format!(
                        "The media in the table are not found, e.g. {}. Is the table from another computer, or has the drive letter changed?",
                        first.display()
                    ),
                },
                Tone::Danger,
                cx,
            )),
            Review::Failed(err) => Some(help_line(err.clone(), Tone::Danger, cx)),
        };
        // The choice feeds both ways of looking; 应用表格到文件 takes the whole table.
        let choice = card(cx)
            .gap(tokens.px("space-3"))
            .child(
                v_flex()
                    .gap(tokens.px("space-1"))
                    .child(div().font_semibold().child(t("挑选", "Choose")))
                    .child(help_line(
                        t(
                            "按物种和评分挑选，在资源管理器或 Caracal 中查看。不挑选时，Caracal 打开整张表。",
                            "Choose by species and rating, then look in the file manager or Caracal. With nothing chosen, Caracal opens the whole table.",
                        ),
                        Tone::Quiet,
                        cx,
                    )),
            )
            .child(self.render_choice(cx));
        // Hard links look like copies but are the same files (browse.md §3): said before the folder is made.
        let links_warning = div()
            .p(tokens.px("space-3"))
            .rounded(tokens.px("radius-sm"))
            .bg(tokens.color("warning-soft"))
            .text_size(tokens.px("text-sm"))
            .child(t(
                "查看文件夹中的文件是原文件的「链接」：编辑内容会直接改动原文件；删除只删除链接，原文件不受影响。",
                "The files in a review folder are links to the originals: editing them changes the originals; deleting removes only the link.",
            ));
        let explorer = self.action(
            t("在资源管理器中查看所选", "Look at the choice in the file manager"),
            t(
                "生成对应媒体的硬链接：缩略图、系统播放器、复制功能都可直接使用，不会额外占用存储空间。",
                "Makes hard links to the chosen media: thumbnails, players and copying work as usual, with no extra storage.",
            ),
            Button::new("make-review")
                .outline()
                .label(t("建立查看文件夹", "Make a review folder"))
                .disabled(self.filtering.is_some() || chosen == 0 || matches!(self.review, Review::Making))
                .on_click(cx.listener(|this, _, _, cx| this.make_review(cx)))
                .into_any_element(),
            Some(
                v_flex()
                    .gap(tokens.px("space-2"))
                    .child(links_warning)
                    .children(review_status),
            ),
            cx,
        );
        let caracal_status = self.caracal.as_ref().map(|saved| match saved {
            Ok((subset, n)) => help_line(
                match language() {
                    Language::Chinese => format!(
                        "已将所选 {} 个文件的行另存为 {}，并在 Caracal 中打开。",
                        count(*n),
                        subset.display()
                    ),
                    Language::English => format!(
                        "Saved the rows of the {} chosen files as {} and opened it in Caracal.",
                        count(*n),
                        subset.display()
                    ),
                },
                Tone::Quiet,
                cx,
            ),
            Err(err) => help_line(
                format!("{} {err}", t("无法保存所选：", "Cannot save the choice:")),
                Tone::Danger,
                cx,
            ),
        });
        let caracal = {
            let path = path.clone();
            self.action(
                t("在 Caracal 中查看和编辑", "View and edit in Caracal"),
                t(
                    "在浏览器中查看和编辑。可将修改交给 Waxbill 确认写入 XMP，或下载表格。",
                    "View and edit in the browser. Send edits to Waxbill for confirmation or download the table.",
                ),
                Button::new("open-caracal")
                    .outline()
                    .disabled(!self.can_open())
                    .label(if self.saving.is_some(){t("正在保存…","Saving…")}else{t("打开 Caracal", "Open Caracal")})
                    .on_click(cx.listener(move |this, _, _, cx| this.open_caracal(&path, cx)))
                    .into_any_element(),
                caracal_status,
                cx,
            )
        };
        v_flex()
            .gap(tokens.px("space-4"))
            .child(table_card)
            .child(choice)
            .child(explorer)
            .child(caracal)
            .child(apply)
    }
}

#[cfg(test)]
mod tests {
    use super::Browse;
    use gpui_kit::{Render, TestAppContext, component::ThemeMode};

    #[gpui_kit::test]
    fn unsupported_dates_and_empty_filters_do_not_broaden_reviews(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(ThemeMode::Light, cx);
        });
        let (view, cx) = cx.add_window_view(Browse::new);
        let dir = tempfile::tempdir().unwrap();
        let table = dir.path().join("tags.csv");
        std::fs::write(
            &table,
            "path,species,rating,datetime\na.jpg,Fox,3,2026年12月29日\n",
        )
        .unwrap();
        view.update_in(cx, |v, win, cx| {
            v.set_table(table.display().to_string(), win, cx)
        });
        cx.run_until_parked();
        view.update_in(cx, |v, win, cx| {
            let _ = v.render(win, cx);
            assert!(v.can_open() && v.dates.is_none());
            assert_eq!(v.records.all.len(), 1);
            v.ratings.insert(5);
            v.refresh(cx);
            assert!(!v.can_open());
        });
        cx.run_until_parked();
        view.update_in(cx, |v, _, _| assert!(!v.can_open()));
    }
}
