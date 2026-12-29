# Working from the user's data

States: [`boards/data.html`](../boards/data.html). Decision [W12](decisions.md).

This is what makes Waxbill more than a form for the command line: it reads the user's input before the run,
builds choices from the real values, checks for problems, and shows what the run will do. Serval stays the only
thing that writes data; Waxbill only reads (and writes repaired copies on request).

## 1. Reading inputs

- CSV inputs (extract, capture, translate, xmp update, xmp sync --csv) are read when chosen, in the background,
  with the `csv` and `encoding_rs` crates (no Polars, to keep Waxbill small). Budget: 100,000 rows in under a
  second on a local disk; larger files show "正在读取…" with a count.
- Read tags accepts a folder or a CSV list through the same path field. The two pickers accept folders and files respectively. For CSV inputs, count rows and distinct paths in the background. Resolve relative entries against the CSV’s parent. Require a `path` column and support for `observe --files-from` in the selected Serval before enabling Run. Show the exact command with `--files-from <CSV>` and omit the positional folder.
- Folder inputs (observe, align, xmp init/sync/copy/remove, rename) are walked with the same ignore rules as
  Serval, counting images, videos and XMP files ("找到 12,480 张图片、1,302 个视频 · 92% 有 XMP"). On a NAS this
  can take a while; the count updates as it goes and never blocks the form.
- Align defaults to media only. Images, videos and XMP each select just that type. Media + XMP
  uses `-t all`, pairs sidecars with media and includes orphan sidecars. Show counts for the
  selected types and keep the preview enabled by default.
- A changed file on disk (modified time) is read again when the screen is shown.

## 2. Table check and repair

Every CSV is checked when chosen. Problems that would make Serval fail block Run, with the reason; others are
warnings. One action, "生成修复后的副本", writes `<name>.utf8.csv` next to the original (never overwriting it)
and points the field at the copy.

Built (2026-10-12, `src/repair.rs`): encoding (GBK, UTF-16, tab-separated) and the time columns `datetime`,
`datetime_original`, `xmp_update_datetime`, under every table field (capture, extract, browse, update,
translate). The check is a warning with the repair button; an unreadable table already blocks Run. The other
rows are not built yet.

| Problem (seen in real files) | Detection | Repair |
| --- | --- | --- |
| Encoding is not UTF-8 (Excel's "CSV" on Chinese Windows saves GBK; "Unicode text" is UTF-16) | BOM; strict UTF-8 decode; else GB18030 decode succeeds | Re-encode to UTF-8 with BOM (Serval reads it; Excel opens it correctly) |
| Times reformatted by Excel/WPS (`2023/10/5 06:09`, `2023-10-5 06:09`) | Only where Serval is strict: 整表写入 with 时间 (`xmp write` takes year-month-day with `-`, a space or `T`, and seconds; padding optional). Elsewhere Serval reads times with Polars, which takes every Excel/WPS form tested (2026-10-15: slashes, no seconds, no padding, day first, a mixed column), so nothing is checked. | Rewrite to `yyyy-MM-dd HH:mm:ss` only where nothing is lost (`2023/1/5 06:11:00`). Times without seconds are reported with how to fix them in the spreadsheet, never filled with `00` (the seconds are lost data); times not in year-month-day order (day first) are reported, never guessed |
| Required column missing or renamed | per command (e.g. capture: `path`, `datetime`/`datetime_original`, `species`; update: `path`, `xmp_update`, the tag column) | none; the banner names the column |
| IDs that look like numbers (`1` where `001` was likely) | `individual`/ID columns all digits with differing widths, or all short | warning only; leading zeros cannot be restored |
| Paths that do not exist (data moved to another drive or computer, e.g. `G:\…` → `/mnt/nas/…`) | the first 200 paths checked; most missing but a common prefix replacement makes them exist | "替换路径前缀" with the detected old and new prefix, then the repaired copy |
| `.xlsx` chosen instead of CSV | file type | none yet: "请另存为 CSV"; xlsx support comes with Serval 0.9 (W11) |

## 3. Choosing from real values

- **Extract** offers species and independent ratings 1–5. Empty ratings allow every score
  including unrated files. Match any selected species and any selected rating. Use numeric
  ranges so decimal spellings such as `3.0` match. Browse passes its exact selections through.
  Advanced mode sends one expression to Serval as `-f advanced -v <expression>`. Hide the
  ordinary filters and local match estimates while Serval owns expression evaluation.
  An explicit Extract all checkbox sends `-f path -v ALL_VALUES` for media, including untagged
  files. In either whole-event mode it sends `--unit event -f event -v ALL_VALUES` for all
  numbered events. Hide ordinary filters while checked. Never infer this choice from empty
  filters or carry it to a new table. Failed reads remain excluded.
  Compute dates and deployment counts once when loading the table. Compute matches in the
  background. Allow running once counts are ready and cancel obsolete size estimates.
  Long lists only render visible rows. Reset the search when switching tables or search domains.
  Resolve relative input paths from the CSV folder for both sizing and execution. Changing the
  output destination must not change which media are copied. For relative paths, tell users to run
  the copied command from the CSV directory. Count one copy per path and
  sanitised species folder when grouping by species. Include each copy in the size estimate.
- Keep preview work and filesystem probes out of render and plan. Check CSV encoding and delimiters
  without collecting all rows. Capture counts paths per parent with row weights. Cancel outdated
  folder scans on input changes and before launching Serval.
- For XMP Update, compute the preview once per table and field on a worker. Whole-table writes
  require a successful Serval dry run for the current settings. Translate retains species counts
  instead of the source rows. Do not enable Run while a preview is pending.
- **Capture** lists deployments and their row counts from deploymentID or the selected directory level.
  Skipped rows and repeated folder names are called out before running (questions.md §2).
- **Translate**: from/to are chosen from the taglist's header; before the run, the species in the table that the
  taglist cannot translate are listed (missing vs. present with an empty translation) and block Run.
- **XMP update**: a preview groups the `xmp_update` rows per change (old → new, file count), marks conflicting
  rows with their row numbers and blocks Run until they are fixed.

## 4. Showing what the run will do

- Before Run: the number of files and records, the total size and the free space on the output disk (extract,
  align); an example output path for the chosen options; for align, the dry-run plan as a table (from → to).
- Samples: up to six thumbnails of matching media (extract), decoded and scaled in the background, cached;
  clicking one opens a simple viewer (image, file name, tags from the table). Videos show their first frame only
  if a decoder is available, otherwise a video tile.
- Sizes are summed in the background from file metadata; on a NAS this shows "正在计算大小…" until done.

## 5. Further GUI features (for discussion)

Ranked by value for the work Serval supports, cheapest first:

1. **Next steps**: after a run, the result offers the natural next command with the output prefilled (observe →
   extract / capture / XMP update; init → open the table in Caracal; capture → open counts).
2. **Result tables**: a sortable, filterable table view of any produced CSV, with column statistics; species stats
   and capture counts as simple charts (gpui-component `chart`).
3. **Quick look**: now part of [browse](browse.md) (grid, viewer, rating and species edits).
4. **Correction loop**: largely covered by [browse](browse.md) (species and rating edited per image and written in
   the background). A table editor for the `xmp_update` columns remains an option for bulk corrections.
5. **Project memory**: Waxbill remembers per data folder the last inputs, the identified species, the deployment
   level and the taglist, so a returning user starts where they left off.

Extract accepts capture event tables. Choose whole events by species or ID. Rows with an empty event ID are skipped. The preview counts one copy per media path within each selected event. The output contains an event_<id> folder per event.
