# Appearance

Tokens: [`boards/tokens.css`](../boards/tokens.css). Proposal [W09](decisions.md); framework [W01](decisions.md).

## 1. Palette

- **P3 Warm Paper + Deep Charcoal + Coral Bill** (unified with the app icon): warm paper canvas
  (`--background: #f8f7f4`), soft warm sidebar (`--sidebar: #f1efe9`), clean white surfaces (`--surface`),
  neutral deep charcoal for text and primary actions (`--foreground`, `--primary: #1e2022`), and the
  waxbill's coral-red bill (`--accent: #e05250`) as the sole brand accent (selected sidebar indicator, active
  chips, scrollbars, and subtle highlights). Unrelated teal hues are retired.
- Status colours are separate from the accent: `--success`, `--warning`, `--danger`, each with a soft fill for
  banners. Red means a problem, never decoration.
- Dark appearance: warm graphite (`--background: #171716`, `--surface: #222220`) with light ink primary
  (`--primary: #efeee9`) and softened coral accent (`--accent: #f0716f`). Appearance follows the system
  unless set in Settings.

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
- `gpui-kit` 0.7 is currently pinned with `=`; migration to `gpui 0.3.0` / `gpui-kit 1.0.0` is tracked separately
  from visual system iterations.
