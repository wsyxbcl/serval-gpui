# Media redaction in Waxbill

## Scope

Add a Tools module that exports local sharing copies of camera-trap media. Qualify the first release against the maintainer's original JPEG and MP4 samples. Record the actual codecs, orientation, metadata and watermark layouts observed before choosing decoding and encoding profiles. Expand coverage in batches. Custom watermark composition is a later operation on the finished frame.

## Export controls

Users independently enable metadata and picture changes. Offer both “keep selected fields” and “remove selected fields”. The suggested sharing preset retains available capture time, species, individual and rating. Use Serval's sample-backed interpretation for known camera-specific fields and annotation relationships. Apply both policies only to embedded metadata. Sidecar files are outside the input and output set. Default to Keep. In advanced Remove mode warn that private blocks may still contain locations or device identifiers. The keep policy writes fresh metadata from selected values. The remove policy lists the known fields it can remove and discloses retained unknown blocks. Handle old thumbnails and previews even when only the picture changes. Omit them or regenerate them from the final image. Show which fields can survive a given output format before running. Never silently claim success after losing selected annotations.

Offer top or bottom cropping and local opaque masks. Inspect photos and several representative video frames in display orientation. Store geometry relative to the displayed image, normalize for orientation and convert to valid output pixel bounds in one place shared by preview and export. Round the retained crop inward, round masks outward and align cropped MP4 dimensions inward to the pixel format. Offer separate templates by deployment and media type, plus a global proportional crop with a preview for each group. Users can override group assignments when two cameras produce the same dimensions. Picture operations apply throughout a video.

Spatial annotations are outside the initial sample-qualified field set. If a picture edit encounters a recognized region annotation that the export would retain, surface it in the preview and skip the item until the user chooses to omit the region. This avoids attaching stale coordinates to a cropped image.

## Execution and distribution

Waxbill owns the settings, templates and job UI. Use bounded Rust workers for JPEGs and external ffprobe and ffmpeg processes for MP4s. A metadata-only JPEG path should preserve compressed image data. For video, inspect streams, rotation, cover art, chapters and metadata. Explicitly select permitted streams and tags. Qualify stream copying against the sample before enabling it in a sharing preset. Preserve duration and synchronization across picture edits. Preserve the audio track without a user toggle. Finalize codec defaults against the sample and show the chosen output profile in the preview.

Resolve working tools in the same order as Serval: user-selected installation, executables beside Waxbill, then PATH. Discover both programs and report their paths and capabilities. A portable archive may distribute a tested pair with executable permissions and the notices for that build. JPEG processing works independently of video tool availability. External processes reuse Waxbill's cancellation and progress UI. Linking FFmpeg libraries would add platform build dependencies. On-demand download would add a network requirement for portable use.

Write new copies to a separate destination. Show the resulting names and folders since paths can disclose sites. Reject destinations inside or equal to a source directory. Preserve names and skip existing destinations. Stage each media output, publish without clobbering another writer, and clean up staged files on failure or cancellation. Immediately terminate active FFmpeg children on cancellation. Report skipped and failed items individually and keep local diagnostics outside the sharing directory.

## Sample acceptance

For each supplied layout compare the exported pixels at crop and mask boundaries with the preview. Inspect representative frames for video. Inspect output metadata, streams and previews with an independent reader. Reopen the export with Serval or digiKam and compare the selected annotations and capture time with the originals. Exercise missing video tools, cancellation and a mixed batch containing one unsupported input. The supported format list reflects the combinations verified by these checks.

Use a pure Rust JPEG segment writer in Waxbill. Keep compressed scans intact for metadata-only edits, retain ICC and safe JFIF header fields, omit old thumbnail bytes, and rebuild EXIF and XMP from the approved fields. Preserve the source orientation or video display matrix for untouched pixels. Normalize display orientation when editing pixels and clear the corresponding rotation on export. Waxbill does not link xmp_toolkit.

For qualification inspect duplicate and private metadata using ExifTool and MP4 streams using ffprobe. Compare MP4 creation time with the same camera's JPEG and filesystem timestamp before interpreting its timezone. Test metadata-only MP4 exports independently for residual private data. File and directory selection are the initial inputs.

## UVL7 sample observations (2026-12-03)

Two original JPEGs and two MP4s were inspected. Sidecars were excluded. No camera files or coordinates are stored in the repository.

- Both JPEGs are 5632 × 4224, with normal orientation, GPS including altitude, multiple JPEG comments, an unrecognized MakerNote and a repeated TIFF directory pointer. The camera's EXIF dimension tags describe a 160 × 120 image, so use decoded frame dimensions for geometry. The metadata-only Keep path rebuilt primary orientation and optionally DateTimeOriginal, removing GPS, comments and thumbnail metadata. Independent decoding produced identical pixels for both outputs under both time policies. The samples had no embedded species, individual or rating to verify.
- Both MP4s contain a 1920 × 1440 H.264 yuv420p video stream at 40 fps and one AAC audio stream. The container comment includes coordinates. Sample stream selection and metadata stripping removed that comment from both remuxes. This check does not qualify arbitrary video bitstreams for location-free copying.
- Each inspected frame has a bottom strip. Longitude, latitude and altitude occupy the area immediately before the visible timestamp. A trial 450 × 40 opaque mask at (300, 1400) in display-oriented video pixels targets those values and leaves the clock and the separate camera identifier visible. A user sharing site identifiers should include that separate region or crop the entire bar. This is a sample observation, not a universal camera template.
- In one pair the JPEG capture clock, MP4 header clock and visible start time agree to the second. The other pair records different moments. The copied files' modification times describe the copy. Keep the encoded clock value without inferring a UTC offset.
- One AAC track contained 860 readable packets. The second MP4 declared an AAC track but yielded zero packets, and FFmpeg omitted that empty track in both test exports. Distinguish an empty source track from a lost recording when verifying outputs. Both test videos retained the masked area and adjacent clock detail at 0, 10 and 19 seconds.

## Test build

Tools → Media redaction accepts a source directory or selected files. The sharing preset rebuilds the selected JPEG capture time and embedded XMP species, individual and rating fields. The advanced policy removes the selected known location, comment and device fields. It retains other supported writable metadata, which can include arbitrary site names in keywords. Both policies discard obsolete embedded previews. JPEG metadata-only processing preserves compressed pixels. The qualified video profile is unrotated H.264 4:2:0 MP4 with optional AAC. Export re-encodes the picture and removes H.264 SEI, copies audio packets and sets the selected container timestamp. Other layouts are reported per file.

The current workflow applies one rule per batch. Users save crop or mask percentages as named local presets and explicitly apply them to a batch. A preset leaves metadata settings and paths unchanged. See [picture regions](../../../Design/spec/redaction.md). MP4 previews support start, middle and end. The tools directory is optional. Waxbill searches there, next to its own executable, then on PATH for a working ffmpeg/ffprobe pair. The test build uses local tools with libx264; packaging those executables for redistribution is a separate release step.

Local Linux qualification covered both policies across four original files, a mixed template batch, frame geometry, AAC packet preservation, cancellation during encoding and the absence of partial outputs. A temporary derivative with embedded labels was checked with ExifTool and Serval observe; camera originals and coordinates are excluded from the repository.
