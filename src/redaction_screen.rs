//! Tools → Media redaction. A local job independent of the Serval binary.
mod coordinates;
use crate::i18n::t;
use crate::screens::form::{card, pick_folder};
use crate::settings::Settings;
use gpui_kit::component::{
    Disableable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputState},
    v_flex,
};
use gpui_kit::*;
use maze_serval_gpui::redaction::{
    export,
    picture::{Picture, Templates},
    video,
};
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
    scan: Option<Vec<coordinates::Row>>,
    scanning: bool,
    scan_page: usize,
    destination: Option<PathBuf>,
    metadata: maze_serval_gpui::redaction::labels::Metadata,
    templates: Templates,
    group: Option<PathBuf>,
    group_video: bool,
    custom: Option<Entity<InputState>>,
    stop: Option<Arc<AtomicBool>>,
    summary: String,
    preview: Option<Preview>,
    drag: Option<(Point<Pixels>, Point<Pixels>)>,
    previewing: bool,
    jpeg_cache: Option<JpegCache>,
    sample: Option<PathBuf>,
    moment: video::Moment,
    failures: Vec<String>,
}

impl Redaction {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let templates = cx
            .global::<Settings>()
            .value("redaction.templates")
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or_default();
        Self {
            templates,
            custom: Some(cx.new(|cx| {
                InputState::new(window, cx).placeholder("0, 3   /   15.62, 97.22, 39.07, 100")
            })),
            ..Default::default()
        }
    }
    fn selected(&self) -> Picture {
        match &self.group {
            Some(folder) => self
                .templates
                .picture_for(&folder.join(if self.group_video {
                    "sample.mp4"
                } else {
                    "sample.jpg"
                })),
            None => self.templates.default,
        }
    }
    fn save_picture(&mut self, picture: Picture, cx: &mut Context<Self>) {
        if let Some(group) = &self.group {
            self.templates
                .set_group(group.clone(), self.group_video, picture);
        } else {
            self.templates.default = picture;
        }
        self.persist_templates(cx);
    }
    fn persist_templates(&mut self, cx: &mut Context<Self>) {
        if let Ok(json) = serde_json::to_string(&self.templates) {
            Settings::update(cx, |s| s.set_value("redaction.templates", json));
        }
        self.reset_result(cx);
    }
    fn reset_result(&mut self, cx: &mut Context<Self>) {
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
        let templates = self.templates.clone();
        let metadata = self.metadata;
        let tools_dir = cx
            .global::<Settings>()
            .value("redaction.tools")
            .map(PathBuf::from);
        self.previewing = true;
        self.reset_result(cx);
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
            let result = if let Some(path) = path {
                Some(
                    cx.background_executor()
                        .spawn(async move {
                            let path = path.canonicalize()?;
                            let picture = if draw.is_some() {
                                Picture::Unchanged
                            } else {
                                templates.picture_for(&path)
                            };
                            if video::is_video(&path) {
                                let tools = video::Tools::find(tools_dir.as_deref())?;
                                let bytes = video::process(
                                    &tools,
                                    &path,
                                    video::Output::Preview(moment),
                                    picture,
                                    metadata,
                                    &AtomicBool::new(false),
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
                view.previewing = false;
                match result {
                    Some(Ok(mut preview)) => {
                        view.jpeg_cache = preview.jpeg.take();
                        view.sample = Some(preview.path.clone());
                        if draw.is_some() {
                            // A draw action targets the displayed sample's actual deployment and media type.
                            if !view
                                .group
                                .as_ref()
                                .is_some_and(|folder| preview.path.starts_with(folder))
                            {
                                view.group = preview.path.parent().map(|p| p.to_owned());
                            }
                            view.group_video = video::is_video(&preview.path);
                        }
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
        let (inputs, root) = match &self.scan {
            Some(rows) => (
                rows.iter()
                    .filter(|r| r.selected)
                    .map(|r| r.path.clone())
                    .collect(),
                self.inputs.first().cloned(),
            ),
            None => (self.inputs.clone(), None),
        };
        let metadata = self.metadata;
        let tools_dir = cx
            .global::<Settings>()
            .value("redaction.tools")
            .map(PathBuf::from);
        let templates = self.templates.clone();
        let stop = Arc::new(AtomicBool::new(false));
        self.stop = Some(stop.clone());
        self.reset_result(cx);
        let (sender, receiver) = std::sync::mpsc::channel();
        let job = cx.background_executor().spawn(async move {
            export::export_with_progress(
                (&inputs, root.as_deref()),
                &dest,
                metadata,
                &templates,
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
        let busy = self.stop.is_some() || self.previewing || self.scanning;
        let files = Button::new("redact-files")
            .outline()
            .disabled(busy)
            .label(t("选择照片或视频…", "Choose photos or videos…"))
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
                            view.scan = None;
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
                    view.scan = None;
                    view.inputs = vec![path];
                    view.reset_result(cx);
                });
            }));
        let time = Button::new("redact-time")
            .outline()
            .disabled(busy)
            .label(if !self.metadata.time {
                t("拍摄时间：移除", "Capture time: remove")
            } else {
                t("拍摄时间：保留", "Capture time: keep")
            })
            .on_click(cx.listener(|view, _, _, cx| {
                view.metadata.time = !view.metadata.time;
                view.reset_result(cx);
            }));
        let labels = [
            (0, t("物种", "Species"), self.metadata.species),
            (1, t("个体", "Individual"), self.metadata.individual),
            (2, t("评分", "Rating"), self.metadata.rating),
        ]
        .into_iter()
        .map(|(key, label, selected)| {
            let b = Button::new(("keep-label", key as usize))
                .label(label)
                .disabled(busy);
            (if selected { b.primary() } else { b.outline() }).on_click(cx.listener(
                move |v, _, _, cx| {
                    match key {
                        0 => v.metadata.species = !v.metadata.species,
                        1 => v.metadata.individual = !v.metadata.individual,
                        _ => v.metadata.rating = !v.metadata.rating,
                    }
                    v.reset_result(cx);
                },
            ))
        });
        let mut metadata_card = card(cx).child(
            h_flex().gap(px(8.)).children(
                [
                    (false, "keep", t("只保留所选字段", "Keep selected fields")),
                    (
                        true,
                        "remove",
                        t("移除所选字段（高级）", "Remove selected fields (advanced)"),
                    ),
                ]
                .into_iter()
                .map(|(advanced, id, label)| {
                    let b = Button::new(id).label(label).disabled(busy);
                    (if advanced == self.metadata.advanced {
                        b.primary()
                    } else {
                        b.outline()
                    })
                    .on_click(cx.listener(move |v, _, _, cx| {
                        v.metadata.advanced = advanced;
                        v.reset_result(cx);
                    }))
                }),
            ),
        );
        if self.metadata.advanced {
            let switches = [
                (
                    0usize,
                    t("位置与含坐标的备注", "Location and camera comments"),
                    self.metadata.remove_gps,
                ),
                (1, t("备注", "Comments"), self.metadata.remove_comments),
                (
                    2,
                    t("设备编号", "Device identifiers"),
                    self.metadata.remove_device,
                ),
            ];
            let options = switches.into_iter().map(|(key, label, selected)| {
                let button = Button::new(("remove-field", key))
                    .label(label)
                    .disabled(busy);
                let button = if selected {
                    button.primary()
                } else {
                    button.outline()
                };
                button.on_click(cx.listener(move |view, _, _, cx| {
                    let field = match key {
                        0 => &mut view.metadata.remove_gps,
                        1 => &mut view.metadata.remove_comments,
                        _ => &mut view.metadata.remove_device,
                    };
                    *field = !*field;
                    view.reset_result(cx);
                }))
            });
            metadata_card = metadata_card.child(t("保留其他可写字段。未知字段和关键词仍可能含位点；旧预览及不透明厂商块会丢弃。",
                "Other writable fields are retained. Unknown fields and keywords may contain site information. Old previews and opaque vendor blocks are discarded."))
                .child(h_flex().gap(px(8.)).children(options));
        } else {
            metadata_card=metadata_card.child(t("物种、个体和评分适用于 JPEG 内嵌标注。MP4 可保留拍摄时间和音频。",
                "Species, individual and rating apply to embedded JPEG tags. MP4 supports capture time and audio."))
                .child(h_flex().gap(px(8.)).child(time).children(labels));
        }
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
        let ffmpeg_folder = Button::new("ffmpeg-folder")
            .outline()
            .disabled(busy)
            .label(t("指定 FFmpeg 工具目录…", "Choose FFmpeg tools folder…"))
            .on_click(cx.listener(|_, _, window, cx| {
                pick_folder(window, cx, |view: &mut Self, path, _, cx| {
                    Settings::update(cx, |settings| {
                        settings.set_value("redaction.tools", path.to_string_lossy())
                    });
                    view.reset_result(cx);
                })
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
            let button = if self.selected() == picture {
                button.primary()
            } else {
                button.outline()
            };
            button.on_click(cx.listener(move |view, _, _, cx| {
                view.save_picture(picture, cx);
            }))
        });
        let scope = h_flex()
            .gap(px(8.))
            .child(
                Button::new("global")
                    .outline()
                    .disabled(busy)
                    .label(t("全局默认", "Global default"))
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.group = None;
                        view.reset_result(cx);
                    })),
            )
            .child(
                Button::new("deployment")
                    .outline()
                    .disabled(busy)
                    .label(t("选择位点文件夹…", "Choose deployment folder…"))
                    .on_click(cx.listener(|_, _, window, cx| {
                        pick_folder(window, cx, |view: &mut Self, path, _, cx| {
                            match path.canonicalize() {
                                Ok(path) => {
                                    view.group = Some(path);
                                    view.reset_result(cx);
                                }
                                Err(e) => {
                                    view.summary = e.to_string();
                                    cx.notify();
                                }
                            }
                        })
                    })),
            );
        let mut template_card = card(cx).child(scope);
        if let Some(folder) = &self.group {
            template_card = template_card.child(folder.display().to_string()).child(
                h_flex()
                    .gap(px(8.))
                    .children([(false, "JPEG"), (true, "MP4")].into_iter().map(
                        |(video, label)| {
                            let b = Button::new(label).label(label).disabled(busy);
                            (if video == self.group_video {
                                b.primary()
                            } else {
                                b.outline()
                            })
                            .on_click(cx.listener(
                                move |v, _, _, cx| {
                                    v.group_video = video;
                                    v.reset_result(cx);
                                },
                            ))
                        },
                    )),
            );
        }
        template_card = template_card.child(h_flex().gap(px(8.)).children(picture));
        if let Some(custom) = &self.custom {
            template_card = template_card
                .child(t(
                    "自定义百分比：裁切填上、下；遮挡填左、上、右、下。",
                    "Custom percentages: top, bottom for crop; left, top, right, bottom for mask.",
                ))
                .child(Input::new(custom))
                .child(
                    Button::new("apply-region")
                        .outline()
                        .disabled(busy)
                        .label(t("应用自定义区域", "Apply custom region"))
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
                );
        }
        let rule = match self.selected() {
            Picture::Unchanged => t("保留完整画面", "Keep the full picture").to_owned(),
            Picture::Crop { top, bottom } => format!(
                "{} {:.2}% · {} {:.2}%",
                t("裁去上部", "Crop top"),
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
                t("遮挡范围", "Mask"),
                f32::from(left) / 100.,
                f32::from(top) / 100.,
                f32::from(right) / 100.,
                f32::from(bottom) / 100.
            ),
        };
        template_card = template_card.child(rule);
        if self.group.is_some() {
            template_card = template_card.child(
                Button::new("inherit")
                    .outline()
                    .disabled(busy)
                    .label(t("恢复上级规则", "Inherit parent rule"))
                    .on_click(cx.listener(|v, _, _, cx| {
                        v.templates.groups.retain(|g| {
                            Some(&g.folder) != v.group.as_ref() || g.video != v.group_video
                        });
                        v.persist_templates(cx);
                    })),
            );
        }
        let mut sources = card(cx)
            .child(h_flex().gap(px(8.)).child(files).child(folder))
            .children(
                self.inputs
                    .iter()
                    .map(|p| div().child(p.display().to_string())),
            );
        if let [root] = self.inputs.as_slice()
            && root.is_dir()
        {
            let root = root.clone();
            let program = cx
                .try_global::<crate::serval::ServalProgram>()
                .and_then(|p| p.0.clone());
            sources = sources.child(
                Button::new("scan-gps")
                    .outline()
                    .disabled(busy || program.is_none())
                    .label(if self.scanning {
                        t("正在读取元数据…", "Reading metadata…")
                    } else {
                        t("用 Serval 检查坐标", "Check coordinates with Serval")
                    })
                    .on_click(cx.listener(move |v, _, _, cx| {
                        let Some(program) = program.clone() else {
                            return;
                        };
                        v.scanning = true;
                        cx.notify();
                        let root = root.clone();
                        let task = cx
                            .background_executor()
                            .spawn(async move { coordinates::scan(&program, &root) });
                        cx.spawn(async move |v, cx| {
                            let result = task.await;
                            let _ = v.update(cx, |v, cx| {
                                v.scanning = false;
                                match result {
                                    Ok(rows) => {
                                        v.scan = Some(rows);
                                        v.scan_page = 0;
                                        v.reset_result(cx);
                                    }
                                    Err(err) => v.summary = err.to_string(),
                                }
                                cx.notify();
                            });
                        })
                        .detach();
                    })),
            );
        }
        if let Some(rows) = &self.scan {
            let selected = rows.iter().filter(|r| r.selected).count();
            sources=sources.child(format!("{} {selected} / {}", t("已选","Selected"),rows.len()))
                .child(t("坐标检查只读取元数据。请用样片确认画面水印。","Coordinates are read from metadata. Check the sample image for visible watermarks."));
            let mut actions = h_flex().gap(px(8.));
            for (i, label) in [
                t("全选", "All"),
                t("只选有坐标", "With coordinates"),
                t("清空选择", "None"),
            ]
            .into_iter()
            .enumerate()
            {
                actions = actions.child(
                    Button::new(("gps-select", i))
                        .outline()
                        .disabled(busy)
                        .label(label)
                        .on_click(cx.listener(move |v, _, _, cx| {
                            if let Some(rows) = &mut v.scan {
                                for row in rows {
                                    row.selected = i == 0 || (i == 1 && row.gps && !row.failed);
                                }
                            }
                            v.reset_result(cx);
                        })),
                );
            }
            sources = sources.child(actions);
            for (i, r) in rows.iter().enumerate().skip(self.scan_page * 12).take(12) {
                let state = if r.failed {
                    t("读取失败", "Read failed")
                } else if r.gps {
                    t("有坐标", "Coordinates found")
                } else {
                    t("未检出坐标", "No coordinates detected")
                };
                let label = format!(
                    "{} {} · {}",
                    if r.selected { "☑" } else { "☐" },
                    r.path
                        .strip_prefix(&self.inputs[0])
                        .unwrap_or(&r.path)
                        .display(),
                    state
                );
                sources = sources.child(
                    Button::new(("gps-file", i))
                        .outline()
                        .disabled(busy)
                        .label(label)
                        .on_click(cx.listener(move |v, _, _, cx| {
                            if let Some(row) = v.scan.as_mut().and_then(|rows| rows.get_mut(i)) {
                                row.selected = !row.selected;
                            }
                            v.reset_result(cx);
                        })),
                );
            }
            if rows.len() > 12 {
                let pages = rows.len().div_ceil(12);
                sources = sources.child(
                    h_flex()
                        .child(
                            Button::new("gps-prev")
                                .label("‹")
                                .disabled(self.scan_page == 0)
                                .on_click(cx.listener(|v, _, _, cx| {
                                    v.scan_page = v.scan_page.saturating_sub(1);
                                    cx.notify();
                                })),
                        )
                        .child(format!("{} / {pages}", self.scan_page + 1))
                        .child(
                            Button::new("gps-next")
                                .label("›")
                                .disabled(self.scan_page + 1 >= pages)
                                .on_click(cx.listener(move |v, _, _, cx| {
                                    v.scan_page = (v.scan_page + 1).min(pages - 1);
                                    cx.notify();
                                })),
                        ),
                );
            }
        }
        let mut page = v_flex()
            .gap(px(12.))
            .child(sources)
            .child(metadata_card)
            .child(template_card)
            .child(
                card(cx).child(destination).children(
                    self.destination
                        .iter()
                        .map(|p| div().child(p.display().to_string())),
                ),
            );
        page = page.child(
            card(cx).child(ffmpeg_folder).child(
                cx.global::<Settings>()
                    .value("redaction.tools")
                    .unwrap_or(t(
                        "自动查找 ffmpeg 和 ffprobe",
                        "Automatically find ffmpeg and ffprobe",
                    ))
                    .to_owned(),
            ),
        );
        page = page.child(
            Button::new("redact-preview")
                .outline()
                .disabled(busy)
                .label(if self.previewing {
                    t("正在生成预览…", "Preparing preview…")
                } else {
                    t("选择样片预览…", "Preview a sample…")
                })
                .on_click(cx.listener(|view, _, window, cx| view.preview(true, None, window, cx))),
        );
        page = page.child(
            h_flex().gap(px(8.)).children(
                [
                    (
                        "draw-mask",
                        t("样片框选遮挡…", "Draw mask on sample…"),
                        Draw::Mask,
                    ),
                    ("draw-top", t("裁掉顶部…", "Crop from top…"), Draw::Top),
                    (
                        "draw-bottom",
                        t("裁掉底部…", "Crop from bottom…"),
                        Draw::Bottom,
                    ),
                ]
                .into_iter()
                .map(|(id, label, mode)| {
                    Button::new(id)
                        .outline()
                        .disabled(busy)
                        .label(label)
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.preview(false, Some(mode), window, cx)
                        }))
                }),
            ),
        );
        if let Some(sample) = &self.sample {
            let mut controls = h_flex().gap(px(8.)).child(
                Button::new("repeat-preview")
                    .outline()
                    .disabled(busy)
                    .label(t("预览当前规则", "Preview current rule"))
                    .on_click(cx.listener(|v, _, win, cx| v.preview(false, None, win, cx))),
            );
            if video::is_video(sample) {
                controls = controls.children(
                    [
                        (video::Moment::Start, "first", t("首帧", "Start")),
                        (video::Moment::Middle, "middle", t("中段", "Middle")),
                        (video::Moment::End, "end", t("末段", "End")),
                    ]
                    .into_iter()
                    .map(|(moment, id, label)| {
                        let b = Button::new(id).label(label).disabled(busy);
                        (if self.moment == moment {
                            b.primary()
                        } else {
                            b.outline()
                        })
                        .on_click(cx.listener(move |v, _, win, cx| {
                            v.moment = moment;
                            v.preview(false, None, win, cx);
                        }))
                    }),
                );
            }
            page = page.child(controls);
        }
        if let Some(preview) = &self.preview {
            let mut picture = div()
                .relative()
                .overflow_hidden()
                .flex_shrink_0()
                .w_full()
                .h(px(320.))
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
                picture = picture
                    .child(overlay)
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
                                    v.preview(false,None,window,cx);
                                    v.summary = t("已保存选区，可预览当前规则。","Selection saved. Preview the current rule to check the export.").into();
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
            page = page.child(
                card(cx)
                    .child(preview.path.display().to_string())
                    .children(preview.draw.map(|mode| match mode {
                        Draw::Top => t(
                            "点击水印下沿，移除该线上方的全部画面。",
                            "Click below the watermark to remove everything above that line.",
                        ),
                        Draw::Bottom => t(
                            "点击水印上沿，移除该线下方的全部画面。",
                            "Click above the watermark to remove everything below that line.",
                        ),
                        Draw::Mask => t(
                            "拖出矩形，框内将填充为黑色。",
                            "Drag a rectangle to cover it in black.",
                        ),
                    }))
                    .child(picture),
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
                    .disabled(
                        busy || self.inputs.is_empty()
                            || self
                                .scan
                                .as_ref()
                                .is_some_and(|rows| !rows.iter().any(|r| r.selected))
                            || self.destination.is_none(),
                    )
                    .label(t("导出媒体副本", "Export media copies"))
                    .on_click(cx.listener(|view, _, _, cx| view.run(cx))),
            );
        }
        page.child(self.summary.clone())
            .children(self.failures.iter().map(|s| div().child(s.clone())))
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
