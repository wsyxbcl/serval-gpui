//! Read-only labeling progress for a task folder.
use crate::browse::review;
use crate::caracal::{self, Mode};
use crate::i18n::{count, t};
use crate::progress_cache;
use crate::screens::form::{Tone, card, field, help_line, pick_folder};
use crate::table::Csv;
use crate::theme::TokensExt;
use crate::ui;
use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, StyledExt,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::{Duration, SystemTime};

#[derive(Default)]
struct Folder {
    files: usize,
    labeled: usize,
    children: BTreeMap<PathBuf, Folder>,
}

impl Folder {
    fn add(&mut self, path: &Path, labeled: bool) {
        let mut node = self;
        node.files += 1;
        node.labeled += usize::from(labeled);
        for component in path.components() {
            node = node
                .children
                .entry(PathBuf::from(component.as_os_str()))
                .or_default();
            node.files += 1;
            node.labeled += usize::from(labeled);
        }
    }
    fn summary(&self) -> String {
        let percent = if self.files == 0 {
            0.0
        } else {
            self.labeled as f64 * 100.0 / self.files as f64
        };
        format!(
            "{} / {} ({percent:.1}%) · {} {}",
            count(self.labeled),
            count(self.files),
            count(self.files - self.labeled),
            t("待标", "pending")
        )
    }
}

struct Results {
    root: PathBuf,
    table: PathBuf,
    csv: Arc<Csv>,
    tree: Folder,
    changed: usize,
    removed: usize,
    failed: usize,
    scanned_at: SystemTime,
}
impl Results {
    fn read(
        root: PathBuf,
        table: PathBuf,
        changed: usize,
        removed: usize,
        failed: usize,
        scanned_at: SystemTime,
    ) -> Result<Self, String> {
        let csv = Csv::read(&table)?;
        let mut tree = Folder::default();
        let path_col = csv.column("path").ok_or("Missing path column")?;
        let species_col = csv.column("species").ok_or("Missing species column")?;
        let mut media = BTreeMap::<&Path, bool>::new();
        for row in &csv.rows {
            let path = Path::new(csv.cell(row, Some(path_col)));
            *media.entry(path).or_default() |= !csv.cell(row, Some(species_col)).is_empty();
        }
        for (path, labeled) in media {
            let folder = path.parent().unwrap_or(Path::new(""));
            let relative = folder.strip_prefix(&root).map_err(|_| {
                format!(
                    "{}: {}",
                    t("路径不在任务目录中", "Path outside task"),
                    folder.display()
                )
            })?;
            tree.add(relative, labeled);
        }
        Ok(Self {
            root,
            table,
            csv: Arc::new(csv),
            tree,
            changed,
            removed,
            failed,
            scanned_at,
        })
    }
}

#[derive(Default)]
pub struct Progress {
    program: Option<PathBuf>,
    root: Option<PathBuf>,
    results: Option<Results>,
    opening: Option<Task<()>>,
    expanded: BTreeSet<PathBuf>,
    pub(crate) busy: bool,
    status: String,
    error: Option<String>,
}
impl Progress {
    pub fn set_program(&mut self, path: Option<&Path>, supports: bool, cx: &mut Context<Self>) {
        self.program = path.filter(|_| supports).map(Path::to_owned);
        cx.notify();
    }
    pub fn example(&mut self, path: &Path, cx: &mut Context<Self>) {
        let root = PathBuf::from("/data");
        self.root = Some(root.clone());
        self.results = Results::read(root, path.to_owned(), 3, 0, 1, SystemTime::now()).ok();
        cx.notify();
    }
    fn open(&mut self, folder: &Path, cx: &mut Context<Self>) {
        let Some(data) = &self.results else { return };
        if self.busy || self.opening.is_some() {
            return;
        }
        self.error = None;
        if folder.as_os_str().is_empty() {
            caracal::open(Mode::Species, &data.table, cx);
            return;
        }
        let csv = data.csv.clone();
        let prefix = data.root.join(folder);
        let stem = data.table.with_file_name("progress_selection");
        self.opening = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let column = csv.column("path");
                    let rows: Vec<_> = csv
                        .rows
                        .iter()
                        .enumerate()
                        .filter_map(|(i, row)| {
                            Path::new(csv.cell(row, column))
                                .starts_with(&prefix)
                                .then_some(i)
                        })
                        .collect();
                    review::subset(&csv, &rows, &stem)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.opening = None;
                match result {
                    Ok(table) => caracal::open(Mode::Species, &table, cx),
                    Err(err) => this.error = Some(err),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
    fn refresh(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        if self.busy || self.opening.is_some() {
            return;
        }
        let Some(program) = self.program.clone() else {
            self.error = Some(
                t(
                    "请在设置中选择支持 CSV 输入的 Serval。",
                    "Choose a Serval with CSV input support in Settings.",
                )
                .into(),
            );
            cx.notify();
            return;
        };
        self.error = None;
        self.busy = true;
        self.status = t("正在检查文件夹…", "Checking folder…").into();
        cx.notify();
        let (sender, receiver) = mpsc::channel();
        let displayed = self.results.as_ref().map(|r| r.table.clone());
        let worker = cx.background_executor().spawn(async move {
            let (root, snapshot) = progress_cache::refresh_with_progress(&root, &program, |n| {
                let _ = sender.send(n);
            })?;
            if displayed.as_ref() == Some(&snapshot.table) {
                return Ok((None, snapshot.scanned_at));
            }
            Results::read(
                root,
                snapshot.table,
                snapshot.changed,
                snapshot.removed,
                snapshot.failed,
                snapshot.scanned_at,
            )
            .map(|data| (Some(data), snapshot.scanned_at))
        });
        cx.spawn(async move |this, cx| {
            loop {
                match receiver.try_recv() {
                    Ok(n) => {
                        let _ = this.update(cx, |view, cx| {
                            view.status = format!("{} {} XMP", t("正在读取", "Reading"), count(n));
                            cx.notify();
                        });
                    }
                    Err(mpsc::TryRecvError::Disconnected) => break,
                    Err(mpsc::TryRecvError::Empty) => {}
                }
                cx.background_executor()
                    .timer(Duration::from_millis(80))
                    .await;
            }
            let result = worker.await;
            let _ = this.update(cx, |view, cx| {
                view.busy = false;
                match result {
                    Ok((Some(value), _)) => {
                        if view.root.as_ref() != Some(&value.root) {
                            view.expanded.clear();
                        }
                        view.root = Some(value.root.clone());
                        view.results = Some(value);
                    }
                    Ok((None, time)) => {
                        if let Some(data) = &mut view.results {
                            data.changed = 0;
                            data.removed = 0;
                            data.scanned_at = time;
                        }
                    }
                    Err(e) => view.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub fn cache_settings(&self, entity: Entity<Self>, cx: &App) -> Div {
        let mut row = card(cx).child(field(t("标注进度缓存", "Labeling progress cache"), cx));
        if let Some(root) = self.root.clone() {
            row = row.child(
                ui::field_row(cx)
                    .child(ui::path_display(
                        Some(root.display().to_string()),
                        "",
                        None,
                        cx,
                    ))
                    .child(
                        ui::outline_button(
                            "clear-progress",
                            t("清除缓存", "Clear cache"),
                            self.busy || self.opening.is_some(),
                            cx,
                        )
                        .on_click(move |_, _, cx| {
                            entity.update(cx, |view, cx| {
                                if view.busy || view.opening.is_some() {
                                    return;
                                }
                                match progress_cache::clear(&root) {
                                    Ok(()) => {
                                        view.results = None;
                                        view.error = None;
                                        view.root = None;
                                        view.expanded.clear();
                                    }
                                    Err(err) => view.error = Some(err),
                                }
                                cx.notify();
                            })
                        }),
                    ),
            );
            if let Some(err) = &self.error {
                row = row.child(help_line(err.clone(), Tone::Danger, cx))
            }
        } else {
            row = row.child(help_line(
                t("未选择任务", "No task selected"),
                Tone::Quiet,
                cx,
            ));
        }
        row
    }
    fn tree_rows(
        &self,
        node: &Folder,
        path: &Path,
        depth: usize,
        out: &mut Vec<Div>,
        cx: &mut Context<Self>,
    ) {
        let tokens = cx.tokens();
        let idx = out.len();
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| t("全部目录", "All folders").into());
        let fraction = if node.files == 0 {
            0.0
        } else {
            node.labeled as f32 / node.files as f32
        };
        let complete = node.files > 0 && node.labeled == node.files;

        let mut line = h_flex()
            .w_full()
            .items_center()
            .gap(tokens.px("space-3"))
            .py(tokens.px("space-2"))
            .when(depth == 0, |row| {
                row.px(tokens.px("space-3"))
                    .rounded(tokens.px("radius-md"))
                    .bg(cx.theme().secondary)
                    .font_medium()
            })
            .when(depth > 0, |row| {
                row.pl(px(12. + 18. * (depth - 1) as f32))
                    .pr(tokens.px("space-2"))
                    .border_b_1()
                    .border_color(cx.theme().border)
            });

        if !node.children.is_empty() && depth != 0 {
            let folder = path.to_owned();
            line = line.child(
                Button::new(("progress-expand", idx))
                    .ghost()
                    .xsmall()
                    .label(format!(
                        "{} {name}",
                        if self.expanded.contains(path) {
                            "▾"
                        } else {
                            "▸"
                        }
                    ))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.expanded.remove(&folder) {
                            this.expanded.insert(folder.clone());
                        }
                        cx.notify();
                    })),
            );
        } else {
            line = line.child(
                div()
                    .text_size(tokens.px("text-md"))
                    .when(depth == 0, |d| d.font_semibold())
                    .child(name),
            );
        }

        let folder = path.to_owned();
        line = line
            .child(div().flex_1())
            .child(
                div()
                    .w(px(110.))
                    .flex_shrink_0()
                    .child(ui::progress_bar(fraction, complete, cx)),
            )
            .child(
                div()
                    .min_w(px(195.))
                    .text_size(tokens.px("text-sm"))
                    .text_color(if complete {
                        cx.theme().success
                    } else {
                        cx.theme().muted_foreground
                    })
                    .child(node.summary()),
            )
            .child(ui::external_link_button(
                ("progress-caracal", idx),
                t("Caracal 中查看", "Open in Caracal"),
                self.busy || self.opening.is_some(),
                cx.listener(move |this, _, _, cx| this.open(&folder, cx)),
            ));
        out.push(line);
        if depth == 0 || self.expanded.contains(path) {
            for (name, folder) in &node.children {
                self.tree_rows(folder, &path.join(name), depth + 1, out, cx);
            }
        }
    }
}
impl Render for Progress {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = cx.tokens().clone();
        let target = cx.entity();
        let mut path_row = ui::field_row(cx)
            .child(ui::path_display(
                self.root.as_ref().map(|p| p.display().to_string()),
                t(
                    "选择或将任务文件夹拖到这里",
                    "Choose or drop a task folder here",
                ),
                None,
                cx,
            ))
            .child(
                ui::outline_button("pick-task", t("选择…", "Choose…"), self.busy, cx).on_click(
                    cx.listener(|_, _, window, cx| {
                        pick_folder(window, cx, |view: &mut Self, path, _, cx| {
                            view.refresh(path, cx)
                        });
                    }),
                ),
            );
        if let Some(root) = self.root.clone() {
            path_row = path_row.child(
                ui::outline_button("refresh-task", t("刷新进度", "Refresh"), self.busy, cx)
                    .on_click(cx.listener(move |view, _, _, cx| view.refresh(root.clone(), cx))),
            );
        }

        let drop_tint = tokens.color("segmented-active-bg");
        let drop_accent = tokens.color("accent");
        let mut page = v_flex().gap(tokens.px("space-5")).child(
            card(cx)
                .child(
                    field(t("任务文件夹", "Task folder"), cx)
                        .child(path_row)
                        .p(px(4.))
                        .mx(px(-4.))
                        .rounded(tokens.px("radius-md"))
                        .border_1()
                        .border_color(transparent_black())
                        .drag_over::<ExternalPaths>(move |style, _, _, _| {
                            style.bg(drop_tint).border_color(drop_accent)
                        })
                        .on_drop(move |drop: &ExternalPaths, _, cx| {
                            if let Some(path) = drop.paths().first() {
                                target.update(cx, |view, cx| view.refresh(path.to_owned(), cx));
                            }
                        }),
                )
                .when(self.busy, |section| {
                    section.child(help_line(self.status.clone(), Tone::Quiet, cx))
                })
                .when_some(self.error.clone(), |section, error| {
                    section.child(help_line(error, Tone::Danger, cx))
                }),
        );

        if let Some(results) = &self.results {
            let time: chrono::DateTime<chrono::Local> = results.scanned_at.into();
            let mut rows = vec![];
            self.tree_rows(&results.tree, Path::new(""), 0, &mut rows, cx);
            let meta = format!(
                "{} · {} {} · {} {}",
                time.format("%Y-%m-%d %H:%M"),
                results.changed,
                t("个文件已读取", "files read"),
                results.removed,
                t("个文件已移除", "files removed")
            );
            page = page.child(
                card(cx)
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(tokens.px("text-md"))
                                    .font_medium()
                                    .child(t("目录进度", "Folder progress")),
                            )
                            .child(
                                div()
                                    .text_size(tokens.px("text-sm"))
                                    .text_color(cx.theme().muted_foreground)
                                    .child(meta),
                            ),
                    )
                    .when(results.failed > 0, |section| {
                        section.child(help_line(
                            format!(
                                "{} {}",
                                results.failed,
                                t(
                                    "个 XMP 读取失败，已从统计中排除",
                                    "unreadable XMP files excluded"
                                )
                            ),
                            Tone::Danger,
                            cx,
                        ))
                    })
                    .child(v_flex().w_full().gap(tokens.px("space-1")).children(rows)),
            );
        }
        page
    }
}

#[cfg(test)]
mod tests {
    use super::{Folder, Results};
    use std::path::Path;
    #[test]
    fn parent_counts_include_direct_files_and_keep_same_named_branches_apart() {
        let mut tree = Folder::default();
        for (p, marked) in [
            ("", true),
            ("a/site", true),
            ("a/site", false),
            ("b/site", false),
        ] {
            tree.add(Path::new(p), marked);
        }
        assert_eq!((tree.files, tree.labeled), (4, 2));
        assert_eq!(
            tree.children[Path::new("a")].children[Path::new("site")].files,
            2
        );
        assert_eq!(tree.children[Path::new("b")].labeled, 0);
    }

    #[test]
    fn a_multi_species_file_counts_once_and_retains_all_source_rows() {
        let dir =
            std::env::temp_dir().join(format!("waxbill-progress-tree-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let table = dir.join("tags.csv");
        let mut writer = csv::Writer::from_path(&table).unwrap();
        writer.write_record(["path", "species"]).unwrap();
        for (name, species) in [("a.xmp", "Fox"), ("a.xmp", "Pika"), ("b.xmp", "")] {
            writer
                .write_record([dir.join(name).to_str().unwrap(), species])
                .unwrap();
        }
        writer.flush().unwrap();
        let data =
            Results::read(dir.clone(), table, 2, 0, 0, std::time::SystemTime::now()).unwrap();
        assert_eq!(
            (data.tree.files, data.tree.labeled, data.csv.rows.len()),
            (2, 1, 3)
        );
        drop(writer);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
