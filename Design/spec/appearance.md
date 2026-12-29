# Appearance

Tokens: [`boards/tokens.css`](../boards/tokens.css). Proposal [W09](decisions.md); framework [W01](decisions.md).

## 1. Palette

- **Neutral Zinc + Deep Charcoal + Waxbill Red** (unified with the app icon): pure white canvas and surfaces
  (`--background: #ffffff`, `--surface: #ffffff`), cool neutral sidebar (`--sidebar: #f5f5f6`), deep charcoal
  for text and primary actions (`--foreground`, `--primary: #18181b`), and the waxbill's eye-mask red
  (`--brand-bill` / `--accent: #c65050`) as the sole brand accent (selected sidebar indicator, active segmented
  controls, checkboxes, progress bar, focus ring, and scrollbars).
- Status colours are separate from the accent: `--success`, `--warning`, `--danger`, each paired with a soft
  fill for banners. The token foreground/background pairs listed in `src/theme.rs` are verified against
  WCAG 2.1 AA contrast thresholds.
- Dark appearance: neutral charcoal (`--background: #161618`, `--surface: #1c1c1f`, `--sidebar: #111113`) with
  light ink primary (`--primary: #f4f4f5`) and lifted coral accent (`--accent: #e26a6a`). Appearance follows
  the system unless set in Settings.

## 2. Type

- System UI faces with Chinese fallbacks (`--font-ui`); monospace for paths in pickers, the command line and the
  log (`--font-mono`).
- Sizes: `--text-xl` screen titles, `--text-lg` dialog titles, `--text-md` body and controls, `--text-sm` help
  lines and dense lists, `--text-xs` the command line and captions.

## 3. Copy

- Chinese is the default language; English is complete. Labels name the task in the user's words (标签读取, not
  observe); the Serval command name appears in the command line and the help.
- Sentences say what happened and what to do next. Numbers use thousands separators. No status codes or raw
  errors as the only text.
- Buttons are verbs (运行, 停止, 继续运行, 打开文件夹); a button and its shortcut do the same thing.

## 4. Implementation (Layered Design System)

- Three-layer architecture to keep future global changes localized:
  1. **Design Tokens** (`Design/boards/tokens.css`, parsed via `src/theme.rs` with unit tests enforcing light/dark parity).
  2. **UI Primitives** (`src/ui.rs`): `PageLayout`, `centered_stage`, `section` (F2 hairline section), `segmented`
     (recessed equal-width selector), `chip` (multi-select filter toggle), `shortcut_kbd`, `path_display`,
     `progress_bar`, `external_link_button`.
  3. **Screens** (`src/screens/`, `src/progress.rs`, `src/redaction_screen.rs`): compose primitives rather than
     hand-styling colors, spacing, or button variants.
- Built on `gpui-kit` 1.1 (official standalone `gpui` 0.3.0).
