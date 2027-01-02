# Changelog

## 0.9.2

🎉 **Editing, colour, audio and delivery** work since 0.9.1, an **MCP server** for AI clients, **security fixes**, and tool panels that match the rest of the interface. Still **before 1.0**.

📊 **Status at 0.9.2:** **669 of 669** menu entries work (100.00%; some need the right media or platform) and **152 of 167** roadmap items are done (91.02%).

### 🖥️ Interface, translations and assets

- 🧩 **Tool panels restyled** to match the pages: MCP setup, Color Keyframes, Audio output buses, the command finder, Source Tape, Shot Match, the Spectra node bar and the Color page's clip effects. The floating windows have slim title bars and open below the toolbars.
- 🌍 **Translations:** most text of those panels is now in all 39 languages besides English, and their controls are sized for the translated words. The wording has not been reviewed by native speakers.
- 📋 **Menu bar:** only errors are written at the top right; other notes go to the session log.
- 🗂️ **Asset Library:** a saved deep-scan setting, folder browsing and scans that can be cancelled. (giovaceciliato)
- 🗺️ **Roadmap:** grouped by phase.
- ✅ **Tests:** the released source passed 1,432 workspace tests on Linux, none failing (59 optional ignored).

### 🔒 Security and lightweight AI

- ☁️ **Cloud transcription** is an explicit opt-in via the user's Deepgram API key, fixed verified HTTPS endpoint, selected timeline audio consent, bounded requests and editable captions. Credentials are not intentionally saved, logged, copied into process arguments or retained in the password field's Undo buffer. Cancellation or changed project/selection invalidates the job. Transport and native UI tests use fixtures: no live paid provider call or project upload was made during development.
- 🧠 **Native local AI** remains separately optional; no model weights, Python environments or credentials in the normal build.
- 🌈 **HDR export** stages output privately and refuses source aliases, preserves existing output on cancel/failure and rejects changed destinations. FFmpeg ordinary local media probes refuse playlist indirection, devices and named pipes; bounded native HDR decoding and metadata.
- 📷 **RAW import** snapshots explicitly chosen inputs, checks the trusted converter executable, scrubs its environment, bounds metadata and raster dimensions, publishes developed derivatives without overwriting and cleans up failed or stale work. Native converters run with user permissions; this is not an OS sandbox.
- 🔌 **OpenFX approvals** pin the main native binary with SHA-256 plus file identity; replaced/changed or unapproved binaries are refused, worker responses are bounded and ordinary Unix descendants cleaned up. Third-party native plugins and their dependencies remain trusted user code, not sandboxed.
- 🛡️ **Dependency audit** against the local RustSec database dated 2026-12-31 identified 20 vulnerability findings (including duplicate ZIP versions), one unsoundness finding and six yanked packages. Updated SQLite/rusqlite, serde_json, rustix, ZIP, serde and supporting libraries; Candle 0.9.2 now uses ZIP 9.10.0 via a small documented, licensed upstream-source maintenance patch. The repeated lockfile audit has zero vulnerability, unsoundness or yanked findings. Three unmaintained advisories remain (anymap2, paste, ttf-parser; no patched upgrade), so the strict audit exits nonzero. This is not a proof of universal security.
- 📁 **MCP filesystem access** uses anchored regular-file reads and non-overwriting publication; private bounded video/audio snapshots avoid passing a mutable workspace path to decoding subprocesses. Isolated preview/inspection chooses a non-empty source up to 64 MiB; desktop editing retains its wider media support. No network listener or unattended live project modification.

- 🔗 **Imported foreign AAF, XML, OTIO and Resolve locators** are metadata only until explicitly resolved against approved media; offline sources retain relink hints, not arbitrary paths. Restore and relink reject unsafe paths/links and duplicate/bounded metadata. Existing native project playback may resolve its regular local media references, so use trusted projects.
- 🔄 **Updater** requires published size and SHA-256 for automatic downloads; exact release asset selection, bounded ZIP metadata/paths, native package identity, rollback and previous-build preservation tested. Local offline packages remain user-trusted. No publisher signature or native Windows/macOS install validation is implied.

- ✅ **0.9.2 integrated verification:** two complete locked offline workspace runs, each 1,419 passed, zero failed, 59 optional ignored. Seven optional real isolated video/delivery, local speech, updater and screenshot tests passed separately; strict Clippy for bridge/decode/core/export/media/DRP passed. Linux optimized 0.9.2 reports 669/669 contextual menu actions, actual AMD RX 7800 XT Vulkan/VA-API, MCP 61 default/62 optional local speech tools and 98 native commands. Optimized Web 0.9.2 opened all eight pages and executed Blade from the command finder with no recorded console errors. Original roadmap 152/167; 73 verified sub-workflows. Not a claim of 1.0 parity.

### 🌈 Native HDR, RAW development and professional interoperability

- 🌈 **HDR:** separate persistent per-clip real native BT.2020 exposure, balance and saturation, matching PQ/HLG export. Dedicated native clip controls and one Undo; bounded actual high-depth SDR tone-mapped reference (not an HDR monitor); ordinary SDR export refuses active native grade. MCP edits and inspects native grade, reviewed handoff; bounded SDR render refuses silently losing it.
- 📷 **RAW:** official explicitly configured LibRaw, camera/average/daylight WB, ±2EV, highlight policy, half-size native RGB16 derivatives, immutable source and non-overwriting named variants. Actual safe TIFF/DNG source sensor/camera/CFA/WB/EXIF facts separated from derivative metadata; native Photo/Media notes and one Undo. Other camera RAW video/sensor editor remains unsupported.
- 📦 **IMF:** explicit prepared alternative language-specific PCM24 stereo 48 kHz masters alongside the native timeline mix; verified actual EN/PT distinct streams, standard MCA labels, exact samples, six-file independent Photon package, GUI/CLI validation.
- 🔌 **OpenFX:** native premultiplied/opaque Output alpha negotiation, correct straight-alpha compositor boundary, and bounded integer in-canvas Output RoD/ROI in Byte/Short/Float. Actual transparent outside region, correct coordinates/strides, identity and PNG preview match.
- 🎙️ **Local MCP speech:** explicit short embedded audio source mode, native timeline mix, actual model cues and editable Undo from MOV without a WAV sidecar; no hidden external request or model download.
- 🔄 **Updater:** private staging, published size/digest verification when provided, native ELF/SquashFS validation, atomic AppImage replacement and prior-version backup; tested real disposable native/ARM64/truncated fixtures, native release CI transaction test prepared.
- 🪶 **Lightweight distribution:** refuse model data/runtime or credential files in the normal local package; model weights remain separately optional, not preinstalled.

### 🎬 Professional editing and normal local builds

- 📦 **Packaging:** normal `dist/picasso-suite-linux-x86_64` and `dist/picasso-suite-web` names without a feature/candidate suffix; verified contents, explicit version and prior-build retention. `scripts/package_local.py` assembles exact binaries/assets with third-party notices and checksum manifests.
- 🎨 **Color/Spectra:** float serial, parallel, layer and RGB graph processing; precision HSL qualifier, clean black/white and key output; actual native PNG16 distinction of adjacent original values, preview and Undo.
- ✂️ **Cut:** genuine source-range In/Out append and smart insert, synchronized ripple replacement, linked shifts, locked/irregular link protection and actual Cut interaction tests.
- 🔤 **Titles:** nine native clip-local title typography lanes with actual rendered output and persistence across split/reopen; shared title media is not changed by clip animation.
- 🎚️ **Audio/interchange:** genuine constant AAF gain with standard operation UUID and rational amplitude; independent parser and actual decoded PCM roundtrip. Disabled placements retain gaps and ambiguous unsupported transitions are not substituted.
- 🔌 **OpenFX:** tested combined ±1 Source temporal sampling and approved same-time General RGBA still auxiliary, byte/short/float CPU, actual preview/export parity; strict off-time/missing-input protection.
- 🤖 **AI editing:** explicit bounded embedded AAC/PCM timeline audio mixing and actual H.264/AAC delivery, native selected PCM speech-to-caption cues with a real isolated locally configured Faster-Whisper model, explicit caption creation/Undo. No automatic download or remote listener.
- 🖥️ **Interface:** guided-workflow command search by full menu path, translated names and assigned shortcuts with availability checks; actual clicks and Undo verified. Added Portuguese local speech setup labels.
- ✅ **Verification:** final exact full workspace suite: 1,364 passed, zero failed, 55 optional ignored (six relevant optional real video/ASR/GUI/screenshot tests executed separately and passed). Strict Color/core/render/bridge Clippy passed. Portable Color/core/AAF/DRP checks passed for Windows GNU and Apple Silicon macOS (not native runtime tests). MCP wire catalog verified 61 tools normally, 62 with explicit local speech, 97 native commands. 55 verified green sub-workflows; original roadmap still 152/167.

### 🤖 Expanded AI editing workflow

- 🔎 **MCP native command discovery:** paged exact schemas, explicit domain dry-run/apply for timeline, audio, color and project/media; atomic cross-domain edits, strict input validation, revision and Undo protection.
- 🎞️ **Media and editorial:** workspace-scoped file discovery and availability, actual PNG/JPEG and PCM WAV registration, multi-timeline/compounds/bins/multicam/timecode, linked editor controls, actual gap review, native generators, editable subtitle tracks and plain SRT/WebVTT import/export.
- 🎨 **Color/Spectra:** native grade curves, geometric windows, keyframes, nodes, built-in effects (172), transitions (115), title looks and bounded branch routing; safe node read with omissions marked, actual pixel render and saved graph/undo.
- 🎚️ **Decibel:** actual native bus/track insert edits (29 effects), routing/links/fades/dips/automation, actual strict scoped stereo PCM WAV mix measurement and independent PCM sample comparison.
- 🔀 **Interchange and delivery:** scoped native OTIO, FCP XML, AAF mapping and exports; actual bounded exact-CFR footage H.264 render with no overwrite, real isolated source audio measurements, actual contact sheet and frame PNG export.
- 🔊 **AI delivery with sound:** actual bounded PCM24 native timeline WAV and verified H.264/AAC from exact CFR video plus approved stereo PCM WAV mix; unsupported sounding embedded video/non-PCM audio fails, never silently downgrades. Added native Inspector/MCP individual source-audio toggle with linked duplication protection.
- 👀 **Desktop review:** Help > AI Editing / MCP Setup adds explicit base export and reviewed edit request, compact adaptive scrollable setup (actual 720p long-path test). Matching clean project fingerprint/revision, dry-run stats and native parameters, explicit Apply as one atomic Undo. No unattended live control or listener.

- ✅ **Final verification:** 1,343 automated tests passed, zero failed, 53 optional ignored; explicit real video/PCM-AAC/GUI handoff tests also passed. 60 actual packaged MCP tools and 95 native commands, 669/669 declared contextual menu actions. Native Linux candidate and Web build verified, AMD Radeon RX 7800 XT draws/decodes, prior candidates retained. 47 verified sub-workflows on roadmap; original 152/167 (91.02%).

### 🔄 Resolve-transition workflow

- ✂️ **Cut/Edit and usability:** real Blade mode, linked A/V split, Undo, lock protection, three persistent keyboard profiles and eight actionable workspace lessons; direct Photo shortcut and expanded translations.
- 🌈 **HDR Deliver:** separate Native PQ/HLG BT.2020 output on original compatible tagged 10-bit footage, real cuts/trims and ±4-stop exposure, FFV1 lossless or HEVC Main10. Strict refusal of unsupported grades, spatial composition or mislabeled SDR. Independent decoded samples and tags verified.
- 🎚️ **Decibel:** compound track/bus effects and automation remain active at forward/reverse and variable constant speeds; tested with actual native PCM24 preview/export and timeline Undo.
- 🔮 **Spectra:** General CPU OpenFX named auxiliary still routing with actual RGBA pixels, persistent media references and optional disconnect.
- 🧠 **Color AI:** independent actual local depth and face-mask inference over marked short ranges, editable depth gradient relighting, persisted per-frame masks, bounded progress/cancel and exact preview/PNG comparison.
- 🔌 **MCP:** actual isolated MP4/MOV import with measured metadata, preview of the edited footage timeline, multi-timeline and clip/color-node inspection, new transactional edit commands. Approximate timestamp seek for review only; final video/audio delivery remains in desktop.
- 🔀 **Interchange:** independently validated normal-speed multilayer mixed motion AAF and explicitly verified embedded audio mapping; actual preview/export-import pixels and samples match without duplicate sound.
- 🎙️ **Speech:** independent real-model 14-word sample-clock benchmark, conservative long-silence edge correction; average timing error 395 to 263 ms, worst 2 seconds to 510 ms. Timings remain estimates.
- 🌐 **Web:** real marked PNG sequence ZIP, one frame per UI tick, progress/cancel, rational frame rate and original frame numbers in a manifest. Generated/embedded stills only, 24 frames at up to 640 × 360; no browser movie/audio export claim.
- ✅ **Verification:** final Linux and Web optimized builds completed; 1,319 automated tests passed with no failures (50 optional ignored). 669/669 declared menu actions and 22 packaged MCP tools. AMD RX 7800 XT Vulkan/VA-API, package checksums, actual synthetic browser PNG ZIP, targeted real local model and independent media validation passed. Previous candidate retained. Strict original roadmap: 152/167 (91.02%), with 40 tested sub-workflows recorded.


### ✨ Added

- 🔌 **OpenFX:** native CPU Filter effects can be placed on clips, with real static parameters in the Inspector, an explicit local-plugin approval, isolated worker rendering, adjustable blend and saved effect identifiers. Preview and export share the compositor; unavailable/changed plugins are reported, and export fails clearly instead of discarding the effect. Third-party plugins execute with user permissions; process isolation is not a security sandbox. GPU, animation and non-Filter contexts are pending.
- 🎥 **Multicam:** timecode/manual/waveform alignment, shared available range, live decoded camera previews and picture-only or picture-plus-linked-sound cuts. Up to 16 known-length local video angles; waveform uses the first minute.
- 🎨 **Color and effects:** Color Palette, Dust Buster, Patch Replacer, Custom Key Color, Custom HSL Key and Custom 3D Key with real controls and preview picking; gallery split and draggable horizontal/vertical wipe against captured stills.
- 🎚️ **Audio:** choose an actual input device, customize voice ducking, save full audio FX chain presets, preserve final partial recording callbacks.
- 🔀 **Interchange:** standard AAF marker names/positions; nested normal-speed video compounds in OTIO import/export and XML import.
- 📁 **Project management:** create/open/reveal local libraries; search projects; restore moved folder archives, protect previous backups and include every multicam angle. CSV media facts export and safe start-timecode import with undo. Effects Library Search opens and focuses existing dock.
- 📐 **Video layout:** custom resolution and persistent desktop favourites, with size bounds.

### 🛠️ Professional workflows — second development pass

- 🎬 **Editing:** paired-image Trim Editor, detached live timeline, keyboard shuttle audition, exact roll and undo, waveform alignment for retimed/reversed/frozen media, graph and draggable Bézier handles with curve preservation at cuts. Direct Edit viewer transform/crop tools and animated dynamic zoom.
- 🔮 **Spectra / OpenFX:** real searchable serial composition graph with insert, move, remove, bypass and shared Edit parameters; host-sampled animated OpenFX values survive save and split and change exported pixels. Toggle effects RAM cache independently of disk.
- 🎨 **Color:** three independent RGB branches recombined in the renderer; closed editable polygon and B-spline masks with feather and invert; Lightbox shows independently rendered graded thumbnails, filters and navigates to shots.
- 🎚️ **Audio:** persisted undoable linked-track controls, ADR cue/rehearsal and recording workflow, short loop jog, bounded track-effects audio cache with automatic invalidation.
- 🔀 **Interchange:** constant video speed, reverse and freeze round trips in AAF; pre-conformed EDL and portable Picasso bins (not proprietary Resolve DRB).
- 🪟 **Workspace:** native review/clean feed windows, hold current frame, hide/reclaim toolbar, source review, tutorials, Sound Library audio filtering, project manager preview and view modes.
- 🖼️ **Photo:** actual imported stills, albums, ratings, favourites, compare, non-destructive crop/rotate/grade, undo and source-resolution PNG export. RAW remains unsupported.
- 🗄️ **Archive:** streaming ZIP64 `.picarchive` contains the edit and entire pool and restores to a fresh folder; strict validation, moved media relinking and no clobbering existing files.
- ✨ **Graphics:** editable generator settings, rendered title entry/exit/stagger and expanded transition controls shared with preview and export.
- 📋 **All previously planned top-level menu entries** now have action bindings. Context-dependent actions still require valid selections, permissions or supported media; unsupported toolbar controls are disabled or explicitly labelled, with native cross-platform integrations tracked separately.

### 💎 Further professional polishing

- 🥁 **Editing and sound:** timeline marker snap, nearest/batch cuts on a beat, asynchronous beat analysis (reverse and speed mapping), estimated BPM/bar/beat display in Decibel. New actual audio track/monitor controls and adjustable waveform/timeline views; opt-in post-clip echo/reverb ring-out and saved per-knob track FX automation (sampled DSP).
- 🎞️ **Source tools:** proper isolated source transport/reverse/loop/zoom, real filesystem browsing/search/sort/view controls, render preset/queue and transport options; unsupported cloud/live-source options are disabled instead of pretending to work.
- 🎨 **Color UI:** gallery search, sort, list/thumbnails, adjustable size and scope trace display; direct primary RGB bars change actual grading with undo. Unsupported modes are labelled.
- 🏷️ **Media metadata:** reel, scene, take, camera, keywords and description edit form, actual panel display, CSV import/export, persistence and undo.
- 💬 **Subtitles:** render the real local timeline audio mix for transcription; preserve positions and do not attach stale results to an edited or different project. No model download without user choice; word-accurate diarisation remains open.
- ✨ **Graphics:** title style pack (karaoke, neon, chrome, handwritten), lower thirds and scrolling credits, seven transparent camera overlays, native Drop Shadow, Stop Motion and Night Vision, coloured dip transitions. Kalam font distributed under OFL 1.1.
- 🔀 **Interchange:** bridge `export-otio` / `export-xml` from real native project JSON/SQLite; normal-speed editable XML nested video, with unsupported nests reported rather than silently faked.

### 🗺️ Advanced roadmap completion

- 🎯 **Motion tracking and geometry:** real point / four-corner planar Match Move and Surface Tracker; measured motion persisted and transferred to an overlapping overlay; configurable collage; free four-point projective Corner Pin and nine-point 3×3 Warper with direct viewer manipulation and matching rendered output.
- ⚙️ **Effects pipeline:** bounded temporal effects now sample the complete previous stack and actual neighbouring frames, including nested clips and adjustment layers. Failed renders clear stale preview pixels and show a useful error rather than caching an invalid result. Additional real keying, glow, sharpen and vignette controls. Motion Smoothing synthesizes retimed intermediate pictures with bounded motion compensation; exact source frames remain unchanged and missing required frames fail export. Audio Spectrum Bars and Waveform Line display actual bounded top-level desktop timeline mix samples (before track FX), with verified matching exact preview and PNG export; no fake readings or unsupported nested clock claim.
- 🎞️ **Animation:** 17 editable generator channels, native video per-effect amount and supported numeric knobs with clip-local keys, curves, evaluated preview/export, splitting and safe reorder/insert/remove semantics. Appending an exact existing effect stack preserves its keys; ambiguous preset replacements explicitly clear them.
- 🌀 **Transitions:** per-kind motion direction/axis, zoom, strength, angle, repeat/band/cell density and appropriate intrinsic colour controls, in addition to prior reverse/blur/borders. Actual pixel audit of all 115 transition kinds.
- 🎚️ **Audio:** local genuine WebRTC-derived VAD plus stationary-spectrum guard (not a universal speech/singing separator), independent project-saved mono or stereo input mapping across up to 16 channels from one chosen device, synchronized takes and tested distinct WAV output. External hardware and output buses still require further development/validation.
- 📦 **Projects and delivery:** direct `.picarchive` opening into a persistent editable workspace, immutable original, atomically published new archive versions. Regular project saving now writes and syncs a sibling before atomic rename, rejects unsafe outputs, handles stale project save callbacks and does not mark newer edits saved. Native verified Clone Tool copies selected local media without replacing the source or any existing output.
- 🔀 **Interchange:** normal-speed single-picture-slot nested AAF export/import with independently inspected source composition slot, trimmed spans, filler and markers; unsupported mixed/multi-layer/retimed placements explicitly reported.
- 💡 **Creative workflow:** beat-driven actual punch/jolt/flash, native custom effect-stack looks and three editable picture-and-title templates.
- 🌍 **Localisation:** Optimised Media workflows in 39 translated languages (including dynamic states, help and actions); additional professional menus and controls in Portuguese. Sonora BSD-3-Clause and font notices included in distribution recipes.

### 🚀 Final professional expansion

- 🔊 **Audio routing:** up to 16 named stereo submix buses, one output route per track plus nested parent routing, gain, balance, mute and cycle protection; persistent undoable graph, real Decibel control window. Actual PCM24 export matches the common preview mixer byte-for-byte, including cached/live parity. Physical separate outputs and per-bus effects remain open.
- 🔌 **OpenFX:** native General context for exactly Source/Output in addition to Filter; isolated actual C worker and Studio preview/export/reapproval verified. Other contexts, GPU, extra inputs and plugin-native temporal queries remain explicitly unsupported.
- 🖌️ **Paint and particles:** normalized editable freehand mask strokes with size, feather, invert and Undo; deterministic transparent animated Particles generator with count, speed, size, direction and colour. Genuine manual tools, not AI Magic Mask or a full Fusion node graph.
- ✨ **Native effects:** 67 effects and 218 independently pixel-verified expanded numeric controls, with default opt-in matching old renders and scalar keyframe support. No fake shader-specific knobs.
- 🔀 **Interchange:** editable normal-speed audio-only compounds natively and OTIO/XML/AAF; pyaaf2 verifies nested Sound slot and Picasso-specific marker-colour tag carried in standard UserComments. External editors may ignore the tag; retimed nested audio remains unsupported.
- 💬 **Subtitles:** exact marked timeline range, bounded overlapping local audio chunks up to two hours, user-chosen unsharded local Whisper model folder with strict safety checks, logits-based temperature fallback and token cancellation. Model-segment timestamps or clearly labelled estimated shorter word cuts. Actual larger-model inference requires installed weights; true word alignment and diarisation remain unverified.
- 🖥️ **Interface:** Find now searches the actual Edit Index, video effect actions require picture clips, multicam available from a populated media pool, additional interactive tutorials, and professional menu/toolbar routing. No fake cloud or tape device actions.

### 🎨 Professional Color and Spectra workflows

- 🎨 **Color:** real node-local Log Wheels, six overlapping HDR-style SDR tonal ranges, RGB channel mixer, draggable 18-point HSL Color Warper and Key output gain/offset/inversion. Real grade commands, preservation of old project defaults and Undo, matching render/export; no simulated controls.
- 🔬 **Color science:** per-node SDR Color Space Transform, Rec.709/sRGB, Display P3 and Rec.2020 D65 primaries; linear, sRGB, Rec.709/2020 OETF and gamma 2.4 transfer functions, clip or luminance-preserving gamut compression. Double-precision matrix prepared once per node/frame. The pipeline is still RGBA8 between nodes, not native HDR or RAW.
- 📈 **Scopes:** actual overlapping RGB waveform, 8-bit/10-bit-equivalent/IRE scales, 75% Rec.709 chroma targets and approximate skin-hue reference; movable, resizable scope window from the actual rendered preview.
- 🔮 **Spectra:** bounded editable split/merge of two native spatial-effect branches from one input, with serial prefix and suffix, Crossfade, Over, Add, Multiply, Screen and Difference, branch mix and Undo. Real dependency lines, named stage selection and faster opening of Color from the graph; extra inputs, arbitrary DAGs and temporal branches are not claimed.
- 🔌 **OpenFX:** native aligned 8-bit byte, 16-bit unsigned short and 32-bit float CPU RGBA planes with pinned depth and bounded memory. Actual Short-only and Float-only plugins render and export; the compositor and delivery boundary remain RGBA8.
- 🔀 **Interchange:** constant forward/reverse nested video/audio native/OTIO/XML with actual sample/pixel output and nested picture AAF SpeedControl/repeat independently checked with pyaaf2. Compound audio is varispeed; AAF audio-only retiming and true IMF remain unsupported.

### 🧠 Additional professional Color, AI and exchange work

- 🎯 **Precision:** optional per-clip float RGB across consecutive compatible serial color nodes; preserves sub-byte corrections, routes spatial/mixed stages through the existing RGBA8 boundary, keeps legacy projects unchanged. Save/reopen, split, clipboard, Undo and real PNG preview/delivery checked. This is not end-to-end HDR.
- 🎞️ **Animation:** 24 real node-local grading parameters with Linear/Hold/Smooth keys, graph editing and clip-local timeline scrub. Retiming, splitting, trimming, insertion/deletion and persisted curves tested on actual frames. High-precision compatible animation uses evaluated node values.
- 🪞 **Shot Match:** robust per-channel reference-still correction applied as a separate editable serial node. Intended for similar shots, not camera chart calibration. Direct Color access to actual clip Sizing, Power Window Tracker and the shared native motion/blur controls.
- 🧠 **Local AI:** verified U²-NetP ONNX single-frame foreground matte, isolated CPU worker, pinned model SHA256, resource/timeout/cancel controls, user-selected model (not shipped or automatically downloaded). Actual native worker produced a real foreground matte. Static 320×320 soft mask persisted in a PowerWindow, invert/feather/highlight and import of grayscale PNG/JPEG; not tracked segmentation or universal semantic selection. Tract license notices included.
- 💬 **Subtitles:** optional offline Parakeet TDT CPU backend with real token start/duration-derived word and cue timings, exact selected clip or marked timeline audio, local Python executable picker and async availability check. Actual local inference verified on public-domain speech. Runtime and model supplied locally; no upload or download by app.
- 🔀 **Interchange:** two video/two audio layer composites roundtrip in OTIO/XML with identical displayed pixels and mixed samples. Limited one still-picture + separate sound AAF composition uses aligned parent source slots pointing to genuine lower picture/sound slots. Arbitrary multilayer/motion-video/embedded-audio AAF remains open.
- 🌍 **Localisation/packaging:** Portuguese Color and Spectra terminology expanded; Tract dependency notices included in Linux, Windows, macOS and Flatpak recipes. No release or upload of model assets.

### 🪄 Professional workflow polish across the suite

- ✂️ **Cut:** independent picture Source Tape player follows the actual ordered/filtered media pool; seek, previous/next and cross-clip playback use the real source renderer without changing the timeline. Append really places at the timeline end, audio-only append routes to audio tracks, Smart Insert uses the nearest destination boundary, overwrite truly overwrites, Ripple Overwrite is atomic for independent clips (linked A/V is refused to prevent desync). Real UI/Undo regression; continuous source-tape audio/source marks are not claimed.
- 🎚️ **Decibel:** persistent per-bus EQ, compressor, ordered native audio effects, parameter automation and explicit ring-out. Nonlinear DSP runs on the summed signal before gain/balance. Track cache stores pre-bus audio and runs shared bus DSP live; actual PCM24 preview/export and tail-only trim equality verified. Inner flattened compound nonlinear processing and independent physical outputs remain separate scope.
- 📦 **Media/Deliver:** actual IMF CPL package input, independently verified FFmpeg FATE JPEG2000 and 24-bit PCM assets, trim/repeat, sample-exact audio and rounded clip length. Refuses unsafe paths, external/encoded references and symlinks; incomplete CPL-only portable archive/clone/proxy copies are rejected. This is native import/playback, not a standards-certified IMF authoring/export path.
- 🎨 **Color:** geometric matte motion tracking from the exact selected reference picture; measured point/planar transforms across both directions, scale/rotation, persisted path, cancellation, invalidation on source/retime changes, exact preview/PNG export. Static or geometric saliency matte, not semantic temporal resegmentation.
- 🔌 **OpenFX:** native standard single-CPU MultiThread suite and tracked mutex handling, nested-call rejection and genuine same-source IsIdentity action. Actual Filter/General Byte/Short/Float fixture preview/export and Windows GNU/WASM host compile checks passed. No additional input/temporal/GPU claim.
- 🚚 **Distribution:** actual GitHub latest-release discovery; generated pinned Flathub Cargo list matches every registry checksum, desktop/AppStream validation and actual Builder linter. Source-manifest error removed; app ID exception, runtime/sockets and actual submission still require owner/platform validation. Separate verified Linux Color/Spectra checkpoint retained.

### 🔁 Second advanced professional follow-up

- 🤖 **AI editing MCP:** real local stdio server with native transactions, Undo/Redo, revision checks, actual saved project snapshots, OTIO/XML, decoded PNG previews and bounded generated/still H.264 export, and optional isolated Linux source MP4/MOV inspection/PNG preview. Help > AI Editing / MCP Setup copies a provider-independent configuration; explicit workspace, no auto-sync, no network listener and no API keys stored.
- 🌈 **HDR / RAW:** actual PQ/HLG 10-bit input with RGBA64 pre-tone-map precision; native 16-bit SDR still grade/export retaining actual 16-bit differences, with explicit incompatible-operation errors. Optional official LibRaw camera still import converts to a persistent PNG16 derivative, verified with generated Bayer DNG, source preserved. Native HDR mastering and raw sensor editing are not claimed.
- 🧠 **OpenFX / AI:** bounded real temporal previous/next samples through chained CPU filters and adjustment composites, three depths, preview/export. Real optional local per-frame U²-NetP foreground resegmentation and alpha cutout over 2–24 frames. Actual official Depth Anything V2 Small relative-depth fog, view and defocus, and official MediaPipe single-face frame non-destructive retouch with real landmarks and no identity recognition.
- ✂️ **Cut / Decibel:** continuous source-tape audio/picture clock on the existing output stream, exact fractional boundaries, nested forward 1× track/bus effects, opt-in pitch-preserving retime and exact PCM24 mix/export tests.
- 📦 **IMF:** real constrained 1080p24 SDR App2E authoring with explicitly configured local OpenJPEG/CineCert/Photon tools, independent package validation and actual GUI/CLI paths, staged no-overwrite publication to local folder.
- 🎙️ **Speech:** optional offline Faster-Whisper / CT2 real model-aligned words, selected clip and marked mix subtitle/Undo flows. Existing Parakeet and Rust Whisper remain available. Optional genuine anonymous speaker diarization from local explicit Sherpa-ONNX models, ambiguous cues unlabeled; actual speaker-labelled timeline subtitles and Undo verified. No user audio leaves the machine.
- 💻 **Hardware / distribution:** actual local AMD H.264, HEVC and AV1 VA-API encodes (all supported 8/10-bit variants) decoded independently; packaging recipes now test actual MCP executable, plus isolated WebGL2 startup CI workflow. Other platforms/devices and external commercial tools remain unverified.
- 🌐 **Interface / browser:** all menus translated across the supported languages, selected advanced workflows in PT/ES/FR/DE, Arabic paragraph wrap order corrected. Self-contained bounded Web still-media bundles with exact native reopen and actual browser save/reload/reopen proof (byte-identical bundle); no external paths in the portable browser bundle.

### 🐛 Fixed

- 🔧 **Hardware encoding discovery** is joined before native GUI exit, preventing a driver teardown race on quick exits. Headless editor instances no longer perform a real hardware probe.
- 🔌 **The OpenFX inventory** now supplies the required property suite to plugins that use global host setup.
- 🌐 **Restored WebAssembly compilation** by isolating native-only plugins, tracking, archive/relink, audio and file operations; unsupported desktop actions are disabled or explained in the browser. The desktop filesystem autosave clock is now native-only, preventing a browser startup panic; desktop recovery remains unchanged. Actual local WebGL2 startup, eight pages, Color Bars and Source Tape playback were verified. The compact Source Tape strip now reserves two full control rows, with actual browser seek verified at 1280×720.

### ⚠️ Known limitations

- ⚠️ **Full DaVinci Resolve parity is not claimed.** Audio/nested AAF retiming, IMF, AI masks/tracking, full audio routing, unrestricted node graphs and GPU/other-context OpenFX, native Windows/macOS and physical hardware validation remain open.

## 0.9.1

Delivery to MXF and for Pro Tools, a linked Asset Library for your own LUTs, overlays and sounds, and the first groundwork for OpenFX plugins. Most of this version was written by GMNEdits and giovaceciliato.

**Status at 0.9.1:** 609 of 638 menu entries work (95.45%) and 122 of 158 roadmap items are done (77.22%).

### ✨ New

- ✅ **Deliver: MXF and Pro Tools presets.** **MXF** writes an MXF file with MPEG-2, DNxHD or H.264 video and 48 kHz PCM sound through FFmpeg's MXF muxer. **Pro Tools** renders one 48 kHz 16-bit PCM WAV stem per audio track and writes an AAF that references the stems. The AAF uses absolute stem paths and has not been opened in Pro Tools yet; a real IMF package (CPL, PKL and ASSETMAP) is still to do. (GMNEdits)
- ✅ **Asset Library:** **Asset Library** in the top toolbar of the Edit and Audio pages (and **Browse Asset Library** in the Color page's LUT window) links folders of your own files, scans them in the background, remembers them between launches, and searches file, folder and category names. A `.cube` LUT shows an original and graded colour ramp and applies to the selected clip or node as one undo step; a video, overlay, film texture or transition clip shows a still and imports into the Media Pool; a sound can be auditioned for up to 15 seconds before it is imported; PNG and JPEG import too. DRFX, SETTING and ZIP files are only catalogued. It reads at most 32 folders, 50,000 assets and 200,000 entries, skips symlinks and hidden files, and is on the desktop only. (giovaceciliato)
- ✅ **OpenFX groundwork (developer commands):** a new `picasso-ofx` crate finds OpenFX bundles in the standard folders (`--list`), lists the plugins a binary exports in a disposable child process that is stopped after five seconds (`--inspect`), and describes and renders one frame of a CPU Filter effect there (`--describe` and `--render`: RGBA8 straight alpha, static number, whole-number, on/off and choice parameters). It is not connected to clips, the Inspector, the preview or the export yet, and a plugin's own code runs in the child process, which keeps a crash or hang away from the editor but is not a security sandbox. (giovaceciliato)

### 🐛 Fixed

- 🐛 **LUT window:** on the desktop it no longer disappears after its first frame, so files can be imported from it. (giovaceciliato)
- 🐛 **Asset Library:** a pack called "Overlays Pack" no longer turns every video in it into an overlay (the categories now come from the folders inside the linked folder), and an audition pauses the timeline once instead of on every frame.
- 🐛 **Pro Tools export:** a stem's media ID is no longer reused after a removal; a stem whose file already exists is refused instead of overwritten, and a cancelled or failed export removes only the files it made; the silent stem now goes on the first audio track, where it is used.

### 🔧 Changed

- 🔧 Deliver: the fixed PCM choice for MXF and Pro Tools now shows as **PCM**, and the queued job keeps PCM even if the Audio tab was never opened.

### ⚠️ Known limitations

- ❌ The Pro Tools AAF has not been tried in Pro Tools, and the IMF Generic preset writes an MXF file, not a full IMF package.
- ❌ The Asset Library does not drag assets onto the timeline, play moving previews or choose blend modes by itself.
- ❌ OpenFX plugins cannot be used on clips yet.

## 0.9.0

Built on Picasso's own Rust engine: two new effects, music that gets out of the way of speech, fade curves for every fade, two more test patterns, a size limit for the interface, and new names for two pages: **Spectra** and **Decibel**.

**Status at 0.9.0:** 609 of 638 menu entries work (95.45%) and 119 of 155 roadmap items are done (76.77%).

### ✨ New

- ✅ **Dip Music Under Voice** (Clip menu): takes the sound of the selected clips down by 12 dB wherever the clips on the other tracks are loud, with a 0.2 s ramp down before the speech and a 0.5 s ramp up after it, and the music staying down between words less than 1.2 s apart. **Remove Voice Dip** takes it away. The dips are kept with the clip in frames of the timeline, so they stay with the speech when the clip is moved or cut. The mixer and the export apply them, and the whole pass is one undo step. The speech is found by a level detector that needs no model download.
- ✅ **Fade curves:** a **Fade curve** list in the Inspector's Sound section: Straight (as before, and the default), Even power, Midway, Late rise, Early rise and Silk. It shapes every fade in and out, in the viewer, in playback and in an export. At a crossfade, a curve on both clips gives an even-power or silk crossfade. It stays on both halves when a clip is cut, and a straight fade is not written to the project file, so old projects read the same.
- ✅ **Storm Flash** (Picasso FX > Film and Light): a pale glow in the top of the picture and now and then a bolt of light that wanders down from it.
- ✅ **Downbeat Jolt** (Picasso FX > Zoom and Pulse): the picture shakes hardest on the beat and settles between beats.
- ✅ **Studio Bars** (Generators > Test Patterns): the SMPTE ECR 1-1978 bars, with seven 75 % bars, the reversed strip, and the -I, white, +Q and PLUGE row.
- ✅ **Tenfold Grey** (Generators > Test Patterns): ten equal grey steps from black to white, next to the eleven of Grey Scale.
- ✅ **Interface size** (System Preferences > Interface > Largest size, issue #66): **Fit window** (the default, as before) scales the whole interface with the window; 100%, 125%, 150% and 200% of the system's scale stop it from growing past that size in a big window, with the layout kept in the middle.

### 🔧 Changed

- ✅ **Page names:** the **Fusion** page is now **Spectra** and the **Fairlight** page is now **Decibel**, in the page bar, the translations (all 39 languages), the README and the website. The icons are the same. `--page=spectra` and `--page=decibel` open them from the command line; `--page=fusion` and `--page=fairlight` no longer do.
- ✅ Version 0.9.0 in the footer, the Linux package data, the README download table and the website.

### 🔒 Checked and faster

- ✅ A voice dip read from a project file is put in order and bounded like the other settings: at most 4096 dips, ramps of at most about a million frames, a level of at most 0 dB; one with nothing left in it is dropped.
- ✅ Dip Music Under Voice listens to at most 5 minutes of each clip and 15 minutes in all, and says so when it cut a long clip short, so the window is not held for long.
- ✅ Storm Flash skips the part of the picture with no sky and works out a bolt only where there is one: about 2.5 ms for a 1080p picture, with the same pixels as the plain version (tested over 400 frames). Downbeat Jolt takes about 10 ms at 1080p.
- ✅ 998 tests pass, clippy shows no errors, and the install tests passed on Debian 12, Ubuntu 22.04 and 24.04, Fedora and openSUSE, on amd64 and ARM64.

### ⚠️ Known limitations

- ❌ The voice dip's amount (12 dB), ramps and sensitivity are fixed, and everything that makes sound on the other tracks counts as speech, not only voices.
- ❌ The fade curve belongs to the clip: the two clips of a crossfade cannot have different curves.
- ❌ Not made yet: the depth effects, the face effects, Audio Spectrum Bars and Audio Waveform Line, Motion Smoothing, Drop Shadow, Stop Motion, Edge Wipe, Dip to Color Dissolve, lower thirds and scrolling titles, and the camera looks (Night Vision, Binoculars, CCTV and others). See the roadmap.

## 0.8.1

Effect bundles you can install, a docked Effects Library on the Edit page, 23.976 and the other missing frame rates, and tracks that appear when you drag a clip past the last one. Most of this version was written by GMNEdits.

### ✨ New
- ✅ **Effect bundles:** **File > Import > Effect Bundle...**, or a `.picef` file dropped on the window, installs a zip of effect templates, titles, transitions and look-up tables. A bundle is untrusted input and is read within limits: 64 MB for the file, 256 entries, 16 MB for an entry (read through a cap, so a zip bomb stops there), no entry whose name is absolute, holds `..`, a drive letter, a backslash or a control character, and only `.cube` tables and `.json` descriptors are kept, each checked and brought into range. Effect templates appear in the Edit page's Presets list, titles and transitions in **Effects > Titles** and **Effects > Video Transitions**, and look-up tables in the Color page's LUTs window. A bundle with nothing usable, a corrupt one and one over a limit are refused with the reason. (GMNEdits)
- ✅ **Effects Library:** on the Edit page the top-left **Effects** button opens a library in place of the Bins and the Media Pool, with Video Transitions, Titles, Generators, Effects, Looks and Audio FX, a search box that filters across all of them, and each item added to the clip or timeline with one undo step. **Media Pool** brings the pool back. (GMNEdits, rebased onto the new Edit layout)
- ✅ **More frame rates:** Project Settings and Deliver offer 23.976, 24, 25, 29.97, 30, 48, 59.94, 60, 119.88 and 120. The rates that are not whole numbers are kept exactly (24000/1001, 60000/1001, 120000/1001), so sound no longer slips against the picture over a long timeline at 23.976. A render still starts at 60. (GMNEdits, fixes #57)
- ✅ **New tracks when dragging:** dragging a clip above the top video track or below the bottom audio track makes a new track, and a clip with a linked picture or sound takes its partner along, also onto a new track. The whole drag is one undo step, and with Linked Selection off only the dragged clip moves. (GMNEdits)

### 🐛 Fixed
- 🐛 **Edit page with the Inspector open:** the timeline viewer now stays visible in the centre column (it was hidden behind the Inspector, with the empty source viewer left on screen), and the transport icons of the timeline viewer no longer show blank tooltips. (GMNEdits)

### 🔧 Changed
- 🔧 On the Edit page the **Effects** button opens the Effects Library instead of the Inspector (the clip's own effects are still in the Inspector), and **Media Pool** closes the library instead of opening the import window.
- 🔧 The list of frame rates in `picasso-core` (`Fps::PRESETS`) has ten entries instead of five, in ascending order.
- 🔧 Reading an effect bundle is in `picasso-drp`, next to the project reader.

### ⚠️ Known limitations
- Effect bundles hold Picasso's own descriptors; bundles from other programs are not read. An installed title or transition has the settings its descriptor gives and no more.
- 23.976 and the high rates are offered and exported exactly, but drop-frame timecode is still counted only for 29.97 and 59.94.

## 0.8.0

More of the editor's own tools: 29 sound effects for tracks, 22 more picture effects (141 in all), 18 look transitions (115 transitions), 17 ways for a title to come in, 34 keyframe curves, 12 one-click Looks, markers on the beat, a video layout chooser for new projects and subtitles made from speech (Whisper, run in pure Rust on this computer).

### ✨ New
- ✅ **29 sound effects for tracks:** **Effects > Audio FX** now has five groups next to EQ and Dynamics. **Space:** Reverb (a room with size, damping, width and mix), Chorus, Flanger, Phaser, Echo (repeats with feedback), Slapback, Tremolo, Auto Pan (the sound moves between the speakers) and Stereo Widen. **Texture:** Bitcrush, 8-Bit (steps that grow with the level), Crystalizer, Tape (a slow compressor that rounds off the peaks) and Vinyl (a worn record: lows and highs gone, a wandering speed and crackle). **Transmission:** Megaphone, Muffled, Telephone, Underwater and Walkie-Talkie. **Utility:** Noise Gate, De-Esser, Leveler (brings a quiet voice up to a steady level) and Limiter (nothing gets over the ceiling). **Voice:** Alien, Chipmunk, Deep Voice, Robot, Dark Lord and Wobble. A track holds up to eight in a chain that runs after its EQ and compressor; the new **Effects** tab of the Audio FX window turns each on or off, moves it up or down, resets or removes it and sets its knobs, and the menu adds one to the track of the selected clip. Projects keep them; files from before open as they were.
- ✅ **22 more effects:** **Picasso FX > Glitch:** Block Glitch (blocks jump sideways), Digital Glitch (bands shift and split into colours, with an odd flash), Scanline Glitch (rows jump, every other row darker) and RGB Split. **Film and Light:** Film Burn (a warm blot of light that wanders and flickers), Light Leak (a soft band of orange light that sweeps across), Super 8 (warm, grainy, scratches, a picture that wobbles in the gate), VHS and CRT (a bending screen, colour bleed, stripes, noise), Star Filter (streaks along the diagonals from bright points), Bokeh Dream (bright points bloom into soft discs) and Sparkle (little stars twinkle on the brightest points). **Zoom and Pulse:** Infinite Zoom (the picture repeats inside itself and zooms into the middle), Shockwave (a ring runs out from the middle and bends the picture) and Zoom Punch (a quick zoom in every second that settles back). **Paint:** Oil Paint (brushstrokes that keep hard edges) and Neon Edges (edges glow in their own colour). **Grade:** Cinematic Grade (teal shadows, orange lights), Hue Shift, Brightness, Contrast, Gamma and Saturation. The moving ones follow time, so a clip looks the same at any frame rate.
- ✅ **18 look transitions:** **Effects > Video Transitions > Looks:** Interference Blast (a ring of static that pushes the picture apart), Bubbles (the next picture shows inside rising bubbles), Zoom Swirl, Honeycomb (a hexagon grows in every cell), Ink Bleed (drops that soak into the paper), Kaleidoscope Spin, Lens Flare Wipe, Liquid Smudge, Luma Fade (dark parts change first), Digital Rain (falling green characters), Particle Wind (the first picture blows away as grains), Pixel Swap (big blocks in the middle), Plasma Burn (a glowing front burns the first picture away), Radial Zoom Blur, RGB Displacement, Triangle Mosaic (triangles flip over), VHS Roll and Shatter (shards fly off and fade).
- ✅ **Subtitles from speech:** **Timeline > Create Subtitles from Audio...** listens to the sound of the clip being worked on and puts what is said on a new subtitle track, one undo step. It is OpenAI's Whisper speech recogniser, run in pure Rust on the processor (`candle`): the sound never leaves the computer, and there is no runtime to install. The window picks the model (Tiny, Base or Small, each in an English-only and a many-languages form, 151 to 967 MB), the language (or lets the model hear it from the first speech) and how many words a subtitle holds (3 to 14). A model is downloaded the first time it is wanted, from OpenAI's repository on Hugging Face at a fixed revision, with the system's `curl`, and its files are checked against their SHA-256 before they are kept; a stopped or failed download leaves nothing half-written. The sound is read in windows of 30 seconds, quiet ones are skipped (the model makes up words for silence), the times are kept in order by the reference rules for Whisper's timestamps, long sentences are cut into subtitles of a few words with the time shared out by their length, and the subtitles follow the clip's speed. The work runs on a thread with a progress bar and a Stop button; a clip is read for up to half an hour at a time, and reversed or frozen clips are refused. A sample of speech (a 11 second quote) is read word for word by both the Tiny models in about two seconds.
- ✅ **Keyframe curves:** beside a keyframe in the Inspector, the new **~** button chooses how the value moves to the next keyframe: Straight, Jump (it holds, then jumps), Smooth, Ease, and Sine, Quad, Cubic, Quart, Quint, Expo, Circ and Back (each in, out and in-out), Elastic (it overshoots and rings) and Bounce (it lands and bounces), 34 in all. The curve belongs to the keyframe it starts at, stays when the keyframe's value changes, is one undo step and is saved with the project; a property never goes outside its range, so an elastic opacity stays between 0 and 100%. Cutting a clip in the middle of a curved segment keeps the values at the cut but makes the new first segment straight.
- ✅ **Looks:** **Picasso FX > Looks** adds a stack of effects to the selected clip in one click, after the clip's own effects: Cinematic, Dream, Neon Night, Retro Tape, Sunset Leak, Bling, Glitch Cut, Anime Punch, Beat Drop, RGB Rave, Slow-Mo Drop and Snap. Each effect of a look is an ordinary effect, so it can be changed or taken off in the Inspector.
- ✅ **Markers on the beat:** **Mark > Add Markers on Beats** finds the beat of the sound of the clip being worked on (up to three minutes of it) and puts a marker on each beat of the timeline, the first of every four in another colour and named Bar 1, Bar 2 and so on. A sound with no steady tempo gets a marker on each strong hit. It is one undo step, leaves places that have a marker alone and works at any clip speed (not reversed or frozen clips).
- ✅ **Choose your video layout:** a new, empty project now opens a window to pick its picture size: a platform (YouTube, Instagram, Facebook, TikTok, More), one of its templates (YT Video and Short, IG Reel, Story, Post and Feed, FB Reel, Video and Story, TikTok, Snapchat, X / Twitter, LinkedIn, Square, Landscape, Portrait, Classic) and a quality (4K, 1440p, 1080p, 720p), with a preview of the shape and the size in pixels (1080x1920 for a 9:16 at 1080p). Continue sets the size (one undo, the frame rate stays); Decide later keeps it and the window does not come back for that project. **File > Choose Video Layout...** opens it again, on the layout that matches the project's size now.
- ✅ **Titles that come in:** the Inspector's **Text+** section has an **Animation** list for a title: Fade, Slide Left, Right, Up and Down, Rise, Drop, Zoom In and Out, Pop (goes past its size and settles), Stamp, Spin In, Blur In, Wipe, Typewriter (a letter at a time), Flicker and Glitch In, over a duration of 100 ms to 5 s from the start of the clip. When it is over the title is exactly the plain one; projects from before open as they were.

- 🐛 **Responsive panels (issue #50):** on the **Color** page a divider now sits above the palettes, so the wheels and curves can be given more room (or the viewer more), and the four color wheels grow and shrink with their panel, as round as the smaller of its two stretches allows (about 0.4 to 1.4 of the usual size). The puck of each wheel scales with its wheel. On the **Deliver** page the render settings no longer scroll sideways when their column is narrowed: below the usual width the labels go above their controls, the second radio button and the Browse button go under the first, the tabs share the width, the footer stacks, and text that does not fit is cut with an ellipsis instead of running into its neighbour.
- ✅ **Tracking in the interface** (thanks to GMNEdits): a Track button for Match Move and Stabilization in the Inspector on the Edit page, and window tracking on the Color page, using `picasso-track`.
- ✅ **CPU badge in the viewer:** a small badge shows when a video that was meant for the graphics card is being read on the processor.
### 🔧 Changed
- 🔧 A track's effects (`TrackFx`) can no longer be copied bit for bit because they carry the chain of sound effects; the project file only gains a `chain` entry on tracks that use one.
- 🔧 A keyframe has a `curve` and a title's style has an `animation` and its `animation_ms`; both are left out of the project file when they are not used, so projects from before open as they were and files of this version open in the last one with the curves and animations ignored.
- 🔧 There is a new crate, `picasso-asr` (speech to text), built for the desktop only; it adds `candle` (MIT or Apache-2.0) and `sha2` to the dependencies. The speech models are not in the packages: they are downloaded when first wanted.

### ⚠️ Known limitations
- Subtitles from speech pick the likeliest word each time (no retry at other temperatures) and have no word-by-word timing, so the times of a subtitle inside a long sentence are shared out by the length of its words. The Small model needs about 1 GB of memory and is slow on a processor. A clip is read for up to half an hour at a time.
- Cutting a clip in the middle of a curved keyframe segment keeps the values at the cut but makes the new first segment straight.
- Titles come in as a whole (they do not animate letter by letter or word by word), and there is no way out yet.
- The beat of a clip is found for clips at any speed but not for reversed or frozen ones; the Looks are fixed stacks (they do not pulse with the beat).
- The sound effects of a track stop with its last clip: an echo or a reverb has no tail after it.
- The text of the new windows (video layout, subtitles from audio, the Audio FX Effects tab) is English in every language for now.

## 0.7.0

Picasso Suite 0.7.0 adds 119 more effects (time, keys, repair, colour, distortion, warps, transforms, sharpening, looks, blurs, focus, textures and light), green and blue screen keying, 45 more video transitions and 50 wipes, irises and shapes, 21 generators (gradients, test patterns, noise, grid, countdown, timecode), clips that keep their pitch when their speed changes, HDR video shown with the right colours, and a search for the right graphics card for the video encoders. The project file format is the same as in 0.6.4; a project that uses the new effects or transitions does not open in 0.6.4 or older. 518 of 547 menu entries work (94.70%) and 98 of 126 roadmap items are done (77.78%).

### ✨ New
- ✅ **Green Screen and Blue Screen effects:** **Picasso FX > Key** (and the effect list in the Inspector) takes a green or blue screen out of a clip so the tracks below show through. The colour of the screen is measured on the chroma plane, so a shaded or brighter part of the screen is keyed as well; skin tones and greys stay; the spill of the screen on the subject is pulled back; the clip's own transparency is kept. The strength is the tolerance (30 to start). Not yet: a custom screen colour, edge softness and spill amount (an effect has one strength).
- ✅ **20 more effects:** **Picasso FX > Color:** Exposure, Posterize, Vibrance (muted colours first, skin tones half as much), Duotone, Flicker; **Key:** Luma Key (takes out the dark); **Distort:** Twirl, Bulge, Pinch, Kaleidoscope, Mirror Split, Tile, Camera Shake (with motion blur); **Stylize:** Scanlines, Halftone, Hexagon Pixelate, Dot Pixelate, Pencil Sketch, Abstraction, Prism. Each has the one strength every effect has, which drives its main setting (Twirl's angle, Posterize's levels, Camera Shake's size, ...); the other settings sit at their usual values, and sizes follow the picture's height. Flicker and Camera Shake follow the frame number at 24 frames a second. 6 ms to 60 ms for a 1080p picture on a 32-core computer, Pencil Sketch about 160 ms and Abstraction about 200 ms.
- ✅ **7 blur and focus effects and the Blur Dissolve transition:** **Picasso FX > Blur:** Box Blur, Radial Blur (a spin about the middle), Zoom Blur (streaks towards the middle), Tilt-Shift (a sharp band across the picture, blurring away from it in three steps), Lens Blur (a disc of light, bright spots spreading into bright discs), Noise Reduction (a bilateral filter: noise goes, edges stay) and Unsharp Mask. Spin and Zoom Blur average 24 samples along their path, in two passes when the path is long; samples past the edge repeat it. The other blurs of the list (Gaussian, Directional, Diffusion) were already there. **Effects > Video Transitions > More Transitions > Blur Dissolve:** both pictures blur, most in the middle, while they dissolve. The box passes of every blur now run on every core (Box Blur, Tilt-Shift and Unsharp Mask 55 to 170 ms for a 1080p picture on a 32-core computer; Radial, Zoom and Lens Blur 200 to 270 ms).
- ✅ **12 motion transitions:** **Effects > Video Transitions > Motion**: Slide Out Left, Right, Up and Down (the outgoing picture slides away and uncovers the next), Barn Door Vertical and Horizontal (the picture opens like a barn door from the middle) and the same two reversed (the doors close), and Split Horizontal and Vertical (the two halves of the picture move apart in opposite directions, the next picture coming in behind each) and the same two reversed.
- ✅ **3 dissolves:** **Effects > Video Transitions > More Transitions**: Additive Dissolve (each picture at full strength from its half on, so the middle is the sum, back to normal at both ends), Non-Additive Dissolve (the brighter of the two pictures per colour) and Smooth Cut (hides a jump cut by morphing the outgoing picture into the incoming one along the motion between them, found by block matching at a small size; use it on a short transition of 2 to 6 frames; about 32 ms for a 1080p frame). Where no motion is found Smooth Cut is a plain dissolve.
- ✅ **29 more video transitions:** **Effects > Video Transitions > More Transitions**: Brightness Flash, Zoom In, Zoom In and Out, Crash Zoom, Rotate, Rotate 90, Noise Dissolve, Glitch, Camera Shake, Circles, Flip 3D, Slice Push, Warp, Drop Warp, Tunnel of Light, Burn Away, Slide and Pan in four directions each, Fall and Bounce, Film Strip, Foreground Wipe, Paint On and Round and Down. Each is the outgoing picture at its start and the incoming one at its end (checked for all 29), drawn pixel by pixel on the processor on every core (6 to 37 ms for a 1080p frame on a 32-core computer). Saved in the project and in OpenTimelineIO by name; Final Cut XML and AAF files get a dissolve of the same length. The sound at the cut still cross-fades.
- ✅ **11 effects that read other frames of the clip:** **Effects > Picasso FX > Time**: Echo (the frame and three fainter echoes of it), Strobe (holds every third frame), Motion Trails (a fading trail of earlier frames, the lightest wins), Smear (the frame averaged with the two before and after it), Motion Blur (blurs along the motion measured to the next frame and from the last one, like a shutter), Deflicker (pulls the frame's brightness toward the average of the frames around it), Color Stabilizer (matches the frame's colour to the first frame of the clip), Frame Replacer Previous, Next and Mix (swap a damaged frame for its neighbour) and Automatic Dirt Removal (dust and hairs that show in one frame only are filled from the frames around it). The compositor draws the clip at the frames an effect asks for, so the viewer, playback and export show the same picture for the same frame, and a frame past either end of the clip is the nearest one it has. About 5 frames beyond the current one are the most any of them reads.
- ✅ **29 more effects:** **Effects > Picasso FX > Restore**: Despill Green, Blue and Red, Gamut Limiter to Rec. 709 and to DCI-P3 (pulls the colours of a wide-gamut picture back inside the smaller gamut, keeping their brightness), Contrast Pop (local contrast), Fringe Fix Red and Blue and Defringe (lens colour fringes), False Color Exposure, Thermal and Rainbow, Dehaze (the dark channel prior), Deband, Dead Pixel Fixer, and Beauty with Beauty Skin Only. **Picasso FX > Stylize** gains Colored Border (square and rounded), Chromatic Aberration, Edge Detect (and inverted), Emboss, Stroke (outside and inside), Watercolor, and Stylize Relief, Ink Outline and Cutout. One strength each; the slowest (Watercolor) takes about half a second for a 1080p picture on this computer.
- ✅ **17 more keys:** **Effects > Picasso FX > Key**: Red, Magenta, Cyan and Yellow Screen (chroma keys for screens of other colours), HSL Key for each main hue (Red, Yellow, Green, Cyan, Blue, Magenta: takes out a range of hues that is saturated enough and not too dark or light), 3D Keyer Green, Blue, Green and Blue, and Red (takes out colours near the given ones in a space of chroma and brightness, with a soft edge), and Matte Shrink, Matte Grow and Matte Soften (move or soften the edge of the transparency of a keyed picture; when it grows the new rim takes the colour of the picture next to it). With Green Screen, Blue Screen and Luma Key, 20 keys in all. For the HSL and 3D keys the strength is how wide a range goes; 0 switches them off.
- ✅ **2 sharpen effects:** **Effects > Picasso FX > Sharpen**: Sharpen Edges (sharpens only the real edges, leaves flat areas and fine texture alone, and caps the change at any pixel so there are no halos) and Soften and Sharpen (softens fine texture such as skin pores while sharpening the larger edges). One strength each, 0 at nothing, 50 at the usual look, 100 at twice that.
- ✅ **8 transform effects:** **Effects > Picasso FX > Transform**: Feathered Crop (all four edges, or only the left, right, top or bottom, with a soft feather running inwards; 100 cuts away a third of the picture) and Collage 2x2, 3x3 and 4x4 (the picture again and again in a grid of tiles with a soft shadow; the strength is the space between the tiles). A strength of 0 switches an effect off, so a collage at 0 shows the whole picture.
- ✅ **13 warp effects:** **Effects > Picasso FX > Warp**: Lens Barrel and Lens Pincushion (the corners of a barrel are left clear), Ripple (rings of waves from the middle), Wave and Vertical Wave (straight waves), Horizontal Bow and Vertical Bow, Square Bulge and Square Pinch (a dent that follows a square), and Corner Pin Left, Right, Top and Bottom (a perspective tilt that makes one side look farther away, with smooth edges). One strength each, 0 at nothing, 50 at the usual look, 100 at twice that. Ripple and Wave move with the clip's frame number.
- ✅ **6 light effects:** **Effects > Picasso FX > Light**: Light Rays (bright areas cast rays away from the middle of the picture), Bloom (wide layered soft light around highlights), Halation (the reddish halo film shows around bright edges, kept off the highlight itself), Lens Flare (a drawn flare: glow, six streaks, a halo ring and five ghosts along the lens axis), Aperture Diffraction (six starburst spikes from the bright lights) and Lens Reflections (faint coloured copies of the lights, mirrored through the middle). One strength each, 0 at nothing, 50 at the usual look, 100 at twice that. Light is added to the picture and raises its transparency with it, so it also shows over clear areas. About 20 to 290 ms for a 1080p picture on this computer; the ones that trace long paths work at half size.
- ✅ **6 texture effects:** **Effects > Picasso FX > Texture**: Fast Noise (cloudy noise laid over the picture with the Overlay blend), Texture Pop (makes the fine texture of surfaces stand out without touching the large tones, less in highlights and at black), Detail Recovery (brings back detail in crushed shadows and bright highlights), Analog Damage (worn videotape: line jitter, colour bleed, noise, a tracking error band, scanlines), Film Damage (dirt, scratches, vignette, softness, gate weave, flicker) and JPEG Damage (blocks, banding and blotchy colour of a badly compressed picture). One strength each, 0 at nothing, 50 at the usual look, 100 at twice that. The damage effects are repeatable: the same frame always draws the same way, so exports match the preview. Drawn on every core.
- ✅ **21 generators:** **Effects > Generators** adds pictures made from a formula to the media pool: More Gradients (four-colour, vertical, diagonal, radial), Test Patterns (full-field and EBU colour bars, grey ramp, grey scale, 100 mV steps, YCbCr ramp, and the three HDR colour bars of ITU-R BT.2111 with the values printed in the standard), and Patterns and Utilities (noise and colour noise that change every frame, a slowly moving noise gradient, grid, rectangle and ellipse window, a countdown from 10 and a timecode burn-in). They scale to any picture size, are saved in the project and in OpenTimelineIO files, and are drawn on every core.
- ✅ **50 wipes, irises and shapes:** **Effects > Video Transitions > Wipe**: Wipe and Push in four directions each, Band Wipe (horizontal, vertical, and both bilinear), Center Wipe, Clock Wipe, Radial Wipe, Spiral Wipe, Venetian Blind Wipe, X Wipe; **Iris**: Arrow (up, down, left, right), Cross, Diamond, Eye, Hexagon (flat and vertical), Oval (wide and tall), Pentagon (up and down), Square, Triangle (up, down, left, right); **Shape**: Box from each of the four corners and four edge middles, Heart, Star (5, 4 and 6 points), Triangle Left and Right. Each is the outgoing picture at its start and the incoming one at its end (checked for all 50); the irises and shapes grow from the middle to reach the farthest corner exactly at the end. Drawn pixel by pixel on every core.
- ✅ **Clips keep their pitch when their speed changes:** a clip played faster or slower (0.1x to 16x, forward) is time-stretched (WSOLA) instead of resampled like tape, so a 1.5x clip stays at the same note. Reversed clips and speeds outside that range still play like tape.
- ✅ **HDR video:** pictures tagged HLG, PQ (HDR10) or BT.2020 are mapped to the SDR BT.709 timeline when they are decoded (highlights rolled off smoothly, BT.2020 colours converted), so phone HDR footage no longer looks flat and grey. Untagged video is untouched.
- ✅ **Motion tracking maths (`picasso-track`):** a point tracker, a planar tracker, homography fitting with RANSAC and a frame-to-frame stabilisation analysis, with 23 tests. Nothing in the interface uses it yet.

### 🐛 Fixed
- ✅ **HD video was read with the wrong colour matrix:** the picture converter reads every YUV picture as BT.601 unless told, so BT.709 video (all HD) came out with its saturated colours off by tens of levels (pure red read as 229, not 255). The converter is now told each picture's own matrix (BT.709, BT.601, BT.2020) and range, and a picture with no tag is taken as BT.709 from 720 lines up. A test makes clips with each matrix and checks the colours.
- ✅ **The generators read the wrong frame:** the frame number was cut down from the time, so frame 13 at 24 frames a second was read as frame 12 (noise did not change on that frame and a timecode burn-in showed the frame before). It is rounded now.
- ✅ **A reversed clip keeps its pitch** when its speed is not 1x, like a forward one (the sound is stretched on the sound read backwards). A speed ramp is made of clips, and each of them keeps its pitch.
- ✅ **Flicker, Camera Shake, Ripple and Wave follow the project's frame rate,** not a fixed 24 frames a second.
- ✅ **Graphics card encoders on a computer with two cards:** VA-API opened only the default card, which is not always the one that can encode (a processor's graphics beside a separate card). The check now tries the default card and then every `/dev/dri/renderD*`, each without and with the low-power mode, remembers the way that works for each encoder, and the export uses it. Decoding on the card also falls back to any card that opens. Checked by tests and on a computer with one card; a second card has not been tried.

### ⚠️ Known limitations
- ❌ **Keys:** a key colour cannot be picked from the picture (Custom Key Color and the viewer eyedropper need controls in the viewer), so a custom screen colour, a chosen HSL hue and chosen 3D Keyer colours are fixed presets; there is no matte view; spill removal is only for green and blue screens.
- ❌ **Transform group:** a separate Transform effect is not added, as Picasso's clips already move, scale and rotate in the Inspector; Match Move and Surface Tracker need the tracking controls (the tracking maths is in, but not connected to the interface); Video Collage has fixed columns, rows, spacing shape and shadow.
- ❌ **Time effects:** they read the clip's footage and colour grade at the other frames, not the effects before them in the stack; Dust Buster and Patch Replacer (which need a region you place) are not ported; Motion Blur cannot follow a thing that moves more than about 40 percent of the picture's width between frames.
- ❌ **Warper:** the grid of points you move by hand is not ported; it needs controls in the interface. Corner Pin has four fixed tilts, not four free corners.
- ❌ **Generators:** colours are stored, but sizes, line widths, noise scale and the countdown start (10 seconds) are fixed.
- ❌ **Smooth Cut:** the motion search has a limited reach (about 40 percent of the picture's width) and follows the large moves of the picture, not small things moving over a still background.
- ❌ **Transitions:** the 45 more transitions and the 50 wipes use fixed settings (zoom amount, glitch strength, blur size, wipe border and feather, band count and so on); a transition has a kind and a length only. On a computer with few cores the heaviest (Pan, Glitch, Burn Away) are several times slower than the figures above.
- ❌ **Keying and the 119 effects** have fixed settings besides their strength (a custom screen colour, Twirl's radius, Halftone's dot size, Duotone's colours, the blurs' centres, Tilt-Shift's band, Lens Blur's highlights); that needs new controls in the Inspector.
- ❌ **Blurs** repeat the edge of the picture instead of spreading past it, and Lens Blur does not scale a large disc down first, so a very large radius at 4K costs more than the figures above.
- ❌ **Windows and macOS:** the new Rust is plain Rust with no platform code except the graphics card search (VA-API, Linux only; elsewhere it finds nothing and changes nothing). The colour, tracking and project code was checked for Windows, macOS and the browser build; the parts that link FFmpeg (decoding, export, the interface) are built and tested on Linux here, and on Windows and macOS by the release build.
- ❌ **All of the above** are checked by tests, not by hand on real footage in the program.

## 0.6.4

Picasso Suite 0.6.4 adds four effects (RGB Mixer, Color Temperature, Directional Blur and Diffusion), effect presets, and a check that refuses a damaged project file and points at the newest autosave. The project file format is the same as in 0.6.3; a project that uses the new effects does not open in 0.6.3 or older. Contributed by GANESH NIKAM, with review fixes.

### ✨ New
- ✅ **Four effects:** RGB Mixer (a 3 x 3 channel matrix, starting as the identity), Color Temperature (one shift from cool to warm, 0 changes nothing), Directional Blur (along an angle) and Diffusion (a soft glow). Added from **Picasso FX** in the menu like the others; the Inspector has their controls, a Reset for each effect, and larger text in the effects area.
- ✅ **Effect presets:** **Save Current...** in the Inspector keeps the selected clip's whole effect stack in the data folder (`presets/effects/<name>.json`), and the saved presets are listed under **Presets**; a click replaces the clip's effects as one undo step. Names are cleaned for use as file names, files over 1 MiB are not read, values from a preset file are kept in range, and a clip still holds at most 16 effects.
- ✅ **About:** a credits line under a shift-click on the version number.

### 🐛 Fixed
- ✅ **Effect presets are listed and load back:** a saved preset was written without its `.json` ending, so the list never showed it and it could not be applied. Files are saved as `<name>.json` now; names that are empty, only dots, too long or a Windows device name are refused, files over 1 MiB and anything that is not a plain file are not read, at most 500 are listed, and the Inspector keeps the list instead of reading the folder on every repaint.
- ✅ **Effects from a preset or a hand-edited file are kept in range:** replacing a clip's effects (`SetEffects`) and loading a preset run each effect's value checks and the 16-effect cap, so a bad number in a file cannot reach the renderer.
- ✅ **Color Temperature at 0 changes nothing:** the 6600 K point is exactly white; it tinted the picture slightly before.
- ✅ **Directional Blur is bounded and takes any angle:** the angle wraps, a bad value reads as 0, and the work for each pixel is limited (offsets worked out once, at most 33 samples).
- ✅ **A damaged project file is refused with a way back:** opening a project runs SQLite's own integrity check first; a truncated or damaged file is not opened half-read, and the message names the newest autosave copy to recover from. Projects that are not damaged open as before.
- ✅ **Playback:** a hardware decoder that cannot open falls back to a decoder on the processor prepared up front, so the clip does not fail or stall; the fallback is noted once in the session log.
- ✅ **Tests and checks:** a project that is truncated, malformed or of the wrong kind is refused, not panicked on; an autosave cut short by a crash is refused, not "recovered"; the software H.264 export writes exactly 24 frames in a second; the CI runs clippy on the crates a change touches.

### ⚠️ Known limitations
- ❌ **Memory with hardware decoding:** the processor decoder prepared up front is a second decoder for every clip that plays on the graphics card, which takes more memory on a timeline with many clips. System Preferences > Decode Options turns hardware decoding off.
- ❌ **The effects and presets** are checked by pixel tests and by tests of the files, not by hand on every control.
- ❌ **The packages** were built and started by the release checks, not tried by hand on real Macs, Windows or Linux desktops.

## 0.6.3

Picasso Suite 0.6.3 makes **File > Media Management...** cover the whole media pool, and fixes two Linux problems in the window library: files dragged from the file manager on a Wayland desktop that were lost without a word, and a crash when the X server could not list the monitors. Both Linux fixes are checked by tests and by building for Linux, but have not been tried on a Wayland desktop or on the Intel graphics that crashed. The project file format is the same as in 0.6.2.

### ✨ New
- ✅ **Optimised Media covers the whole media pool:** **File > Media Management... > Optimised Media** lists every video of the media pool, used on a timeline or not (a file imported twice once), as Resolve does; **Optimise All** makes a copy of each, **Delete Copies** deletes this project's copies of them (the other projects' copies stay) and **Delete All** deletes every project's. The viewer already read a copy for any video of the pool; only the list and the buttons were limited to what the timelines use. Archive Project still copies only the files the timelines use. Asked by GANESH NIKAM.

### 🐛 Fixed
- ✅ **macOS: the Apple silicon app is built on macOS 15:** GitHub retired the macOS 14 machines it was built on (they refused jobs from October and are gone on 2 November 2026), so it is built on macOS 15 like the Intel app, whose libraries already needed macOS 15; the Apple silicon app needs macOS 15 or newer now too (the build log shows 67 of its files asking for macOS 15.0, the 3 others for 11.0), so a Mac on macOS 14 or older stays on 0.6.2.
- ✅ **Linux, Wayland: files dragged from the file manager are no longer lost silently:** the window opens through XWayland on a Wayland desktop, and winit's X11 drag and drop gave up on the whole drag for one thing it could not read, or dropped nothing when the drop came before the file manager's list of files did (slower for a large batch). The program now uses winit 0.30.13 with that part changed (`third_party/winit`, see `PICASSO.md` there): each file in the list stands alone (a name that is not UTF-8, `file://localhost/`, a NUL at the end, a file that is gone no longer spoil the others), a drop that comes before the list waits for it, and every way a drag can still fail is a warning in the session log (`PICASSO_LOG=debug` for more), with the reason. **File > Media Management...** has a note about it on Wayland. The change is checked by tests of the list reading and by compiling for Linux; it has not been tried on a Wayland desktop. Reported by GANESH NIKAM.
- ✅ **Linux: the program no longer closes when the X server cannot list the monitors:** a `RandrBadCrtc` answer (seen on Intel graphics, even at the start) made winit panic with "Failed to get monitor list"; the four places that did it now log a warning and carry on (`third_party/winit`, see `PICASSO.md`). Reported by GANESH NIKAM.
- ✅ **Linux, Wayland: a note on lost drops:** **File > Media Management...** says on a Wayland desktop that files dragged from the file manager may not arrive, and points at **File > Import** and a session on Xorg.
- ✅ **Tests that make a video or a tone no longer fail at random:** the tests that write a file with ffmpeg wrote the same file in the temp folder and ran at the same time, so one could read it while another rewrote it; each test has a file of its own now.

### ⚠️ Known limitations
- ❌ **The Wayland drop change and the monitor crash fix** have not been tried on a real Wayland desktop or on the Intel graphics that crashed: they are checked by tests of the list reading and by compiling for Linux only. A large drag can still lose files; the session log says why.
- ❌ **A native Wayland window** still takes no dropped files (winit 0.30), so the window opens through XWayland until winit supports it.
- ❌ **The Apple silicon app needs macOS 15 or newer:** a Mac on macOS 14 or older stays on 0.6.2.
- ❌ **Optimise All** now makes a copy of every video of the media pool, which takes long on a big project (Cancel stops it); Archive Project still copies only the files the timelines use.
- ❌ **The packages** were built and started by the release checks (the Linux ones in containers, the macOS ones on GitHub's machines), not tried by hand on real Macs or Linux desktops.

## 0.6.2

Picasso Suite 0.6.2 is the biggest update since 0.6.0: the program can be shown in 39 languages (**Help > Language**, kept for the next start), videos can have small Optimised Media copies for smooth scrubbing, work is saved by autosave and can be recovered, missing media can be relinked and a project archived, and the updater is safer. It also fixes exports that read back one frame short and menus that did not open on two pages. The project file format is the same as in 0.6.1.

### ✨ New
- ✅ **Auto Align Clips > Based on Waveform:** select two clips or more (a picture and its linked sound count once) and the same sound lands on the same timeline frame: the earliest clip stays and the others are placed from how their sound lines up with its, comparing up to a minute of each clip from the frame it shows (so slipped clips line up by what they show). It works for sound recorded by different microphones at different levels, a camera against a recorder, say. If a clip shares no clear sound with the first, nothing moves and the message says which clip. Reversed, frozen and re-timed clips are refused; it is one undo step.
- ✅ **Autosave and recovery:** while a project has changes that were not saved, a copy of it is written every minute beside the project file (`shot.picasso.autosave`, with the two before it), or in the data folder for a project that was never saved. Opening a project whose copy is newer asks "Recover unsaved changes?"; **Recover** opens it with the project's own file kept as the place it saves to, and **Discard** deletes the copy and leaves the project file alone. A save, or Exit without saving, deletes the copies. A crash or a power cut now costs at most a minute of work.
- ✅ **Relink missing media:** right-click a clip in the Media Pool and choose **Relink Missing Media...** (or use **File > Media Management...**) to choose the folder the files moved to. Files are matched by name, and only when exactly one file under the folder has that name: a name that appears twice is reported, never guessed, because relinking to the wrong take is worse than not relinking. A relink is one undo step, and the new file is what plays.
- ✅ **Archive a project:** **File > Media Management... > Archive Project...** copies the files the timelines use into a folder (`<chosen>/<project>/media/`) and writes a copy of the project there that points at them, so the folder can be moved, handed over or backed up as one thing. The project you are editing is not changed. Files that are missing are reported and the rest are still archived.
- ✅ **Help > Language:** the menus and the pages can be shown in Español, Português (de Portugal), Français, Deutsch, Italiano, Nederlands, Polski, Türkçe, Svenska, Norsk, Русский, Українська, Ελληνικά, Dansk, Suomi, Bahasa Indonesia, Čeština, Slovenčina, Română, Magyar, Hrvatski, Bosanski, Српски, Català, Eesti, Latviešu, Lietuvių, Íslenska, Lëtzebuergesch, Shqip, Filipino, Tiếng Việt, 한국어, বাংলা, ไทย, 中文, 日本語, العربية and हिन्दी; English (Default) is the one chosen until another is. The choice is kept in `preferences.txt` and is back at the next start. Every language has every menu entry and the text the pages show (about 190 pieces of text each: the Media, Cut, Edit, Fusion, Color, Fairlight and Deliver pages, the Render Settings tabs, the Inspector and Mixer headings). A translation never makes the text wider than the English: a word that is too long for its place is a short form (`Arch.` for File in Spanish, `Export. rápida` for Quick Export) that is still clear, and text is never drawn smaller than the text around it. The update window and the frame-rate question ("Change Project Frame Rate?") are translated too, sentences with a version or a frame rate in them included (`{}` in the tables marks the piece). A text with no translation yet (the other dialogs, a tooltip, a status message) shows in English. Chinese, Japanese and Arabic come with fonts of their own (Noto Sans SC, JP and Arabic, cut down to the characters those languages need, about 3 MB together); Japanese uses half-width katakana (`ﾌｧｲﾙ`) where the full-width word would not fit, and Arabic is joined and set in reading order when the table is made, because the text drawing sets letters one by one from the left (the layout of the pages is not mirrored, and a sentence that wraps over several lines in Arabic reads in the wrong line order). Hindi, Bengali and Thai are shaped at build time too (conjuncts, vowel signs and marks are set by HarfBuzz and each word becomes one glyph of a font made for it, `scripts/i18n/devanagari.py`); Korean uses its own font (the 2,350 common syllables and the ones the tables use). `scripts/i18n/nums.py`, `derive.py` and `addlang.py` make adding a language a matter of one numbered file.
- ✅ **Optimised Media:** small H.264 copies of the video files a timeline uses (at most 1280 pixels on the long side, a key frame every 8 pictures, no B-frames), made once and kept in the data folder for every project, so scrubbing and playing 4K and long-GOP clips is smooth. **Playback > Use Optimised Media** turns them on and off (the choice is kept; an OPTIMISED badge shows in the viewer while the copies are read), and **File > Media Management... > Optimised Media** lists the files, makes the copies (**Optimise All**) and deletes them. A copy is used only while its file has the same size and date; exports read the originals unless **Use proxy media** is ticked on the Deliver page. Thanks to GANESH NIKAM.
- ✅ **Update window and frame-rate question translated:** the update window and "Change Project Frame Rate?" (with sentences that hold a version or a frame rate) are in all 39 languages.

### 🐛 Fixed
- ✅ **Optimised Media: Cancel, and variable frame rate:** **File > Media Management... > Optimised Media** has a **Cancel** button that stops the copy being made (its partial file is removed) and forgets the ones waiting; the copies already made stay. A file whose frame rate is not fixed (a phone or screen recording) is no longer given a constant-rate copy, whose pictures could be a frame off: it is read as it is and listed as "Read as it is".
- ✅ **Edit page Inspector scroll:** the Inspector's scroll area had the same id as another list on the page, so dragging its bar moved the other list and the mouse wheel did not scroll the Inspector. It has its own id now, and a test checks that no page draws two widgets with one id. Reported by a tester on CachyOS.
- ✅ **Edit page Effects button:** it no longer jumps to the Fusion page; it opens the Inspector, where a clip's effects are added and ordered.
- ✅ **Exported files no longer read back one frame short:** the encoder gave the last video packet no duration, so 24 frames at 24 fps had a length of 23/24 s; every packet now carries one frame. Thanks to GANESH NIKAM.
- ✅ **Recovering a copy that cannot be read:** Autosave no longer says it recovered a copy that is not a project (the project was marked changed with changes that never existed); it names the file and points at Discard. Thanks to GANESH NIKAM.
- ✅ **Optimised media, made safer:** the index of copies can only name files inside the copies folder (an edited index could make Delete Copies remove another file), two paths that hash alike never share a copy (the hash is 64 bits and a taken name is not reused), a file name with a tab or a line break keeps no copy, and copies that were never finished (the program closed while one was being made) are swept at the next start when they are an hour old.
- ✅ **Updater hardened:** the update is downloaded over HTTPS only (redirects included), a package name from GitHub must be a plain file name, and the folder it is downloaded to has a name nobody can guess and is private to the user (a `.deb` or `.rpm` is installed with `pkexec` after the download, so another user could have swapped the file in a shared `/tmp`).
- ✅ **Help menu:** the first menus (File to Timeline, or all of them on the Media page) did not open on the Media and Deliver pages, in any language; the menu row is now above the pages' layers. A long submenu such as Help > Language is a short window that scrolls.

## 0.6.1

Picasso Suite 0.6.1 plays smoother on Windows and in 4K and at 60 fps, adds Auto Align Clips by timecode and the six Hue/Sat/Lum curves on the Color page, and fixes what the pull requests since 0.6.0 left open. Much of it is GANESH NIKAM's work. Packages for Windows, macOS and Linux (x86_64 and ARM64).

### ✨ New
- ✅ **Audio > Auto Align Clips > Based on Timecode:** select two or more clips and choose *Audio > Auto Align Clips > Based on Timecode*. The clips move so that the same source timecode falls on the same timeline frame: the clip with the earliest timecode stays where it is, and the others line up with it. A clip's first shown frame counts from the file's start timecode plus its source in, so slipped clips still line up. The start timecode is read from the video stream's metadata (the `tmcd` track of a QuickTime file) or the file's metadata, kept on the media item, and counted the way drop-frame files do at every tenth minute. Thanks to GANESH NIKAM for the pull request.
- ✅ **Color page hue/sat/lum curves:** the six Hue vs Hue, Hue vs Sat, Hue vs Lum, Lum vs Sat, Sat vs Sat and Sat vs Lum curve buttons in the Curves panel now work. Drag on the graph to bend hue, saturation or luminance by how far the curve is from straight; the histogram behind it keys the same value, and the curves are saved per node.
- ✅ **New Effects Clip:** a transparent clip whose color grade and effects apply to the composite of all tracks below it, like DaVinci Resolve's Effects Clip. Add one from the Timeline menu (`Alt+Shift+E`) or the Clip toolbar; it lands on a free video track above the clips at the playhead. Drag on its grade in the Color page or add effects in the Inspector to process everything underneath.
- ✅ **Exit Picasso Suite?:** closing the window (the close button, File > Quit, Alt+F4 or the taskbar) with changes that were not saved asks "Do you really want to exit, without saving?" in the same box as "Change Project Frame Rate?". **Exit without saving** closes the program; the red **Save Project** saves as File > Save Project does (to the project's file, or after asking where on the computer to put it) and closes once the project is written; if the save is cancelled or fails the program stays open, and Escape leaves the box. A project with nothing to save closes at once.

### 🛠️ Fixed
- ✅ **Smoother playback at 60 fps and in 4K, above all on Windows:** the decoder copied each whole decoded picture (12 MB at 4K) twice, once to keep it and again on every request, and wrote every converted picture into a new allocation; it now keeps the picture it decoded, converts into one reused buffer, and a picture asked for again (24 fps footage in a 60 fps project asks for each picture two or three times) is not converted again. On a Ryzen 9 5950X, 4K 60 fps pictures take 7 ms instead of 15 ms, and 1080p 24 fps footage in a 60 fps project half as long.
- ✅ **The graphics card is used only where it is faster:** copying pictures off the card is slow with Direct3D 11 (10-bit 4K HEVC took 21 ms a picture on an RX 7800 XT against 9 ms on the processor, and jumping to another place took three times as long). While a file plays, the first pictures are timed on the card, and when they take more than 6 ms the processor is tried and the faster way is kept for that file for the rest of the run. System Preferences > Decode Options still turns the card off or on.
- ✅ **Audio > Auto Align Clips > Based on Timecode, drop-frame:** the drop-frame rule counts two (or four at 60 fps) skipped frame numbers every minute but every tenth, the way broadcast files do, so aligning clips keeps their frames.
- ✅ **Color page scopes no longer block the interface:** the histogram, waveform, vectorscope and parade are measured on a background thread, so the 6 ms a frame of pixel reads no longer stalls clicks, drags and scrolling.
- ✅ **Color page scopes and curve histogram:** a scope or the histogram behind the curves could stay empty or out of date, because each of the two threw away the other's finished measurement; they are kept now, and the page redraws as soon as one is ready.
- ✅ **Hue vs Lum, Hue vs Sat and Hue vs Hue leave greys alone:** a grey pixel has no hue and was treated as red, so a bump at red also changed greys, white and black. Hue curves now count for less the less colour a pixel has.
- ✅ **Hue/sat/lum curves are about twice as fast:** they are sampled once for a picture instead of being worked out again for every pixel.
- ✅ **Auto align by timecode, other frame rates:** a start timecode counted at the file's own frame rate (25 fps footage in a 24 fps project) is turned into the project's rate on import instead of being refused or read wrongly.
- ✅ **Auto align by timecode, bad files:** a timecode with an absurd hour count is refused instead of overflowing.
- ✅ **Auto align by timecode, linked sound:** a clip's linked sound moves with it, so lining pictures up by timecode no longer leaves their sound behind. A reversed clip lines up by the frame it shows first.
- ✅ **New Effects Clip, one shortcut and a clearer export note:** `Alt+Shift+E` was given to two menu entries (Timeline and Clip); it is on the Timeline entry only. Exporting XML or AAF says that an effects clip's grade and effects are not carried, as no other editor is given them.

### 🔒 Security
- ✅ **Checked, nothing found to fix:** media paths still refuse `http:`, `concat:`, `subfile` and network paths in every decode and audio open, the updater downloads only from this project's GitHub releases, the render queue's script setting is not saved in project files, and Resolve zips, projects and images are read within size and count limits. The one gap found, a timecode with an absurd hour count, is closed (see Fixed).

### 🚧 In progress
- 🚧 **Tested in other editors:** Media Composer, Pro Tools, Premiere and Final Cut Pro 7 themselves still need people to try the AAF and XML files; send a report if one refuses a file.
- 🚧 **Intel VA-API decoding on Linux:** waiting for confirmation on the Intel machine that reported it (issue [#21](https://github.com/fabox-os/Picasso-Suite/issues/21)).
- 🚧 **Flatpak Check for Updates test:** the release container has no `flatpak-session-helper`; it stays non-blocking until a release has passed it.
- 🚧 **Playback on other computers:** the 0.6.1 timings are from a Ryzen 9 5950X with a Radeon RX 7800 XT; reports from other Windows computers, above all with NVIDIA or Intel cards, are welcome.

### ⚠️ Known limitations
- ❌ **Auto align by waveform** is not made yet; only timecode is.
- ❌ **A file switching from the graphics card to the processor** stutters once, for 0.1 to 0.3 seconds, the first time it plays in a run.
- ❌ **An effects clip's grade and effects are not carried** to XML or AAF (the export says so); OpenTimelineIO keeps the clip.
- ❌ **Exit Picasso Suite?** is asked only when there are unsaved changes; a project with nothing to save closes at once.
- ❌ AAF speed changes and markers, nested sequences from other editors, the IMF and Pro Tools presets, a signed macOS app and the newer Flatpak runtime are still to do (see 0.6.0).

### 🙏 Thanks
- Thanks to GANESH NIKAM ([@GMNEdits](https://github.com/GMNEdits)) for:
  - ✅ Audio > Auto Align Clips > Based on Timecode ([#27](https://github.com/fabox-os/Picasso-Suite/pull/27))
  - ✅ The six Hue/Sat/Lum curves on the Color page, with the clippy cleanups and the Color page scopes measured on a background thread ([#28](https://github.com/fabox-os/Picasso-Suite/pull/28))
  - ✅ New Effects Clip, and auto align taking a clip's linked sound with it ([#29](https://github.com/fabox-os/Picasso-Suite/pull/29))

## 0.6.0

Picasso Suite 0.6.0 brings timelines in from other editors as well as out: Final Cut Pro 7 / Premiere / Resolve XML and Avid AAF files open on a new timeline, with their clips matched to the media. Paste Mix to Current Track, audio scrubbing and Bounce Selected Tracks work, the Edit page's track buttons take clicks and its tracks scroll, and the graphics check says whether video decodes on the graphics card. Much of it is GANESH NIKAM's work (pull requests #19 to #26). Packages for Windows, macOS and Linux (x86_64 and ARM64).

### ✨ New
- ✅ **XML and AAF import:** File > Import > Timeline (or dropping the file on the window) reads a Final Cut Pro 7 / Premiere XML sequence (Resolve exports the same) or an AAF composition (Avid Media Composer, Pro Tools, Premiere, Resolve) onto a new timeline, as one undo, the way OpenTimelineIO files are: clips are matched to the media pool by path, then by name, files not in the pool are imported, and files not on this computer are kept offline. XML brings gaps, dissolves, speed changes, reverse, freeze frames, disabled clips, turned off tracks and markers; AAF brings each clip through its master clip to its file's address, fillers and dissolves on their cut points. A stereo pair is one sound clip, and other frame rates are converted. An `.xml` file that is not a sequence is still read as a Resolve XML export, for its media.
- ✅ **Edit > Paste Mix to Current Track:** pastes only the sound of the copied clips onto the current sound track (the one the selected clip is on, or the first unlocked one), the first clip at the playhead and the others at their offsets, as one undo. A video brings its sound and not its picture; a video whose sound is a linked clip of its own brings that clip only, so it is not heard twice. Thanks to GANESH NIKAM.
- ✅ **Clip > Enable / Disable Audio Scrubbing:** with it on, dragging the playhead by a ruler (Edit, both Cut timelines, Fairlight) plays a tenth of a second of the mix at each new place, through the same mix as playback (volume, mute, solo, levels). It is on by default, kept in the preferences, and also in System Preferences > Playback. A scrub is heard but not counted by the loudness meter. Thanks to GANESH NIKAM.
- ✅ **Audio > Bounce Selected Tracks:** bounces only the tracks the selected clips are on (a video track's sound included) to a new sound track, like Bounce Mix to Track; the other tracks and any solo are left out of it. Thanks to GANESH NIKAM.
- ✅ **Edit timeline, track scrolling:** tracks keep their size instead of being squeezed until they cannot be read; when they do not all fit, the mouse wheel scrolls them (Shift + wheel pans) and a bar at the right edge shows where they are. When they fit, the wheel pans the timeline as before. Thanks to GANESH NIKAM.
- ✅ **Graphics check:** `picasso-suite --graphics-check` also says whether video decodes on the graphics card (D3D11, VA-API, CUDA or VideoToolbox), and when it does not, why: on Linux, a card whose VA-API driver is not installed is named, with the package to install.

### 🛠️ Fixed
- ✅ **Imported timelines heard twice:** a video and its sound imported from OpenTimelineIO came in unlinked, so the picture played its own sound as well as the sound clip; a picture and the sound clips of the same file at the same place are now linked when a timeline is imported (from XML and AAF too), as the timeline links them.
- ✅ **Edit page track headers:** the lock, mute and solo buttons never took a click (the column's right-click area was on top of them); they work now, solo lights amber, and a right click anywhere in the header still opens the Add / Delete Track menu. The names and buttons are bigger, so they can be read and hit in a small window. Thanks to GANESH NIKAM.
- ✅ **No false graphics card errors at start (Linux):** the program no longer prints "Cannot load libcuda.so.1" and "Failed to initialise VAAPI connection" when it looks for a decoder the computer does not have: CUDA is only tried with NVIDIA's driver, and the attempts are logged at debug level instead (`PICASSO_LOG=debug`). Thanks to GANESH NIKAM.
- ✅ **Intel graphics on Linux:** the .deb recommends `va-driver-all` (every VA-API driver, Intel's included) as well as `mesa-va-drivers`, which covers AMD but not Intel, and the .rpm recommends Intel's driver under Fedora's and openSUSE's names, so a new install decodes on an Intel card too. An install that has no VA-API driver for its card decodes on the processor; the graphics check now says so.
- ✅ **Color page:** the mini timeline's ruler no longer shows the same time ten times on an empty or very short timeline. Thanks to GANESH NIKAM.
- ✅ **Fixes to the above before release:** the scroll bar could panic in a very short panel, and showed up with nothing to scroll when the tracks fit but started low; the scrub's sound was counted by the loudness meter the next time the timeline played; a ruler drag let go over another panel could keep scrubbing; the decoder check could leave FFmpeg's messages silenced for the whole run; and the bounce's message says again to mute the tracks it came from.

### 🔄 Changed
- ✅ **Exports checked by other programs:** CI opens the AAF this program writes with pyaaf2 (the library OpenTimelineIO's AAF adapter uses), which follows every clip to its file, and reads the XML with Python's XML parser, checking it the way Final Cut Pro 7 and Premiere read it (`scripts/check_interchange.py`). The AAF reader is tested on an Avid-style edit written by pyaaf2 (`crates/picasso-aaf/tests/data`).
- 🚧 **Flatpak update test:** the release workflow's Check for Updates test inside the Flatpak failed because the build container's session bus had no service for org.freedesktop.Flatpak; a service was added for 0.6.0, and the test still failed there: the container has no `flatpak-session-helper` to start. It stays non-blocking until a release has passed it.
- ✅ **Development:** the workflows use the Node.js 24 versions of GitHub's checkout, cache and artifact actions, which removes the Node.js 20 warnings. Thanks to GANESH NIKAM for the first part.

### 🚧 In progress
- 🚧 **Tested in other editors:** every AAF and XML export is now opened by other programs in CI (pyaaf2 and an XML parser), and the AAF reader reads an Avid-style file written by pyaaf2; Media Composer, Pro Tools, Premiere and Final Cut Pro 7 themselves still need people to try them. Please send a report if one refuses a file.
- 🚧 **Intel video decoding on Linux:** the packages now bring Intel's VA-API driver; waiting for confirmation on the Intel machine that reported it (issue #21).
- 🚧 **Flatpak Check for Updates test:** failed again in the 0.6.0 release build (the container has no `flatpak-session-helper`); it stays non-blocking until a release has passed it.

### ⚠️ Known limitations
- ❌ AAF: speed changes, reverse and freeze are written at normal speed and read without them; markers in an AAF file are not read; big-endian AAF files (some old Macs) are not read.
- ❌ A nested sequence (a compound clip from another editor) is left out of OpenTimelineIO, XML and AAF imports, keeping its time as a gap; the app says how many.
- ❌ The IMF Generic and Pro Tools presets are still greyed out (they need an MXF writer and AAF with the sound in it).
- ❌ The macOS app is not signed or notarised (right-click > Open the first time).
- ❌ The Flatpak is built on the freedesktop 24.08 runtime, which has reached its end of life; a newer one is next.

### 🙏 Thanks
- **GANESH NIKAM (@GMNEdits)** for most of this release:
  - ✅ Paste Mix to Current Track (#20)
  - ✅ Audio scrubbing (#22)
  - ✅ Bounce Selected Tracks (#23)
  - ✅ Clickable track header buttons and track scrolling on the Edit page (#24)
  - ✅ No false graphics card errors at start (#25)
  - ✅ The Node.js 24 GitHub actions (#26)
  - ✅ The Color page ruler fix (#19)
  - ✅ The Intel UHD graphics report (#21), which led to the graphics check's video decoding line and the Intel VA-API driver in the packages

## 0.5.0

Picasso Suite 0.5.0 opens the timeline to other editors: it writes Final Cut Pro 7 / Premiere XML and AAF for Avid Media Composer and Pro Tools, and reads OpenTimelineIO timelines from Resolve, Premiere, Avid and others. The Deliver page's Final Cut Pro 7, Premiere XML and AVID AAF presets work, timelines and subtitles dropped on the window open, and Help > Export Log File saves a log of the session to send with a bug report. Packages for Windows, macOS and Linux (x86_64 and ARM64).

### ✨ New
- ✅ **File > Export > Timeline: XML:** the timeline as an `xmeml` (version 5) sequence that Final Cut Pro 7, Premiere Pro and DaVinci Resolve import: every track, each clip pointing at its file, gaps, cross dissolves and dips (centred on the cut), speed changes, reverse and freeze frames (as Time Remap), disabled clips, muted tracks and markers. The Deliver page's **Final Cut Pro 7** and **Premiere XML** presets are no longer greyed out: they write the same file, pointing at the original media (nothing is rendered).
- ✅ **File > Export > Timeline: AAF:** the timeline as an AAF file (AAF Edit Protocol) for Avid Media Composer, Pro Tools and others: a composition with a timecode track starting at 01:00:00:00, V and A tracks of clips, fillers and dissolves, and for each file a master clip and a file source with the file's address, so the editor links to the media where it is. A file keeps the same master clip from one export to the next. The **AVID AAF** preset on the Deliver page writes it too.
- ✅ **OpenTimelineIO import:** File > Import > Timeline (or dropping an `.otio` file on the window) puts the timeline on a new timeline of the project, as one undo. Clips are matched to the media pool by file path, then by name; files that are not in the pool are imported first (read in the background), and files that are not on this computer are added as offline media so the clips keep their place. Gaps, dissolves, speed changes, reverse, freeze frames, disabled clips, muted tracks and markers come across, and times in other frame rates are converted. Solid colours, bars, gradients and text from generators are made here.
- ✅ **Help > Export Log File...:** saves a text file of what happened since Picasso Suite started, to attach to a bug report: the version, the system, the graphics card and driver, what the status line said (projects opened and saved, imports, renders, every error) and the warnings and errors of the program and of the graphics libraries. The log is kept in memory (the last 5000 lines), so nothing is written to disk while the program runs, and nothing is sent anywhere; it names the files that were opened. `PICASSO_LOG=info` (or `debug`) keeps more.
- ✅ **Crash reports:** if the program crashes, the log and the crash (with where it happened) are written to `crash-<time>.txt` in the data folder's `logs` folder (`%APPDATA%\Picasso Suite\logs` on Windows); the last 5 are kept, and the next Export Log File adds the latest one to the file it saves.

### 🛠️ Fixed
- ✅ **Dropped timelines and subtitles:** an `.edl`, `.otio`, `.srt` or `.vtt` file dropped on the window opens like the same file chosen in File > Import; it was read as a picture before and refused.

### 🔄 Changed
- ✅ **macOS universal app:** `picasso-suite-0.5.0-macos-universal.zip` runs natively on Apple silicon and Intel Macs (Intel needs macOS 15 or newer); it is built on both kinds of Mac and joined, and checked on both. The Apple silicon zip is still there. The 0.3.0 and 0.4.0 releases get a universal app too, built from their own code. Check for Updates on an Intel Mac takes the universal one.
- ✅ **File > Export:** the planned "Timeline: AAF, XML..." entry is now two working entries, **Timeline: XML...** and **Timeline: AAF...**; the Open dialog lists OpenTimelineIO files.
- ✅ **Development:** a new `picasso-aaf` crate writes AAF (an AAF file is a Microsoft compound file of objects and properties, through the MIT-licensed `cfb` crate), written from the AMWA's published AAF Object Specification and Low-Level Container Specification; `picasso-core` gains the XML writer (`xmeml`), the OTIO reader (`otio::read_otio`) and an `ImportTimeline` command that builds an imported timeline as one edit, leaving out clips that do not fit.

### ⚠️ Known limitations
- ❌ The AAF file has been read back with pyaaf2 (every clip resolves to its master clip, file source and address) but not yet opened in Media Composer, Pro Tools or Premiere; please send a report if one of them refuses it.
- ❌ AAF: speed changes, reverse and freeze are written at normal speed. Generated media, titles and compound clips have no file and are left out of the XML and AAF (the app says how many).
- ❌ OTIO import: a nested stack (a compound clip from another editor) is left out, keeping its time as a gap. XML and AAF files are not imported yet.
- ❌ The IMF Generic and Pro Tools presets are still greyed out (they need an MXF writer and AAF with the sound in it).
- ❌ Flatpak: Check for Updates installs the new version only where the Flatpak may use the host's `flatpak`; elsewhere it shows the command to run. The 0.5.0 Flatpaks are in the release again (0.4.0 shipped without them, as this check stopped their upload).

## 0.4.0

Picasso Suite 0.4.0 makes playback smoother and steadier: the viewer's picture is put together on a thread of its own, scrubbing camera video is faster, the timelines move at the right speed at every frame rate, and the Edit page's source viewer no longer blinks. It adds saved layouts, working track buttons and height arrows on the Cut page, a mini timeline on the Color page and a Hardware Decoding switch in the Playback menu, with security fixes for project and Resolve files. Packages for Windows, macOS and Linux (x86_64 and ARM64).

### ✨ New
- ✅ **Playback > Hardware Decoding:** turns decoding on the graphics card off (or on) straight from the Playback menu, the same switch as System Preferences > Decode Options. Pictures already made with the card are forgotten, so the change shows at once. If playback shakes, blinks or goes black on your computer, try it off and tell us your graphics card.
- ✅ **Smoother playback:** the viewer's picture is put together on a thread of its own, so the window no longer waits for it. Measured with a 1080p clip playing, the interface's work per frame went from 3.0 to 1.35 ms on the Edit page, 2.2 to 0.66 ms on Cut and 3.9 to 2.3 ms on Color on average; the medians are now 0.6 to 0.9 ms, from 2.2 to 2.6 ms.
- ✅ **Faster scrubbing on long-GOP video** (camera H.264/H.265): a picture being decoded is dropped as soon as the playhead moves on, and the key frame it starts from is shown while the rest is decoded and kept for the next pass. Dragging across 4K video with a key frame every 2 seconds, the exact picture arrives about 200 ms after letting go instead of 370 ms (worst case 270 ms instead of 570 ms).
- ✅ **Cut page:** the height arrows beside the tracks make the picture rows taller or shorter; the height is kept with the panel sizes, in saved layouts too, and Reset UI Layout puts it back.
- ✅ **Color page:** the mini timeline under the clips shows each clip where it sits on up to three picture tracks, with the clip being graded outlined, instead of one solid bar.
- ✅ **Development:** `--play` starts playback once the files given with `--place` are on the timeline (answering the frame-rate question), so `PICASSO_PERF=1` can time playback.
- ✅ **Saved layouts:** Workspace › Layout › Save Layout keeps the sizes of the panels on every page under a name (`layouts/<name>.txt` in the data folder, readable and editable by hand); Load Layout puts one back. Thanks to GANESH NIKAM for the pull request.
- ✅ **Cut page track buttons:** the button row beside the tracks now works. Lock, mute, **solo** and **picture** act on the track of the selected clip (V1 when nothing is selected), undo, and are saved with the project. Solo silences every track that is not soloed, in playback, the mixdown and compound clips; picture off keeps a video track out of the program, the Color and Deliver previews and the subtitles. Older projects open with every track unsoloed and its picture on. Thanks to GANESH NIKAM.

### 🛠️ Fixed
- ✅ **Viewer:** a picture still being put together when a newer one was shown from the render cache no longer replaces it when it arrives (playing a stretch a second time could jump back a frame). It is still kept for later.
- ✅ **DaVinci Resolve files:** one still being read when another project is opened no longer replaces that project when it arrives.
- ✅ **Playback with many stills:** the still images are shared with the viewer's thread instead of copied for every picture it puts together.
- ✅ **Memory:** the key frames kept for scrubbing take at most 32 MB per video (96 before), so a multicam of nine angles stays under 300 MB for them.
- ✅ **Edit page source viewer:** it no longer blinks black while the timeline plays the same clip, and playback no longer stutters for it. Both viewers asked one decoder for the clip, which then sought back and forth between their two moments, and the source viewer drew itself again on every frame. It now has a decoder of its own and draws again only when its own picture changes (Edit page with a 1080p clip: 1.04 to 0.49 ms of work a frame, the slowest frames 3.3 to 0.7 ms). Confirmed on the computer where the choppy, blinking playback was seen.
- ✅ **Long clip names:** the source viewer's header cuts a long name with “…” where it would run over the length beside it.
- ✅ **Timelines at 60 fps:** a second was two and a half times wider in a 60 fps project than in a 24 fps one (600 points on the Cut page's lower timeline instead of 240), so the playhead raced across while the picture and the timecode played at the right speed. The timelines now keep the width of a second at every frame rate.
- ✅ **Cut page:** the lower timeline keeps the playhead in the middle while playing, even after a drag of the playhead whose end it missed (it used to stay still and let the playhead run across).
- ✅ **Long clips:** the film strip and the waveform are drawn only where they are on screen; a 12-minute clip queued over a thousand film-strip tiles and spread its waveform along its whole length on every frame. The waveform is also sharper: one line per point.
- ✅ **Check for Updates on openSUSE:** the new .rpm is installed with `--allow-unsigned-rpm`; zypper refused the release's unsigned package before.
- ✅ **Check for Updates as root:** the .deb or .rpm is installed directly, without `pkexec`, which asked for a password that root does not need (and fails where there is no polkit).
- ✅ **Security:** a project file (`.picasso`) that takes more than 5 seconds to read is refused, so a file built to run a query for ever cannot freeze the app; at most 100,000 media entries are read.
- ✅ **DaVinci Resolve files** (`.drp`, `.drt`, `.drb`, XML) are read on a thread of their own, and the media they list is imported in the background, so a big project no longer freezes the window while it opens.
- ✅ **Timecode:** the readouts on the Cut (TCG), Color and Deliver pages started at 00:00:00:00 while the rulers and the Edit page start at 01:00:00:00; they now agree. Thanks to GANESH NIKAM.
- ✅ **Photo tab:** the second page tab said "Media" like the first; it now says **Photo**. `--page=photo`, `--page=fusion` and `--page=fairlight` open their pages (they were ignored); the old names still work. Thanks to GANESH NIKAM.
- ✅ **Reset UI Layout** now puts the panel dividers back too, not only the floating windows.
- ✅ A damaged layout file is refused with a message instead of loading as the default sizes.
- ✅ A layout is found by its file, so a file renamed by hand still loads; names that make the same file name (`My Layout`, `my-layout`) no longer replace each other; names like `con` or `nul` are not written to Windows devices.
- ✅ The Save and Load Layout windows read the layouts once when they open, not on every frame, and Enter with no name no longer closes Save Layout.

### 🔄 Changed
- ✅ **Releases:** the release workflow now tries Check for Updates where each package really runs (its first run is still to come): the .deb (Ubuntu 22.04 and 24.04, Debian 12) and .rpm (Fedora, openSUSE) are updated to a copy marked newer and the package manager must have it, the macOS app and the Windows folder are replaced with the old copy set aside, and the Flatpak is reinstalled through the host's flatpak, on x86_64 and ARM64.
- ✅ **Development:** `picasso-suite --update-from <package>` installs a release package over this copy with the updater's own code (the download is the only step left out), and `picasso-suite --version` prints the version and, for release builds, the commit. `PICASSO_PERF=1` also gives the time between frames and how many took over 50 ms (`PICASSO_PERF_FRAMES` sets how many frames are timed).
- ✅ **Development:** CI fails when `docs/status.svg` or the README's Status numbers no longer match `Menu-Status.md` and `ROADMAP.md` (run `python3 scripts/status.py`). Thanks to GANESH NIKAM.

### ⚠️ Known limitations
- ❌ Scrubbing video with very few key frames (one every 20 seconds of 4K) still takes seconds for the exact picture; that needs optimised media (proxies).
- ❌ Check for Updates is tested by the release workflow on every package from this release on; before, it was only tried on Windows.
- ❌ Not tried on real NVIDIA, Intel, Apple or ARM graphics cards, nor on a Raspberry Pi; the Color page's scopes still measure on the interface thread.
- ❌ Native Wayland windows take no dropped files (winit 0.30), and the Flathub submission is still to be made.

## 0.3.0

Picasso Suite 0.3.0 adds Linux on ARM64 (.deb, .rpm, AppImage and Flatpak), an AppImage for
x86_64, panels you can resize on every page, a graphics check, and a faster window when
switching pages and importing media. Packages for Windows, macOS and Linux (x86_64 and ARM64).

**✨ New**
- ✅ **Linux on ARM64:** .deb, .rpm and AppImage for 64-bit ARM computers (Raspberry Pi 5, ARM laptops and servers)
- ✅ **Linux Flatpak on ARM64:** `picasso-suite-X-aarch64.flatpak` beside the x86_64 one; Help > Check for Updates installs the one for the computer's processor
- ✅ **Graphics check:** `picasso-suite --graphics-check` lists the graphics cards and interfaces (Vulkan, DirectX 12, Metal, OpenGL), tells which ones draw a test picture and saves the report as `picasso-graphics-report.txt`; there is a "Graphics report" issue form for sending it in
- ✅ **AppImage:** one file that runs on most Linux distributions without installing; Help > Check for Updates replaces it with the new version
- ✅ **Cut page:** files dragged over the window show a drop target on the media pool, and 3GP, 3G2, F4V, VOB, DV, ASF and M2TS video can be imported
- ✅ **Resizable panels:** on every page, drag the dividers between the panels to resize them (Edit: bins, media pool, viewers, timeline; Cut: pool, viewer, timelines; Media: files, queue, viewer, storage, meters, upper and lower rows; Fusion: viewers, node area, inspector; Color: gallery, viewer, nodes, clips, scopes; Fairlight: meters, video, console, track headers, mixer; Deliver: settings, viewer, queue, timeline; Photo: pool, viewer, inspector, album). The divider lights up under the pointer, a double click puts it back, and the sizes are kept for the next start. Panels keep at least two fifths of their usual size; the text, icons and buttons in a narrowed panel get smaller with it instead of running into the next one (toolbars, track headers, transport, empty-panel messages), and the Deliver settings form scrolls sideways in a narrow column. The color wheels keep their size, so the palettes are not resizable
- ✅ **Cut page:** the empty timeline before a track's first clip is grey, as in Resolve, so a clip that starts late is easy to see

**🛠️ Fixed**
- ✅ **Linux:** dragging video files from the file manager into the media pool works on Wayland desktops (Ubuntu's default); the window opens through XWayland, and `PICASSO_WAYLAND=1` keeps a native Wayland window
- ✅ **Linux:** the dock shows Picasso Suite's icon and groups the window with its launcher
- ✅ **Linux:** a per-user Flatpak installs its update per-user, and the command shown when that fails says `--user`
- ✅ **Linux:** programs started from Picasso Suite (the browser, the installer) still see the Wayland desktop; the window asks for X11 itself instead of hiding the Wayland display from everything
- ✅ **Check for Updates:** a download that breaks off leaves no half-file behind
- ✅ **Media pool:** video thumbnails are made without holding up the window while the first frame decodes, by their own decoder, so the viewer no longer leaves them (and the clips on the timeline) black; they are decoded at a quarter of the size and the decoder is closed once the picture is made, so a pool of 4K clips does not keep a full picture and a thread for each
- ✅ **Speed:** importing videos and sound no longer holds up the window (twelve clips took half a second; their files are now read in the background, so no frame took more than 1 ms), opening the Color page with many clips no longer freezes for a moment (it read every video's codec before drawing the first frame), the Deliver page no longer copies the whole project on every frame, and the Media page's file browser and media pool draw only the clips in view, so big projects and folders with thousands of files stay smooth when switching pages
- ✅ **Timeline:** a disabled clip no longer shows through a transition (dissolve or dip) next to it
- ✅ **Timeline:** dragging a clip, trim or roll no longer copies the whole project on every pointer move
- ✅ **Stills:** shrinking a big picture uses less memory, and an image too big to show is refused from its header before it is decoded
- ✅ **Projects:** the pictures kept in a project (stills) load faster
- ✅ **Video:** a frame with no time of its own is placed by its best-effort time instead of at the start of the file

**🔄 Changed**
- ✅ **Linux packages:** `.picasso`, `.drp`, `.drt` and `.drb` files open with Picasso Suite, and video files offer it under "Open With", several at once
- ✅ **Linux packages:** the .deb and .rpm name the window libraries they need, so a minimal system gets them; the .rpm names them in a way both Fedora and openSUSE understand
- ✅ **Flatpak:** footage on USB drives and memory cards (`/media`, `/run/media`) can be imported
- ✅ **Linux:** icons in 16 to 256 pixels, so menus and docks show a sharp icon at every size
- ✅ **Releases:** a release is only published when every package built and the Linux ones installed and started on seven systems, so a failed build can no longer leave a release with fewer packages
- ✅ **Flathub:** a manifest that builds FFmpeg and its codecs from source (`packaging/flathub`), built in CI on x86_64 and ARM64 and checked with Flathub's linter, with notes for the submission, which is not made yet; the screenshots and links in the app's appstream entry are filled in
- ✅ **Releases:** a release candidate (a tag such as `v0.3.0-rc1`) is published as a pre-release for testing; Check for Updates does not offer it
- ✅ **Development:** the tests run on every pull request, and a test checks `Menu-Status.md` against the menus' table
- ✅ **Development:** `PICASSO_PERF=pages picasso-suite [--place] <files>` shows each page in turn and prints how long its frames take, and files given with `--place` now go one after another on the timeline instead of all at the playhead
- ✅ **Status in the README:** a picture and a table of how much is made (menu entries that work, roadmap items done), drawn from `Menu-Status.md` and `ROADMAP.md` by `python3 scripts/status.py`

**⚠️ Known limitations**
- ❌ A native Wayland window takes no dropped files (winit 0.30 has no support and eframe 0.37 uses it), so the window opens through XWayland
- ❌ The ARM64 and Flatpak packages are only started on GitHub's machines (containers with a virtual screen and a software Vulkan), not on real ARM or Linux desktops
- ❌ Vulkan and the other graphics interfaces were only tried on an AMD card; run `picasso-suite --graphics-check` and send the report in
- ❌ Nothing has been tried on a real Raspberry Pi or other ARM computer yet; if you have one, run `picasso-suite --graphics-check` and send the report in
- ❌ The Color page's palettes (the wheels) keep their size, so they cannot be resized, and the Deliver settings form scrolls sideways in a narrow column instead of shrinking
- ❌ The Flathub submission is not made yet

## 0.2.1

Picasso Suite 0.2.1 is the full editor: all eight pages (Media, Photo, Cut, Edit, Fusion, Color,
Fairlight and Deliver), with FFmpeg included in every package.

**✨ New**
- ✅ **Curve editing:** on the Color page, add, drag and remove points on the Y, R, G and B curves to grade the picture
- ✅ **Curve intensity:** each curve's strength can be set from 0 to 100
- ✅ **Soft Clip:** clip and soften black (Low, L.S.) and white (High, H.S.)
- ✅ **Curves are saved** with each node, and a whole drag is one undo step
- ✅ **Check for Updates:** Help > Check for Updates finds the latest release and installs it on Windows, macOS, Flatpak, .deb and .rpm
- ✅ **Safe Windows updates:** if an update fails partway, your version is restored
- ✅ **More codecs on the Deliver page:** AV1 (MP4), VP9 (WebM), Avid DNxHR LB, SQ, HQ, HQX and 444 (QuickTime), lossless FFV1 with FLAC sound (Matroska) and MP3 audio
- ✅ **10-bit video:** H.264 High 10, H.265 Main 10, AV1 and VP9 profile 2, from the Encoding Profile list
- ✅ **Graphics card encoders:** Encoder can be NVIDIA, Intel Quick Sync, AMD, Apple VideoToolbox or VA-API for H.264, H.265 and AV1; the ones this computer has no card for are greyed out
- ✅ **Hardware decoding:** H.264, H.265, AV1, VP9, MPEG-2 and VC-1 are decoded on the graphics card (D3D11 on Windows, VideoToolbox on macOS, VA-API or CUDA on Linux), with a switch in System Preferences > Decode Options; a clip the card can't decode falls back to the processor
- ✅ **Keyboard Customization:** click any command's keys and press a new one; a key another command has is moved after asking; Reset and Reset All
- ✅ **OpenTimelineIO export:** File > Export > Timeline: OpenTimelineIO, for Resolve, Premiere, Avid and others
- ✅ System Preferences and your keys are saved, and stay after a restart

**🔄 Changed**
- ✅ Renders start at **60 fps** by default
- ✅ The camera tab on the page bar is now called **Media**

**🛠️ Fixed**
- 🛠️ Media and Deliver no longer flash black when you open them
- 🛠️ Dragging a clip from the media pool onto the Cut page timeline works again
- 🛠️ Dragging the playhead no longer makes the viewer flash black

**⚡ Performance**
- 🛠️ Playback is about **2x lighter**: Cut 4.8 → 2.4 ms, Edit 6.6 → 3.1 ms, Color 8.6 → ~4 ms per frame
- 🛠️ Videos are decoded at the viewer's size, so pictures show faster
- 🛠️ The Color page scopes update 20 times a second and no longer slow down playback
- 🛠️ Color grading is up to **14x faster** (wheels + curves: 6.5 → 0.45 ms per picture)

**⚠️ Known limitations**
- ❌ The Hue vs Hue, Hue vs Sat, Hue vs Lum, Lum vs Sat, Sat vs Sat and Sat vs Lum curves aren't done yet
- ❌ Check for Updates has only been tested on Windows so far
- ❌ The graphics card encoders were only tried with an AMD card on Windows; NVIDIA, Intel, Apple and VA-API are untested
- ❌ The cards make no 10-bit H.264 (it is offered with the Native encoder only)
- ❌ The macOS package is for Apple silicon only
- ❌ Projects from 0.2.0 and earlier (`.pcsp`) do not open in 0.2.1, which saves `.picasso` projects

## 0.2.0 hotfix

### New
- [x] **Preferences:** **File ▸ Preferences…** (`Ctrl/Cmd+,`) with a **Decode Options** section, arranged as in Resolve's Preferences ▸ System ▸ Decode Options. Contributed by @GMNEdits.
- [x] **Hardware-decode toggle:** turn hardware decoding on or off for the whole app, for when a GPU driver decodes a clip badly (green frames, corruption, media going offline). It was only possible with the `PICASSO_NO_HWACCEL` environment variable before.
- [x] The preview and source viewers restart their decoders when the toggle changes, so it applies without restarting the app. Export, thumbnails and overviews follow the setting when they are created.
- [x] The setting is saved to `preferences.json` in the per-user config folder next to `keybinds.json` (`%APPDATA%\PicassoSuite`, `~/Library/Application Support/PicassoSuite`, `~/.config/PicassoSuite`), and is not stored in the project.

### Changed
- [x] Hardware decoding stays on by default, as before; nothing is written until the toggle is used.
- [x] `PICASSO_NO_HWACCEL=1` still turns hardware decoding off for a single run, whatever the preference says.
- [x] The README documents the Preferences window, the `Ctrl/Cmd+,` shortcut and `preferences.json`.

### Thanks
- Thanks to @GMNEdits for the Preferences window and the hardware-decode toggle.

## 0.2.0

### New
- [x] **Sound during playback:** the timeline's audio plays in sync with the viewer at normal speed, with each clip's volume.
- [x] **Edit page:** the media pool, source and timeline viewers and track headers laid out as in DaVinci Resolve at 1080p.
- [x] **Color page:** Curves panel with a histogram that follows playback; wheels, Soft Clip and scopes arranged as in Resolve.
- [x] **Deliver page:** Custom Export preset list with icons and submenus; the render settings fit without scrolling.
- [x] **Frame-rate prompt:** when the first imported video has another frame rate, you choose whether to change the project's.
- [x] **Delete track:** right-click a track header to delete it (the last track of each kind stays).
- [x] New projects start with one picture track (V1) and one sound track (A1), as in Resolve.
- [x] Linux: the Flatpak may use the sound server (`--socket=pulseaudio`).

### Changed
- [x] Every page is laid out to Resolve's 1080p size; the layout scales with the window.
- [x] Selection arrow and loop icon redrawn to match Resolve.
- [x] Cut page timeline, overview and detail views as in Resolve.
- [x] Release builds use full link-time optimisation and drop debug symbols.
- [x] Page bar and top toolbars labelled as in Resolve.

### Fixed
- [x] The Selection tool's red arrow was misshapen; it is a proper cursor arrow now. The speaker icon too.
- [x] The 1080p pages keep a safe minimum body height, so a very short window cannot give them negative sizes.

### Removed
- [x] The unused `tracing` dependency of `picasso-media`.

### Known limitations
- [ ] Curve editing in the Color page's Curves panel is not yet possible (the histogram and controls are shown).
- [ ] Edit and Soft Clip effects are shown but do nothing yet.
- [ ] Deliver's interchange presets (Premiere, Avid) are listed but not built.
- [ ] Cut page track buttons are shown but do nothing yet.
- [ ] The Photo page still shows the Capture tools.
- [ ] Sound plays at normal speed only; fast-forward and reverse stay silent.
- [ ] macOS package does not include FFmpeg yet.

## 0.1.0 hotfix

### Fixed
- ✅ UI stalls while the About window was open: it started `ffprobe` and `ffmpeg` on every frame (about 115 ms each). The FFmpeg version is now read once at startup.
- ✅ The window title was sent to the operating system on every frame; now only when it changes.
- ✅ **Windows: FFmpeg is now included.** The zip has `ffmpeg.exe` and `ffprobe.exe` next to `picasso-suite.exe`, so the app works right after unzipping (FFmpeg 8.1, BtbN's GPL build, checked against its SHA-256).
- ✅ The "FFmpeg is missing" message now says that two programs are needed (`ffmpeg` and `ffprobe`), names the one that is missing, and says exactly where to put them on each system.
- ✅ Flatpak: building FFmpeg from source inside the sandbox kept failing; the Flatpak now ships a prebuilt static FFmpeg 8.1 (BtbN's GPL build, with x264/x265), checked against its published SHA-256.

### Added
- ✅ **Rebindable keyboard shortcuts** (Help → Keyboard Shortcuts): click a key and press the new combination. If another command already uses it you get a warning and can replace it or cancel. Reset per command or all; saved to `keybinds.json` in the user's config folder.
- ✅ `PICASSO_PERF=1` prints frame times and closes, for checking performance.

### Docs
- ✅ README: install table per operating system, build-from-source section, screenshots.
- ✅ Roadmap grouped by phases; changelog with checkboxes.

## 0.1.0 — first release

### Application
- ✅ Native Rust application (egui/eframe, wgpu) with a borderless window and DaVinci Resolve-style
  chrome: menu bar, interface toolbar, page bar, and a design-grid scaler that keeps every
  proportion fixed at any window size.
- ✅ **Cut page** (default): media pool, viewer with dB meter, transport row with TCG timecode,
  overview timeline with draggable playhead and 10-second ruler labels, zoomable detail
  timeline with a fixed centre playhead and drag-to-scrub.
- ✅ **Edit page** and **Deliver page** with a reusable timeline widget.
- ✅ One command table drives menus, shortcut labels and key handling (a test asserts no key is
  bound twice).
- ✅ Original vector icon set drawn in code; Noto Sans bundled (SIL OFL).

### Editing
- ✅ Multi-track video and audio timeline; place/overwrite, blade, delete and ripple delete, move,
  trim, snapping, linked picture/sound groups.
- ✅ Per-clip zoom, position, opacity and volume.
- ✅ Snapshot-based undo/redo.
- ✅ Timelines start at 01:00:00:00, like Resolve.

### Media (via FFmpeg, on every OS)
- ✅ Probe and frame-accurate decode of every format FFmpeg reads: H.264, H.265/HEVC, ProRes,
  DNxHR, AV1, VP9, MPEG-2, image sequences (EXR, DPX, TIFF, PNG…), stills, and audio formats.
- ✅ Thumbnails and waveforms for the timeline.
- ✅ Float32 compositor with a decoder pool.

### Export
- ✅ H.264 and H.265 (8- and 10-bit) with x264/x265 and hardware encoders: NVENC, Quick Sync,
  AMF, VA-API (Linux), VideoToolbox (macOS), whichever your FFmpeg build provides.
- ✅ MP4/MOV/MKV containers; ProRes, DNxHR, AV1, VP9, FFV1, PNG sequences, WAV, MP3.
- ✅ Audio mixed across segments with an `amix` graph.

### Projects and interchange
- ✅ `.pcsp` project files (JSON).
- ✅ **`.drp` import**: timeline, tracks, clips, media paths, resolution and frame rate; verified
  against the shipped `Fuse.drp`. Media paths from other operating systems are relinked.
- ✅ OpenTimelineIO export.

### Command line
- ✅ `picasso`: `probe`, `presets`, `new`, `import-drp`, `otio`, `render`.

### Packaging
- ✅ Windows zip, Linux `.deb`, `.rpm` and Flatpak, macOS universal (Intel + Apple silicon) app,
  all built by the release workflow.

### Known limitations
- ❌ No real-time audio playback yet.
- ❌ Edit and Deliver pages are not yet restyled to match the Cut page.
- ❌ FFmpeg (`ffmpeg`/`ffprobe`) must be installed, except in the Flatpak, which bundles it.
- ❌ Only plain-XML parts of `.drp` files are imported.
- ❌ Not affiliated with Blackmagic Design.
