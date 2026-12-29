# Run

States: [`boards/run-states.html`](../boards/run-states.html). Proposal [W06](decisions.md); output location
decided in [W02](decisions.md).

## 1. Run bar

The run bar always answers one of: what will happen, what is happening, what happened.

| State | Dot | Status line | Button |
| --- | --- | --- | --- |
| Not ready | grey | "还不能运行 · <the first missing thing>" | 运行, disabled |
| Ready | grey | "就绪 · <what will be processed>" (e.g. "将读取 13,782 个文件") | 运行 Ctrl+Enter |
| Running | teal | "<phase> · done / total · 剩余约 m:ss" and a progress bar | 暂停 Ctrl+. ("正在暂停…" until Serval has stopped) |
| Needs a decision | amber | "需要你的选择 · 还没有写入任何文件" | 运行, disabled while the dialog is open |
| Finished | green | "完成 · <one line>" | 再次运行 |
| Finished with warnings | amber | "完成，有 N 条警告" | 再次运行 |
| Failed | red | "失败 · <how far it got>" | 重新运行 |
| Paused | grey | "已暂停 · done / total" | 继续 Ctrl+Enter, and 取消 beside it |

- The terminal command (with task options and any conflict decision) is shown under the status line before, during and after
  the run, and "复制命令" copies it, quoted so that a shell gets the same arguments (single quotes on Linux and
  macOS; on Windows double quotes unless an argument holds what cmd or PowerShell would expand, then PowerShell's
  single quotes). During a failure the secondary action is "复制日志".
- The remaining-time estimate appears only after 5 seconds of a phase with a known total.
- Commands that change files in place (重命名, 路径对齐) start as a preview (`--dryrun`, on by default and not
  remembered). A finished preview opens its log, which holds Serval's plan, and the bar says "预览完成" with
  **按此执行**, which runs the same command without `--dryrun`. Continuing it after a pause, running it again after
  a failure, or answering a conflict repeats what ran (for real, with earlier answers), not the form's preview.
- While running, the form is read-only (dimmed; its inputs disabled, so the keyboard cannot change it either), the screen's sidebar entry shows a spinner, and other screens
  can be visited (their Run is disabled: "其他命令正在运行"). Leaving the screen does not warn: nothing
  stops; only closing the window asks.
- Once the form says a different command from the last run's, the bar is about the form again (就绪); the last
  run's results stay on the screen until the next run.

## 2. Progress

- From `--progress json` events ([protocol §4](serval-protocol.md#4-progress-and-result-events)). Phase names
  are shown in words: scan 扫描, read 读取, plan 检查目标, copy 正在复制, move 正在移动, write 正在写入,
  analyse 正在分析.
- A phase without a total shows an indeterminate bar and the count so far.

## 3. Results

After a run, a result area appears at the top of the screen, above the form (the form stays editable for the
next run):

- A banner with the outcome as a sentence: what was done, how many, how long. Green (`--success-soft`) for
  finished, amber for warnings, red for failed, neutral (`--info-soft`) for paused.
- Failed and paused banners say the next step in plain words: "请选择其他输出位置后重新运行；已复制的 412 个
  文件会被识别并跳过。" Never a status code or a raw error as the only text; the raw error is in the log.
- Paused always says the run can be continued: Serval's writes are complete-or-absent (temp files and rename),
  and a rerun skips finished work.
- Warnings: the count in the banner title, the list (path, reason) below it, at most 200 rows with "另外 N 条".
- When a run ends on the screen in view, the page scrolls to the top, where its results are; switching screens
  also starts each screen at its top. (2026-10-23)
- 打开输出文件夹 opens the command destination or, when inferred, the folder containing the results.
  Keep it available after a successful XMP export even when Serval only reports counts.
- Files: one row per `output` event — name, size or row count, "预览" (CSV: a table view), "打开". A folder row
  opens the folder.
- Extra notices that need an action get their own banner with that action, e.g. unresolved identified species:
  "设置物种并重新运行" ([questions §4](questions.md#4-identified-species)).

The result area is kept until the next run of that screen starts, and is not restored after relaunch.

## 4. Log

- "运行日志" below the results, collapsed when the run succeeded, expanded when it failed.
- Plain text, monospace, warnings and errors coloured; it contains Serval's ordinary output (not the JSON events)
  and the command line at the top. "复制日志" copies it.

## 5. Output location

- Default: a sibling of the input named `<input>_serval_output/<serval_command>/` — e.g. input folder
  `/data/2024_spring` → `/data/2024_spring_serval_output/serval_observe/`; input CSV
  `/data/2024_spring_serval_output/serval_observe/tags.csv` → stays in `/data/2024_spring_serval_output/` (a CSV
  already inside a `*_serval_output` folder keeps that root).
- The output field shows the same destination as the command’s `-o` or XMP copy’s positional destination. With 默认, extract adds
  a dated filter folder under `serval_extract`. 更改… selects the **final folder** for this form.
  Write directly there without adding command or date folders. 恢复默认 restores the generated path.
  Keep explicit source hierarchy, event and species grouping inside either destination.
- Start Serval in the closest existing directory at or above the default root or custom folder.
  This keeps run logs away from the application directory.
- XMP 初始化 uses the standard options checkbox 生成完整信息表, checked by default. See
  [xmp-init](../boards/questions.html#xmp-init). Remember the choice with the other form options.
  Checked, show the output card and pass `--info -o <destination>` for a whole-folder time and GPS report.
  Unchecked, hide the card, ignore any custom output location and pass neither flag. Only missing
  sidecars are created. The run summary still reports created, existing and failed counts.
- Detect `--info` in `xmp init --help`. Older supported versions write the report unconditionally.
  Keep the checkbox checked and disabled for them, explain why and use the original `-o` command.
  Preserve the user's preference when switching programs.
- `rename`, `xmp update`, `xmp sync` and `xmp remove` write only next to the data, and their run log
  goes to the output root.

## 6. Pausing and cancelling

- 暂停 sends an interrupt and, if Serval has not exited after 3 seconds, ends it. The banner then shows
  "已暂停"; nothing needs cleaning up. 继续 runs the same command again, which skips finished work.
- 取消 goes back to 就绪 and keeps what was written. When the run created its output folder and only copies into
  it (extract; align without moving), 取消 first asks, with "同时删除这次运行新建的文件夹" unticked. Only the
  run's own `-o` folder is deleted, and only if it did not exist before the run started (checked before Serval
  starts); folders above it that the run created go only if they are empty, so another command's results
  written there in the meantime stay. While the question is open nothing starts or stops, and the deletion
  removes only the run it was asked about.
- Closing the window while a command runs asks "停止并退出 / 继续运行".

## Backup batches

Open **更多维护工具 → XMP 备份** ([board](../boards/backups.html)). Use the centered command form
and shared 34px controls. Selecting a folder requests a read-only inventory from Serval in the
background. A compact switch chooses cleanup or restore. Radio rows show the local write time,
a distinguishing suffix and the number of backups. Older backups are grouped by timestamp.

Cleanup initially selects all batches. Restore requires choosing one batch. Keep the affected
count and the consequence beside a fresh confirmation checkbox. Only the bottom Run button
executes changes. Changing the folder, program, operation or batch clears confirmation.
Refresh the inventory after a run, including interruption and partial failure. Never persist
a confirmation or a batch selection across launches.
