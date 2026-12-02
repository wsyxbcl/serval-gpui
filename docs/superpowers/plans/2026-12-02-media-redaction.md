# Media redaction implementation plan

Implement the approved sample-based design in ../specs/2026-12-02-media-redaction-design.md. The implementation follows the planning and execution skills task by task.

- [x] Implement and independently exercise the pure Rust JPEG segment filter. Handle private metadata between progressive scans, JFIF thumbnail bytes, ICC profiles and trailing data.
- [ ] Inspect the camera samples. Map embedded fields and orientation using Serval semantics. Verify capture time and annotations with independent readers. Implement both field policies for qualified inputs.
- [x] Implement inward crop and outward mask bounds with optional even alignment for display-oriented pixels.
- [ ] Connect geometry to preview and export, then verify orientation and chroma alignment on the sample layouts.
- [ ] Qualify MP4 streams and times, implement probe and export with tool discovery, progress and cancellation.
- [ ] Wire file and folder selection, per-deployment photo/video settings, global crop and previews into Tools. Stage and publish outputs with no-clobber semantics and reject nested destinations.
- [ ] Validate both export paths with original samples, inspect exports with independent tools and record supported combinations.
