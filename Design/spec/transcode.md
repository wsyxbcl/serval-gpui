# Video conversion

[Maintenance tool](../boards/transcode.html) · [Shell](shell.md)

Use a centered form with the standard path fields, segmented control and bottom run bar.
Pick or drop a single folder on either path field. A new selection clears the plan and consent.
Choose an AVI/MOV tree. Export to a separate folder by default, preserving the tree under
the exact chosen root. Replace in place is explicit and hides the destination picker.
Inspect on a background thread before starting. Discover paths first and show candidate
count, video bytes, available space and skipped paths. Count only files awaiting codec
inspection as candidates. Show determinate progress only for a nonempty set of candidates.
During inspection and conversion disable both folder pickers, drops, mode selection
and FFmpeg settings. Keep Cancel available, including in the inspection preview.
Keep the plan and consent checkbox hidden until inspection finishes. Cancellation drops
the incomplete plan. Show final eligible counts, remux versus video encoding, byte totals,
available space and conflicts. Changing folders, mode or FFmpeg
invalidates the plan. Require the review checkbox before enabling the explicit replacement button.
Never remember consent. Explain that quality and private metadata can be lost.

- Convert one video at a time. Reuse FFmpeg discovery and cancellation with Redaction.
  Copy compatible H.264 streams and AAC, encode other supported video as H.264 and
  audio as AAC. Preserve silence, channel count, source mtime and known creation times.
  Accept explicit offsets such as +0800 and +08:00 as equivalent.
  Match MP4 creation times at whole-second precision. Preserve literal unzoned
  clock values without applying the host timezone. Preserve and check a single
  continuous tmcd track. Check output frames against the FFmpeg count, allowing
  up to two frames of AVI header error after checking the RIFF length. A duration
  difference above 250 ms requires matching nominal and average rates and both
  durations must agree with their respective frame counts at that rate within 10 ms
  for silent video or 60 ms for video with an audio track.
  Do not invent a camera time from mtime. Reject ambiguous streams, rotations and times.
- Skip colliding destinations as groups, including existing MP4s and orphan sidecars.
  Copy .xmp or .XMP. In replacement mode also migrate timestamped Serval backups.
  Force the staged video and sidecars to disk only for replacement. Separate exports
  keep originals and use the same no-overwrite publication without per-file sync.
  Check every output with ffprobe. When replacing, also decode the staged MP4
  in full if any stream was copied. Fully re-encoded files already passed FFmpeg
  with error handling enabled. Verify the new group before deleting originals.
  Never clobber an existing file.
- Persist the current replacement in local settings storage before publishing. On
  interruption require a new review and confirmation. Compare sizes and modification
  times against the receipt. On recovery also probe the published MP4 before moving
  sidecars or removing originals. These checks avoid full media hashes and can miss
  readable substitutions with identical sizes and timestamps. A receipt with no
  published MP4 and intact originals
  is discarded under lock on the next confirmed run. Preserve conflicts for manual review. Cancel stops scheduling
  and lets a started cleanup finish. Completed replacements cannot be undone.
- Report cancellation as idle. Use danger for errors and pending recovery, and warning for partial results.
- Show progress, actual byte change and per-file failures. Offer a local CSV record
  with both paths. Remind users to read tags again after conversions.
