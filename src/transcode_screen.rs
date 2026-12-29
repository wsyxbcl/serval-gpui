//! Local conversion tool. Replacement consent belongs to one inspected plan.
use crate::{
    app::Waxbill,
    i18n::{count, t},
    run_bar::{Bar, Tone as BarTone, run_bar},
    screens::{
        ScreenId,
        form::{Tone, accept_path_drop, card, field, help_line, pick_folder},
    },
    settings::{self, Settings},
    theme::TokensExt,
    ui,
};
use gpui_kit::component::v_flex;
use gpui_kit::*;
use maze_serval_gpui::media::transcode::{Inspection, Plan, Progress, Report, SaveMode};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

#[derive(Default)]
pub struct Conversion {
    pub source: Option<PathBuf>,
    output: Option<PathBuf>,
    replace: bool,
    pub(crate) approved: bool,
    plan: Option<Plan>,
    total: usize,
    skipped: usize,
    progress: Progress,
    inspection: Option<Inspection>,
    report: Option<Report>,
    error: Option<String>,
    inspection_cancelled: bool,
    pub stop: Option<Arc<AtomicBool>>,
}

fn size(n: u64) -> String {
    if n < 1_000_000 {
        format!("{:.1} KB", n as f64 / 1e3)
    } else if n < 1_000_000_000 {
        format!("{:.1} MB", n as f64 / 1e6)
    } else {
        format!("{:.2} GB", n as f64 / 1e9)
    }
}

fn batch_summary(videos: usize, bytes: u64, free: Option<u64>) -> String {
    format!(
        "{} {} · {} · {} {}",
        count(videos),
        t("个视频", "videos"),
        size(bytes),
        t("可用空间", "Available space"),
        free.map(size).unwrap_or_else(|| "—".into())
    )
}

impl Conversion {
    pub fn inspection_example() -> Self {
        Self {
            source: Some("/data/2024_spring".into()),
            replace: true,
            inspection: Some(Inspection {
                candidates: 1285,
                bytes: 86_400_000_000,
                free: Some(120_500_000_000),
                skipped: 1,
                checked: Some(514),
            }),
            ..Default::default()
        }
    }

    fn busy(&self) -> bool {
        self.stop.is_some() || self.inspection.is_some()
    }

    fn reset(&mut self) {
        self.approved = false;
        self.plan = None;
        self.total = 0;
        self.skipped = 0;
        self.progress = Progress::default();
        self.inspection = None;
        self.report = None;
        self.error = None;
        self.inspection_cancelled = false;
    }
    pub fn cancel(&self) {
        if let Some(stop) = &self.stop {
            stop.store(true, Ordering::Relaxed);
        }
    }
    fn ready(&self) -> bool {
        self.source.is_some()
            && (self.replace || self.output.is_some())
            && self
                .plan
                .as_ref()
                .is_none_or(|p| p.total() == 0 || !self.replace || self.approved)
    }
}

enum Finished {
    Inspected(Plan),
    Converted(Report),
}

impl Waxbill {
    fn convert_or_stop(&mut self, cx: &mut Context<Self>) {
        if self.conversion.stop.is_some() {
            self.conversion.cancel();
            cx.notify();
            return;
        }
        if self.conversion.inspection.take().is_some() {
            // The design preview has no background job to cancel.
            self.conversion.inspection_cancelled = true;
            cx.notify();
            return;
        }
        if self.screen != ScreenId::Transcode
            || self.tools_busy(cx)
            || self.running_screen().is_some()
            || self.handoff.is_some()
            || !self.conversion.ready()
        {
            return;
        }
        let view = &mut self.conversion;
        let Some(state) = settings::config_dir() else {
            view.error = Some(t("找不到配置目录", "Cannot locate configuration folder").into());
            cx.notify();
            return;
        };
        let source = view.source.clone().unwrap();
        let mode = if view.replace {
            SaveMode::ReplaceInPlace
        } else if let Some(dir) = &view.output {
            SaveMode::ExportTo(dir.clone())
        } else {
            return;
        };
        let tools = cx
            .global::<Settings>()
            .value("redaction.tools")
            .map(PathBuf::from);
        let plan = view.plan.take().filter(|p| p.total() > 0);
        view.reset();
        if let Some(p) = &plan {
            view.total = p.total();
            view.skipped = p.skipped.len();
        }
        let stop = Arc::new(AtomicBool::new(false));
        view.stop = Some(stop.clone());
        cx.notify();
        let (tx, rx) = std::sync::mpsc::channel();
        let task = cx.background_executor().spawn(async move {
            if let Some(plan) = plan {
                plan.execute(&stop, |p| {
                    let _ = tx.send((p.clone(), None));
                })
                .map(Finished::Converted)
            } else {
                Plan::inspect(
                    &source,
                    mode,
                    &state.join("conversion"),
                    tools.as_deref(),
                    &stop,
                    |path, inspection| {
                        let _ = tx.send((
                            Progress {
                                current: path.to_owned(),
                                ..Default::default()
                            },
                            Some(inspection),
                        ));
                    },
                )
                .map(Finished::Inspected)
            }
        });
        cx.spawn(async move |this, cx| {
            loop {
                let mut last = None;
                let done = loop {
                    match rx.try_recv() {
                        Ok(p) => last = Some(p),
                        Err(std::sync::mpsc::TryRecvError::Empty) => break false,
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => break true,
                    }
                };
                if let Some(p) = last {
                    let _ = this.update(cx, |app, cx| {
                        (app.conversion.progress, app.conversion.inspection) = p;
                        cx.notify();
                    });
                }
                if done {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(120))
                    .await;
            }
            let result = task.await;
            let _ = this.update(cx, |app, cx| {
                let view = &mut app.conversion;
                view.inspection = None;
                let cancelled = view.stop.take().is_some_and(|s| s.load(Ordering::Relaxed));
                match result {
                    Ok(Finished::Converted(r)) => view.report = Some(r),
                    _ if cancelled && view.total == 0 => view.inspection_cancelled = true,
                    Ok(Finished::Inspected(plan)) => view.plan = Some(plan),
                    Err(e) => view.error = Some(e.to_string()),
                }
                app.page_top();
                cx.notify();
            });
        })
        .detach();
    }

    fn set_conversion_folder(&mut self, source: bool, path: PathBuf, cx: &mut Context<Self>) {
        let view = &mut self.conversion;
        if view.busy() {
            return;
        }
        view.reset();
        if source {
            view.source = Some(path);
        } else {
            view.output = Some(path);
        }
        cx.notify();
    }

    fn folder_field(&self, source: bool, cx: &mut Context<Self>) -> Div {
        let view = &self.conversion;
        let (id, label, path) = if source {
            ("tc-source", t("视频文件夹", "Video folder"), &view.source)
        } else {
            ("tc-output", t("输出位置", "Output folder"), &view.output)
        };
        let row = field(label, cx).child(
            ui::field_row(cx)
                .child(ui::path_display(
                    path.as_ref().map(|p| p.display().to_string()),
                    t("选择或拖入文件夹", "Choose or drop a folder"),
                    None,
                    cx,
                ))
                .child(
                    ui::outline_button(id, t("选择…", "Choose…"), view.busy(), cx).on_click(
                        cx.listener(move |_, _, window, cx| {
                            pick_folder(window, cx, move |app: &mut Self, path, _, cx| {
                                app.set_conversion_folder(source, path, cx);
                            });
                        }),
                    ),
                ),
        );
        if view.busy() {
            return row;
        }
        let entity = cx.entity();
        accept_path_drop(row, cx, move |path, _, cx| {
            if path.is_dir() {
                entity.update(cx, |app, cx| {
                    app.set_conversion_folder(source, path.to_owned(), cx)
                });
            }
        })
    }

    pub fn conversion_form(&self, cx: &mut Context<Self>) -> Div {
        let view = &self.conversion;
        let busy = view.busy();
        let entity = cx.entity();
        let options = ui::segmented(
            "tc-mode",
            &[
                t("导出到新目录", "Separate folder"),
                t("原地替换", "Replace in place"),
            ],
            usize::from(view.replace),
            busy,
            cx,
            move |i, _, cx| {
                entity.update(cx, |app, cx| {
                    if !app.conversion.busy() {
                        app.conversion.reset();
                        app.conversion.replace = i == 1;
                        cx.notify();
                    }
                });
            },
        );
        let mut fields = card(cx)
            .child(self.folder_field(true, cx))
            .child(field(t("保存方式", "Save mode"), cx).child(options));
        if view.replace {
            let warning = t(
                "逐个验证 MP4 并迁移 XMP 和备份后删除原件。已完成的替换无法撤销。",
                "After MP4 verification and XMP migration, originals are deleted permanently.",
            );
            fields = fields.child(help_line(warning, Tone::Danger, cx));
        } else {
            let hint = t(
                "保留原件，复制配套 XMP。请选择与源目录分开的文件夹。",
                "Keep originals and copy XMP sidecars. Choose a folder outside the source tree.",
            );
            fields =
                fields
                    .child(self.folder_field(false, cx))
                    .child(help_line(hint, Tone::Quiet, cx));
        }
        let mut body = v_flex().gap(cx.tokens().px("space-4")).child(fields);
        let mut issues = &[][..];
        if let Some(check) = view.inspection {
            let section = field(t("候选视频", "Candidate videos"), cx)
                .child(batch_summary(check.candidates, check.bytes, check.free))
                .child(help_line(
                    format!(
                        "{} {} · {}",
                        count(check.skipped),
                        t("个跳过", "skipped"),
                        t("检查完成后显示可转换数量", "Final count after inspection")
                    ),
                    Tone::Quiet,
                    cx,
                ));
            body = body.child(card(cx).child(section));
        }
        if let Some(plan) = &view.plan {
            let mut section = field(t("转换计划", "Conversion plan"), cx)
                .child(batch_summary(plan.total(), plan.bytes, plan.free))
                .child(help_line(
                    format!(
                        "{} {} · {} {} · {} {}",
                        count(plan.copy_video),
                        t("个保留视频流", "without video recompression"),
                        count(plan.reencode()),
                        t("个重新编码", "re-encoded"),
                        count(plan.skipped.len()),
                        t("个跳过", "skipped")
                    ),
                    Tone::Quiet,
                    cx,
                ))
                .child(help_line(
                    t(
                        "重编码可能降低画质，部分私有元数据可能丢失。",
                        "Re-encoding can reduce quality. Some private metadata may be lost.",
                    ),
                    Tone::Quiet,
                    cx,
                ));
            if plan.recovery() {
                section = section.child(help_line(
                    t(
                        "发现未完成的替换。将先核对记录和文件内容，再继续清理。",
                        "An interrupted replacement will be verified before cleanup.",
                    ),
                    Tone::Danger,
                    cx,
                ));
            }
            if view.replace && plan.total() > 0 {
                let entity = cx.entity();
                section = section.child(ui::checkbox(
                    "tc-consent",
                    t(
                        "我已核对范围，同意删除转换成功的原件",
                        "I reviewed the scope and agree to remove converted originals",
                    ),
                    view.approved,
                    false,
                    cx,
                    move |_, _, cx| {
                        entity.update(cx, |app, cx| {
                            app.conversion.approved = !app.conversion.approved;
                            cx.notify();
                        });
                    },
                ));
            }
            issues = &plan.skipped;
            body = body.child(card(cx).child(section));
        }
        if let Some(report) = &view.report {
            let p = &report.progress;
            let mut section = field(t("转换结果", "Conversion results"), cx)
                .child(format!(
                    "{} {} · {} {} · {} {}",
                    count(p.written),
                    t("个完成", "completed"),
                    count(view.skipped),
                    t("个跳过", "skipped"),
                    count(report.errors.len()),
                    t("个失败", "failed")
                ))
                .child(help_line(
                    format!(
                        "{} → {} · {} {}",
                        size(p.before),
                        size(p.after),
                        if p.before >= p.after {
                            t("体积减少", "Size reduction")
                        } else {
                            t("体积增加", "Size increase")
                        },
                        size(p.before.abs_diff(p.after))
                    ),
                    Tone::Quiet,
                    cx,
                ));
            if report.interrupted {
                section = section.child(help_line(
                    t(
                        "任务已停止。请检查存储空间和磁盘连接，重新检查后继续。",
                        "Stopped. Check disk space and connections, then inspect again.",
                    ),
                    Tone::Danger,
                    cx,
                ));
            }
            if report.pending {
                section = section.child(help_line(
                    t(
                        "有替换待核对。请重新检查同一目录。",
                        "Pending replacement. Inspect the same folder again.",
                    ),
                    Tone::Danger,
                    cx,
                ));
            }
            let log = report.log.clone();
            section = section
                .child(help_line(
                    t(
                        "请对转换后的目录重新运行标签读取，更新表内路径。",
                        "Run Read tags again on the converted folder to refresh paths.",
                    ),
                    Tone::Quiet,
                    cx,
                ))
                .child(
                    ui::outline_button(
                        "tc-report",
                        t("打开转换记录", "Open conversion log"),
                        false,
                        cx,
                    )
                    .on_click(move |_, _, cx| cx.open_with_system(&log)),
                );
            issues = &report.errors;
            body = body.child(card(cx).child(section));
        }
        if let Some(error) = &view.error {
            body = body.child(help_line(error.clone(), Tone::Danger, cx));
        }
        for (path, msg) in issues.iter().take(10) {
            body = body.child(help_line(
                format!("{} — {msg}", path.display()),
                Tone::Danger,
                cx,
            ));
        }
        body
    }

    pub fn conversion_bar(&self, vp: ui::Viewport, cx: &mut Context<Self>) -> AnyElement {
        let view = &self.conversion;
        let busy = view.busy();
        let mut fraction = None;
        let blocked = !busy && (self.tools_busy(cx) || self.running_screen().is_some());
        let (tone, title) = if busy {
            let p = &view.progress;
            if let Some(check) = view.inspection
                && check.candidates > 0
                && let Some(done) = check.checked
            {
                fraction = Some(done as f32 / check.candidates as f32);
                (
                    BarTone::Running,
                    format!(
                        "{} · {} / {}",
                        t("正在检查视频格式", "Inspecting video formats"),
                        count(done),
                        count(check.candidates)
                    ),
                )
            } else if view.total == 0 {
                (
                    BarTone::Running,
                    t("正在扫描文件夹", "Scanning folders").into(),
                )
            } else {
                fraction = Some(p.done as f32 / view.total as f32);
                (
                    BarTone::Running,
                    format!(
                        "{} / {} · {} → {}",
                        count(p.done),
                        count(view.total),
                        size(p.before),
                        size(p.after)
                    ),
                )
            }
        } else if blocked {
            (
                BarTone::Warning,
                t("请等待当前任务结束", "Wait for the running task").into(),
            )
        } else if let Some(r) = &view.report {
            if r.pending || r.interrupted || !r.errors.is_empty() && r.progress.written == 0 {
                (
                    BarTone::Danger,
                    t("请检查上方提示", "Check the message above").into(),
                )
            } else if r.cancelled {
                (BarTone::Idle, t("已取消", "Cancelled").into())
            } else if !r.errors.is_empty() || r.progress.done != view.total {
                (
                    BarTone::Warning,
                    t("部分任务未完成", "Some conversions did not finish").into(),
                )
            } else {
                (
                    BarTone::Success,
                    t("转换完成", "Conversion finished").into(),
                )
            }
        } else if view.inspection_cancelled {
            (
                BarTone::Idle,
                t("已取消检查", "Inspection cancelled").into(),
            )
        } else if view.error.is_some() {
            (
                BarTone::Danger,
                t("请检查上方提示", "Check the message above").into(),
            )
        } else if let Some(p) = &view.plan {
            (
                BarTone::Idle,
                if p.total() == 0 {
                    t("没有可转换的视频", "No eligible videos")
                } else {
                    t("请核对转换计划", "Review the plan")
                }
                .into(),
            )
        } else {
            (
                BarTone::Idle,
                t("选择文件夹并检查视频", "Choose folders and inspect videos").into(),
            )
        };
        let bar = Bar {
            tone,
            title,
            detail: if busy {
                view.progress.current.display().to_string()
            } else {
                cx.global::<Settings>()
                    .value("redaction.tools")
                    .unwrap_or(t("自动查找 FFmpeg", "Find FFmpeg automatically"))
                    .into()
            },
            progress: busy.then_some(fraction),
            command: String::new(),
            copied: false,
            shortcut: "",
            button: if busy {
                t("取消", "Cancel")
            } else if view.plan.as_ref().is_none_or(|p| p.total() == 0) {
                t("检查视频", "Inspect videos")
            } else if view.replace {
                t("确认替换并删除原件", "Replace and delete originals")
            } else {
                t("开始转码", "Convert")
            },
            enabled: busy || (!blocked && view.ready()),
            secondary: (!busy).then_some(t("FFmpeg 目录…", "FFmpeg folder…")),
        };
        run_bar(
            bar,
            Some(vp.content_max_w),
            vp.page_pad_x,
            cx.listener(|app, _, _, cx| app.convert_or_stop(cx)),
            cx.listener(|_, _, window, cx| {
                pick_folder(window, cx, |app: &mut Self, path, _, cx| {
                    if !app.conversion.busy() {
                        Settings::update(cx, |s| {
                            s.set_value("redaction.tools", path.to_string_lossy())
                        });
                        app.conversion.reset();
                        cx.notify();
                    }
                })
            }),
            |_, _, _| {},
            cx,
        )
        .into_any_element()
    }
}
