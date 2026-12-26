use super::*;
use crate::table::RedactionList;

#[derive(Clone)]
pub(super) enum Source {
    Picked(Vec<PathBuf>),
    Reading(PathBuf),
    Invalid(PathBuf, String),
    List(PathBuf, Arc<RedactionList>),
}

impl Source {
    pub(super) fn paths(&self, gps_only: bool) -> &[PathBuf] {
        match self {
            Self::Picked(paths) => paths,
            Self::List(_, list) => list.selected(gps_only),
            Self::Reading(_) | Self::Invalid(..) => &[],
        }
    }

    pub(super) fn notice(&self, gps_only: bool) -> Option<&'static str> {
        match self {
            Self::Reading(_) => Some(t("正在读取 CSV 清单…", "Reading CSV list…")),
            Self::Invalid(..) => Some(t("请检查 CSV 清单", "Check the CSV list")),
            Self::List(_, list) if list.files.is_empty() => Some(t(
                "清单中没有可处理的 JPEG 或 MP4 路径。",
                "No eligible JPEG or MP4 paths in the list.",
            )),
            Self::List(_, list) if gps_only && list.gps_count.is_none() => Some(t(
                "清单缺少坐标列，无法按 GPS 筛选。",
                "GPS filtering needs both coordinate columns.",
            )),
            Self::List(_, list) if gps_only && list.gps_count == Some(0) => Some(t(
                "表中没有符合条件的 GPS 坐标。",
                "No valid GPS pairs in the table.",
            )),
            _ => None,
        }
    }
}

impl Redaction {
    fn reset_sample(&mut self, cx: &mut Context<Self>) {
        self.sample = None;
        self.jpeg_cache = None;
        self.reset_result(cx);
    }

    fn set_picked(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        self.list_task = None;
        self.source = Source::Picked(paths);
        self.gps_only = false;
        self.reset_sample(cx);
    }

    pub fn set_list(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.stop.is_some() {
            return;
        }
        self.source = Source::Reading(path.clone());
        self.reset_sample(cx);
        // Dropping the previous task prevents an older read replacing a newer choice.
        self.list_task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    match RedactionList::read(&path) {
                        Ok(list) => Source::List(path, Arc::new(list)),
                        Err(error) => Source::Invalid(path, error),
                    }
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.source = result;
                cx.notify();
            });
        }));
    }

    fn choose_files(&mut self, csv: bool, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: !csv,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picked.await
                && !paths.is_empty()
            {
                let _ = this.update(cx, |view, cx| {
                    if csv
                        || (paths.len() == 1
                            && paths[0]
                                .extension()
                                .is_some_and(|ext| ext.eq_ignore_ascii_case("csv")))
                    {
                        view.set_list(paths[0].clone(), cx);
                    } else {
                        view.set_picked(paths, cx);
                    }
                });
            }
        })
        .detach();
    }

    pub(super) fn source_field(&self, busy: bool, cx: &mut Context<Self>) -> Div {
        let paths = self.source.paths(self.gps_only);
        let summary = match &self.source {
            Source::Reading(path) | Source::Invalid(path, _) | Source::List(path, _) => {
                Some(path.display().to_string())
            }
            Source::Picked(_) => match paths {
                [] => None,
                [single] => Some(single.display().to_string()),
                many => Some(format!(
                    "{} {}",
                    count(many.len()),
                    t("项媒体输入", "media items selected")
                )),
            },
        };
        let files = ui::outline_button("redact-files", t("选择文件…", "Files…"), busy, cx)
            .on_click(cx.listener(|view, _, window, cx| view.choose_files(false, window, cx)));
        let folder = ui::outline_button("redact-folder", t("选择文件夹…", "Folder…"), busy, cx)
            .on_click(cx.listener(|_, _, window, cx| {
                pick_folder(window, cx, |view: &mut Self, path, _, cx| {
                    view.set_picked(vec![path], cx)
                });
            }));
        let csv = ui::outline_button("redact-csv", t("CSV 清单…", "CSV list…"), busy, cx)
            .on_click(cx.listener(|view, _, window, cx| view.choose_files(true, window, cx)));
        let mut source = field(t("待处理媒体", "Source media"), cx)
            .child(ui::path_display(
                summary,
                t(
                    "选择媒体、文件夹或 CSV 清单",
                    "Choose media, a folder or a CSV list",
                ),
                None,
                cx,
            ))
            .child(
                ui::field_row(cx)
                    .flex_wrap()
                    .child(files)
                    .child(folder)
                    .child(csv),
            );
        match &self.source {
            Source::Invalid(_, err) => {
                return source.child(help_line(err.clone(), Tone::Danger, cx));
            }
            Source::List(_, list) => {
                if let Some(n) = list.gps_count {
                    source = source.child(self.gps_checkbox(busy, Some(n), cx));
                } else {
                    if self.gps_only {
                        source = source.child(self.gps_checkbox(busy, None, cx));
                    }
                    source = source.child(help_line(
                        t(
                            "如需筛选 GPS，请在「标签读取」选择媒体文件并勾选 GPS 坐标。",
                            "Run Read tags on media files with GPS coordinates enabled to filter by GPS.",
                        ),
                        Tone::Quiet,
                        cx,
                    ));
                }
                let mut parts = vec![format!(
                    "{} {} / {}",
                    t("已选", "Selected"),
                    count(paths.len()),
                    count(list.files.len())
                )];
                if list.failed > 0 {
                    parts.push(format!(
                        "{} {}",
                        count(list.failed),
                        t("行读取失败", "failed rows")
                    ));
                }
                if list.unsupported > 0 {
                    parts.push(format!(
                        "{} {}",
                        count(list.unsupported),
                        t("行非 JPEG/MP4", "non-JPEG/MP4 rows")
                    ));
                }
                source = source.child(help_line(parts.join(" · "), Tone::Quiet, cx));
                if self.gps_only && list.gps_count.is_some() {
                    source = source.child(help_line(
                        t(
                            "仅按表中坐标筛选，画面水印仍需人工检查。",
                            "This filter uses table coordinates. Check visible watermarks separately.",
                        ),
                        Tone::Quiet,
                        cx,
                    ));
                }
            }
            _ => {}
        }
        if paths.len() > 1 || (paths.len() == 1 && matches!(self.source, Source::List(..))) {
            let mut names = paths
                .iter()
                .take(3)
                .filter_map(|p| p.file_name())
                .map(|n| n.to_string_lossy())
                .collect::<Vec<_>>()
                .join(", ");
            if paths.len() > 3 {
                names.push_str(&format!(" … (+{})", count(paths.len() - 3)));
            }
            source = source.child(help_line(names, Tone::Quiet, cx));
        }
        source
    }

    fn gps_checkbox(&self, busy: bool, n: Option<usize>, cx: &mut Context<Self>) -> AnyElement {
        let label = t(
            "仅处理表中有 GPS 坐标的媒体",
            "Only media with GPS in the table",
        );
        let label = n.map_or_else(|| label.to_string(), |n| format!("{label} ({})", count(n)));
        ui::checkbox(
            "redact-gps",
            label,
            self.gps_only,
            busy,
            cx,
            cx.listener(|view, _, _, cx| {
                view.gps_only = !view.gps_only;
                view.reset_sample(cx);
            }),
        )
        .into_any_element()
    }
}
