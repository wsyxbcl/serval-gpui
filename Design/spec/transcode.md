# Video conversion

[Maintenance tool](../boards/transcode.html) · [Shell](shell.md)

Use a centered form with the standard path fields, segmented control and bottom run bar.
Choose an AVI/MOV tree. Export to a separate folder by default, preserving the tree under
the exact chosen root. Replace in place is explicit and hides the destination picker.
Inspect on a background thread before starting. Show eligible counts, remux versus video
encoding, byte totals, available space and conflicts. Changing folders, mode or FFmpeg
invalidates the plan. Require the review checkbox before enabling the explicit replacement button.
Never remember consent. Explain that quality and private metadata can be lost.

- Convert one video at a time. Reuse FFmpeg discovery and cancellation with Redaction.
  Copy compatible H.264 streams and AAC, encode other supported video as H.264 and
  audio as AAC. Preserve silence, channel count, source mtime and known creation times.
  Do not invent a camera time from mtime. Reject ambiguous streams, rotations and times.
- Skip colliding destinations as groups, including existing MP4s and orphan sidecars.
  Copy .xmp or .XMP. In replacement mode also migrate timestamped Serval backups.
  Keep the original group until the staged MP4 passes stream and full decode checks
  and the entire new group is verified. Never clobber an existing file.
- Persist the current replacement in local settings storage before publishing. On
  interruption require a new review and confirmation. Check source and output identities
  before resuming cleanup. Preserve conflicts for manual review. Cancel stops scheduling
  and lets a started cleanup finish. Completed replacements cannot be undone.
- Show progress, actual byte change and per-file failures. Offer a local CSV record
  with both paths. Remind users to read tags again after conversions.
