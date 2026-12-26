# Picture regions

[Media redaction board](../boards/redaction.html) · [Split workspace](shell.md)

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
