//! Pieces every command form shares (Design/spec/shell.md §3): cards, field labels, help lines, path fields, and
//! the quiet line that says what Waxbill found in an input.

use crate::i18n::t;
use crate::theme::TokensExt;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::path::{Path, PathBuf};

/// A lightweight form section holding one group of fields (delegated to `ui::section`).
pub fn card(cx: &App) -> Div {
    crate::ui::section(cx)
}

/// A field: its label above, its control and help lines below.
pub fn field(label: &'static str, cx: &App) -> Div {
    v_flex().gap(cx.tokens().px("space-2")).child(
        div()
            .text_size(cx.tokens().px("text-md"))
            .font_medium()
            .child(label),
    )
}

#[derive(Clone, Copy, PartialEq)]
pub enum Tone {
    Quiet,
    Danger,
}

/// One line under a field: what Waxbill found, or what is wrong.
pub fn help_line(text: impl Into<SharedString>, tone: Tone, cx: &App) -> Div {
    let tokens = cx.tokens();
    div()
        .text_size(tokens.px("text-sm"))
        .text_color(match tone {
            Tone::Quiet => cx.theme().muted_foreground,
            Tone::Danger => tokens.color("danger"),
        })
        .child(text.into())
}

/// What an input folder holds, counted without running Serval.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FolderCount {
    pub images: usize,
    pub videos: usize,
    pub sidecars: usize,
}

const IMAGE_EXTENSIONS: &[&str] = &["jpg", "jpeg", "png"];
const VIDEO_EXTENSIONS: &[&str] = &["avi", "mp4", "mov"];

/// Count media and sidecars under `dir`, skipping Serval's own output folders (as Serval does).
pub fn count_folder(dir: &Path, stop: &std::sync::atomic::AtomicBool) -> FolderCount {
    use std::sync::atomic::Ordering;
    let mut count = FolderCount::default();
    let mut stack: Vec<PathBuf> = vec![dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            if stop.load(Ordering::Relaxed) {
                return count;
            }
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_lowercase();
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                if name != "serval_output" && !name.ends_with("_serval_output") {
                    stack.push(path);
                }
                continue;
            }
            let ext = name.rsplit_once('.').map(|(_, ext)| ext).unwrap_or("");
            if ext == "xmp" {
                count.sidecars += 1;
            } else if IMAGE_EXTENSIONS.contains(&ext) {
                count.images += 1;
            } else if VIDEO_EXTENSIONS.contains(&ext) {
                count.videos += 1;
            }
        }
    }
    count
}

/// Let a path field take a folder or file dropped from the file manager: the first path fills `input` as if it
/// had been typed, so the form reacts through its usual `InputEvent::Change` subscription.
pub fn accept_drop(field: Div, input: &Entity<InputState>, cx: &App) -> Div {
    let input = input.clone();
    accept_path_drop(field, cx, move |path, window, cx| {
        input.update(cx, |input, cx| {
            input.set_value(path.to_string_lossy().to_string(), window, cx);
            cx.emit(InputEvent::Change);
        });
    })
}

/// Share the drop target with forms that store native paths directly.
pub fn accept_path_drop(
    field: Div,
    cx: &App,
    apply: impl Fn(&Path, &mut Window, &mut App) + 'static,
) -> Div {
    let tokens = cx.tokens();
    let tint = tokens.color("segmented-active-bg");
    let accent = tokens.color("accent");
    field
        .p(px(4.))
        .mx(px(-4.))
        .rounded(tokens.px("radius-md"))
        .border_1()
        .border_color(transparent_black())
        .drag_over::<ExternalPaths>(move |style, _, _, _| style.bg(tint).border_color(accent))
        .on_drop(move |paths: &ExternalPaths, window, cx| {
            if let Some(path) = paths.paths().first() {
                apply(path, window, cx);
            }
        })
}

/// Ask for a folder and hand it to the form.
pub fn pick_folder<V: 'static>(
    window: &mut Window,
    cx: &mut Context<V>,
    apply: impl FnOnce(&mut V, PathBuf, &mut Window, &mut Context<V>) + 'static,
) {
    let paths = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: None,
    });
    cx.spawn_in(window, async move |this, cx| {
        if let Ok(Ok(Some(paths))) = paths.await
            && let Some(path) = paths.into_iter().next()
        {
            let _ = this.update_in(cx, |this, window, cx| apply(this, path, window, cx));
        }
    })
    .detach();
}

/// The output location field (run.md §5): the resolved destination, "默认" or "自定义", "更改…", and "恢复默认" for a
/// custom one. `destination` is `None` until an input or custom folder is chosen.
pub fn output_field<V: 'static>(
    destination: Option<&Path>,
    custom: bool,
    cx: &mut Context<V>,
    on_change: impl Fn(&mut V, Option<PathBuf>, &mut Context<V>) + Clone + 'static,
) -> Div {
    let tokens = cx.tokens().clone();
    let change = on_change.clone();
    field(t("输出位置", "Output location"), cx)
        .child(
            crate::ui::field_row(cx)
                .child(crate::ui::path_display(
                    destination.map(|p| p.to_string_lossy().to_string()),
                    t("选择输入后确定", "Set after choosing the input"),
                    destination.map(|_| {
                        if custom {
                            t("自定义", "custom")
                        } else {
                            t("默认", "default")
                        }
                    }),
                    cx,
                ))
                .child(
                    crate::ui::outline_button("choose-output", t("更改…", "Change…"), false, cx)
                        .on_click(cx.listener(move |_, _, window, cx| {
                            let change = change.clone();
                            pick_folder(window, cx, move |this, path, _, cx| {
                                change(this, Some(path), cx)
                            });
                        })),
                ),
        )
        .child(
            h_flex()
                .gap(tokens.px("space-2"))
                .child(help_line(
                    if custom {
                        t(
                            "结果写入你选择的文件夹。",
                            "Results go to the folder you chose.",
                        )
                    } else {
                        t(
                            "根据输入路径自动确定输出文件夹。",
                            "The default folder follows the input path.",
                        )
                    },
                    Tone::Quiet,
                    cx,
                ))
                .when(custom, |row| {
                    row.child(
                        Button::new("reset-output")
                            .ghost()
                            .compact()
                            .label(t("恢复默认", "Use default"))
                            .on_click(cx.listener(move |this, _, _, cx| on_change(this, None, cx))),
                    )
                }),
        )
}

/// A segmented control for a short exclusive choice (≤ 4 options, shell.md §3).
pub fn segmented(
    id: &'static str,
    options: &[&'static str],
    selected: usize,
    cx: &App,
    on_select: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> Div {
    crate::ui::segmented(id, options, selected, false, cx, on_select)
}

pub fn rating_picker(
    id: &'static str,
    chosen: &std::collections::BTreeSet<u8>,
    locked: bool,
    cx: &App,
    on_change: impl Fn(std::collections::BTreeSet<u8>, &mut App) + Clone + 'static,
) -> Div {
    let mut row = h_flex().gap(cx.tokens().px("space-3")).flex_wrap();
    for rating in 1..=5 {
        let mut next = chosen.clone();
        let selected = next.remove(&rating);
        if !selected {
            next.insert(rating);
        }
        let change = on_change.clone();
        row = row.child(crate::ui::checkbox(
            (id, rating as usize),
            rating.to_string(),
            selected,
            locked,
            cx,
            move |_, _, cx| change(next.clone(), cx),
        ));
    }
    field(t("评分（可多选）", "Ratings (select any)"), cx)
        .child(row)
        .child(help_line(
            t("不选则不限评分", "Leave empty for all ratings"),
            Tone::Quiet,
            cx,
        ))
}

/// The path level picker (questions.md §2): the sample path as segments; every folder can be chosen, the file
/// cannot. `detected` is marked "自动识别".
pub fn level_picker<V: 'static>(
    sample: &str,
    selected: Option<usize>,
    cx: &mut Context<V>,
    on_select: impl Fn(&mut V, usize, &mut Context<V>) + Clone + 'static,
) -> Div {
    let tokens = cx.tokens().clone();
    let components: Vec<String> = sample.split(['/', '\\']).map(str::to_string).collect();
    let last = components.len().saturating_sub(1);
    let mono = cx.theme().mono_font_family.clone();
    let mut row = h_flex()
        .flex_wrap()
        .gap(tokens.px("space-1"))
        .p(tokens.px("space-2"))
        .rounded(tokens.px("radius-sm"))
        .bg(cx.theme().muted)
        .font_family(mono)
        .text_size(tokens.px("text-sm"));
    for (level, name) in components.iter().enumerate() {
        // Level 0 is the root ("" or "C:"); it is not a folder one can choose.
        if level == 0 && name.is_empty() {
            continue;
        }
        if level > 1 || (level == 1 && !components[0].is_empty()) {
            row = row.child(div().text_color(cx.theme().muted_foreground).child("/"));
        }
        let chip = div()
            .id(("level", level))
            .px(tokens.px("space-2"))
            .py(px(3.))
            .rounded(tokens.px("radius-sm"))
            .font_medium()
            .child(name.clone());
        row = row.child(if level == 0 || level == last {
            chip.text_color(cx.theme().muted_foreground)
        } else if selected == Some(level) {
            chip.bg(tokens.color("segmented-active-bg"))
                .border_1()
                .border_color(tokens.color("accent"))
                .text_color(tokens.color("segmented-active-fg"))
        } else {
            let on_select = on_select.clone();
            chip.bg(tokens.color("surface"))
                .border_1()
                .border_color(tokens.color("input-border"))
                .cursor_pointer()
                .hover(|chip| chip.border_color(tokens.color("ring")))
                .on_click(cx.listener(move |this, _, _, cx| on_select(this, level, cx)))
        });
    }
    row
}
