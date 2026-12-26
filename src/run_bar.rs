//! The run bar (Design/spec/run.md §1): one calm status line on the left, quiet utility actions
//! (copy CLI command with inline confirmation, cancel while paused, or FFmpeg folder), and the
//! screen's single primary button.

use crate::i18n::t;
use crate::theme::TokensExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::progress::Progress;
use gpui_kit::component::{
    ActiveTheme, Disableable as _, Icon, IconName, StyledExt, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Idle,
    Running,
    Success,
    Warning,
    Danger,
}

pub struct Bar {
    pub tone: Tone,
    pub title: String,
    pub detail: String,
    /// While running: the fraction done, or `None` when the total is unknown.
    pub progress: Option<Option<f32>>,
    pub command: String,
    /// Shows inline "已复制" feedback briefly after copying the CLI command.
    pub copied: bool,
    pub button: &'static str,
    /// The button's shortcut, as a GPUI keystroke ("secondary-enter"), or empty for none.
    pub shortcut: &'static str,
    pub enabled: bool,
    /// A second, quieter button: 取消 while paused (or FFmpeg folder on Redaction).
    pub secondary: Option<&'static str>,
}

fn shortcut_hint(button: &str, shortcut: &str) -> String {
    let key = match shortcut {
        "secondary-enter" => {
            if cfg!(target_os = "macos") {
                "⌘⏎"
            } else {
                "Ctrl+Enter"
            }
        }
        "secondary-." => {
            if cfg!(target_os = "macos") {
                "⌘."
            } else {
                "Ctrl+."
            }
        }
        other => other,
    };
    if key.is_empty() {
        button.to_owned()
    } else {
        format!("{button} ({key})")
    }
}

pub fn run_bar<F, G, H>(
    bar: Bar,
    max_width: Option<Pixels>,
    pad_x: Pixels,
    on_click: F,
    on_secondary: G,
    on_copy: H,
    cx: &App,
) -> impl IntoElement + use<F, G, H>
where
    F: Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    G: Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    H: Fn(String, &mut Window, &mut App) + 'static,
{
    let tokens = cx.tokens();
    let dot = match bar.tone {
        Tone::Idle => tokens.color("subtle-foreground"),
        Tone::Running => tokens.color("accent"),
        Tone::Success => tokens.color("success"),
        Tone::Warning => tokens.color("warning"),
        Tone::Danger => tokens.color("danger"),
    };
    let command = bar.command.clone();
    let has_command = !command.is_empty();
    let running = bar.tone == Tone::Running;
    let field_h = tokens.px("field-h");

    // When disabled, tell the user directly why the button cannot be clicked yet.
    let primary_tip = if bar.enabled {
        shortcut_hint(bar.button, bar.shortcut)
    } else if !bar.detail.is_empty() {
        format!("{} · {}", bar.title, bar.detail)
    } else {
        bar.title.clone()
    };

    v_flex()
        .flex_shrink_0()
        .bg(tokens.color("surface"))
        .border_t_1()
        .border_color(cx.theme().border)
        .when_some(bar.progress, |column, fraction| {
            column.child(
                Progress::new("run-progress")
                    .value(fraction.map(|f| f * 100.0).unwrap_or(0.0))
                    .h(px(3.))
                    .rounded_none(),
            )
        })
        .child(
            h_flex()
                .w_full()
                .h(tokens.px("runbar-h"))
                .when_some(max_width, |row, w| row.max_w(w).mx_auto())
                .px(pad_x)
                .gap(tokens.px("space-4"))
                .justify_between()
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap(tokens.px("space-2"))
                        .text_size(tokens.px("text-md"))
                        .child(div().size(px(7.)).flex_shrink_0().rounded_full().bg(dot))
                        .child(div().font_semibold().whitespace_nowrap().child(bar.title))
                        .when(!bar.detail.is_empty(), |row| {
                            row.child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(format!("· {}", bar.detail)),
                            )
                        }),
                )
                .child(
                    h_flex()
                        .flex_shrink_0()
                        .items_center()
                        .gap(tokens.px("space-2"))
                        .when(has_command, |row| {
                            let cmd = command.clone();
                            let tip = command.clone();
                            let copied = bar.copied;
                            let success = tokens.color("success");
                            row.child(
                                Button::new("copy-command")
                                    .outline()
                                    .h(field_h)
                                    .min_w(px(104.))
                                    .px(tokens.px("space-3"))
                                    .icon(
                                        Icon::new(if copied {
                                            IconName::Check
                                        } else {
                                            IconName::Copy
                                        })
                                        .size(px(13.)),
                                    )
                                    .label(if copied {
                                        t("已复制", "Copied")
                                    } else {
                                        t("复制命令", "Copy command")
                                    })
                                    .when(copied, |btn| btn.text_color(success))
                                    .tooltip(tip)
                                    .on_click(move |_, window, cx| {
                                        on_copy(cmd.clone(), window, cx)
                                    }),
                            )
                        })
                        .when_some(bar.secondary, |row, label| {
                            row.child(
                                Button::new("run-secondary")
                                    .outline()
                                    .h(field_h)
                                    .px(tokens.px("space-3"))
                                    .label(label)
                                    .on_click(on_secondary),
                            )
                        })
                        .child(
                            Button::new("run")
                                .map(|button| {
                                    if running {
                                        button.outline()
                                    } else {
                                        button.primary()
                                    }
                                })
                                .disabled(!bar.enabled)
                                .h(field_h)
                                .px(px(18.))
                                .label(bar.button)
                                .tooltip(primary_tip)
                                .on_click(on_click),
                        ),
                ),
        )
}
