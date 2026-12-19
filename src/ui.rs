//! Unified Waxbill UI primitive layer.
//!
//! All screens compose these semantic primitives instead of hand-styling surfaces,
//! segmented switches, checkboxes, or inline selectors:
//! - [`PageLayout`] classifies each screen as either a centered single-column form or a split workspace.
//! - [`centered_stage`] constrains standard forms to `--content-max-w` (`920px`) centered in the window.
//! - [`section`] renders lightweight F2 top-hairline sections instead of nested white cards.
//! - [`segmented`] renders crisp flat 34px bordered exclusive-choice bars (no recessed trough or underline).
//! - [`checkbox`] renders 34px vertically aligned native checkboxes using the Waxbill brand red accent.
//! - [`path_display`], [`progress_bar`], and [`external_link_button`] unify read-only path fields and rows.

use crate::theme::TokensExt;
use gpui_kit::component::button::Button;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

/// Page layout archetype dispatched by the shell (`app.rs`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PageLayout {
    /// Standard single-column form / list centered to `--content-max-w` (`920px`),
    /// aligned with the bottom run bar.
    CenteredForm,
    /// Full-bleed split workspace reserved for screens with a live visual canvas
    /// (currently Media Redaction).
    SplitWorkspace,
}

/// Center a standard screen to `--content-max-w` (`920px`) with balanced horizontal padding.
pub fn centered_stage(content: impl IntoElement, cx: &App) -> Div {
    let tokens = cx.tokens();
    v_flex()
        .w_full()
        .max_w(tokens.px("content-max-w"))
        .mx_auto()
        .px(tokens.px("space-6"))
        .py(tokens.px("space-5"))
        .gap(tokens.px("space-5"))
        .child(content)
}

/// Lightweight F2 section separated by a crisp top hairline rule.
pub fn section(cx: &App) -> Div {
    let tokens = cx.tokens();
    v_flex()
        .w_full()
        .pt(tokens.px("space-4"))
        .border_t_1()
        .border_color(cx.theme().border)
        .gap(tokens.px("space-3"))
}

/// A crisp 34px flat bordered segmented control for short exclusive choices (2–4 options).
/// Uses a quiet tinted fill for the active segment without heavy troughs or bottom underlines.
pub fn segmented(
    id: &'static str,
    options: &[&'static str],
    selected: usize,
    disabled: bool,
    cx: &App,
    on_select: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> Div {
    let tokens = cx.tokens();
    let active_bg = tokens.color("segmented-active-bg");
    let active_fg = tokens.color("segmented-active-fg");
    let hover_bg = tokens.color("segmented-hover-bg");
    let fg = cx.theme().foreground;
    let muted_fg = cx.theme().muted_foreground;
    let divider = cx.theme().border;
    let on_select = std::rc::Rc::new(on_select);
    let last = options.len().saturating_sub(1);

    let mut row = h_flex()
        .h(tokens.px("field-h"))
        .rounded(tokens.px("radius-sm"))
        .border_1()
        .border_color(tokens.color("input-border"))
        .bg(tokens.color("surface"))
        .overflow_hidden()
        .when(disabled, |r| r.opacity(0.58));

    for (index, label) in options.iter().enumerate() {
        let is_selected = index == selected;
        let on_select = on_select.clone();
        row = row.child(
            div()
                .id((id, index))
                .flex_1()
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .px(tokens.px("space-3"))
                .text_size(tokens.px("text-sm"))
                .whitespace_nowrap()
                .when(index < last, |item| item.border_r_1().border_color(divider))
                .when(is_selected, |item| {
                    item.bg(active_bg).text_color(active_fg).font_semibold()
                })
                .when(!is_selected, |item| {
                    item.text_color(muted_fg).when(!disabled, |item| {
                        item.cursor_pointer()
                            .hover(move |s| s.bg(hover_bg).text_color(fg))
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

/// A 34px-aligned minimal native checkbox tinted with the Waxbill brand accent.
/// Aligns cleanly on the same horizontal row as `segmented` and path inputs without extra boxes.
pub fn checkbox(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    checked: bool,
    disabled: bool,
    cx: &App,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let tokens = cx.tokens();
    let accent = tokens.color("accent");
    let input_border = tokens.color("input-border");
    let surface = tokens.color("surface");
    let fg = cx.theme().foreground;
    let muted_fg = cx.theme().muted_foreground;

    let box_el = div()
        .size(px(15.))
        .flex_shrink_0()
        .rounded(px(3.5))
        .flex()
        .items_center()
        .justify_center()
        .border_1()
        .when(checked, |b| {
            b.bg(accent)
                .border_color(accent)
                .child(Icon::new(IconName::Check).size(px(10.)).text_color(rgb(0xffffff)))
        })
        .when(!checked, |b| b.bg(surface).border_color(input_border));

    h_flex()
        .id(id)
        .h(tokens.px("field-h"))
        .items_center()
        .gap(px(7.))
        .text_size(tokens.px("text-sm"))
        .text_color(if checked { fg } else { muted_fg })
        .whitespace_nowrap()
        .when(disabled, |row| row.opacity(0.55))
        .when(!disabled, |row| {
            row.cursor_pointer()
                .hover(move |s| s.text_color(fg))
                .on_click(on_click)
        })
        .child(box_el)
        .child(label.into())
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
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_family(cx.theme().mono_font_family.clone())
                .text_size(tokens.px("text-sm"))
                .text_color(if is_empty { muted } else { cx.theme().foreground })
                .child(value.unwrap_or_else(|| placeholder.to_string())),
        )
        .when_some(badge, |row, tag| {
            row.child(
                div()
                    .px(px(6.))
                    .py(px(1.))
                    .rounded(px(4.))
                    .bg(cx.theme().muted)
                    .text_size(tokens.px("text-xs"))
                    .text_color(muted)
                    .child(tag),
            )
        })
}

/// A clean rounded progress bar track + fill for folder/task completion rows.
pub fn progress_bar(fraction: f32, complete: bool, cx: &App) -> Div {
    let tokens = cx.tokens();
    let clamped = fraction.clamp(0.0, 1.0);
    let fill_color = if complete {
        tokens.color("success")
    } else {
        tokens.color("progress-bar")
    };
    div()
        .h(px(6.))
        .w_full()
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

/// An external-action outline button with an external-link icon (e.g. "Open in Caracal").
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
        .icon(IconName::ExternalLink)
        .label(label)
        .on_click(on_click)
}
