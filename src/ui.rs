//! Unified Waxbill UI primitive layer.
//!
//! Enforces three structural invariants across every screen:
//! 1. **Single Control-Height Contract (`--field-h` = 34px)**: [`field_row`], [`text_input`],
//!    [`outline_button`], [`path_display`], [`segmented`], and [`checkbox`] all share the exact
//!    same 34px height and vertical centering so adjacent controls never misalign.
//! 2. **Zero-Jitter Selection**: Interactive tabs, segments, and nav items never change font weight
//!    between active and inactive states, eliminating horizontal text reflow on click.
//! 3. **Responsive Viewport Adaptation**: [`Viewport`] derives sidebar width, form max-width,
//!    horizontal padding, and split-workspace rail width from the live window width.

use crate::theme::TokensExt;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, StyledExt, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

/// Page layout archetype dispatched by the shell (`app.rs`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PageLayout {
    /// Standard single-column form / list centered to the viewport's responsive max-width,
    /// aligned with the bottom run bar.
    CenteredForm,
    /// Full-bleed split workspace reserved for screens with a live visual canvas
    /// (currently Media Redaction).
    SplitWorkspace,
}

/// Responsive desktop layout metrics derived from the current window width.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Viewport {
    pub sidebar_w: Pixels,
    pub content_max_w: Pixels,
    pub page_pad_x: Pixels,
    pub split_panel_w: Pixels,
    pub stacked_split: bool,
}

impl Viewport {
    /// Compute responsive dimensions for a logical window width.
    pub fn for_width(width: Pixels, cx: &App) -> Self {
        let tokens = cx.tokens();
        Self::from_px(
            f32::from(width),
            f32::from(tokens.px("sidebar-w")),
            f32::from(tokens.px("content-max-w")),
            f32::from(tokens.px("split-panel-w")),
        )
    }

    pub fn from_window(window: &Window, cx: &App) -> Self {
        Self::for_width(window.viewport_size().width, cx)
    }

    fn from_px(width: f32, default_sidebar: f32, default_max_w: f32, default_split: f32) -> Self {
        if width < 1040.0 {
            Self {
                sidebar_w: px(184.0),
                content_max_w: px(default_max_w),
                page_pad_x: px(20.0),
                split_panel_w: px(320.0),
                stacked_split: width < 820.0,
            }
        } else if width < 1480.0 {
            Self {
                sidebar_w: px(default_sidebar),
                content_max_w: px(default_max_w),
                page_pad_x: px(28.0),
                split_panel_w: px((default_split - 20.0).max(340.0)),
                stacked_split: false,
            }
        } else {
            Self {
                sidebar_w: px((default_sidebar + 12.0).min(232.0)),
                content_max_w: px((default_max_w + 40.0).min(980.0)),
                page_pad_x: px(32.0),
                split_panel_w: px((default_split + 20.0).min(420.0)),
                stacked_split: false,
            }
        }
    }
}

/// Center a standard screen to the responsive content width with balanced horizontal padding.
pub fn centered_stage(content: impl IntoElement, vp: Viewport, cx: &App) -> Div {
    let tokens = cx.tokens();
    v_flex()
        .w_full()
        .max_w(vp.content_max_w)
        .mx_auto()
        .px(vp.page_pad_x)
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

/// Canonical horizontal row for inputs/paths and their inline action buttons.
/// Guarantees vertical centering and consistent gap across every screen.
pub fn field_row(cx: &App) -> Div {
    h_flex()
        .w_full()
        .items_center()
        .gap(cx.tokens().px("space-2"))
}

/// Canonical single-line text/path input locked to `--field-h` (`34px`) with a built-in clear button.
/// Calls `Styled::h` explicitly because `Input::h` shadows it and only applies to multi-line inputs.
pub fn text_input(state: &Entity<InputState>, disabled: bool, cx: &App) -> Input {
    let tokens = cx.tokens();
    let input = Input::new(state)
        .disabled(disabled)
        .cleanable(true)
        .bg(tokens.color("surface"));
    let input = <Input as Styled>::h(input, tokens.px("field-h"));
    <Input as Styled>::py(input, px(0.))
}

/// Crisp framed Waxbill brand mark for the title bar, keeping plumage edges sharp in both
/// light and dark appearances.
pub fn brand_badge(icon: std::sync::Arc<Image>, size: Pixels, cx: &App) -> Div {
    let tokens = cx.tokens();
    let is_dark = cx.theme().mode.is_dark();
    div()
        .size(size)
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .p(px(2.))
        .rounded(px(7.))
        .border_1()
        .border_color(if is_dark {
            tokens.color("input-border")
        } else {
            cx.theme().border
        })
        .bg(if is_dark {
            tokens.color("sidebar-active")
        } else {
            tokens.color("surface")
        })
        .child(img(icon).size_full().object_fit(ObjectFit::Contain))
}

/// Uniform `28px × 28px` icon-only utility button for the top-right title bar cluster.
pub fn title_icon_button(
    id: impl Into<ElementId>,
    icon: impl Into<Icon>,
    active: bool,
    tooltip: impl Into<SharedString>,
    cx: &App,
) -> Button {
    let tokens = cx.tokens();
    Button::new(id)
        .ghost()
        .size(px(28.))
        .rounded(tokens.px("radius-sm"))
        .icon(icon.into().size(px(15.)))
        .tooltip(tooltip)
        .when(active, |btn| {
            btn.bg(tokens.color("segmented-active-bg"))
                .text_color(tokens.color("segmented-active-fg"))
        })
}

/// Canonical inline form outline button locked to `--field-h` (`34px`).
pub fn outline_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    disabled: bool,
    cx: &App,
) -> Button {
    let tokens = cx.tokens();
    Button::new(id)
        .outline()
        .disabled(disabled)
        .h(tokens.px("field-h"))
        .px(tokens.px("space-3"))
        .label(label)
}

/// A crisp 34px flat bordered segmented control for short exclusive choices (2–4 options).
/// Keeps uniform `font_medium` across both active and inactive states so clicking never causes
/// horizontal text-width jitter.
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
        .flex_shrink_0()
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
                .test_support()
                .flex_1()
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .px(tokens.px("space-3"))
                .text_size(tokens.px("text-sm"))
                .font_medium()
                .whitespace_nowrap()
                .when(index < last, |item| item.border_r_1().border_color(divider))
                .when(is_selected, |item| item.bg(active_bg).text_color(active_fg))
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

/// A single selectable row in a longer set of exclusive choices.
pub fn radio_row(
    id: impl Into<ElementId>,
    label: String,
    checked: bool,
    disabled: bool,
    cx: &App,
    on_change: impl Fn(&bool, &mut Window, &mut App) + 'static,
) -> Div {
    h_flex().h(cx.tokens().px("field-h")).items_center().child(
        gpui_kit::component::radio::Radio::new(id)
            .label(label)
            .checked(checked)
            .disabled(disabled)
            .on_change(on_change),
    )
}

/// A 34px-aligned minimal native checkbox tinted with the Waxbill brand accent.
/// Aligns cleanly on the same horizontal row as `segmented` and path inputs without extra boxes.
pub fn checkbox<I, L, F>(
    id: I,
    label: L,
    checked: bool,
    disabled: bool,
    cx: &App,
    on_click: F,
) -> impl IntoElement + use<I, L, F>
where
    I: Into<ElementId>,
    L: Into<SharedString>,
    F: Fn(&ClickEvent, &mut Window, &mut App) + 'static,
{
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
            b.bg(accent).border_color(accent).child(
                Icon::new(IconName::Check)
                    .size(px(10.))
                    .text_color(rgb(0xffffff)),
            )
        })
        .when(!checked, |b| b.bg(surface).border_color(input_border));

    h_flex()
        .id(id)
        .test_support()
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

/// A read-only path field box locked to `--field-h` (`34px`) with mono typography.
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
                .text_color(if is_empty {
                    muted
                } else {
                    cx.theme().foreground
                })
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

#[cfg(test)]
mod tests {
    use super::{
        Viewport, checkbox, field_row, outline_button, path_display, segmented, text_input,
    };
    use crate::theme::TokensExt as _;
    use gpui_kit::base::Root;
    use gpui_kit::component::input::InputState;
    use gpui_kit::component::theme::ThemeMode;
    use gpui_kit::component::v_flex;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
        Render, Styled as _, TestAppContext, TestSupportExt as _, Window, div, px, size,
    };

    #[test]
    fn responsive_breakpoints_preserve_preview_canvas_at_min_width() {
        let min_w = 920.0;
        let compact = Viewport::from_px(min_w, 212.0, 920.0, 380.0);
        let preview_w = min_w - f32::from(compact.sidebar_w) - f32::from(compact.split_panel_w);
        assert!(
            preview_w >= 400.0,
            "compact layout must leave >= 400px for live preview canvas, got {preview_w}"
        );
        assert!(!compact.stacked_split);

        let regular = Viewport::from_px(1240.0, 212.0, 920.0, 380.0);
        assert!(regular.sidebar_w > compact.sidebar_w);
        assert!(regular.page_pad_x > compact.page_pad_x);

        let wide = Viewport::from_px(1680.0, 212.0, 920.0, 380.0);
        assert!(wide.content_max_w > regular.content_max_w);
        assert!(wide.split_panel_w > regular.split_panel_w);
    }

    struct ContractHarness {
        input: Entity<InputState>,
        selected: usize,
        checked: bool,
    }

    impl Render for ContractHarness {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let entity = cx.entity().downgrade();
            let toggle = cx.entity().downgrade();
            v_flex()
                .size_full()
                .p_4()
                .gap_3()
                .child(
                    field_row(cx)
                        .child(text_input(&self.input, false, cx).id("path-input").flex_1())
                        .child(outline_button("browse-btn", "选择…", false, cx)),
                )
                .child(
                    field_row(cx)
                        .child(
                            div()
                                .id("path-display")
                                .test_support()
                                .flex_1()
                                .child(path_display(None, "选择或拖入文件夹", None, cx)),
                        )
                        .child(segmented(
                            "source-mode",
                            &["媒体文件", "XMP sidecar"],
                            self.selected,
                            false,
                            cx,
                            move |index, _, cx| {
                                let _ = entity.update(cx, |this, cx| {
                                    this.selected = index;
                                    cx.notify();
                                });
                            },
                        ))
                        .child(checkbox(
                            "include-photos",
                            "图片",
                            self.checked,
                            false,
                            cx,
                            move |_, _, cx| {
                                let _ = toggle.update(cx, |this, cx| {
                                    this.checked = !this.checked;
                                    cx.notify();
                                });
                            },
                        )),
                )
        }
    }

    #[gpui_kit::test]
    fn controls_enforce_34px_height_and_zero_jitter_selection(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(ThemeMode::Light, cx);
        });
        let field_h = cx.update(|cx| cx.tokens().px("field-h"));
        let mut harness_entity = None;
        let window = cx.open_window(size(px(860.), px(320.)), |window, cx| {
            let view = cx.new(|cx| ContractHarness {
                input: cx.new(|cx| InputState::new(window, cx)),
                selected: 0,
                checked: true,
            });
            harness_entity = Some(view.clone());
            Root::new(view, window, cx)
        });
        let harness = harness_entity.expect("harness built");

        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);

            let input = window.find("path-input").bounds();
            let button = window.find("browse-btn").bounds();
            let display = window.find("path-display").bounds();
            let check = window.find("include-photos").bounds();
            let seg0_before = window.find(("source-mode", 0usize)).bounds();
            let seg1_before = window.find(("source-mode", 1usize)).bounds();

            assert_eq!(input.size.height, field_h, "text_input must stay 34px");
            assert_eq!(button.size.height, field_h, "outline_button must stay 34px");
            assert_eq!(display.size.height, field_h, "path_display must stay 34px");
            assert_eq!(check.size.height, field_h, "checkbox must stay 34px");
            assert_eq!(
                input.top(),
                button.top(),
                "input and adjacent outline button must align on the same top edge"
            );
            assert_eq!(
                input.bottom(),
                button.bottom(),
                "input and adjacent outline button must align on the same bottom edge"
            );

            // Switching segmented selection must never change segment widths (no font-weight reflow).
            window.click(("source-mode", 1usize), cx);
            let seg0_after = window.find(("source-mode", 0usize)).bounds();
            let seg1_after = window.find(("source-mode", 1usize)).bounds();
            assert_eq!(seg0_after.size.width, seg0_before.size.width);
            assert_eq!(seg1_after.size.width, seg1_before.size.width);
            assert_eq!(seg0_after.left(), seg0_before.left());
            assert_eq!(seg1_after.left(), seg1_before.left());

            // Checkbox click toggles owner state cleanly through real hit testing.
            window.click("include-photos", cx);
        })
        .unwrap();

        cx.update(|cx| {
            let state = harness.read(cx);
            assert_eq!(state.selected, 1);
            assert!(!state.checked);
        });
    }
}
