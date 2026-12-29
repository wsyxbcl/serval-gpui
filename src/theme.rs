//! The Waxbill theme, built from `Design/boards/tokens.css`, the single source for colours and sizes. The file is
//! embedded at compile time: gpui-component's theme keys are filled from it, and the tokens gpui-component has no
//! slot for (soft status fills, the accent marker, layout sizes) are read with [`Tokens`].

use gpui_kit::component::theme::{Theme, ThemeMode, ThemeRegistry};
use gpui_kit::*;
use std::collections::HashMap;

const TOKENS_CSS: &str = include_str!("../Design/boards/tokens.css");

/// gpui-component theme key → token name. Keys without an entry keep gpui-component's defaults.
const THEME_KEYS: &[(&str, &str)] = &[
    ("background", "background"),
    ("foreground", "foreground"),
    ("border", "border"),
    ("input.border", "input-border"),
    ("ring", "ring"),
    ("caret", "foreground"),
    ("muted.background", "muted"),
    ("muted.foreground", "muted-foreground"),
    ("primary.background", "primary"),
    ("primary.hover.background", "primary-hover"),
    ("primary.active.background", "primary-hover"),
    ("primary.foreground", "primary-foreground"),
    ("secondary.background", "surface"),
    ("secondary.hover.background", "muted"),
    ("secondary.active.background", "muted"),
    ("secondary.foreground", "foreground"),
    ("accent.background", "muted"),
    ("accent.foreground", "foreground"),
    ("link", "accent"),
    ("scrollbar.thumb.background", "scrollbar-thumb"),
    ("scrollbar.thumb.hover.background", "scrollbar-thumb-hover"),
    ("link.hover", "accent"),
    ("link.active", "accent"),
    ("popover.background", "surface"),
    ("popover.foreground", "foreground"),
    ("list.background", "surface"),
    ("sidebar.background", "sidebar"),
    ("sidebar.foreground", "sidebar-foreground"),
    ("sidebar.accent.background", "sidebar-active"),
    ("sidebar.accent.foreground", "foreground"),
    ("sidebar.border", "border"),
    ("title_bar.background", "background"),
    ("title_bar.border", "border"),
    ("success.background", "success"),
    ("warning.background", "warning"),
    ("danger.background", "danger"),
    ("progress.bar.background", "progress-bar"),
    ("overlay", "overlay"),
    ("window.border", "border"),
];

/// Token values for one appearance. Colours are `#rrggbb`, `#rrggbbaa` (from `rgba()`), sizes `px` numbers.
#[derive(Clone)]
pub struct Tokens {
    values: HashMap<String, String>,
}

impl Tokens {
    /// The tokens of the light (`:root`) or dark (`[data-appearance="dark"]`, over `:root`) appearance.
    pub fn parse(dark: bool) -> Tokens {
        let mut values = HashMap::new();
        let mut block = "";
        for line in TOKENS_CSS.lines() {
            let line = line.trim();
            if line.starts_with(":root") {
                block = "light";
            } else if line.starts_with("[data-appearance=\"dark\"]") {
                block = "dark";
            } else if let Some(rest) = line.strip_prefix("--")
                && (block == "light" || (dark && block == "dark"))
                && let Some((name, value)) = rest.split_once(':')
            {
                let value = value
                    .split("/*")
                    .next()
                    .unwrap()
                    .trim()
                    .trim_end_matches(';');
                values.insert(name.trim().to_string(), value.trim().to_string());
            }
        }
        let mut tokens = Tokens { values };
        // Resolve `var(--name)` references and normalise colours to hex.
        let names: Vec<String> = tokens.values.keys().cloned().collect();
        for name in names {
            let value = tokens.resolve(&name);
            tokens.values.insert(name, value);
        }
        tokens
    }

    fn resolve(&self, name: &str) -> String {
        let value = self
            .values
            .get(name)
            .unwrap_or_else(|| panic!("token --{name} is not in tokens.css"));
        if let Some(reference) = value.strip_prefix("var(--") {
            return self.resolve(reference.trim_end_matches(')'));
        }
        if let Some(args) = value.strip_prefix("rgba(") {
            let parts: Vec<f32> = args
                .trim_end_matches(')')
                .split(',')
                .map(|p| p.trim().parse().expect("rgba() component"))
                .collect();
            return format!(
                "#{:02x}{:02x}{:02x}{:02x}",
                parts[0] as u8,
                parts[1] as u8,
                parts[2] as u8,
                (parts[3] * 255.0).round() as u8
            );
        }
        value.clone()
    }

    pub fn color(&self, name: &str) -> Hsla {
        let hex = self.resolve(name);
        let digits = hex.trim_start_matches('#');
        let value = u32::from_str_radix(digits, 16)
            .unwrap_or_else(|_| panic!("token --{name} is not a colour: {hex}"));
        match digits.len() {
            6 => rgb(value).into(),
            8 => rgba(value).into(),
            _ => panic!("token --{name} is not a colour: {hex}"),
        }
    }

    pub fn px(&self, name: &str) -> Pixels {
        let value = self.resolve(name);
        px(value
            .trim_end_matches("px")
            .parse()
            .unwrap_or_else(|_| panic!("token --{name} is not a size: {value}")))
    }

    /// The gpui-component theme for this appearance, as gpui-component's theme JSON.
    fn theme_json(&self, name: &str, dark: bool, font: Option<&str>) -> serde_json::Value {
        let colors: serde_json::Map<String, serde_json::Value> = THEME_KEYS
            .iter()
            .map(|(key, token)| (key.to_string(), self.resolve(token).into()))
            .collect();
        let mut theme = serde_json::json!({
            "name": name,
            "mode": if dark { "dark" } else { "light" },
            "font.size": self.px("text-md").as_f32(),
            "radius": self.px("radius-sm").as_f32() as usize,
            "radius.lg": self.px("radius-lg").as_f32() as usize,
            "shadow": false,
            "colors": colors,
        });
        if let Some(font) = font {
            theme["font.family"] = font.into();
        }
        theme
    }
}

/// The tokens of the current appearance, for drawing what gpui-component does not cover.
pub struct ActiveTokens(pub Tokens);

impl Global for ActiveTokens {}

pub trait TokensExt {
    fn tokens(&self) -> &Tokens;
}

impl TokensExt for App {
    fn tokens(&self) -> &Tokens {
        &self.global::<ActiveTokens>().0
    }
}

/// Register the Waxbill light and dark themes and switch to `mode`.
/// Simplified-Chinese UI families as Linux distributions name them, in order of preference. Each also covers Latin.
const LINUX_UI_FONTS: &[&str] = &[
    "Noto Sans CJK SC",
    "Source Han Sans SC",
    "Source Han Sans CN",
    "WenQuanYi Micro Hei",
    "WenQuanYi Zen Hei",
];

/// The UI font to name on the theme. On Linux the system UI font (Noto Sans, Cantarell…) has no Chinese, and
/// every Chinese character then falls back on its own, sometimes to a Japanese or Korean face, so one word can mix
/// fonts; naming an installed Simplified-Chinese family keeps a line in one font. Windows and macOS fall back to
/// Microsoft YaHei and PingFang, which is right.
fn ui_font(cx: &App) -> Option<String> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let installed = cx.text_system().all_font_names();
    LINUX_UI_FONTS
        .iter()
        .find(|family| installed.iter().any(|name| name == *family))
        .map(|family| family.to_string())
}

pub fn init(mode: ThemeMode, cx: &mut App) {
    let light = Tokens::parse(false);
    let dark = Tokens::parse(true);
    let font = ui_font(cx);
    let set = serde_json::json!({
        "name": "Waxbill",
        "themes": [
            light.theme_json("Waxbill Light", false, font.as_deref()),
            dark.theme_json("Waxbill Dark", true, font.as_deref()),
        ],
    });
    ThemeRegistry::global_mut(cx)
        .load_themes_from_str(&set.to_string())
        .expect("the Waxbill theme loads");
    let themes = ThemeRegistry::global(cx).themes().clone();
    let theme = Theme::global_mut(cx);
    theme.light_theme = themes["Waxbill Light"].clone();
    theme.dark_theme = themes["Waxbill Dark"].clone();
    // A scrollbar wherever something does not fit (page, sidebar, log), not only while scrolling: a long screen
    // shows that there is more below. Areas that fit show none.
    theme.scrollbar_mode = gpui_kit::component::scroll::ScrollbarMode::Always;
    set_mode(mode, cx);
}

pub fn set_mode(mode: ThemeMode, cx: &mut App) {
    cx.set_global(ActiveTokens(Tokens::parse(mode.is_dark())));
    Theme::change(mode, None, cx);
}

#[cfg(test)]
mod tests {
    // Not `super::*`: GPUI's glob export includes its own `test` macro.
    use super::{THEME_KEYS, Tokens};

    #[test]
    fn every_theme_key_has_a_colour_in_both_appearances() {
        const EXTRA_COLOR_TOKENS: &[&str] = &[
            "preview-canvas",
            "segmented-active-bg",
            "segmented-active-fg",
            "segmented-hover-bg",
            "progress-track",
            "progress-bar",
            "success-soft",
            "warning-soft",
            "danger-soft",
            "info-soft",
        ];
        const LAYOUT_TOKENS: &[&str] = &[
            "window-default-w",
            "window-default-h",
            "window-min-w",
            "window-min-h",
            "sidebar-w",
            "content-max-w",
            "split-panel-w",
            "titlebar-h",
            "runbar-h",
            "field-h",
        ];
        for dark in [false, true] {
            let tokens = Tokens::parse(dark);
            for (_, token) in THEME_KEYS {
                tokens.color(token);
            }
            for token in EXTRA_COLOR_TOKENS {
                tokens.color(token);
            }
            for token in LAYOUT_TOKENS {
                tokens.px(token);
            }
        }
        assert_ne!(
            Tokens::parse(false).resolve("primary"),
            Tokens::parse(true).resolve("primary")
        );
    }

    fn parse_rgba(hex: &str) -> (f64, f64, f64, f64) {
        let digits = hex.trim_start_matches('#');
        let value = u32::from_str_radix(digits, 16).expect("valid hex colour");
        match digits.len() {
            6 => (
                ((value >> 16) & 0xff) as f64 / 255.0,
                ((value >> 8) & 0xff) as f64 / 255.0,
                (value & 0xff) as f64 / 255.0,
                1.0,
            ),
            8 => (
                ((value >> 24) & 0xff) as f64 / 255.0,
                ((value >> 16) & 0xff) as f64 / 255.0,
                ((value >> 8) & 0xff) as f64 / 255.0,
                (value & 0xff) as f64 / 255.0,
            ),
            _ => panic!("unexpected hex length: {hex}"),
        }
    }

    fn composite(fg: (f64, f64, f64, f64), bg: (f64, f64, f64)) -> (f64, f64, f64) {
        let a = fg.3;
        (
            fg.0 * a + bg.0 * (1.0 - a),
            fg.1 * a + bg.1 * (1.0 - a),
            fg.2 * a + bg.2 * (1.0 - a),
        )
    }

    fn relative_luminance((r, g, b): (f64, f64, f64)) -> f64 {
        let linear = |c: f64| {
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
    }

    fn contrast_ratio(fg: (f64, f64, f64), bg: (f64, f64, f64)) -> f64 {
        let l1 = relative_luminance(fg);
        let l2 = relative_luminance(bg);
        let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
        (hi + 0.05) / (lo + 0.05)
    }

    #[test]
    fn semantic_pairs_meet_wcag_contrast() {
        // Normal body / label / status text pairs must meet WCAG 2.1 AA (4.5:1).
        const TEXT_PAIRS: &[(&str, &str)] = &[
            ("foreground", "background"),
            ("foreground", "surface"),
            ("foreground", "sidebar"),
            ("foreground", "sidebar-active"),
            ("foreground", "muted"),
            ("muted-foreground", "background"),
            ("muted-foreground", "surface"),
            ("muted-foreground", "muted"),
            ("sidebar-foreground", "sidebar"),
            ("primary-foreground", "primary"),
            ("primary-foreground", "primary-hover"),
            ("accent", "background"),
            ("accent", "surface"),
            ("segmented-active-fg", "segmented-active-bg"),
            ("success", "background"),
            ("success", "surface"),
            ("success", "success-soft"),
            ("warning", "background"),
            ("warning", "surface"),
            ("warning", "warning-soft"),
            ("danger", "background"),
            ("danger", "surface"),
            ("danger", "danger-soft"),
        ];
        // Placeholders and non-text UI indicators must meet WCAG 2.1 AA UI contrast (3.0:1).
        const UI_PAIRS: &[(&str, &str)] = &[
            ("subtle-foreground", "background"),
            ("subtle-foreground", "surface"),
            ("ring", "background"),
            ("ring", "surface"),
            ("accent", "sidebar"),
            ("progress-bar", "progress-track"),
        ];

        for (dark, mode) in [(false, "light"), (true, "dark")] {
            let tokens = Tokens::parse(dark);
            let surface = parse_rgba(&tokens.resolve("surface"));
            let surface_rgb = (surface.0, surface.1, surface.2);

            let check = |pairs: &[(&str, &str)], min_ratio: f64| {
                for &(fg_name, bg_name) in pairs {
                    let bg_raw = parse_rgba(&tokens.resolve(bg_name));
                    let bg_rgb = composite(bg_raw, surface_rgb);
                    let fg_raw = parse_rgba(&tokens.resolve(fg_name));
                    let fg_rgb = composite(fg_raw, bg_rgb);
                    let ratio = contrast_ratio(fg_rgb, bg_rgb);
                    assert!(
                        ratio >= min_ratio,
                        "{mode}: --{fg_name} ({}) on --{bg_name} ({}) has contrast {ratio:.2}:1 (< {min_ratio:.1}:1)",
                        tokens.resolve(fg_name),
                        tokens.resolve(bg_name),
                    );
                }
            };

            check(TEXT_PAIRS, 4.5);
            check(UI_PAIRS, 3.0);
        }
    }
}
