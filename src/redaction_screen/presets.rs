use super::*;
use std::collections::BTreeMap;

const KEY: &str = "redaction.regions";

pub(super) struct Presets {
    rules: BTreeMap<String, Picture>,
    confirming: Option<String>,
}

impl Presets {
    pub(super) fn load(cx: &App) -> Option<Self> {
        let text = cx.global::<Settings>().value(KEY).unwrap_or("{}");
        let rules: BTreeMap<String, Picture> = serde_json::from_str(text).ok()?;
        for (name, &rule) in &rules {
            if name.trim().is_empty() || parse_region(&percentages(rule)) != Some(rule) {
                return None;
            }
        }
        Some(Self {
            rules,
            confirming: None,
        })
    }

    fn persist(&mut self, cx: &mut Context<Redaction>) {
        self.confirming = None;
        if let Ok(text) = serde_json::to_string(&self.rules) {
            Settings::update(cx, |settings| settings.set_value(KEY, text));
        }
        cx.notify();
    }
}

impl Redaction {
    pub(super) fn preset_section(&self, busy: bool, pending: bool, cx: &mut Context<Self>) -> Div {
        let mut section = field(t("区域预设", "Region presets"), cx);
        let Some(presets) = &self.presets else {
            return card(cx).child(section.child(help_line(
                t(
                    "无法读取已保存的区域预设，原设置已保留。",
                    "Could not load region presets. Saved settings are intact.",
                ),
                Tone::Danger,
                cx,
            )));
        };
        let name = self.preset_name.read(cx).value().trim().to_owned();
        let existing = presets.rules.get(&name);
        let action = if existing.is_some() {
            t("更新", "Update")
        } else {
            t("保存", "Save")
        };
        let disabled = busy
            || pending
            || name.is_empty()
            || self.picture == Picture::Unchanged
            || existing == Some(&self.picture);
        section = section
            .child(
                ui::field_row(cx)
                    .child(div().flex_1().min_w_0().child(ui::text_input(
                        &self.preset_name,
                        busy,
                        cx,
                    )))
                    .child(
                        ui::outline_button("save-region", action, disabled, cx).on_click(
                            cx.listener(move |view, _, _, cx| {
                                if let Some(presets) = &mut view.presets {
                                    presets.rules.insert(name.clone(), view.picture);
                                    presets.persist(cx);
                                }
                            }),
                        ),
                    ),
            )
            .child(help_line(
                t(
                    "仅保存裁切或遮挡区域，元数据设置保持不变。",
                    "Save only the crop or mask. Metadata settings stay unchanged.",
                ),
                Tone::Quiet,
                cx,
            ));

        for (index, (name, &rule)) in presets.rules.iter().enumerate() {
            let confirming = presets.confirming.as_ref() == Some(name);
            let apply = if confirming {
                t("取消", "Cancel")
            } else {
                t("套用", "Use")
            };
            let remove = if confirming {
                t("确认删除", "Confirm")
            } else {
                t("删除", "Delete")
            };
            let apply_name = name.clone();
            let remove_name = name.clone();
            section = section.child(
                ui::field_row(cx)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(cx.tokens().px("text-sm"))
                            .child(name.clone()),
                    )
                    .child(
                        ui::outline_button(("use-region", index), apply, busy, cx).on_click(
                            cx.listener(move |view, _, window, cx| {
                                if let Some(presets) = &mut view.presets {
                                    presets.confirming = None;
                                }
                                if confirming {
                                    cx.notify();
                                } else {
                                    view.preset_name.update(cx, |input, cx| {
                                        input.set_value(apply_name.clone(), window, cx)
                                    });
                                    view.apply_picture(rule, window, cx);
                                }
                            }),
                        ),
                    )
                    .child(
                        ui::outline_button(("remove-region", index), remove, busy, cx).on_click(
                            cx.listener(move |view, _, _, cx| {
                                if let Some(presets) = &mut view.presets {
                                    if confirming {
                                        presets.rules.remove(&remove_name);
                                        presets.persist(cx);
                                    } else {
                                        presets.confirming = Some(remove_name.clone());
                                        cx.notify();
                                    }
                                }
                            }),
                        ),
                    ),
            );
        }
        card(cx).child(section)
    }
}
