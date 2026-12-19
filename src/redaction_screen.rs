//! Tools → Media redaction. A local job independent of the Serval binary.
use crate::i18n::{count, t};
use crate::run_bar::{Bar, Tone as BarTone, run_bar};
use crate::screens::form::{Tone, card, field, help_line, pick_folder};
use crate::scroll_area::with_scrollbar;
use crate::settings::Settings;
use crate::theme::TokensExt;
use crate::ui;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, StyledExt,
    button::Button,
    h_flex,
    input::{Input, InputState},
    v_flex,
};
use gpui_kit::*;
use maze_serval_gpui::redaction::{export, picture::Picture, video};
use std::{cell::Cell, path::PathBuf, rc::Rc};

#[derive(Clone, Copy, PartialEq)]
enum Draw {
    Mask,
    Top,
    Bottom,
}
type JpegCache = (
    PathBuf,
    std::time::SystemTime,
    u64,
    Arc<image::DynamicImage>,
);
struct Preview {
    jpeg: Option<JpegCache>,
    path: PathBuf,
    image: Arc<Image>,
    aspect: f32,
    draw: Option<Draw>,
}
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[derive(Default)]
pub struct Redaction {
    inputs: Vec<PathBuf>,
    destination: Option<PathBuf>,
    metadata: maze_serval_gpui::redaction::labels::Metadata,
    picture: Picture,
    custom: Option<Entity<InputState>>,
    pub(crate) stop: Option<Arc<AtomicBool>>,
    summary: String,
    preview: Option<Preview>,
    drag: Option<(Point<Pixels>, Point<Pixels>)>,
    preview_stop: Option<Arc<AtomicBool>>,
    jpeg_cache: Option<JpegCache>,
    sample: Option<PathBuf>,
    moment: video::Moment,
    failures: Vec<String>,
    left_scroll: ScrollHandle,
}

impl Redaction {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            custom: Some(
                cx.new(|cx| InputState::new(window, cx).placeholder("0, 3   /   10, 90, 40, 100")),
            ),
            ..Default::default()
        }
    }
    fn save_picture(&mut self, picture: Picture, cx: &mut Context<Self>) {
        self.picture = picture;
        self.reset_result(cx);
    }
    fn reset_result(&mut self, cx: &mut Context<Self>) {
        if let Some(stop) = self.preview_stop.take() {
            stop.store(true, Ordering::Relaxed);
        }
        self.drag = None;
        self.preview = None;
        self.summary.clear();
        self.failures.clear();
        cx.notify();
    }
    fn preview(
        &mut self,
        choose: bool,
        draw: Option<Draw>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let sample = self.sample.clone();
        let moment = self.moment;
        let cached = self.jpeg_cache.clone();
        let picked = (choose || sample.is_none()).then(|| {
            cx.prompt_for_paths(PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: None,
            })
        });
        let picture = self.picture;
        let metadata = self.metadata;
        let tools_dir = cx
            .global::<Settings>()
            .value("redaction.tools")
            .map(PathBuf::from);
        self.reset_result(cx);
        let stop = Arc::new(AtomicBool::new(false));
        self.preview_stop = Some(stop.clone());
        cx.spawn_in(window, async move |this, cx| {
            let path = match picked {
                Some(picked) => picked
                    .await
                    .ok()
                    .and_then(Result::ok)
                    .flatten()
                    .and_then(|paths| paths.into_iter().next()),
                None => sample,
            };
            let worker_stop = stop.clone();
            let result = if let Some(path) = path {
                Some(
                    cx.background_executor()
                        .spawn(async move {
                            let path = path.canonicalize()?;
                            let picture = if draw.is_some() {
                                Picture::Unchanged
                            } else {
                                picture
                            };
                            if video::is_video(&path) {
                                let tools = video::Tools::find(tools_dir.as_deref())?;
                                let bytes = video::process(
                                    &tools,
                                    &path,
                                    video::Output::Preview(moment),
                                    picture,
                                    metadata,
                                    &worker_stop,
                                )?;
                                if bytes.is_empty() {
                                    return Err(std::io::Error::other("No preview frame decoded"));
                                }
                                let thumb = image::load_from_memory(&bytes)
                                    .map_err(std::io::Error::other)?;
                                return Ok(Preview {
                                    jpeg: None,
                                    path,
                                    aspect: thumb.width() as f32 / thumb.height() as f32,
                                    image: Arc::new(Image::from_bytes(ImageFormat::Jpeg, bytes)),
                                    draw,
                                });
                            }
                            let stat = path.metadata()?;
                            let stamp = stat.modified()?;
                            let base = match cached {
                                Some((ref p, time, len, ref image))
                                    if p == &path && time == stamp && len == stat.len() =>
                                {
                                    image.clone()
                                }
                                _ => {
                                    use image::ImageDecoder as _;
                                    let mut decoder = image::codecs::jpeg::JpegDecoder::new(
                                        std::io::BufReader::new(std::fs::File::open(&path)?),
                                    )
                                    .map_err(std::io::Error::other)?;
                                    let orientation =
                                        decoder.orientation().map_err(std::io::Error::other)?;
                                    let mut frame = image::DynamicImage::from_decoder(decoder)
                                        .map_err(std::io::Error::other)?;
                                    frame.apply_orientation(orientation);
                                    Arc::new(frame.thumbnail(960, 720))
                                }
                            };
                            let image = image::DynamicImage::ImageRgb8(
                                maze_serval_gpui::redaction::picture::edit(
                                    (*base).clone(),
                                    picture,
                                )?,
                            );
                            let mut thumbnail = std::io::Cursor::new(Vec::new());
                            image
                                .write_to(&mut thumbnail, image::ImageFormat::Jpeg)
                                .map_err(std::io::Error::other)?;
                            Ok::<_, std::io::Error>(Preview {
                                jpeg: Some((path.clone(), stamp, stat.len(), base)),
                                path,
                                aspect: image.width() as f32 / image.height() as f32,
                                image: Arc::new(Image::from_bytes(
                                    ImageFormat::Jpeg,
                                    thumbnail.into_inner(),
                                )),
                                draw,
                            })
                        })
                        .await,
                )
            } else {
                None
            };
            let _ = this.update(cx, |view, cx| {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                view.preview_stop = None;
                match result {
                    Some(Ok(mut preview)) => {
                        view.jpeg_cache = preview.jpeg.take();
                        view.sample = Some(preview.path.clone());
                        view.preview = Some(preview);
                    }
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
        let metadata = self.metadata;
        let tools_dir = cx
            .global::<Settings>()
            .value("redaction.tools")
            .map(PathBuf::from);
        let picture = self.picture;
        let stop = Arc::new(AtomicBool::new(false));
        self.stop = Some(stop.clone());
        self.reset_result(cx);
        let (sender, receiver) = std::sync::mpsc::channel();
        let job = cx.background_executor().spawn(async move {
            export::export_with_progress(
                &inputs,
                &dest,
                metadata,
                picture,
                tools_dir.as_deref(),
                &stop,
                |path, done| {
                    let _ = sender.send((path.to_owned(), done));
                },
            )
        });
        cx.spawn(async move |this, cx| {
            loop {
                let mut last = None;
                let disconnected = loop {
                    match receiver.try_recv() {
                        Ok(update) => last = Some(update),
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => break true,
                        Err(std::sync::mpsc::TryRecvError::Empty) => break false,
                    }
                };
                if let Some((path, done)) = last {
                    let _ = this.update(cx, |view, cx| {
                        view.summary = format!(
                            "{} {} · {} {}",
                            t("已处理", "Processed"),
                            done,
                            t("当前文件", "Current file"),
                            path.display()
                        );
                        cx.notify();
                    });
                }
                if disconnected {
                    break;
                }
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(120))
                    .await;
            }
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
        let tokens = cx.tokens().clone();
        let busy = self.stop.is_some() || self.preview_stop.is_some();
        let entity = cx.entity();

        // ── Section 1: Sources & Output ─────────────────────────────────────────
        let input_summary = match self.inputs.as_slice() {
            [] => None,
            [single] => Some(single.display().to_string()),
            many => Some(format!(
                "{} {}",
                count(many.len()),
                t("项媒体输入", "media items selected")
            )),
        };
        let files_btn = Button::new("redact-files")
            .outline()
            .small()
            .disabled(busy)
            .label(t("选择文件…", "Files…"))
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
                            view.sample = None;
                            view.jpeg_cache = None;
                            view.inputs = paths;
                            view.reset_result(cx);
                        });
                    }
                })
                .detach();
            }));
        let folder_btn = Button::new("redact-folder")
            .outline()
            .small()
            .disabled(busy)
            .label(t("选择文件夹…", "Folder…"))
            .on_click(cx.listener(|_, _, window, cx| {
                pick_folder(window, cx, |view: &mut Self, path, _, cx| {
                    view.sample = None;
                    view.jpeg_cache = None;
                    view.inputs = vec![path];
                    view.reset_result(cx);
                });
            }));
        let dest_btn = Button::new("redact-dest")
            .outline()
            .small()
            .disabled(busy)
            .label(t("选择…", "Choose…"))
            .on_click(cx.listener(|_, _, window, cx| {
                pick_folder(window, cx, |view: &mut Self, path, _, cx| {
                    view.destination = Some(path);
                    view.reset_result(cx);
                });
            }));

        let mut io_section = card(cx)
            .child(
                field(t("待处理媒体", "Source media"), cx)
                    .child(ui::path_display(
                        input_summary,
                        t(
                            "未选择照片、视频或文件夹",
                            "No photos, videos, or folder chosen",
                        ),
                        None,
                        cx,
                    ))
                    .child(
                        h_flex()
                            .gap(tokens.px("space-2"))
                            .child(files_btn)
                            .child(folder_btn),
                    ),
            )
            .child(
                field(t("输出文件夹", "Output folder"), cx).child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .gap(tokens.px("space-2"))
                        .child(ui::path_display(
                            self.destination.as_ref().map(|p| p.display().to_string()),
                            t("选择导出目录", "Choose destination folder"),
                            None,
                            cx,
                        ))
                        .child(dest_btn),
                ),
            );
        if self.inputs.len() > 1 {
            let preview_names: Vec<String> = self
                .inputs
                .iter()
                .take(3)
                .map(|p| {
                    p.file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| p.display().to_string())
                })
                .collect();
            let suffix = if self.inputs.len() > 3 {
                format!(" … (+{})", self.inputs.len() - 3)
            } else {
                String::new()
            };
            io_section = io_section.child(help_line(
                format!("{}{suffix}", preview_names.join(", ")),
                Tone::Quiet,
                cx,
            ));
        }

        // ── Section 2: Metadata policy ──────────────────────────────────────────
        let meta_entity = entity.clone();
        let meta_mode = ui::segmented(
            "redact-meta-mode",
            &[
                t("只保留所选", "Keep selected"),
                t("按项移除（高级）", "Remove (advanced)"),
            ],
            usize::from(self.metadata.advanced),
            busy,
            cx,
            move |idx, _, cx| {
                meta_entity.update(cx, |v, cx| {
                    v.metadata.advanced = idx == 1;
                    v.reset_result(cx);
                });
            },
        );
        let mut metadata_section = card(cx).child(field(t("元数据策略", "Metadata policy"), cx).child(meta_mode));
        if self.metadata.advanced {
            let switches = [
                (
                    0usize,
                    t("位置与含坐标备注", "Location & GPS comments"),
                    self.metadata.remove_gps,
                ),
                (1, t("备注", "Comments"), self.metadata.remove_comments),
                (
                    2,
                    t("设备编号", "Device IDs"),
                    self.metadata.remove_device,
                ),
            ];
            let chips = switches.into_iter().map(|(key, label, selected)| {
                ui::chip(
                    ("remove-field", key),
                    label,
                    selected,
                    busy,
                    cx,
                    cx.listener(move |view, _, _, cx| {
                        let slot = match key {
                            0 => &mut view.metadata.remove_gps,
                            1 => &mut view.metadata.remove_comments,
                            _ => &mut view.metadata.remove_device,
                        };
                        *slot = !*slot;
                        view.reset_result(cx);
                    }),
                )
            });
            metadata_section = metadata_section
                .child(h_flex().gap(tokens.px("space-2")).flex_wrap().children(chips))
                .child(help_line(
                    t(
                        "保留其他可写字段；未知字段与关键词仍可能含位点，旧预览和不透明厂商块将丢弃。",
                        "Other writable fields are kept. Unknown fields and keywords may still hold site info; old previews and opaque vendor blocks are dropped.",
                    ),
                    Tone::Quiet,
                    cx,
                ));
        } else {
            let switches = [
                (0usize, t("拍摄时间", "Capture time"), self.metadata.time),
                (1, t("物种", "Species"), self.metadata.species),
                (2, t("个体", "Individual"), self.metadata.individual),
                (3, t("评分", "Rating"), self.metadata.rating),
            ];
            let chips = switches.into_iter().map(|(key, label, selected)| {
                ui::chip(
                    ("keep-label", key),
                    label,
                    selected,
                    busy,
                    cx,
                    cx.listener(move |v, _, _, cx| {
                        match key {
                            0 => v.metadata.time = !v.metadata.time,
                            1 => v.metadata.species = !v.metadata.species,
                            2 => v.metadata.individual = !v.metadata.individual,
                            _ => v.metadata.rating = !v.metadata.rating,
                        }
                        v.reset_result(cx);
                    }),
                )
            });
            metadata_section = metadata_section
                .child(h_flex().gap(tokens.px("space-2")).flex_wrap().children(chips))
                .child(help_line(
                    t(
                        "物种、个体和评分适用于 JPEG 内嵌标注；MP4 可保留拍摄时间和音频。",
                        "Species, individual, and rating apply to embedded JPEG tags. MP4 supports capture time and audio.",
                    ),
                    Tone::Quiet,
                    cx,
                ));
        }

        // ── Section 3: Picture edit ─────────────────────────────────────────────
        let crop_3 = Picture::Crop {
            top: 0,
            bottom: 300,
        };
        let preset_index = if self.picture == Picture::Unchanged {
            0
        } else if self.picture == crop_3 {
            1
        } else {
            usize::MAX
        };
        let pic_entity = entity.clone();
        let picture_preset = ui::segmented(
            "redact-picture-preset",
            &[
                t("保留画面", "Keep picture"),
                t("裁去底部 3%", "Crop bottom 3%"),
            ],
            preset_index,
            busy,
            cx,
            move |idx, _, cx| {
                let next = if idx == 0 {
                    Picture::Unchanged
                } else {
                    crop_3
                };
                pic_entity.update(cx, |view, cx| view.save_picture(next, cx));
            },
        );
        let rule = match self.picture {
            Picture::Unchanged => t("当前规则：保留完整画面", "Rule: keep full picture").to_owned(),
            Picture::Crop { top, bottom } => format!(
                "{} {:.2}% · {} {:.2}%",
                t("当前规则：裁去上部", "Rule: crop top"),
                f32::from(top) / 100.,
                t("下部", "bottom"),
                f32::from(bottom) / 100.
            ),
            Picture::Mask {
                left,
                top,
                right,
                bottom,
            } => format!(
                "{} ({:.2}%, {:.2}%) – ({:.2}%, {:.2}%)",
                t("当前规则：遮挡", "Rule: mask"),
                f32::from(left) / 100.,
                f32::from(top) / 100.,
                f32::from(right) / 100.,
                f32::from(bottom) / 100.
            ),
        };
        let mut picture_section = card(cx).child(field(t("画面处理", "Picture edit"), cx).child(picture_preset));
        if let Some(custom) = &self.custom {
            picture_section = picture_section
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .gap(tokens.px("space-2"))
                        .child(div().flex_1().min_w_0().child(Input::new(custom)))
                        .child(
                            Button::new("apply-region")
                                .outline()
                                .small()
                                .disabled(busy)
                                .label(t("应用", "Apply"))
                                .on_click(cx.listener(|view, _, _, cx| {
                                    let text = view.custom.as_ref().unwrap().read(cx).value();
                                    match parse_region(&text) {
                                        Some(p) => view.save_picture(p, cx),
                                        None => {
                                            view.summary = t(
                                                "请输入有效的 2 或 4 个百分比，以逗号分隔。",
                                                "Enter two or four valid comma-separated percentages.",
                                            )
                                            .into();
                                            cx.notify();
                                        }
                                    }
                                })),
                        ),
                )
                .child(help_line(
                    t(
                        "自定义百分比：裁切填「上, 下」；遮挡填「左, 上, 右, 下」，或直接在右侧预览图上框选。",
                        "Custom percentages: top, bottom for crop; left, top, right, bottom for mask — or draw on the right preview.",
                    ),
                    Tone::Quiet,
                    cx,
                ));
        }
        picture_section = picture_section
            .child(
                div()
                    .px(tokens.px("space-3"))
                    .py(tokens.px("space-2"))
                    .rounded(tokens.px("radius-sm"))
                    .bg(cx.theme().secondary)
                    .text_size(tokens.px("text-sm"))
                    .font_medium()
                    .child(rule.clone()),
            )
            .child(help_line(
                if self.picture == Picture::Unchanged {
                    t(
                        "JPEG 仅改元数据，画质无损且较快；MP4 会重新编码，耗时较长。",
                        "JPEG metadata edits keep quality intact and are fast. MP4 is re-encoded and takes longer.",
                    )
                } else {
                    t(
                        "裁切或遮挡会重新编码，可能轻微影响画质；视频通常比照片耗时更长。",
                        "Crop and mask re-encode media and may affect quality. Videos typically take longer than photos.",
                    )
                },
                Tone::Quiet,
                cx,
            ));

        // ── Left control rail (scrollable) ──────────────────────────────────────
        let mut left_content = v_flex()
            .w_full()
            .p(tokens.px("space-5"))
            .gap(tokens.px("space-5"))
            .child(
                v_flex()
                    .gap(tokens.px("space-1"))
                    .child(
                        div()
                            .text_size(tokens.px("text-xl"))
                            .font_semibold()
                            .child(t("媒体脱敏", "Media redaction")),
                    )
                    .child(
                        div()
                            .text_size(tokens.px("text-sm"))
                            .text_color(cx.theme().muted_foreground)
                            .child(t(
                                "清除敏感位点与画面水印，导出可安全分享的媒体副本。",
                                "Strip sensitive metadata and watermarks into shareable media copies.",
                            )),
                    ),
            )
            .child(io_section)
            .child(metadata_section)
            .child(picture_section);

        if !self.failures.is_empty() {
            left_content = left_content.child(
                card(cx)
                    .child(
                        div()
                            .text_size(tokens.px("text-sm"))
                            .font_semibold()
                            .text_color(cx.theme().danger)
                            .child(format!(
                                "{} ({})",
                                t("导出失败项", "Failed items"),
                                self.failures.len()
                            )),
                    )
                    .children(self.failures.iter().map(|s| {
                        div()
                            .text_size(tokens.px("text-xs"))
                            .text_color(cx.theme().danger)
                            .child(s.clone())
                    })),
            );
        }

        let left_rail = with_scrollbar(
            div()
                .w(tokens.px("split-panel-w"))
                .flex_shrink_0()
                .h_full()
                .bg(tokens.color("surface"))
                .border_r_1()
                .border_color(cx.theme().border),
            div()
                .id("redaction-controls")
                .size_full()
                .overflow_y_scroll()
                .child(left_content),
            &self.left_scroll,
            "redaction-controls",
        );

        // ── Right live preview canvas ───────────────────────────────────────────
        let active_draw = self.preview.as_ref().and_then(|p| p.draw);
        let mut toolbar_left = h_flex().gap(tokens.px("space-2")).items_center().child(
            Button::new("redact-preview")
                .outline()
                .small()
                .disabled(self.stop.is_some())
                .label(if self.preview_stop.is_some() {
                    t("正在生成预览…", "Preparing preview…")
                } else if self.sample.is_some() {
                    t("更换样片…", "Change sample…")
                } else {
                    t("选择样片预览…", "Preview a sample…")
                })
                .on_click(cx.listener(|view, _, window, cx| view.preview(true, None, window, cx))),
        );
        if self.sample.is_some() {
            toolbar_left = toolbar_left.child(
                Button::new("repeat-preview")
                    .outline()
                    .small()
                    .disabled(busy)
                    .label(t("预览当前规则", "Preview rule"))
                    .on_click(cx.listener(|v, _, win, cx| v.preview(false, None, win, cx))),
            );
        }

        let draw_tools = h_flex().gap(tokens.px("space-2")).items_center().children(
            [
                ("draw-mask", t("框选遮挡", "Draw mask"), Draw::Mask),
                ("draw-top", t("裁顶", "Crop top"), Draw::Top),
                ("draw-bottom", t("裁底", "Crop bottom"), Draw::Bottom),
            ]
            .into_iter()
            .map(|(id, label, mode)| {
                ui::chip(
                    id,
                    label,
                    active_draw == Some(mode),
                    busy,
                    cx,
                    cx.listener(move |view, _, window, cx| {
                        view.preview(false, Some(mode), window, cx)
                    }),
                )
            }),
        );

        let mut toolbar_right = h_flex()
            .gap(tokens.px("space-2"))
            .items_center()
            .flex_wrap()
            .child(draw_tools);
        if let Some(sample) = &self.sample
            && video::is_video(sample)
        {
            let moment_idx = match self.moment {
                video::Moment::Start => 0,
                video::Moment::Middle => 1,
                video::Moment::End => 2,
            };
            let moment_entity = entity.clone();
            toolbar_right = toolbar_right.child(ui::segmented(
                "redact-video-moment",
                &[t("首帧", "Start"), t("中段", "Middle"), t("末段", "End")],
                moment_idx,
                self.stop.is_some(),
                cx,
                move |idx, window, cx| {
                    let moment = match idx {
                        0 => video::Moment::Start,
                        1 => video::Moment::Middle,
                        _ => video::Moment::End,
                    };
                    moment_entity.update(cx, |v, cx| {
                        v.moment = moment;
                        v.preview(false, None, window, cx);
                    });
                },
            ));
        }

        let stage = if let Some(preview) = &self.preview {
            let mut picture = div()
                .relative()
                .overflow_hidden()
                .flex_1()
                .min_h_0()
                .w_full()
                .rounded(tokens.px("radius-lg"))
                .bg(rgb(0x191c1e))
                .border_1()
                .border_color(cx.theme().border)
                .child(
                    img(preview.image.clone())
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .object_fit(ObjectFit::Contain),
                );
            if let Some(draw) = preview.draw {
                let bounds = Rc::new(Cell::new(Bounds::<Pixels>::default()));
                let painted = bounds.clone();
                let drag = self.drag;
                let aspect = preview.aspect;
                let overlay = canvas(
                    move |b, _, _| {
                        let width = f32::from(b.size.width).min(f32::from(b.size.height) * aspect);
                        let size = size(px(width), px(width / aspect));
                        let area = Bounds::new(
                            point(
                                b.origin.x + (b.size.width - size.width) * 0.5,
                                b.origin.y + (b.size.height - size.height) * 0.5,
                            ),
                            size,
                        );
                        painted.set(area);
                        area
                    },
                    move |_, area, window, _| {
                        if let Some((a, b)) = drag {
                            let x1 = a.x.min(b.x);
                            let y1 = a.y.min(b.y);
                            let selection = match draw {
                                Draw::Mask => Bounds::new(
                                    point(x1, y1),
                                    size(a.x.max(b.x) - x1, a.y.max(b.y) - y1),
                                ),
                                Draw::Top => Bounds::new(
                                    area.origin,
                                    size(area.size.width, b.y - area.origin.y),
                                ),
                                Draw::Bottom => Bounds::new(
                                    point(area.origin.x, b.y),
                                    size(area.size.width, area.bottom() - b.y),
                                ),
                            };
                            window.paint_quad(fill(selection, rgba(0x000000a0)));
                        }
                    },
                )
                .absolute()
                .size_full();
                let start = bounds.clone();
                let movement = bounds.clone();
                let draw_hint = match draw {
                    Draw::Top => t(
                        "点击水印下沿，移除该线上方的全部画面",
                        "Click below the watermark to crop everything above",
                    ),
                    Draw::Bottom => t(
                        "点击水印上沿，移除该线下方的全部画面",
                        "Click above the watermark to crop everything below",
                    ),
                    Draw::Mask => t(
                        "在画面上拖出矩形，框内将填充为纯黑",
                        "Drag a rectangle on the frame to mask it in black",
                    ),
                };
                picture = picture
                    .child(overlay)
                    .child(
                        div()
                            .absolute()
                            .bottom(tokens.px("space-3"))
                            .left(tokens.px("space-3"))
                            .px(tokens.px("space-3"))
                            .py(tokens.px("space-1"))
                            .rounded(tokens.px("radius-sm"))
                            .bg(rgba(0x191c1ed8))
                            .text_size(tokens.px("text-xs"))
                            .text_color(rgb(0xf4f2ed))
                            .child(draw_hint),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |v, e: &MouseDownEvent, _, cx| {
                            if start.get().contains(&e.position) {
                                v.drag = Some((e.position, e.position));
                                cx.notify();
                            }
                        }),
                    )
                    .on_mouse_move(cx.listener(move |v, e: &MouseMoveEvent, _, cx| {
                        if let Some((a, _)) = v.drag {
                            v.drag = Some((a, clamp_point(movement.get(), e.position)));
                            cx.notify();
                        }
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(move |v, e: &MouseUpEvent, window, cx| {
                            if let Some((a, _)) = v.drag.take() {
                                let area = bounds.get();
                                let b = clamp_point(area, e.position);
                                let x = |p: Pixels| {
                                    ((p - area.left()) / area.size.width * 10000.).round() as u16
                                };
                                let y = |p: Pixels| {
                                    ((p - area.top()) / area.size.height * 10000.).round() as u16
                                };
                                let rule = match draw {
                                    Draw::Mask if x(a.x) != x(b.x) && y(a.y) != y(b.y) => {
                                        Some(Picture::Mask {
                                            left: x(a.x.min(b.x)),
                                            top: y(a.y.min(b.y)),
                                            right: x(a.x.max(b.x)),
                                            bottom: y(a.y.max(b.y)),
                                        })
                                    }
                                    Draw::Top if y(b.y) < 10000 => Some(Picture::Crop {
                                        top: y(b.y),
                                        bottom: 0,
                                    }),
                                    Draw::Bottom if y(b.y) > 0 => Some(Picture::Crop {
                                        top: 0,
                                        bottom: 10000 - y(b.y),
                                    }),
                                    _ => None,
                                };
                                if let Some(rule) = rule {
                                    v.save_picture(rule, cx);
                                    v.preview(false, None, window, cx);
                                    v.summary = t(
                                        "已保存选区，正在预览当前规则。",
                                        "Selection saved; previewing the current rule.",
                                    )
                                    .into();
                                } else {
                                    cx.notify();
                                }
                            }
                        }),
                    )
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(|v, _, _, cx| {
                            v.drag = None;
                            cx.notify();
                        }),
                    );
            }
            picture
        } else {
            v_flex()
                .flex_1()
                .min_h_0()
                .w_full()
                .items_center()
                .justify_center()
                .gap(tokens.px("space-3"))
                .rounded(tokens.px("radius-lg"))
                .bg(tokens.color("surface"))
                .border_1()
                .border_color(cx.theme().border)
                .p(tokens.px("space-6"))
                .child(
                    Icon::new(IconName::EyeOff)
                        .size(px(28.))
                        .text_color(cx.theme().muted_foreground),
                )
                .child(
                    div()
                        .text_size(tokens.px("text-lg"))
                        .font_semibold()
                        .child(t("实时画面预览", "Live picture preview")),
                )
                .child(
                    div()
                        .max_w(px(360.))
                        .text_center()
                        .text_size(tokens.px("text-sm"))
                        .text_color(cx.theme().muted_foreground)
                        .child(t(
                            "选择一张样片照片或视频，即可在右侧预览当前规则，或直接框选遮挡与裁切边界。",
                            "Pick a sample photo or video to preview the current rule, or draw a mask / crop boundary directly.",
                        )),
                )
                .child(
                    Button::new("redact-preview-empty")
                        .outline()
                        .disabled(self.stop.is_some())
                        .label(if self.preview_stop.is_some() {
                            t("正在生成预览…", "Preparing preview…")
                        } else {
                            t("选择样片预览…", "Choose sample…")
                        })
                        .on_click(
                            cx.listener(|view, _, window, cx| view.preview(true, None, window, cx)),
                        ),
                )
        };

        let sample_caption = self
            .preview
            .as_ref()
            .map(|p| p.path.display().to_string())
            .or_else(|| self.sample.as_ref().map(|p| p.display().to_string()))
            .unwrap_or_else(|| t("未加载样片", "No sample loaded").into());

        let right_canvas = v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(tokens.color("preview-canvas"))
            .p(tokens.px("space-5"))
            .gap(tokens.px("space-3"))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap(tokens.px("space-3"))
                    .flex_wrap()
                    .child(toolbar_left)
                    .child(toolbar_right),
            )
            .child(stage)
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap(tokens.px("space-3"))
                    .text_size(tokens.px("text-xs"))
                    .text_color(cx.theme().muted_foreground)
                    .child(div().flex_1().min_w_0().truncate().child(sample_caption))
                    .child(div().flex_shrink_0().child(rule)),
            );

        // ── Bottom unified Run Bar ──────────────────────────────────────────────
        let ffmpeg_status = cx
            .global::<Settings>()
            .value("redaction.tools")
            .map(|dir| format!("FFmpeg: {dir}"))
            .unwrap_or_else(|| {
                t("FFmpeg：自动查找", "FFmpeg: auto-detect").into()
            });
        let running = self.stop.is_some();
        let ready = !busy && !self.inputs.is_empty() && self.destination.is_some();
        let (bar_tone, bar_title, bar_detail) = if running {
            (
                BarTone::Running,
                t("正在导出媒体副本…", "Exporting media copies…").to_owned(),
                self.summary.clone(),
            )
        } else if !self.summary.is_empty() {
            let tone = if !self.failures.is_empty() {
                BarTone::Warning
            } else {
                BarTone::Success
            };
            (tone, self.summary.clone(), ffmpeg_status)
        } else if ready {
            (
                BarTone::Idle,
                format!(
                    "{} {} {}",
                    t("就绪：将处理", "Ready:"),
                    count(self.inputs.len()),
                    t("项输入", "input(s)")
                ),
                ffmpeg_status,
            )
        } else {
            (
                BarTone::Idle,
                t("请选择待处理媒体与输出文件夹", "Choose source media and an output folder")
                    .to_owned(),
                ffmpeg_status,
            )
        };
        let bar = Bar {
            tone: bar_tone,
            title: bar_title,
            detail: bar_detail,
            progress: running.then_some(None),
            command: String::new(),
            button: if running {
                t("取消导出", "Cancel export")
            } else {
                t("导出媒体副本", "Export media copies")
            },
            shortcut: "",
            enabled: running || ready,
            secondary: (!busy).then_some(t("FFmpeg 目录…", "FFmpeg folder…")),
        };

        let stop_handle = self.stop.clone();
        let run_action = cx.listener(move |view, _, _, cx| {
            if let Some(stop) = &stop_handle {
                stop.store(true, Ordering::Relaxed);
            } else {
                view.run(cx);
            }
        });
        let ffmpeg_action = cx.listener(|_, _, window, cx| {
            pick_folder(window, cx, |view: &mut Self, path, _, cx| {
                Settings::update(cx, |settings| {
                    settings.set_value("redaction.tools", path.to_string_lossy())
                });
                view.reset_result(cx);
            })
        });

        v_flex()
            .size_full()
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(left_rail)
                    .child(right_canvas),
            )
            .child(run_bar(bar, None, run_action, ffmpeg_action, cx))
    }
}

fn parse_region(text: &str) -> Option<Picture> {
    let values: Vec<u16> = text
        .replace('，', ",")
        .split(',')
        .map(|s| {
            let v = s.trim().trim_end_matches('%').parse::<f64>().ok()?;
            (0.0..=100.0)
                .contains(&v)
                .then(|| (v * 100.).round() as u16)
        })
        .collect::<Option<_>>()?;
    match values.as_slice() {
        [top, bottom] if u32::from(*top) + u32::from(*bottom) < 10000 => Some(Picture::Crop {
            top: *top,
            bottom: *bottom,
        }),
        [left, top, right, bottom] if left < right && top < bottom => Some(Picture::Mask {
            left: *left,
            top: *top,
            right: *right,
            bottom: *bottom,
        }),
        _ => None,
    }
}

fn clamp_point(bounds: Bounds<Pixels>, p: Point<Pixels>) -> Point<Pixels> {
    point(
        p.x.clamp(bounds.left(), bounds.right()),
        p.y.clamp(bounds.top(), bounds.bottom()),
    )
}
