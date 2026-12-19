//! The run bar (Design/spec/run.md §1): what will happen, what is happening or what happened, the exact command,
//! and the screen's one primary button (with 取消 beside it while a run is paused).

use crate::i18n::t;
use crate::theme::TokensExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::progress::Progress;
use gpui_kit::component::{ActiveTheme, Disableable as _, StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

#[derive(Clone, Copy, PartialEq)]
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
    pub button: &'static str,
    /// The button's shortcut, as a GPUI keystroke ("secondary-enter"), or empty for none.
    pub shortcut: &'static str,
    pub enabled: bool,
    /// A second, quieter button: 取消 while paused (or FFmpeg folder on Redaction).
    pub secondary: Option<&'static str>,
}

pub fn run_bar<F, G>(
    bar: Bar,
    max_width: Option<Pixels>,
    on_click: F,
    on_secondary: G,
    cx: &App,
) -> impl IntoElement + use<F, G>
where
    F: Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    G: Fn(&ClickEvent, &mut Window, &mut App) + 'static,
{
    let tokens = cx.tokens();
    let dot = match bar.tone {
        Tone::Idle => tokens.color("subtle-foreground"),
        Tone::Running => tokens.color("primary"),
        Tone::Success => tokens.color("success"),
        Tone::Warning => tokens.color("warning"),
        Tone::Danger => tokens.color("danger"),
    };
    let command = bar.command.clone();
    let has_command = !command.is_empty();
    let running = bar.tone == Tone::Running;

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
                .px(tokens.px("space-6"))
                .gap(tokens.px("space-4"))
                .justify_between()
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap(tokens.px("space-1"))
                        .child(
                            h_flex()
                                .gap(tokens.px("space-2"))
                                .text_size(tokens.px("text-md"))
                                .child(div().size(px(8.)).rounded_full().bg(dot))
                                .child(div().font_semibold().child(bar.title))
                                .when(!bar.detail.is_empty(), |row| {
                                    row.child(
                                        div()
                                            .truncate()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(format!("· {}", bar.detail)),
                                    )
                                }),
                        )
                        .when(has_command, |col| {
                            col.child(
                                div()
                                    .font_family(cx.theme().mono_font_family.clone())
                                    .text_size(tokens.px("text-xs"))
                                    .text_color(cx.theme().muted_foreground)
                                    .truncate()
                                    .child(bar.command),
                            )
                        }),
                )
                .child(
                    h_flex()
                        .gap(tokens.px("space-3"))
                        .when(has_command, |row| {
                            let cmd = command.clone();
                            row.child(
                                Button::new("copy-command")
                                    .ghost()
                                    .label(t("复制命令", "Copy command"))
                                    .on_click(move |_, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            cmd.clone(),
                                        ))
                                    }),
                            )
                        })
                        .when_some(bar.secondary, |row, label| {
                            row.child(
                                Button::new("run-secondary")
                                    .outline()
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
                                .label(bar.button)
                                .when(!bar.shortcut.is_empty(), |btn| {
                                    btn.child(crate::ui::shortcut_kbd(bar.shortcut, !running, cx))
                                })
                                .on_click(on_click),
                        ),
                ),
        )
}
