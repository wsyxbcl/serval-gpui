# ROADMAP

This file is the operational task tracker for the `serval-gpui` project.

Rules:
- Keep exactly three sections: Agent Work, User Work, and Future Work.
- Only add or update items in Agent Work for tracking implementation progress.
- When Agent Work is fully complete, pick the next item from User Work and execute it.
- When User Work is exhausted, continue with Future Work.
- Keep this file current as implementation progresses.

---

## Agent Work

- [x] Resolve executable names and relative input paths consistently. Count per-species copies.
- [x] Keep Browse responsive, handle unusual dates and distinguish empty matches from no filters.
- [ ] Move large table previews and subset exports off the UI thread. Avoid redundant table checks.
- [ ] Cancel stale directory scans, aggregate capture paths and reuse unchanged redaction samples.

- [x] Keep extraction previews responsive on large tables and support unfiltered media and whole events.

- [x] Resolve relative Serval paths before switching to the job folder.
- [x] Expose paired media and XMP alignment and report the selected resource count.
- [x] Restore multi-rating selection in Browse and Extract and expose custom Serval filters.
- [x] Keep redaction samples stable and choose previews from the current input.

- [x] Prepare Waxbill 2.1.0-rc.7 for testing with Serval 0.8.3-rc.3.
  Finish pending in-place conversions with rc.6 before switching to the new recovery format.
- [ ] Review conversion, redaction and Caracal writeback UX before the 2.1.0 release.

- [x] Disable conversion inputs consistently during inspection and handle zero candidates.

- [x] Allow audio tails in low-rate AVI conversions and reserve extra decode checks for
  replacements that copy at least one stream.

- [x] Prepare Waxbill 2.1.0-rc.6 for joint testing with Serval 0.8.3-rc.3 on Windows, Linux and macOS.

- [x] Accept compact timezone offsets and verify frame-count drift in slow AVI recordings.
- [x] Keep per-file durability barriers specific to in-place replacement.
- [x] Report video discovery and codec inspection separately before confirmation.
- [x] Replace full media hashes with size and modification checks. Probe the published MP4
  on recovery. Test unreadable output, unavailable media, a blocked sidecar and cancellation.
- [ ] Plan a separate file and media repair tool. Accept conversion and observation failures
  or folder scans. Export recovered or isolated copies only. Keep original media intact and
  offer read-only guidance for damaged volumes.

- [x] Document performance and data integrity guidelines for large media batches in AGENTS.md.

- [x] Verify AVI header drift, continuous MOV timecode and whole-second creation times.
  Reuse the source directory index, retire stale pre-publication receipts under lock,
  accept folder drops and align cancellation and error announcements with the run bar.

- [x] Reuse bounded photo workers, drain edits before video export and suppress cancellation errors.

- [x] Share FFmpeg probes and add AVI/MOV conversion with verified in-place replacement, XMP migration and recovery.

- [x] Use the selected destination directly for custom output and show the resolved default path.

- [x] Speed up edited JPEG batches, tune H.264 thread use and optimise development image builds.

- [x] Select JPEG and MP4 paths from a CSV or Read tags output and filter by GPS coordinates.
  Checked the Linux handoff, both selection scopes and re-reading exported media with Serval.

- [x] Save named picture regions and improve small, edge-aligned mask and crop selection.
  Checked JPEG to MP4 preset reuse across launches, edge drags and both crop lines with the Linux GPUI driver.

- [x] Preview, clean and restore XMP backup batches through Serval in Maintenance tools.
  Checked the Linux UI with clean all, one batch, restore, stale inventories and a previous Serval build.

- [x] Keep full XMP initialization reports on by default and offer incremental creation with compatible Serval builds.
  Verified both modes and the older report-only command on Linux with the GPUI driver.

- [x] Set the Waxbill version to 2.1.0-rc.5 after the GPUI upgrade and deployment preview fixes. Packaging is deferred.

- [x] Harden batch naming, preview cancellation, JPEG metadata and MP4 export for 2.1.0-rc.3.
- [ ] Verify MP4 preview, export and cancellation on Windows with local FFmpeg tools.

- [x] Prepare Waxbill 2.1.0-rc.4 with path-only indexing, a single native Caracal confirmation, one Serval xmp set process and per-file receipts.
- [ ] Verify Edge local network permission and native approval/cancellation on Windows.
- [x] Expose a manual Windows release build that shares the Windows job with multi-platform releases.

- [x] Tools → Media redaction exports JPEG copies with capture-time selection, custom masks and bottom crop, and previews the chosen picture operation.
- [x] Qualify embedded JPEG and MP4 redaction on UVL7 samples, including scoped photo/video templates, draw and numeric controls, field policies, audio and cancellation.
- [x] Read coordinates on request in Observe. Media redaction uses one manually selected rule per batch, cached JPEG previews, and source-aware encoding.
- [x] Integrate the Caracal writeback handoff with native preview confirmation and capability detection.
- PR #1 review: align failed-row handling and manifest validation with Serval, retain the displayed task on failed refresh, preserve media folder selection and use interoperable Windows paths.

- [x] Terminal-friendly copied commands and whole-event extraction by species or ID.

- [x] Tools → 标注进度 scans a task folder incrementally, excludes unreadable sidecars and paired digiKam frame captures, shows a folder tree and opens its current selection in Caracal. Read tags also accepts path lists from CSV. See Design/spec/volunteer-progress.md.

### Completed
- [x] Created initial project specification and working plan.
- [x] Defined v1 direction: thin GUI wrapper over the existing `serval` CLI.
- [x] Decided to support both plain subprocess execution and PTY-backed interactive execution.
- [x] Identified GPUI as the GUI framework for the first implementation.
- [x] Established that Serval should remain unchanged for v1 unless refactoring is clearly needed.
- [x] Create the initial repository structure for `serval-gpui`.
- [x] Create a minimal runnable GPUI application.
- [x] Add a basic app layout with a command selection area and an output pane.
- [x] Define internal command metadata structures for Serval subcommands.
- [x] Implement command preview generation from structured UI input.
- [x] Implement subprocess execution for non-interactive commands.
- [x] Stream stdout and stderr into the output pane.
- [x] Implement file and directory picking.
- [x] Add initial UI support for `observe`.
- [x] Add PTY-backed execution support for interactive commands.
- [x] Verify that `serval capture ...` can prompt and accept user input inside the app after Run is clicked.
- [x] Add initial UI support for `capture`.
- [x] Add copy-command and copy-log actions.
- [x] Add open input dir / open output dir actions.
- [x] Add a setup interface so the user can configure the Serval binary path, and use it for launches when set.
- [x] Add initial UI support for `xmp` and its subfunctions
- [x] Add initial UI support for `extract`
- [x] Add initial UI support for `translate`
- [x] Add collapsible panels so configuration sections do not push the output panel offscreen.
- [x] Add corresponding help messages for each function.
- [x] Improve help UX: load full `serval ... --help` content and show it on Help hover
- [x] Extend hover help to option toggles/chips (observe/capture/xmp update/extract)
- [x] Render help as overlay instead of in-panel block to avoid hover layout shifts
- [x] Refine help interactions: command help via click toggle, option help via hover only
- [x] Move help text to manually configured local source (`src/help_texts.rs`) for future i18n
- [x] Add top-level Helper Mode toggle and gate all help overlays behind mode state
- [x] Add i18n foundation (`src/i18n.rs`) with key-based text lookup and language enum
- [x] Add language selector in Setup and wire core header/panel/action labels to i18n keys
- [x] Make help text source language-aware (`help_texts::text_for_key(language, key)`)
- [x] Localize additional labels/prompts/messages and command buttons using i18n keys
- [x] Add i18n language support and let the user configure it in Setup.
- [x] Add language support for simplified Chinese
- [x] Add a GitHub Actions workflow to build a Windows release binary and upload it as an artifact
- [x] Fix Windows PTY interactive prompt/input forwarding for `serval capture`
- [x] Rename the Cargo package to `maze-serval-gpui` for publishing
- [x] Fix `cargo publish --dry-run` by using a single `portable-pty` dependency source plus local patch override
- [x] Add basic Cargo publish metadata: description, repository, and Apache-2.0 license
- [x] Fix the Windows stack overflow triggered by browsing for the `capture` CSV path
- [x] Add cancellation support for running processes: probably a button that do something like ctrl-c to the terminal (or other better implement)
- [x] Implement run state management: idle, running, success, failed, cancelled.
- [x] Preserve carriage-return progress updates in the integrated output pane so PTY-rendered progress bars remain visible
- [x] Route `serval observe` through PTY so its progress bars can render in the GUI
- [x] Prototype a decoupled GUI-assist layer for `capture` that keeps raw PTY input authoritative
- [x] Use the GUI assist layer for other Serval commands that need interaction, such as `serval extract`.
- [x] Evaluate routing progress-heavy non-interactive Serval commands through PTY when needed so their progress bars can render in the GUI
- [x] Support clipboard and other inline shortcuts
- [x] Fix IME composition handling in custom text inputs so Chinese input works on Windows
- [x] Quote preview and copied command arguments so spaces and shell-sensitive values stay copy-pastable
- [x] Add cross-platform app icon assets/resources and attribution notice
- [x] Derive blank output dirs from the input location and show the auto-output hint in the UI
- [x] Rename the shipped binary and user-facing app identity to Waxbill
- [x] Build the Windows app as a GUI subsystem executable so it does not open an empty console window
- [x] Keep the UI usable on smaller devices with a page-level scrollbar and wrapped top-level control rows.
- [x] Show serval version at the top, and guide the user to Setup when the executable is only coming from PATH or not configured.
- [x] Refine the Active Binary status line so version/setup guidance stays on one line, and only prompt Setup when Serval is missing or its version cannot be read.
- [x] Adapt to Serval v0.6.7 by removing stale `observe` options and adding `serval xmp init --info` support.
- [x] Add a GUI assist layer for `serval xmp init --info`.
- [x] Improve interactive input contrast by making the text black.
- [x] Remove the command panel collapse toggle.
- [x] Add preset `from` and `to` options for `serval translate`: `tag`, `tagCN`, `mazeNameCN`, and `mazeScientificName`.
- [x] Show the Waxbill lockup image in the top-left header area.
- [x] Refine Chinese status copy so header messaging explicitly refers to Serval.
- [x] Give the Setup window a compact default size instead of opening it at the full app size.
- [x] Persist Setup preferences across launches using cross-platform config storage.
- [x] Add an About dialog in the header with centered version, source link, attribution, and copyright footer details.
- [x] Sync the built-in help text with the current Serval CLI, complete bilingual help coverage, and normalize the Chinese help/i18n formatting.
- [x] Refine Chinese command copy by separating extract-specific labels from XMP update labels, tightening extract filter wording, and replacing raw translate preset column names with user-facing labels.
- [x] Default first-launch language to Chinese and make the key Setup labels/actions bilingual in the Chinese UI.
- [x] Give the command help overlay its own scroll context so long help text does not scroll the whole page.
- [x] Investigate Windows startup/save UI stalls and move setup persistence plus Serval version detection off the UI thread.
- [x] Suppress transient Windows console flashes for background `serval` and `taskkill` subprocesses.
- [x] Embed the Waxbill lockup image into the binary so packaged Windows builds always show the header logo.
- [x] Add a GitHub Actions workflow to build macOS artifacts for both Intel and Apple Silicon.
- [x] Pin the macOS font-stack dependencies so the manual macOS workflow resolves a compatible `core-text` and `core-graphics` pair.
- [x] Update the macOS x86 workflow runner label to a currently supported Intel macOS image.
- [x] Keep the PTY output pane fixed-size with internal scrolling, and add a clear-log action.
- [x] Keep the interaction helper bounded with internal scrolling when prompts/options are long.
- [x] Fix nested output/helper scrolling so wheel events update the internal panes instead of the page.
- [x] Add visible scrollbar thumbs for the page and PTY output panes.
- [x] Add mouse drag/click support to the visible page, PTY output, and interaction helper scrollbars.
- [x] Stop showing the interaction helper for free-text prompts that already use the PTY input field.
- [x] Auto-scroll the page when a clickable interaction helper appears.
- [x] Clean up clippy warnings and dead code across the codebase (derived Defaults, dead program tuple in command builders, platform-gated pid fields).
- [x] Harden process/output handling: stop the output pump spinning when a worker thread dies, cap terminal scrollback and CSI cursor-down moves, bound the interaction-helper scan buffer, report PTY write failures, fix POSIX quoting of backslash/`!` args, and guard positional args starting with `-` behind `--`.
- [x] Make the output pane scale to long runs: per-line render cache with lazy per-frame rebuild instead of re-rendering the whole buffer on every PTY chunk, and sticky auto-scroll that stops following the tail while the user has scrolled up.
- [x] Refactor `RootView::render` to extract shared `chip`/`chip_base`/`input_row`/`browse_button`/`muted_label` helpers and centralize the chip color palette, cutting `main.rs` from ~5150 to ~4030 lines with no behavior change.
- [x] Add a CI workflow that runs `cargo test` and `cargo clippy -D warnings` on push/PR (no prior workflow verified the codebase before release).
- [x] Review the app against the current Serval (findings G1–G12 in the 2026-10-08 review) and start the redesign: `Design/` with specs, boards, tokens and the decision log (see `Design/spec/decisions.md` for what is confirmed).
- [x] Serval side: flags, `--progress json` events and exit codes from `Design/spec/serval-protocol.md` (Serval 0.8.0), plus `xmp write` and the hidden `xmp get`/`xmp set`.
- [x] Rebuild on `gpui-kit` 0.7 (rewrite; the old PTY wrapper is in git history): theme built from `Design/boards/tokens.css` at compile time, shell (title bar with Serval pill, grouped sidebar, screen anatomy), `--design-state` for board comparison, observe form, run bar.
- [x] Run Serval with `--progress json`: runner (events on stderr, other lines to the log), run bar states, results (banner, warnings, output files, log), stop (interrupt, then end after 3 s), Ctrl+Enter / Ctrl+.; launch options `<folder>`, `--serval`, `--run`.
- [x] Settings: choose the Serval program (W08), language, appearance (following the system by default), about; first-run card; `settings.conf` keeps its format and gains `appearance` and each form's last values (saved off the UI thread); shared output-location field with change and reset; Ctrl+,.
- [x] 独立捕获 (capture): the table is read first (row count, Camtrap DP detection); deployment level picked on a real sample path with Serval's detection preselected and the deployment count; interval (the timeline of a real busy day was removed after the 2026-10-12 test); measure-from, by, options; `--size` for tall screenshots; `waxbill <table.csv>` opens it.
- [x] 媒体提取 (extract), step 1: species chosen from the table with faceted counts and bars, rating, a live summary (files, records, size, deployments), kept folders on a real path with an example output path, organise options; Serval's filter built from the choice; a stable dated output folder so reruns continue; the conflicts dialog (exit 3) rerunning with `--on-existing`; the last screen and the extract choice are remembered.
- [ ] 媒体提取 step 2: deployments and date range through a subset table (data.md §3). Held 2026-10-13 for a later version.
- [x] XMP 初始化, 重命名, 路径对齐, XMP 导出, XMP 删除, 元数据同步 as one shared form described per screen (`screens/simple.rs`); XMP 删除 needs an explicit confirmation before Run.
- [x] 物种名替换: columns from the taglist's header; every species checked against the taglist before Run (missing, empty translation, repeated), as Serval checks it.
- [x] 元数据更新: preview of the changes per file (old → new, file count) with conflicting rows marked; rows with media paths (which `xmp update` skips) block Run with how to make an XMP table.
- [ ] Ask: should `serval xmp update` accept media paths and use their sidecars (as `xmp write`/`xmp set` do)?
- [x] Questions as fields and dialogs: path-level pickers (capture, extract), conflicts dialog (exit 3), identified species after observe (remembered per folder).
- [x] Browse and pick (W16, revised): a native grid, thumbnails and viewer were built and removed (no video in GPUI; Waxbill stays small). The screen now chooses by species and rating and hands off: a hard-linked review folder for Explorer (falling back to 媒体提取 when links cannot be made), Caracal in the browser (path copied), and 应用表格到文件.
- [x] 元数据更新 · 整表写入: `xmp write` with a background `--dry-run` preview (per field, lost values, created sidecars, problem files block Run).
- [x] W19 bridge for the hosted Caracal, v1 read-only (branch `w19-bridge`, `Design/spec/caracal-bridge.md`): a loopback server (token, Caracal origin only, files listed in the table only, Range for video), `source=` in the link, a switch in Settings. Edge shows the local-network prompt and then allows the request (tested 2026-10-13).
- [ ] (Users test it on 2.0.0.) W19 end to end with Caracal on Windows, once Caracal reads `source=` and is deployed to caracal.hinature.cn (served from 127.0.0.1 it never shows the prompt): Edge's prompt on the first `info`, then whether thumbnails fetched by background workers are allowed too, the NAS share, a video seek, the "N of M found" count from `missing`.
- [x] W20 Explorer search over embedded labels (experiment): works on Windows after 元数据同步 (`标记:`, `分级:` find the photos). Opt-in only, since it changes the original files.
- [x] Windows test 2026-10-12, fixes: paths can be dropped onto every path field; observe counts images, videos and XMP; the log scrolls; durations under a minute in seconds; no growing estimate after Stop; the run bar returns to Ready once the form changes; 整表写入 leaves time off by default; the capture timeline is removed.
- [x] Table check and repair (data.md §2): GBK, UTF-16 and tab-separated tables and times rewritten by Excel/WPS are found under every table field; "生成修复后的副本" writes `<name>.utf8.csv` and switches the field to it.
- [x] Pause, continue and cancel a run (暂停 / 继续 / 取消, with an option to delete the partial results on cancel).
- [x] 在 Caracal 中打开 (2026-10-13, level b): links name the mode and the table's full path (`#review|#species|#time&table=<path>`), no clipboard; browse, observe's tags table and xmp init's table. Caracal still has to read the fragment (in progress): `~/Downloads/caracal-waxbill-links-2026-10-13.md` for the Caracal side.
- [x] Progress says what it counts ("正在检查 · 37 / 126 个文件"), so 整表写入's check over every file no longer reads as 126 writes.
- [x] While a command runs: a spinner on its sidebar entry, its form read-only, and a question when the window is closed (停止并退出 / 继续运行).
- [x] Serval ends with Waxbill, also when Waxbill is killed or crashes: a Job Object on Windows (to be tested there), the parent-death signal on Linux (tested); macOS keeps finishing the run.
- [x] Ship Serval with Waxbill (W08 revised): `serval.exe` next to `waxbill.exe` in the archive is found without setup; a chosen program still wins while it works.
- [x] Release builds for Windows, Linux and macOS (Waxbill and Serval as separate downloads; no full zip in CI, decided 2026-10-19), as GitHub Releases.
- [ ] Update check and download from the project's own server (manifest, checksums, signature); Waxbill itself notify-only at first. Later.
- [x] 2026-10-14 review: the run log scrolls (the page takes the wheel only at the log's ends; a rendering test); Chinese in one font on Linux; sidebar in five groups (查看媒体, XMP 更新 renamed); a larger logo and the logo in 关于; paths not remembered across launches; capture event IDs on; rename/align start as a preview with 按此执行; next steps from 标签读取's tags table (独立捕获, 媒体提取, 查看媒体).
- [x] Help (帮助, F1): a panel per screen with the written texts (help/zh, drafts for review) and Serval's `--help` on request. English texts to follow.
- [x] 在 Caracal 中打开 for 独立捕获's `events_…` (by species, Serval 0.8.2+): `#species`, shown only when the table has `path`, `datetime` and `species`; per-individual and Camtrap DP results follow when Caracal supports them. Review-folder names aligned with Caracal (`<species>__<individuals>__<deployment>__<file>`, `_1`, `_2`). (2026-10-23)
- [x] Layout at 1366×768 (also with help open): fits, with the sidebar and page scrolling. Plain-language messages for the commonest Serval errors (missing file or folder, permission, file in use, disk full, missing column, bad times, bad deploymentID), Serval's own words beside them. (Copy diagnostics: not needed, 2026-10-16.)
- [x] Serval 0.8.1 (2026-10-19): transfer and sidecar fixes, and `observe` on a missing folder is an error. Binaries: run Serval's "Build Release Binaries" with v0.8.1.
- [ ] Draw the board for the hand-off screen.
- [x] One `release` workflow builds Windows, Linux (Ubuntu 22.04) and both macOS targets on a v* tag or by hand, and drafts a GitHub Release on a tag; it replaces windows-release and macos-build. First run: v2.0.0-beta.1, all four targets.
- [x] 2026-10-23: 查看媒体's choice (挑选, with 反选 and 清空) feeds both the review folder and Caracal (the chosen rows saved next to the table); why links cannot be made (exFAT/FAT32, network); 应用表格到文件 asks for its table; `waxbill.log`. Code review (Serval S01–S02, Waxbill G01–G11) fixed; wording passes 3 and 4 (标签读取, `<collection>`, 替换).

---

## User Work

- Release 2.0.0 (2026-10-23): code review and wording review done; merged into `master`, tagged `v2.0.0` (check and
  publish the drafted GitHub Release); Serval 0.8.2 built with "Build Release Binaries". Users test on 2.0.0
  (title bar, drag and drop, killing Waxbill mid-run ends Serval, the Caracal end-to-end list in the shared spec §9).
- Decide which subcommands beyond the initial set deserve first-class GUI forms.

---

## Future Work

- After 2.0.0: English help texts; 媒体提取 by deployment and date; gpui-kit 0.8 (Waxbill pins 0.7.1; a breaking upgrade of the toolkit), Polars 0.55 in Serval, and the
  routine lock-file updates in both, each with a full test pass.
- English help texts (help/en), once the Chinese ones are final.

- Add more polished forms for all Serval subcommands, e.g. pre-read CSV input to offer more advanced options in `translate` or pre-read species values in CSV for `extract`.
- Revisit adaptive sizing/scaling for very small windows after the core workflows settle.
- Add presets, recent inputs, and saved workflows.
- Add a visualization module utilizing Charton + WASM, by starting a serval in native rust to visualize csv
- Add richer output presentation for tables and generated paths.
- A sync preview for 元数据同步: what differs between the sidecar and the labels inside the media, before writing (needs a Serval dry-run with a per-field summary). Held 2026-10-13.
- A help illustration for 独立捕获: measuring from the previous record vs. from the previous independent one. Held.
- The rest of the table check (data.md §2): paths that moved to another computer or drive (find the new prefix from where the table sits, or from a chosen media folder; rewrite it in the repaired copy) and required columns missing or differently cased, named per command. Leading zeros lost by spreadsheets are not worth a warning. For a future version.
- CamtrapDP export (Serval). Held.
- xlsx input (W11). Held: CSV stays the format.
- Improve packaging and distribution for Linux, Windows, and macOS.
- Consider extracting reusable Serval command metadata from the CLI project if it materially improves maintainability.
