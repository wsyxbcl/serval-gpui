//! Quiet brand presence and idiomatic GPUI micro-interaction for the Waxbill mascot.
//!
//! Encapsulates its own animation & easter-egg state as a GPUI [`Entity`] so `app.rs` stays clean:
//! - Renders a subtle peek-a-boo Waxbill footer at the bottom of the sidebar.
//! - Uses GPUI's native [`AnimationExt::with_animation`] (which automatically honors
//!   `App::reduce_motion`) for a brief bounce hop on click.
//! - After 3 quick pokes, cycles a quiet, short chirp in place of the version caption for 2.4s.

use crate::i18n::t;
use crate::theme::TokensExt;
use gpui_kit::component::{ActiveTheme as _, StyledExt, h_flex, v_flex};
use gpui_kit::*;
use std::sync::Arc;
use std::time::{Duration, Instant};

const CHIRPS: &[(&str, &str)] = &[
    ("啾！今天也在认真看相机数据", "Chirp! Sorting camera traps today"),
    ("祝这批照片里全都是目标物种", "May this batch be full of target species"),
    ("红嘴梅花雀 · Serval 的桌面搭档", "Common Waxbill · companion to Serval"),
    ("已识别：一只精神满满的梅花雀", "Detected: one very alert Waxbill"),
];

pub struct Mascot {
    icon: Arc<Image>,
    taps: u8,
    last_tap: Option<Instant>,
    hop_gen: usize,
    chirp_index: usize,
    chirp: Option<(&'static str, &'static str)>,
    chirp_seq: u64,
}

impl Mascot {
    pub fn new(icon: Arc<Image>) -> Self {
        Self {
            icon,
            taps: 0,
            last_tap: None,
            hop_gen: 0,
            chirp_index: 0,
            chirp: None,
            chirp_seq: 0,
        }
    }

    /// Gently poke the bird (triggered by clicking either the sidebar mascot or the title-bar logo).
    pub fn poke(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        if self
            .last_tap
            .is_some_and(|prev| now.duration_since(prev) > Duration::from_millis(1500))
        {
            self.taps = 0;
        }
        self.last_tap = Some(now);
        self.taps = self.taps.saturating_add(1);
        self.hop_gen = self.hop_gen.wrapping_add(1);

        if self.taps >= 3 {
            let line = CHIRPS[self.chirp_index % CHIRPS.len()];
            self.chirp_index = self.chirp_index.wrapping_add(1);
            self.taps = 0;
            self.chirp = Some(line);
            self.chirp_seq = self.chirp_seq.wrapping_add(1);
            let seq = self.chirp_seq;
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(2400))
                    .await;
                let _ = this.update(cx, |this, cx| {
                    if this.chirp_seq == seq {
                        this.chirp = None;
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        cx.notify();
    }
}

impl Render for Mascot {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = cx.tokens();
        let hopping = self.hop_gen > 0;
        let caption = match self.chirp {
            Some((zh, en)) => t(zh, en).to_string(),
            None => format!("v{}", env!("CARGO_PKG_VERSION")),
        };
        let caption_color = if self.chirp.is_some() {
            tokens.color("segmented-active-fg")
        } else {
            cx.theme().muted_foreground
        };

        h_flex()
            .id("sidebar-mascot")
            .w_full()
            .px(tokens.px("space-3"))
            .pt(tokens.px("space-2"))
            .pb(px(0.))
            .gap(tokens.px("space-2"))
            .items_end()
            .border_t_1()
            .border_color(cx.theme().border)
            .cursor_pointer()
            .on_click(cx.listener(|this, _, _, cx| this.poke(cx)))
            .child(
                div()
                    .w(px(36.))
                    .h(px(32.))
                    .flex_shrink_0()
                    .overflow_hidden()
                    .child(
                        img(self.icon.clone())
                            .size(px(36.))
                            .mt(px(4.))
                            .with_animation(
                                ("mascot-hop", self.hop_gen),
                                Animation::new(Duration::from_millis(380))
                                    .with_easing(bounce(ease_in_out)),
                                move |el, delta| {
                                    if hopping {
                                        el.mt(px(4. - 6. * delta))
                                    } else {
                                        el
                                    }
                                },
                            ),
                    ),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .pb(px(6.))
                    .gap(px(1.))
                    .child(
                        div()
                            .text_size(tokens.px("text-xs"))
                            .font_medium()
                            .text_color(cx.theme().foreground)
                            .child("Waxbill"),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(caption_color)
                            .truncate()
                            .child(caption),
                    ),
            )
    }
}
