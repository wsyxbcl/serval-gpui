//! A transient, read-only XMP update page. The manual UpdateForm remains untouched.
use crate::app::Waxbill;
use crate::i18n::{count, t};
use crate::screens::{
    ScreenId,
    form::{Tone, card, help_line},
};
use crate::writeback::{Decision, Request, Update};
use gpui_kit::component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    progress::Progress,
    v_flex,
};
use gpui_kit::*;
use std::sync::mpsc;

pub struct Page {
    previous: ScreenId,
    pub(crate) answer: mpsc::Sender<Decision>,
    table: String,
    total: usize,
    state: Update,
    expanded: bool,
    page: usize,
}

impl Page {
    pub fn example() -> Self {
        let edits = (1..=154)
            .map(|i| {
                let mut set = serde_json::Map::new();
                if i <= 120 {
                    set.insert("species".into(), serde_json::json!(["Fox"]));
                }
                if i > 106 {
                    set.insert("rating".into(), 4.into());
                }
                if i <= 6 {
                    set.insert("individuals".into(), serde_json::json!(["A"]));
                }
                (format!("CAM01/IMG_{i:04}.jpg.xmp").into(), set)
            })
            .collect();
        Self {
            previous: ScreenId::Browse,
            answer: mpsc::channel().0,
            table: "tags_example.csv".into(),
            total: 156,
            state: Update::Preview {
                edits,
                issues: vec![
                    t(
                        "CAM01/IMG_0155.jpg · 附属文件缺失或路径已变化",
                        "CAM01/IMG_0155.jpg · Missing sidecar",
                    )
                    .into(),
                    t(
                        "CAM01/IMG_0156.jpg · 请检查空值或评分冲突",
                        "CAM01/IMG_0156.jpg · Invalid rating",
                    )
                    .into(),
                ],
            },
            expanded: false,
            page: 0,
        }
    }
    pub fn writing(&self) -> bool {
        matches!(self.state, Update::Writing(..))
    }
    pub fn finished(&self) -> bool {
        matches!(self.state, Update::Finished { .. })
    }
}

impl Waxbill {
    pub(crate) fn listen_for_edits(window: &mut Window, cx: &mut Context<Self>) {
        let (send, requests) = async_channel::bounded::<Request>(1);
        cx.set_global(crate::caracal::Inbox(send));
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(request) = requests.recv().await {
                let accepted = this
                    .update_in(cx, |app, window, cx| {
                        if app.running_screen().is_some()
                            || app.run_question_open()
                            || app.tools_busy(cx)
                        {
                            let _ = request.answer.send(Decision::Busy);
                            return false;
                        }
                        if request.answer.send(Decision::Begin).is_err() {
                            return false;
                        }
                        let previous = app.handoff.as_ref().map_or(app.screen, |p| p.previous);
                        app.handoff = Some(Page {
                            previous,
                            answer: request.answer,
                            table: request.table.display().to_string(),
                            total: request.total,
                            state: Update::Checking(0),
                            expanded: false,
                            page: 0,
                        });
                        app.screen = ScreenId::XmpUpdate;
                        app.help.open = false;
                        app.page_top();
                        window.activate_window();
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !accepted {
                    continue;
                }
                while let Ok(update) = request.updates.recv().await {
                    let _ = this.update(cx, |app, cx| {
                        if let Some(page) = &mut app.handoff {
                            if matches!(update, Update::Finished { .. } | Update::Preview { .. }) {
                                page.page = 0;
                                page.expanded = false;
                            }
                            page.state = update;
                            cx.notify();
                        }
                    });
                }
                let _ = this.update(cx, |app, cx| {
                    if app.handoff.as_ref().is_some_and(|page| !page.finished()) {
                        app.dismiss_handoff(cx);
                    }
                });
            }
        })
        .detach();
    }

    pub(crate) fn dismiss_handoff(&mut self, cx: &mut Context<Self>) {
        if let Some(page) = self.handoff.take() {
            let _ = page.answer.send(Decision::Cancel);
            self.go(page.previous, cx);
        }
    }

    pub(crate) fn render_handoff(&self, page: &Page, cx: &mut Context<Self>) -> Div {
        let mut content = v_flex()
            .gap(px(16.))
            .child(
                div()
                    .text_xl()
                    .child(t("XMP 更新 · 来自 Caracal", "Update XMP · From Caracal")),
            )
            .child(div().child(page.table.clone()));
        let mut summary = card(cx);
        let cancel = Button::new("handoff-close")
            .outline()
            .label(if page.finished() {
                t("返回", "Back")
            } else {
                t("取消", "Cancel")
            })
            .on_click(cx.listener(|app, _, _, cx| app.dismiss_handoff(cx)));
        let (issues, edits) = match &page.state {
            Update::Checking(done) | Update::Writing(done, _) => {
                let (title, total) = match page.state {
                    Update::Writing(_, n) => (
                        t(
                            "正在写入，请保持 Waxbill 打开",
                            "Writing. Keep Waxbill open",
                        ),
                        n,
                    ),
                    _ => (t("正在检查附属文件", "Checking sidecars"), page.total),
                };
                summary = summary
                    .child(format!("{title} · {} / {}", count(*done), count(total)))
                    .child(
                        Progress::new("handoff-progress")
                            .value(100. * (*done as f32) / total.max(1) as f32),
                    );
                if !page.writing() {
                    summary = summary.child(cancel);
                }
                return content.child(summary);
            }
            Update::Preview { edits, issues } => {
                let n = edits.len();
                let fields = |name: &str| {
                    count(
                        edits
                            .iter()
                            .filter(|(_, set)| set.contains_key(name))
                            .count(),
                    )
                };
                let confirm = Button::new("handoff-write")
                    .primary()
                    .label(format!(
                        "{} {} {}",
                        t("写入", "Write"),
                        count(n),
                        t("个文件", "files")
                    ))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if let Some(p) = &mut app.handoff
                            && matches!(p.state, Update::Preview { .. })
                            && p.answer.send(Decision::Approve).is_ok()
                        {
                            p.state = Update::Writing(0, n);
                            app.page_top();
                            cx.notify();
                        }
                    }));
                let totals = format!(
                    "{} {}   ·   {} {}   ·   {} {}",
                    t("提交", "Submitted"),
                    count(page.total),
                    t("待写入", "Ready"),
                    count(n),
                    t("需检查", "Check"),
                    count(issues.len())
                );
                let labels = format!(
                    "{} {}   ·   {} {}   ·   {} {}",
                    t("物种", "Species"),
                    fields("species"),
                    t("个体", "Individuals"),
                    fields("individuals"),
                    t("评分", "Rating"),
                    fields("rating")
                );
                let warning = t(
                    "仅替换列出的字段，物种和个体按完整列表替换。不会检查外部编辑。原表不变，每次写入保留备份。",
                    "Only listed fields are replaced, including full species and individual lists. External edits are not checked. The table stays unchanged. Each write keeps a backup.",
                );
                summary = summary
                    .child(totals)
                    .child(labels)
                    .child(warning)
                    .child(help_line(
                        "serval xmp set --progress json --backup each",
                        Tone::Quiet,
                        cx,
                    ))
                    .child(h_flex().gap(px(10.)).child(cancel).child(confirm));
                (issues, Some(edits))
            }
            Update::Finished {
                written,
                already,
                issues,
            } => {
                summary = summary
                    .child(format!(
                        "{} {}   ·   {} {}   ·   {} {}",
                        t("已写入", "Written"),
                        count(*written),
                        t("无变化", "Unchanged"),
                        count(*already),
                        t("需检查", "Check"),
                        count(issues.len())
                    ))
                    .child(cancel);
                (issues, None)
            }
        };
        content = content.child(summary);
        if !issues.is_empty() {
            content = content.child(
                card(cx).child(t("需检查", "Check")).child(
                    div()
                        .id("handoff-issues")
                        .max_h(px(180.))
                        .overflow_y_scroll()
                        .children(
                            issues
                                .iter()
                                .map(|s| help_line(s.clone(), Tone::Danger, cx)),
                        ),
                ),
            );
        }
        if let Some(edits) = edits {
            content = content.child(
                Button::new("handoff-details")
                    .outline()
                    .label(if page.expanded {
                        t("收起明细", "Hide details")
                    } else {
                        t("查看写入明细", "Show proposed values")
                    })
                    .on_click(cx.listener(|app, _, _, cx| {
                        if let Some(page) = &mut app.handoff {
                            page.expanded = !page.expanded;
                            cx.notify();
                        }
                    })),
            );
            if page.expanded {
                const SIZE: usize = 25;
                let pages = edits.len().div_ceil(SIZE);
                let mut nav = h_flex()
                    .gap(px(10.))
                    .child(format!("{} / {pages}", page.page + 1));
                for (id, label, to) in [
                    (
                        "prev-edit",
                        t("上一页", "Previous"),
                        page.page.checked_sub(1),
                    ),
                    (
                        "next-edit",
                        t("下一页", "Next"),
                        (page.page + 1 < pages).then_some(page.page + 1),
                    ),
                ] {
                    if let Some(to) = to {
                        nav = nav.child(Button::new(id).outline().label(label).on_click(
                            cx.listener(move |app, _, _, cx| {
                                if let Some(page) = &mut app.handoff {
                                    page.page = to;
                                    cx.notify();
                                }
                            }),
                        ));
                    }
                }
                content = content.child(
                    card(cx).child(nav).children(
                        edits
                            .iter()
                            .skip(page.page * SIZE)
                            .take(SIZE)
                            .map(|(path, set)| {
                                let mut row = v_flex().child(path.display().to_string());
                                for (key, name) in [
                                    ("species", t("物种", "Species")),
                                    ("individuals", t("个体", "Individuals")),
                                    ("rating", t("评分", "Rating")),
                                ] {
                                    if let Some(value) = set.get(key) {
                                        row = row.child(format!("{name}  {value}"));
                                    }
                                }
                                row
                            }),
                    ),
                );
            }
        }
        content
    }
}
