//! Serval owns filename recognition, inventory checks and all file changes.
use super::Plan;
use super::form::{Tone, accept_drop, card, field, help_line, pick_folder};
use crate::i18n::{Language, count, language, t};
use crate::theme::TokensExt;
use crate::ui;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::*;
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Deserialize)]
struct Batch {
    id: String,
    count: usize,
}

impl Batch {
    fn label(&self) -> String {
        // IDs remain opaque on the command line. Keep any extra precision or
        // collision suffix visible to distinguish writes in the same second.
        let id = self
            .id
            .split_at_checked(15)
            .and_then(|(stamp, suffix)| {
                let time = chrono::NaiveDateTime::parse_from_str(stamp, "%Y%m%d_%H%M%S").ok()?;
                let suffix = suffix.replacen('-', ".", 1);
                Some(format!("{time}{suffix}"))
            })
            .unwrap_or_else(|| self.id.clone());
        format!("{id} · {}{}", count(self.count), t(" 份", " backups"))
    }
}

#[derive(Deserialize)]
struct Inventory {
    snapshot: String,
    batches: Vec<Batch>,
}

impl Inventory {
    fn total(&self) -> usize {
        self.batches.iter().map(|b| b.count).sum()
    }
}

fn scan(program: &Path, folder: &Path) -> Result<Inventory, String> {
    let output = crate::runner::background_command(program)
        .args(["xmp", "backup", "list"])
        .arg(folder)
        .args(["--progress", "json"])
        .output()
        .map_err(|err| format!("{} {err}", t("无法启动 Serval。", "Cannot start Serval.")))?;
    let mut error = None;
    for line in output.stderr.split(|b| *b == b'\n') {
        let Ok(event) = serde_json::from_slice::<serde_json::Value>(line) else {
            continue;
        };
        match event["serval"].as_str() {
            Some("backup_inventory") if output.status.success() => {
                return serde_json::from_value(event)
                    .map_err(|_| t("无法解析备份清单。", "Invalid backup inventory.").into());
            }
            Some("error") => error = event["message"].as_str().map(str::to_owned),
            _ => {}
        }
    }
    match error {
        Some(detail) => Err(format!("{} {detail}", t("扫描失败。", "Scan failed."))),
        None => Err(t(
            "未收到备份清单。请检查 Serval 是否支持 XMP 备份。",
            "No inventory received. Check that Serval supports XMP backups.",
        )
        .into()),
    }
}

enum State {
    Empty,
    Scanning,
    Ready(Inventory),
    Failed(String),
}

pub struct Backups {
    input: Entity<InputState>,
    _subscription: Subscription,
    state: State,
    generation: usize,
    restore: bool,
    selected: Option<usize>,
    confirmed: bool,
    pub locked: bool,
}

impl Backups {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t("选择或拖入一个文件夹", "Choose or drop a folder"))
        });
        let subscription = cx.subscribe(&input, |this: &mut Self, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                this.refresh(cx);
            }
        });
        Self {
            input,
            _subscription: subscription,
            state: State::Empty,
            generation: 0,
            restore: false,
            selected: None,
            confirmed: false,
            locked: false,
        }
    }

    pub fn example(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| {
            input.set_value("/data/2024_spring", window, cx)
        });
        self.state = State::Ready(Inventory {
            snapshot: "example".into(),
            batches: vec![
                Batch {
                    id: "20261220_142030".into(),
                    count: 125,
                },
                Batch {
                    id: "20261212_100530".into(),
                    count: 60,
                },
            ],
        });
    }

    fn folder(&self, cx: &App) -> Option<PathBuf> {
        let text = self.input.read(cx).value();
        let path = text.trim();
        if path.is_empty() {
            return None;
        }
        std::path::absolute(path).ok()
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        self.confirmed = false;
        self.selected = None;
        self.state = State::Empty;
        cx.notify();
        let Some(folder) = self.folder(cx) else {
            return;
        };
        let Some(program) = cx
            .try_global::<crate::serval::ServalProgram>()
            .and_then(|p| p.path.clone())
        else {
            return;
        };
        let generation = self.generation;
        self.state = State::Scanning;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(300))
                .await;
            if this
                .update(cx, |this, _| this.generation != generation)
                .unwrap_or(true)
            {
                return;
            }
            let result = cx
                .background_executor()
                .spawn(async move { scan(&program, &folder) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.generation == generation {
                    this.state = match result {
                        Ok(list) => State::Ready(list),
                        Err(err) => State::Failed(err),
                    };
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn selection(&self) -> Option<(&Inventory, Option<&Batch>, usize)> {
        let State::Ready(list) = &self.state else {
            return None;
        };
        let batch = match self.selected {
            Some(i) => Some(list.batches.get(i)?),
            None => None,
        };
        let n = match batch {
            Some(batch) => batch.count,
            None if self.restore => return None,
            None => list.total(),
        };
        Some((list, batch, n))
    }

    pub fn plan(&self, cx: &App) -> Plan {
        let folder = self.folder(cx);
        let action = if self.restore { "restore" } else { "clean" };
        let mut args = vec!["xmp".into(), "backup".into(), action.into()];
        if let Some(path) = &folder {
            args.push(path.to_string_lossy().into_owned());
        }
        let ready = match &self.state {
            State::Empty => Err(t("请选择媒体文件夹", "Choose a media folder").into()),
            State::Scanning => Err(t("正在扫描备份…", "Scanning backups…").into()),
            State::Failed(_) => {
                Err(t("请检查文件夹和 Serval", "Check the folder and Serval").into())
            }
            State::Ready(list) if list.batches.is_empty() => {
                Err(t("没有找到备份", "No backups found").into())
            }
            State::Ready(_) => {
                if let Some((list, batch, n)) = self.selection() {
                    if let Some(batch) = batch {
                        args.extend(["--batch".into(), batch.id.clone()]);
                    }
                    if self.confirmed {
                        args.extend(["--apply".into(), "--snapshot".into(), list.snapshot.clone()]);
                        Ok(format!("{}{}", count(n), t(" 份备份", " backups")))
                    } else {
                        Err(t("请先确认操作", "Confirm the operation first").into())
                    }
                } else {
                    Err(t("请选择要恢复的批次", "Select a batch to restore").into())
                }
            }
        };
        let cwd = folder
            .and_then(|dir| dir.parent().map(Path::to_owned))
            .unwrap_or_else(std::env::temp_dir);
        Plan { args, cwd, ready }
    }

    fn row(&self, index: Option<usize>, label: String, cx: &mut Context<Self>) -> Div {
        ui::radio_row(
            ("backup-batch", index.map_or(0, |i| i + 1)),
            label,
            self.selected == index,
            self.locked,
            cx,
            cx.listener(move |this, _, _, cx| {
                this.selected = index;
                this.confirmed = false;
                cx.notify();
            }),
        )
    }
}

impl Backups {
    fn folder_field(&self, cx: &mut Context<Self>) -> Div {
        let controls = ui::field_row(cx)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(ui::text_input(&self.input, self.locked, cx)),
            )
            .child(
                ui::outline_button("backup-folder", t("选择…", "Choose…"), self.locked, cx)
                    .on_click(cx.listener(|_, _, window, cx| {
                        pick_folder(window, cx, |this: &mut Self, path, window, cx| {
                            this.input.update(cx, |input, cx| {
                                input.set_value(path.to_string_lossy().into_owned(), window, cx)
                            });
                            this.refresh(cx);
                        })
                    })),
            )
            .child(
                ui::outline_button(
                    "backup-refresh",
                    t("刷新", "Refresh"),
                    self.locked || self.folder(cx).is_none(),
                    cx,
                )
                .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
            );
        let folder = field(t("媒体文件夹", "Media folder"), cx).child(controls);
        let hint = match &self.state {
            State::Empty => None,
            State::Scanning => Some(help_line(
                t("正在扫描备份…", "Scanning backups…"),
                Tone::Quiet,
                cx,
            )),
            State::Failed(error) => Some(help_line(error.clone(), Tone::Danger, cx)),
            State::Ready(list) => {
                let n = count(list.batches.len());
                let m = count(list.total());
                let line = match language() {
                    Language::Chinese => format!("找到 {n} 个批次，共 {m} 份备份"),
                    Language::English => format!("{n} batches · {m} backups"),
                };
                Some(help_line(line, Tone::Quiet, cx))
            }
        };
        card(cx).child(accept_drop(folder.children(hint), &self.input, cx))
    }

    fn action_and_batches(&self, cx: &mut Context<Self>) -> Div {
        let this = cx.entity().downgrade();
        let action = ui::segmented(
            "backup-action",
            &[t("清理备份", "Clean up"), t("恢复 XMP", "Restore XMP")],
            self.restore as usize,
            self.locked,
            cx,
            move |index, _, cx| {
                let _ = this.update(cx, |this, cx| {
                    this.restore = index == 1;
                    this.confirmed = false;
                    this.selected = None;
                    cx.notify();
                });
            },
        );
        let mut options =
            card(cx).child(field(t("操作", "Action"), cx).child(h_flex().child(action)));
        if let State::Ready(list) = &self.state
            && !list.batches.is_empty()
        {
            let mut batches = field(t("备份批次", "Backup batch"), cx);
            if !self.restore {
                batches = batches.child(self.row(
                    None,
                    format!(
                        "{} · {}{}",
                        t("全部批次", "All batches"),
                        count(list.total()),
                        t(" 份", " backups")
                    ),
                    cx,
                ));
            }
            let n = list.batches.len();
            let rows = uniform_list(
                "backup-list",
                n,
                cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                    let State::Ready(list) = &this.state else {
                        return Vec::new();
                    };
                    range
                        .filter_map(|i| {
                            list.batches
                                .get(i)
                                .map(|b| this.row(Some(i), b.label(), cx))
                        })
                        .collect::<Vec<_>>()
                }),
            )
            .h(cx.tokens().px("field-h") * n.min(5) as f32);
            options = options.child(batches.child(rows));
            if n > 5 {
                options = options.child(help_line(
                    t("滚动列表查看更多批次。", "Scroll for more batches."),
                    Tone::Quiet,
                    cx,
                ));
            }
        }
        options
    }

    fn confirmation(&self, cx: &mut Context<Self>) -> Option<Div> {
        let (list, batch, n) = self.selection()?;
        if n == 0 {
            return None;
        }
        let n = count(n);
        let label = match (language(), self.restore) {
            (Language::Chinese, true) => format!("确认从 {n} 份备份恢复 XMP"),
            (Language::Chinese, false) => format!("确认永久删除 {n} 份备份"),
            (Language::English, true) => format!("Restore XMP from {n} backups"),
            (Language::English, false) => format!("Permanently delete {n} backups"),
        };
        let note = if self.restore {
            t(
                "将替换整份 XMP。当前版本有改动时会先备份，原备份仍保留。",
                "Replace complete sidecars. Changed versions are backed up first. The selected backups are kept.",
            )
        } else {
            t(
                "保留媒体和当前 XMP。即使原 XMP 已丢失，选中的备份也会永久删除。",
                "Media and current XMP files stay intact. Selected backups are deleted even if the original XMP is missing.",
            )
        };
        let selected = batch
            .filter(|_| list.batches.len() > 5)
            .map(|b| help_line(b.label(), Tone::Quiet, cx));
        Some(
            card(cx)
                .children(selected)
                .child(ui::checkbox(
                    "backup-confirm",
                    label,
                    self.confirmed,
                    self.locked,
                    cx,
                    cx.listener(|this, _, _, cx| {
                        this.confirmed = !this.confirmed;
                        cx.notify();
                    }),
                ))
                .child(help_line(note, Tone::Quiet, cx)),
        )
    }
}

impl Render for Backups {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .gap(cx.tokens().px("space-4"))
            .child(self.folder_field(cx))
            .child(self.action_and_batches(cx))
            .children(self.confirmation(cx))
    }
}
