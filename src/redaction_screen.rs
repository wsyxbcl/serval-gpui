//! Tools → Media redaction. A local job independent of the Serval binary.
use crate::i18n::t;
use crate::screens::form::{card, pick_folder};
use gpui_kit::component::{
    Disableable as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use gpui_kit::*;
use maze_serval_gpui::redaction::{export, picture::Picture};
use std::path::PathBuf;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[derive(Default)]
pub struct Redaction {
    inputs: Vec<PathBuf>,
    destination: Option<PathBuf>,
    omit_time: bool,
    picture: Picture,
    stop: Option<Arc<AtomicBool>>,
    summary: String,
    preview: Option<(PathBuf, Arc<Image>)>,
    previewing: bool,
    failures: Vec<String>,
}

impl Redaction {
    fn reset_result(&mut self, cx: &mut Context<Self>) {
        self.preview = None;
        self.summary.clear();
        self.failures.clear();
        cx.notify();
    }
    fn preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        let picture = self.picture;
        let keep_time = !self.omit_time;
        self.previewing = true;
        self.reset_result(cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = if let Ok(Ok(Some(paths))) = picked.await
                && let Some(path) = paths.into_iter().next()
            {
                Some(
                    cx.background_executor()
                        .spawn(async move {
                            let input = std::fs::read(&path)?;
                            let bytes = maze_serval_gpui::redaction::picture::export_jpeg(
                                &input, keep_time, picture,
                            )?;
                            let image =
                                image::load_from_memory(&bytes).map_err(std::io::Error::other)?;
                            let mut thumbnail = std::io::Cursor::new(Vec::new());
                            image
                                .thumbnail(960, 720)
                                .write_to(&mut thumbnail, image::ImageFormat::Jpeg)
                                .map_err(std::io::Error::other)?;
                            Ok::<_, std::io::Error>((
                                path,
                                Arc::new(Image::from_bytes(
                                    ImageFormat::Jpeg,
                                    thumbnail.into_inner(),
                                )),
                            ))
                        })
                        .await,
                )
            } else {
                None
            };
            let _ = this.update(cx, |view, cx| {
                view.previewing = false;
                match result {
                    Some(Ok(preview)) => view.preview = Some(preview),
                    Some(Err(e)) => view.summary = e.to_string(),
                    None => (),
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn run(&mut self, cx: &mut Context<Self>) {
        if self.stop.is_some() || self.inputs.is_empty() {
            return;
        }
        let Some(dest) = self.destination.clone() else {
            return;
        };
        let inputs = self.inputs.clone();
        let keep_time = !self.omit_time;
        let picture = self.picture;
        let stop = Arc::new(AtomicBool::new(false));
        self.stop = Some(stop.clone());
        self.reset_result(cx);
        let job = cx
            .background_executor()
            .spawn(async move { export::export(&inputs, &dest, keep_time, picture, &stop) });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |view, cx| {
                view.stop = None;
                match result {
                    Ok(report) => {
                        view.summary = format!(
                            "{} · {} {} · {} {} · {} {}",
                            if report.cancelled {
                                t("已取消", "Cancelled")
                            } else {
                                t("已完成", "Finished")
                            },
                            report.written,
                            t("已导出", "exported"),
                            report.existing,
                            t("已有，跳过", "already present"),
                            report.errors.len(),
                            t("失败", "failed")
                        );
                        view.failures = report
                            .errors
                            .into_iter()
                            .map(|(path, e)| format!("{} — {e}", path.display()))
                            .collect();
                    }
                    Err(e) => view.summary = e.to_string(),
                }
                cx.notify();
            });
        })
        .detach();
    }
}
impl Render for Redaction {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let busy = self.stop.is_some() || self.previewing;
        let files = Button::new("redact-files")
            .outline()
            .disabled(busy)
            .label(t("选择 JPEG…", "Choose JPEGs…"))
            .on_click(cx.listener(|_, _, window, cx| {
                let picked = cx.prompt_for_paths(PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: true,
                    prompt: None,
                });
                cx.spawn_in(window, async move |this, cx| {
                    if let Ok(Ok(Some(paths))) = picked.await {
                        let _ = this.update(cx, |view, cx| {
                            view.inputs = paths;
                            view.reset_result(cx);
                        });
                    }
                })
                .detach();
            }));
        let folder = Button::new("redact-folder")
            .outline()
            .disabled(busy)
            .label(t("选择源文件夹…", "Choose source folder…"))
            .on_click(cx.listener(|_, _, window, cx| {
                pick_folder(window, cx, |view: &mut Self, path, _, cx| {
                    view.inputs = vec![path];
                    view.reset_result(cx);
                });
            }));
        let time = Button::new("redact-time")
            .outline()
            .disabled(busy)
            .label(if self.omit_time {
                t("拍摄时间：移除", "Capture time: remove")
            } else {
                t("拍摄时间：保留", "Capture time: keep")
            })
            .on_click(cx.listener(|view, _, _, cx| {
                view.omit_time = !view.omit_time;
                view.reset_result(cx);
            }));
        let destination = Button::new("redact-dest")
            .outline()
            .disabled(busy)
            .label(t("选择输出文件夹…", "Choose output folder…"))
            .on_click(cx.listener(|_, _, window, cx| {
                pick_folder(window, cx, |view: &mut Self, path, _, cx| {
                    view.destination = Some(path);
                    view.reset_result(cx);
                });
            }));
        let choices = [
            (
                "unchanged",
                t("保留画面", "Keep picture"),
                Picture::Unchanged,
            ),
            (
                "crop",
                t("裁去底部 3%", "Crop bottom 3%"),
                Picture::Crop {
                    top: 0,
                    bottom: 300,
                },
            ),
            (
                "mask",
                t("遮挡 UVL7 坐标与海拔", "Mask UVL7 coordinates and altitude"),
                Picture::Mask {
                    left: 1562,
                    top: 9722,
                    right: 3907,
                    bottom: 10000,
                },
            ),
        ];
        let picture = choices.into_iter().map(|(id, label, picture)| {
            let button = Button::new(id).label(label).disabled(busy);
            let button = if self.picture == picture {
                button.primary()
            } else {
                button.outline()
            };
            button.on_click(cx.listener(move |view, _, _, cx| {
                view.picture = picture;
                view.reset_result(cx);
            }))
        });
        let mut page = v_flex().gap(px(12.))
            .child(card(cx).child(h_flex().gap(px(8.)).child(files).child(folder))
                .children(self.inputs.iter().map(|p| div().child(p.display().to_string()))))
            .child(card(cx).child(t("仅保留方向、色彩配置和选定的拍摄时间。导出副本不含内嵌标注。",
                "Keeps orientation, colour profiles and optionally capture time. Exported copies omit embedded labels.")).child(time))
            .child(card(cx).child(t("画面处理","Picture")).child(h_flex().gap(px(8.)).children(picture)))
            .child(card(cx).child(destination).children(self.destination.iter().map(|p| div().child(p.display().to_string()))));
        page = page.child(
            Button::new("redact-preview")
                .outline()
                .disabled(busy)
                .label(if self.previewing {
                    t("正在生成预览…", "Preparing preview…")
                } else {
                    t("选择样片预览…", "Preview a sample…")
                })
                .on_click(cx.listener(|view, _, window, cx| view.preview(window, cx))),
        );
        if let Some((path, image)) = &self.preview {
            page = page.child(
                card(cx).child(path.display().to_string()).child(
                    img(image.clone())
                        .w_full()
                        .h(px(320.))
                        .object_fit(ObjectFit::Contain),
                ),
            );
        }
        if let Some(stop) = self.stop.clone() {
            page = page.child(
                Button::new("redact-stop")
                    .label(t("取消导出", "Cancel export"))
                    .on_click(move |_, _, _| stop.store(true, Ordering::Relaxed)),
            );
        } else {
            page = page.child(
                Button::new("redact-start")
                    .primary()
                    .disabled(busy || self.inputs.is_empty() || self.destination.is_none())
                    .label(t("导出 JPEG 副本", "Export JPEG copies"))
                    .on_click(cx.listener(|view, _, _, cx| view.run(cx))),
            );
        }
        page.child(self.summary.clone())
            .children(self.failures.iter().map(|s| div().child(s.clone())))
    }
}
