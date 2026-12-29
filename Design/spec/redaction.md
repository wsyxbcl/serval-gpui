# Media redaction

[Media redaction board](../boards/redaction.html) · [Split workspace](shell.md)

## Media selection

- Offer files, a folder or a CSV list. A completed Read tags run on original media can open
  its tags table here. Keep XMP runs separate. Reuse Read tags with GPS enabled for new scans.
- Read a UTF-8 CSV with a path column in the background. Resolve relative paths beside the CSV.
  Count distinct JPEG and MP4 paths. Show skipped failed and unsupported rows. Never expand a
  directory supplied by a list. Check actual availability during export, as for individually picked files.
- Default to all supported paths. Offer an explicit filter for valid latitude and longitude pairs.
  A single zero is valid. Ignore 0,0, invalid ranges and non-finite values. Any successful row
  with a usable pair qualifies that path. This filter cannot detect coordinates printed on an image.
  If columns are missing, explain how to produce them. Never silently broaden a GPS-only selection.
- Automatically preview a supported file from the selected files, folder or filtered list.
  Keep the current sample if still eligible. Resolve aliases on explicit selection while
  respecting batch boundaries and excluded symlinks. Reuse a completed preview when the same
  unmodified sample remains selected under the same rules. Next sample advances within the selection and wraps.
  Allow picking a specific sample within the selection, or a standalone example before choosing inputs.
  Cancelling the picker and changing metadata or output leave the picture intact. Refresh the same
  sample after a picture edit. Discover files off the UI thread and stop at the first match.
  Disable export while reading, after a list error
  and for an empty selection. Reuse the existing output naming and collision handling.

## Picture regions

- Keep the existing metadata policy and one picture rule for a batch. Users decide which preset
  to use with each camera or file type. Use local named presets for a crop or an opaque mask.
  Store only names and display-relative percentages in Waxbill settings. Leave metadata, sample,
  file selection and output folder alone. Never apply a saved region automatically on launch.
- Use the standard 34px fields and outline buttons. A matching name changes Save to Update.
  Applying a preset fills in the name and numeric fields and refreshes the sample. Confirm removal
  inline. Removing a preset leaves the current picture rule intact.
- In draw mode show the full oriented frame. Keep hints outside the image so corner watermarks stay
  visible. Use a crosshair and a light outline over the dark fill. Drag a rectangle in either direction. Clip a release outside the preview to its edge.
  Snap only the outward edges of a mask within three logical pixels of the frame boundary.
  A click without a rectangle leaves the previous rule unchanged.
- Crop top and bottom independently. A new boundary keeps the opposite boundary. Reject crossing
  lines. Apply the same coordinates to the numeric fields and preview. Percentages are editable
  to 0.01%. Block export and preset saving while drawing or while numeric changes are pending.
- Use the existing JPEG and MP4 geometry for final pixel alignment. Always let users inspect
  the result on a sample. Export remains the sole primary action in the bottom bar.

## Export performance

- Assign destination names before starting workers. Reuse up to four JPEG workers and publish completed photos as they finish.
  Keep metadata-only JPEG scans intact. Wait for all photo edits before starting FFmpeg.
- Estimate JPEG size from small strips of the edited image. Prefer quality 85, 75 or 65
  when the estimate fits within 5% of the original size. Recheck the actual encoded size.
  Allow up to 10% growth before retrying at a lower quality, stopping at 55. Size is a
  target, not a guarantee. Never recompress a previous attempt.
- Count completed files, including failures and skips. Cancel stops scheduling new work
  and discards unpublished copies. Existing destination files stay untouched.
- These copies can be regenerated. Stage each one in its destination directory
  and publish without overwriting. Do not force a disk sync per file.
