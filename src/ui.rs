//! Unified Waxbill UI primitives (Token → Primitive → Screen).
//!
//! Every screen builds on this module rather than styling raw GPUI widgets ad hoc:
//! - [`PageLayout`] enforces the two window layout archetypes (`CenteredForm` vs `SplitWorkspace`).
//! - [`section`] provides the lightweight F2 hairline-separated surface rhythm across all forms.
//! - [`segmented`] renders evenly distributed, recessed exclusive-choice controls.
//! - [`chip`] renders multi-select filter toggles without borrowing primary-button fills.
//! - [`shortcut_kbd`] renders legible inline shortcut keycaps on both primary and outline buttons.
//! - [`progress_bar`], [`path_display`] and [`external_link_button`] keep secondary tools visually consistent.

use crate::theme::TokensExt;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::{ActiveTheme, Disableable as _, Icon, Sizable as _, StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

/// The two layout archetypes supported by the Waxbill shell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageLayout {
    /// Horizontally centered single-column form (`--content-max-w`), aligned with the bottom run bar.
    CenteredForm,
    /// Full-bleed split canvas (left control rail + right live preview) for visual-preview screens.
    SplitWorkspace,
}

/// Wrap a centered-form screen body so content is symmetrically centered on wide displays.
pub fn centered_stage(content: impl IntoElement, cx: &App) -> Div {
    let tokens = cx.tokens();
    div()
        .w_full()
        .max_w(tokens.px("content-max-w"))
        .mx_auto()
        .px(tokens.px("space-6"))
        .py(tokens.px("space-5"))
        .child(content)
}

/// A lightweight F2 form section: a crisp top hairline divider and breathing room,
/// replacing nested white cards on warm paper while keeping a single global choke point.
pub fn section(cx: &App) -> Div {
    let tokens = cx.tokens();
    v_flex()
        .gap(tokens.px("space-3"))
        .pt(tokens.px("space-4"))
        .border_t_1()
        .border_color(cx.theme().border)
}

/// An evenly distributed recessed segmented control for short exclusive choices (≤ 4 options).
pub fn segmented(
    id: &'static str,
    options: &[&'static str],
    selected: usize,
    disabled: bool,
    cx: &App,
    on_select: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> Div {
    let tokens = cx.tokens();
    let track = tokens.color("segmented-track");
    let active_bg = tokens.color("segmented-active");
    let active_border = tokens.color("border");
    let fg = cx.theme().foreground;
    let muted_fg = cx.theme().muted_foreground;
    let radius = tokens.px("radius-sm");
    let on_select = std::rc::Rc::new(on_select);

    let mut row = h_flex()
        .p(px(3.))
        .gap(px(2.))
        .rounded(radius)
        .bg(track)
        .when(disabled, |r| r.opacity(0.6));

    for (index, label) in options.iter().enumerate() {
        let is_selected = index == selected;
        let on_select = on_select.clone();
        row = row.child(
            div()
                .id((id, index))
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .px(tokens.px("space-3"))
                .py(px(5.))
                .rounded(px(5.))
                .text_size(tokens.px("text-sm"))
                .whitespace_nowrap()
                .when(is_selected, |item| {
                    item.bg(active_bg)
                        .border_1()
                        .border_color(active_border)
                        .text_color(fg)
                        .font_semibold()
                })
                .when(!is_selected, |item| {
                    item.border_1()
                        .border_color(transparent_black())
                        .text_color(muted_fg)
                        .when(!disabled, |item| {
                            item.cursor_pointer().hover(move |s| s.text_color(fg))
                        })
                })
                .when(!disabled && !is_selected, |item| {
                    item.on_click(move |_, window, cx| on_select(index, window, cx))
                })
                .child(*label),
        );
    }
    row
}

/// A pill-shaped multi-select filter chip. Never uses primary-button solid fill so
/// the screen keeps strictly one primary action button.
pub fn chip(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    selected: bool,
    disabled: bool,
    cx: &App,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let tokens = cx.tokens();
    let label: SharedString = label.into();
    let text = if selected {
        SharedString::from(format!("✓ {label}"))
    } else {
        label
    };
    let fg = cx.theme().foreground;
    let muted_fg = cx.theme().muted_foreground;

    div()
        .id(id)
        .flex()
        .items_center()
        .px(tokens.px("space-3"))
        .py(px(4.))
        .rounded_full()
        .border_1()
        .text_size(tokens.px("text-sm"))
        .whitespace_nowrap()
        .when(selected, |c| {
            c.bg(tokens.color("chip-active-bg"))
                .border_color(tokens.color("chip-active-border"))
                .text_color(tokens.color("chip-active-fg"))
                .font_medium()
        })
        .when(!selected, |c| {
            c.bg(tokens.color("surface"))
                .border_color(tokens.color("input-border"))
                .text_color(muted_fg)
                .when(!disabled, |c| {
                    c.cursor_pointer()
                        .hover(move |s| s.border_color(muted_fg).text_color(fg))
                })
        })
        .when(disabled, |c| c.opacity(0.55))
        .when(!disabled, |c| c.cursor_pointer().on_click(on_click))
        .child(text)
}

/// An inline keyboard shortcut badge tailored for primary or outline action buttons.
pub fn shortcut_kbd(shortcut: &str, on_primary: bool, cx: &App) -> Div {
    let tokens = cx.tokens();
    let label = format_shortcut(shortcut);
    div()
        .ml(tokens.px("space-2"))
        .px(px(6.))
        .py(px(1.))
        .rounded(px(4.))
        .border_1()
        .font_family(cx.theme().mono_font_family.clone())
        .text_size(px(11.))
        .when(on_primary, |badge| {
            badge
                .bg(tokens.color("kbd-on-primary-bg"))
                .border_color(tokens.color("kbd-on-primary-border"))
                .text_color(tokens.color("kbd-on-primary-fg"))
        })
        .when(!on_primary, |badge| {
            badge
                .bg(cx.theme().muted)
                .border_color(cx.theme().border)
                .text_color(cx.theme().muted_foreground)
        })
        .child(label)
}

/// Human-readable platform shortcut string for GPUI keystrokes like `"secondary-enter"`.
pub fn format_shortcut(shortcut: &str) -> String {
    match shortcut {
        "secondary-enter" => {
            if cfg!(target_os = "macos") {
                "⌘⏎".into()
            } else {
                "Ctrl+Enter".into()
            }
        }
        "secondary-." => {
            if cfg!(target_os = "macos") {
                "⌘.".into()
            } else {
                "Ctrl+.".into()
            }
        }
        other => other.to_string(),
    }
}

/// A read-only path field box matching `output_field` height, border and mono typography.
pub fn path_display(
    value: Option<String>,
    placeholder: &'static str,
    badge: Option<&'static str>,
    cx: &App,
) -> Div {
    let tokens = cx.tokens();
    let muted = cx.theme().muted_foreground;
    let is_empty = value.is_none();
    h_flex()
        .flex_1()
        .min_w_0()
        .h(tokens.px("field-h"))
        .px(tokens.px("space-3"))
        .gap(tokens.px("space-2"))
        .bg(tokens.color("surface"))
        .border_1()
        .border_color(tokens.color("input-border"))
        .rounded(tokens.px("radius-sm"))
        .justify_between()
        .child(
            div()
                .min_w_0()
                .truncate()
                .font_family(cx.theme().mono_font_family.clone())
                .text_size(tokens.px("text-sm"))
                .when(is_empty, |d| d.text_color(muted))
                .child(value.unwrap_or_else(|| placeholder.to_string())),
        )
        .when_some(badge, |row, tag| {
            row.child(
                div()
                    .flex_shrink_0()
                    .text_size(tokens.px("text-xs"))
                    .text_color(muted)
                    .child(tag),
            )
        })
}

/// A sleek horizontal progress bar (0.0..=1.0), turning `--success` when complete.
pub fn progress_bar(fraction: f32, complete: bool, cx: &App) -> Div {
    let tokens = cx.tokens();
    let clamped = fraction.clamp(0.0, 1.0);
    let fill_color = if complete {
        tokens.color("success")
    } else {
        tokens.color("primary")
    };
    div()
        .w_full()
        .h(px(6.))
        .rounded_full()
        .overflow_hidden()
        .bg(tokens.color("progress-track"))
        .child(
            div()
                .h_full()
                .w(relative(clamped))
                .rounded_full()
                .bg(fill_color),
        )
}

/// A clearly afforded secondary button with an external-link icon (e.g. "Open in Caracal").
pub fn external_link_button(
    id: impl Into<ElementId>,
    label: &'static str,
    disabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Button {
    Button::new(id)
        .outline()
        .small()
        .disabled(disabled)
        .label(label)
        .icon(Icon::new(IconName::ExternalLink))
        .on_click(on_click)
}
