# Shell

States: [`boards/shell.html`](../boards/shell.html). Proposal [W05](decisions.md); sizes are tokens in
[`boards/tokens.css`](../boards/tokens.css).

## 1. Window

- One main window, default `--window-default-w` × `--window-default-h`, minimum `--window-min-w` ×
  `--window-min-h`. Size and position are restored on the next launch.
- Title bar (`--titlebar-h`): the brand mark and "Waxbill" on the left; on the right the Serval status pill and
  a contextual `? 帮助` button (shown whenever the active screen has help text, replacing the duplicate top-right
  settings icon). The pill is the only place Serval's state is shown outside Settings:
  ready (`Serval 0.8.0`, green dot), missing or unsupported (red); "update available" (amber) comes with the
  download server ([settings §1](settings.md#1-delivering-serval)). Clicking it opens Settings.
- No About window: version, licence and source link are at the bottom of Settings.

## 2. Sidebar

Three clean primary groups (no step numbers, no emojis) plus a collapsible **更多维护工具** drawer for low-frequency maintenance utilities; Settings stays pinned at the bottom:

| Group | Item | Serval command |
| --- | --- | --- |
| 数据准备 Data prep | XMP 初始化 Initialise XMP | `xmp init` |
| | 重命名 Rename | `rename` |
| | 路径对齐 Align paths | `align` |
| 标签与核查 Tagging & review | 标签读取 Read tags | `observe` |
| | 标注进度 Progress | `observe` (incremental) |
| | 查看媒体 View media | `xmp get`, `xmp set`, `xmp write` ([browse](browse.md)) |
| | XMP 更新 Update XMP | `xmp update`, `xmp write` |
| 统计与交付 Analysis & delivery | 独立捕获 Independent captures | `capture` |
| | 媒体提取 Extract media | `extract` |
| | 媒体脱敏 Media redaction | Local JPEG/MP4 metadata & picture redaction (Split Workspace) |
| 更多维护工具 (collapsible) | 媒体转码 Convert media | Local AVI and MOV to MP4 ([conversion](transcode.md)) |
| | 元数据同步 Sync metadata | `xmp sync` |
| | 物种名替换 Translate species | `translate` |
| | XMP 导出 Export XMP | `xmp copy` |
| | XMP 备份 XMP backups | `xmp backup` ([backup batches](run.md#backup-batches)) |
| | XMP 删除 Remove XMP | `xmp remove` |
| (bottom) | 设置 Settings | |

- The collapsible maintenance drawer expands automatically if one of its screens is active.
- Scrollbars (page, sidebar, log) appear wherever the content does not fit, in a softened coral
  (`--scrollbar-thumb`, the full bill on hover); areas that fit show none.
- Width `--sidebar-w`. The selected item has the `--sidebar-active` fill and an unclipped 3px `--accent` left bar.
- A running command shows a small spinner next to its item, so the user can look at other screens meanwhile.
  Only one command runs at a time; Run on another screen is disabled with "其他命令正在运行".

## 3. Screen anatomy & Layout archetypes

Waxbill uses two layout archetypes defined by `ui::PageLayout`:

1. **`CenteredForm` (all command forms, Progress, Browse, Settings)**:
   - Single-column content centered via `ui::centered_stage` (`max-w: --content-max-w`, `920px`) with no redundant right-side summary panel.
   - Lightweight F2 hairline top-bordered sections (`ui::section`) without step numbers.
   - Sticky bottom Run Bar (`--runbar-h`) whose inner content aligns to the same `--content-max-w` (`920px`) center axis.
2. **`SplitWorkspace` (Media Redaction only — screens with a live visual canvas)**:
   - Left scrollable control rail (`--split-panel-w`, `380px`) + right elastic live preview & draw canvas (`--preview-canvas`).
   - Picture controls and named regions stay in the scrollable rail. Drawing instructions and
     selection values stay outside the frame. See [picture regions](redaction.md).
   - Full-width unified bottom Run Bar (`导出媒体副本` as the sole primary button, `FFmpeg 目录…` as secondary).

Rules:

- **Strictly one primary button per screen**, always in the bottom run bar. Multi-select toggles use `ui::chip`; exclusive short sets use `ui::segmented`; nothing else uses `--primary` fill.
- Inline keyboard shortcut badges inside primary buttons use translucent `ui::shortcut_kbd` instead of solid white outlines.
- Controls say what they are: radio buttons for exclusive choices, checkboxes for independent flags, a
  segmented control for short exclusive sets (≤ 4 options), a text field with a unit for numbers.
- Paths: a field plus "选择…"; folders can be dropped onto the field. A path that does not exist or has the
  wrong type is marked at once (`.input.invalid` and a one-line reason), not at Run.
- Under an input folder or CSV, one quiet line confirms what Waxbill found (e.g. "找到 12,480 张图片、1,302
  个视频", "14,106 行"), read without running Serval.
- Each form keeps everything while Waxbill runs. Across launches it remembers its options (checkboxes, choices,
  intervals) but not paths: data moves, a stale path only gives errors at start, and an empty field shows the
  drop hint. The one exception is 物种名替换's taglist, a reference file that rarely moves. Previews and
  confirmations are not remembered either (2026-10-14).

## 4. Keyboard

- Shortcuts follow the platform: Ctrl on Windows and Linux, ⌘ on macOS, and are shown that way in buttons and
  hints ("运行 Ctrl+Enter" / "运行 ⌘⏎"). Boards show the Windows form, the most common among users.
- Ctrl+Enter runs; Ctrl+. stops a running command. The button and the shortcut do the same thing.
- Ctrl+1…Ctrl+9 select the first nine sidebar items; Ctrl+, opens Settings.
- Tab order follows the form top to bottom, then the run bar.

## 5. Not in the shell

- No embedded terminal. The run log is plain text (see [run §4](run.md#4-log)); Serval's questions are fields or
  a dialog ([questions](questions.md)).
- No help mode toggle: help is a link per screen and a one-line description under fields that need one.
- 帮助 (or F1) opens a panel on the right with the screen's text (`help/zh/<screen>.md`: one line on what it does,
  输入, 输出, 注意) and, on request, Serval's own `--help` for the command. English shows the Chinese text with a
  note until English texts exist. (2026-10-16)

Read tags exposes an optional GPS checkbox when the selected Serval advertises `observe --gps`. It starts unchecked and applies to either media or sidecars, including CSV input lists.
