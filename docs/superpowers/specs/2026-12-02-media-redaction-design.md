# Media redaction in Waxbill

## Scope

Add a Tools module that exports local sharing copies of camera-trap media. Qualify the first release against the maintainer's original JPEG and MP4 samples and any associated digiKam XMP sidecars. Record the actual codecs, orientation, metadata and watermark layouts observed before choosing decoding and encoding profiles. Expand coverage in batches. Custom watermark composition is a later operation on the finished frame.

## Export controls

Users independently enable metadata and picture changes. Offer both “keep selected fields” and “remove selected fields”. The suggested sharing preset retains available capture time, species, individual and rating. Use Serval's sample-backed interpretation for known camera-specific fields and annotation relationships. Apply the field policy to embedded metadata and sidecars. The keep policy writes fresh metadata from selected values. The remove policy lists the known fields it can remove and discloses retained unknown blocks. Handle old thumbnails and previews even when only the picture changes. Omit them or regenerate them from the final image. Show which fields can survive a given output format before running. Never silently claim success after losing selected annotations.

Offer top or bottom cropping and local opaque or mosaic masks. Inspect photos and several representative video frames in display orientation. Store geometry relative to the displayed image, normalize for orientation and convert to valid output pixel bounds in one place shared by preview and export. Round mask edges outward. Offer separate templates by layout and media type, plus a global proportional crop with a preview for each group. Users can override group assignments when two cameras produce the same dimensions. Picture operations apply throughout a video.

Spatial annotations are outside the initial sample-qualified field set. If a picture edit encounters a recognized region annotation that the export would retain, surface it in the preview and skip the item until the user chooses to omit the region. This avoids attaching stale coordinates to a cropped image.

## Execution and distribution

Waxbill owns the settings, templates and job UI. Use bounded Rust workers for JPEGs and external ffprobe and ffmpeg processes for MP4s. A metadata-only JPEG path should preserve compressed image data. For video, inspect streams, rotation, cover art, chapters and metadata. Explicitly select permitted streams and tags. Qualify stream copying against the sample before enabling it in a sharing preset. Preserve duration and synchronization across picture edits. Finalize audio and codec defaults against the sample and show the chosen output profile in the preview.

Resolve working tools in the same order as Serval: user-selected installation, executables beside Waxbill, then PATH. Discover both programs and report their paths and capabilities. A portable archive may distribute a tested pair with executable permissions and the notices for that build. JPEG processing works independently of video tool availability. External processes reuse Waxbill's cancellation and progress UI. Linking FFmpeg libraries would add platform build dependencies. On-demand download would add a network requirement for portable use.

Write new copies to a separate destination. Show the resulting names and folders since paths can disclose sites. Stage each media file and its optional sidecar before reporting success. Handle collisions without overwriting source or previously exported files. Report skipped and failed items individually and keep local diagnostics outside the sharing directory.

## Sample acceptance

For each supplied layout compare the exported pixels at crop and mask boundaries with the preview. Inspect representative frames for video. Inspect output metadata, streams, previews and sidecars with an independent reader. Reopen the export with Serval or digiKam and compare the selected annotations and capture time with the originals. Exercise missing video tools, cancellation and a mixed batch containing one unsupported input. The supported format list reflects the combinations verified by these checks.
