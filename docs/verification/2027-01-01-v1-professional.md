# Professional 1.0 preparation — 2027-01-01

This is the follow-up to `2027-01-01-v1-preparation.md`. The local development version is still 0.9.1; no commit/tag/push or release publication was performed. The prior 0.9.1 work and two portable checkpoints are retained. The final package is intended at `dist/picasso-suite-1.0-profissional-linux-x86_64/`.

## What was implemented and exercised

| Area | Real workflow | Scope / remaining limits |
|---|---|---|
| Menus | 22 previously planned menu commands connected, plus 13 new commands including cut on beats, editorial metadata, production effects and overlays: 657 declared entries with action handlers | Context/selection/permissions and desktop platform apply; not every scenario of every control or external application is certified. Unsupported toolbar modes are expressly disabled rather than simulated (Clone Tool, Tape, some advanced Color modes, live/Cloud inputs, RAW). |
| Editing | Dual-image Trim Editor, JKL, roll with linked audio and undo, detachable timeline, real audio waveform alignment with retimed/reversed/frozen clips, draggable graph/Bezier curves, shape-preserving splits, direct viewer crop/transform and animated dynamic zoom | Native multiple windows verified in Linux. |
| Beat workflows | Async local WAV analysis, marker-aware snap, nearest/batch cuts and undo, Decibel tempo and estimated 4/4 bars; reverse and playback-speed mapping | Frozen audio has no sound; use other audible beat grid for frozen pictures. Not arbitrary time signature detection. |
| Spectra/OFX | Searchable serial compositing graph, ordering/bypass/remove with shared Inspector, real native CPU Filter preview/PNG export, animated numeric/held discrete parameters and exact splits; RAM cache independently toggleable | Native plugin-native temporal animation, arbitrary branching, extra contexts, GPU, and all commercial plug-in compatibility remain open. Process isolation is not a security sandbox. |
| Color | 3 RGB branches, polygon/B-spline masks, actual graded Lightbox thumbnails, gallery tools, configurable scopes/primary bars, view controls and undo | No Magic Mask/AI face/depth/Paint/particles claim. |
| Decibel | ADR cue/record, persisted linked-track mix, loop jog, cache, real sample-anchored track FX automation, opt-in post-clip echo/reverb ring-out and bounded pre-roll before an export trim, track mixer and live meters | No full multichannel routing or physical per-track I/O certification. WAV automation/trim and tail-only export compared sample-for-sample. |
| Photo | Actual albums, favourites and ratings; imported still preview, non-destructive crop/rotate/grade, comparison, undo, source-resolution PNG export | RAW disabled. |
| Graphics | Editable native generator settings, alpha shadow, frame-holding Stop Motion, configurable colour dip/wipes, seven camera overlays, four title styles incl. OFL Kalam font, lower third, scroll, entry/exit/stagger | Native effects/overlays, not copied Resolve presets or live sensor data; full per-effect parameter and animation catalogue remains partial. |
| Projects | Streaming portable ZIP64 archive restores to fresh folder with CRC/path/symlink/collision protections; files include unused pool media; real editorial media metadata with safe literal CSV, undo, persistence | Direct editing/incremental saving inside the ZIP still open. Portable bin is Picasso format, not proprietary Resolve DRB. |
| Interchange | Native AAF constant video speed/reverse/freeze tested with independent pyaaf2; pre-conformed master EDL; editable normal-speed XML nested video and bridge JSON/SQLite OTIO/XML export | Unsupported nested/audio retiming exported as explicit gaps or reported; proprietary host compatibility needs real editors. |
| Subtitles | Render actual audible local timeline mix with offsets, gain/fades, effect processing and timeline placement, cancellation/stale-edit rejection (up to 30 minutes) | Actual Whisper recognition needs installed model weights; no weights were downloaded or cloud audio sent during this work. Word timing/speaker labels/GPU remain open. |
| Workspace | Source preview/reverse/loop/zoom independent of timeline; media file navigation/search/list/sort, detached program review and clean feed, current-frame hold, toolbar visibility, tutorials, project manager preview, render queue and metadata dialogs | Explicit unsupported modes remain named; native display movement/fullscreen behavior depends on OS. |

## Visual review

All eight real UI pages rendered at 960×540 and 3840×2160 from the actual egui renderer (16 images in `docs/screenshots/1.0-professional-2027-01-01/`). Reviewed both sets. The real Linux X11/XWayland review and clean-feed viewports opened in a native run with a local synthetic video and isolated preferences; the root capture from that checkpoint is retained alongside them. No user project was overwritten. Native final smoke and exact test counts are recorded below after the final verification.

## Roadmap and remaining scope

The strict roadmap count is **141/167 (84.43%)** versus 134/167 (80.24%) before this follow-up. It measures listed milestones, not exact Resolve parity. 26 remain (some now substantially implemented but not fully closed). The practical uncompleted areas include IMF, advanced tracking/warping, AI segmentation/face/depth and motion interpolation, complete native FX/generator/transition settings, advanced audio buses, word-aligned ASR, full interchange and plugin contexts. Externally dependent items include Flathub submission by the owner, native Windows/macOS and diverse GPU/hardware or physical devices, official update installs and proprietary editor fixtures. The document deliberately does not mark those done on synthetic or compilation evidence alone.

See `ROADMAP.md`, `Menu-Status.md` and `CHANGELOG.md` for the detailed current record.

## Verified checkpoint before the further 26-milestone work

- Exact native workspace executable tests: **1,137 passed, 0 failed, 21 ignored**; the final UI test group passed after correcting the translated bin-button overlap. The doctest run from the exact checkpoint began while the next VAD dependency was being integrated, so it was interrupted by that source/manifest mismatch; the previous clean standalone `--doc` run had passed. A new complete run is required after the next integration freezes.
- The checkpoint optimized Linux editor and bridge were built successfully, and the real desktop editor opened a synthetic clip on AMD Radeon RX 7800 XT Vulkan. `--version`, 657-entry menu report, portable SHA-256 files and bridge CLI help were verified. Native binary and all font/FFmpeg licences retained in `dist/picasso-suite-1.0-profissional-linux-x86_64/`.
- 4K/compact screenshot tool passed independently; all 16 captures retained. WASM check passed after guarding native preset chooser; CI-style Clippy passed (warnings remain). This is an independently preserved intermediate build, not a 1.0 release.
