# Picasso Suite - Roadmap - Clean Room Implementation
# DaVinci Resolve MVP Deconstruction

> This is a clean-room functional description. No Blackmagic Design code, UI assets, or proprietary algorithms were referenced. Only public functional behavior is described.

## 1. DaVinci Resolve - What It Actually Is (MVP Terms)

Resolve is 7 apps in one. For MVP, we deconstruct into functional modules in English:

### A. Media (Media Pool / Media Page)
- **Ingest:** Import files, folder watch, drag & drop
- **Metadata:** Resolution, FPS, codec, timecode, reel parsing
- **Bin Management:** Smart Bins, search, proxy workflow
- **MVP Must:** Unlimited format support via FFmpeg (crucial for Linux)

### B. Cut / Edit (Cut Page + Edit Page)
- **Timeline Model:** Tracks (V1..Vn, A1..An), magnetic vs non-magnetic
- **Trim:** Ripple, Roll, Slip, Slide (JKL + trim tools)
- **Operations:** Insert, Overwrite, Replace, Fit to Fill, Place On Top
- **Compositing:** Opacity, Blend Modes, Transform (position/scale/rotation/crop)

### C. Fusion (Compositing - Node Based)
- **Node Graph:** Merge, Transform, Keyer, Tracker, Particle
- **MVP Subset:** Merge + Transform + ColorCorrect + Blur + Mask is enough for 80%

### D. Color (Color Page)
- **Primary:** Lift/Gamma/Gain/Offset, Color Wheels, Log Wheels
- **Secondary:** Qualifier (HSL), Power Windows (mask), Tracker
- **LUTs / Color Management:** ACES, DaVinci YRGB Color Managed, LUT application
- **Scopes:** Waveform, Vectorscope, Histogram, Parade

### E. Fairlight (Audio Post)
- **Mixer:** Bus, track fader, pan, EQ, Dynamics, ADR
- **Edit:** Audio clip gain, crossfade, Fairlight FX
- **MVP:** Waveform render, per-clip gain, bus mix to stereo

### F. Deliver (Render / Export)
- **Encoder Pipeline:** Timeline -> Frame Server -> Encoder (H264/H265/ProRes/AV1/EXR)
- **Queue, In/Out, Render Presets, Hardware Acceleration**

### G. Core Engine (Invisible but critical)
- **Media Engine:** Decoder (FFmpeg + custom), Frame Cache, Proxy Generator
- **Timeline Engine:** Non-destructive EDL, timecode math, 64-bit float time
- **Color Engine:** 32-bit float image processing pipeline, OCIO compatible
- **Audio Engine:** Sample-accurate, 192kHz

---

## 2. Picasso Suite - Architecture (Rust + WASM)

### Stack Decision
```
UI Shell: egui / iced / Dioxus (Rust) -> compiled to native + WASM
Core: Rust crates (pure, no OS lock)
Decoding: ffmpeg-next (static build) + symphonia (audio fallback)
Rendering: wgpu (Vulkan/Metal/DX12/WebGPU) - unified
Timeline: rkyv / serde + OT-like CRDT for undo
Audio: cpal + rubato
Color: custom 32f pipeline (OCIO config)
WASM Target: wasm32-unknown-unknown + wasm-bindgen + web worker for decode
```

### Crates Structure
```
/crates
  picasso-core - Project model, timeline, EDL
  picasso-media - Ingest, probe, metadata DB (sqlite)
  picasso-decode - FFmpeg abstraction, FrameProvider trait
  picasso-timeline - Timeline math, track management
  picasso-render - wgpu render graph, effects
  picasso-color - Primary/Secondary nodes, LUT, OCIO
  picasso-audio - Mixer, Fairlight MVP
  picasso-export - Encoder abstraction (ffmpeg, x264, rav1e)
  picasso-cache - Frame cache, proxy, disk cache
  picasso-ui - Your current UI (keep it as shell)
```

### Linux Format Freedom
- Bundle ffmpeg 7.x static with: --enable-gpl --enable-nonfree --enable-libx264 --enable-libx265 --enable-nvenc --enable-amf --enable-libvpx --enable-libaom --enable-libopus --enable-libfdk-aac
- Never rely on OS codecs. Ship own decoders. That's how you beat Resolve on Linux.
- Use `vulkan` backend for wgpu on Linux, not GL.

---

## 3. ROADMAP - Phased MVP

#### Current state: 0.9.2

Current local development build 0.9.2, after the published 0.9.1, progressing towards 1.0.0. Native third-party compatibility is not inferred from automated fixtures. A row is checked only when its whole documented scope is complete; the remaining rows describe partial work explicitly.

This local update follows the published 0.9.1. It is not a stable 1.0 claim. Full historical changes are grouped under 0.9.2 in [CHANGELOG.md](CHANGELOG.md). The original 167 milestones remain the basis of the completion figure.

- **Editing and media:** linked Cut/Edit operations, Source Tape, multicamera, compounds, portable projects, relink, RAW still development and camera metadata; real transitions and animated titles.
- **Color and Spectra:** precision grading, HSL, node graphs, animated parameters, qualifiers, masks, HDR reference workflows, native PQ/HLG delivery and isolated OpenFX CPU effects.
- **Decibel and Deliver:** real buses, audio processing and retiming, caption workflows, native mix and video export; AAF/OTIO/XML interoperability and independently verified constrained IMF multilingual packages.
- **AI and MCP:** native transaction, review, rollback and export tools; cloud speech with user API key and explicit audio consent, optional local inference; no model bundled with the normal package.
- **Professional usability:** interactive command discovery, keyboard profiles, compact layouts, translated controls, normal desktop/Web build names, package integrity and security review.
- **Validation:** security regressions, dependency advisories, two full exact-version test runs and package checks are release gates. External platform/editor/plugin/hardware validation remains distinct from local tests.

How to read the phases: **Plan** is the original list, marked ✅ when the feature works and ⬜ when not (these are not counted), with a note where it was built differently. **Done** and **Open** are the counted milestones. **Progress** lines are tested parts of work that is still open and are not counted as milestones.

### Phase 0: Foundation - v0.0.1

**Milestones:** 6 done, 0 open. Progress lines: 0.

#### Plan

- ✅ UI shell (Media Pool + Timeline + Viewer)
- ✅ Project file .picasso (json + sqlite)
- ✅ Media Pool: import via drag/drop, store metadata
- ✅ wgpu viewer with checkerboard when no clip - done: View > Viewer Overlays > Checkerboard Background (Alpha) shows grey squares wherever no clip covers the picture

#### Done

- [x] Project: autosave every minute beside the project file with "Recover unsaved changes?" at the next open; File > Media Management: Relink Missing Media (matched by name, never guessed when two files share one) and Archive Project (the files the timelines use copied into a folder with a project that points at them)
- [x] Project: Choose Video Layout (YouTube, Instagram, Facebook, TikTok and more: a platform, a template and a quality give the picture size; asked on a new project and from File)
- [x] Project: 23.976, 48, 59.94, 119.88 and 120 frames per second in Project Settings and Deliver, stored exactly (24000/1001 and so on), so sound does not drift over a long timeline
- [x] Project: custom video dimensions in the layout chooser, exact current-size selection, validation and up to 16 local favourites.
- [x] Project: local folder-based project libraries (create, open, reveal, independent lists, search); portable archive restore remaps media safely, includes uncut multicam angles, and refuses to overwrite an existing archive.
- [x] Project: single-file ZIP64 `.picarchive` holds edit and whole pool; direct Open creates an editable workspace, normal Save writes its project, and explicit Save New Archive Version atomically publishes a crash-safe new single-file project. Independent moved-archive/CRC/path/symlink/no-clobber and real workspace save/version test passed. The original archive is intentionally immutable (no in-place ZIP rewrite).

### Phase 1: Media Engine MVP - v0.1.0 (2-3 weeks)

**Milestones:** 11 done, 0 open. Progress lines: 3.

#### Plan

- ✅ Implement `FrameProvider`: `get_frame(timecode) -> RGBA32F` **Differs from the plan: `FrameProvider::frame_at` returns 8-bit RGBA, not RGBA32F.**
- ✅ FFmpeg decoder: H264, H265, ProRes, AV1, VP9, JPEG, PNG, EXR **EXR is accepted on import; decoding it was not checked for this update.**
- ✅ Audio decode to f32 PCM
- ✅ Thumbnail generation + waveform extraction in background thread pool
- ✅ SQLite media pool

#### Done

- [x] Media: bins, smart bins, folder import as a bin, sort and views, source viewer with match frame, EDL and subtitle import/export
- [x] Media: "Change Project Frame Rate?" when the first video of an empty project has another frame rate
- [x] Decoding on the graphics card (D3D11, VideoToolbox, VA-API, CUDA) with a System Preferences switch, falling back to the processor
- [x] Playback: Playback > Hardware Decoding switches decoding on the graphics card off and on without opening System Preferences (the shaking and black pictures a tester saw came from the Edit page's source viewer sharing the timeline's decoder; fixed in 0.4.0 and confirmed on that computer)
- [x] Playback: the graphics card is used for a file only when it is faster than the processor (timed while the file plays, kept for the run); Direct3D 11 was slower than the processor for 10-bit 4K HEVC
- [x] Performance: Optimised Media: small H.264 copies of video files (1280 px, a key frame every 8 pictures) in the data folder, used by the viewer and the timeline with Playback > Use Optimised Media; File > Media Management lists, makes and deletes them for every video of the media pool, on a timeline or not (a file imported twice once), as Resolve does
- [x] Performance: Optimised Media can be cancelled, and a file with a variable frame rate is read as it is instead of getting a constant-rate copy a frame off
- [x] Colour matrix: every YUV picture is read with its own matrix (BT.709, BT.601, BT.2020) and range
- [x] Playback: HDR video (HLG, PQ, BT.2020) is mapped to the SDR timeline when decoded
- [x] Media: Asset Library (Edit and Audio page toolbars, and the Color page's LUT window): linked folders scanned in the background and remembered, search by file, folder and category, previews (LUT colour ramps, a still, a 15 second sound audition), import into the Media Pool, and `.cube` LUTs applied to the selected clip or node as one undo step
- [x] Project metadata: bounded CSV export of file facts and import of source/timeline start timecodes matched only to unambiguous media already in the pool; one undo step. Effects Library Search menu opens and focuses the real search.

#### Progress

- ✅ Camera RAW: explicit locally configured official LibRaw converter, actual DNG Bayer conversion to persistent 16-bit SDR PNG, imported and placed in native GUI; original preserved. No native sensor controls or BRAW/R3D claim.
- ✅ RAW still development: official local LibRaw converts actual DNG to native RGB16, camera/auto/daylight white balance, bounded ±2EV, explicit highlight handling and optional half-size. Native UI imports separately named, non-overwriting developed variants with saved settings; original byte-identical and one Undo. Not a live camera RAW editor, other camera formats unverified.
- ✅ RAW source metadata: bounded classic TIFF/DNG sensor IFD parser reads real camera, sensor dimensions/bits, Bayer CFA, DNG version, available WB and EXIF, never substitutes JPEG preview facts or invents missing values; native import atomically persists source/derivative notes accessible in Photo and Media with Undo. Malformed/unsupported metadata remains unavailable without blocking a valid official decode.

### Phase 2: Timeline Edit MVP - v0.2.0 (Core Resolve)

**Milestones:** 15 done, 0 open. Progress lines: 3.

#### Plan

- ✅ Track model: Vec<Track>, Track { clips: Vec<Clip> }
- ✅ Clip { media_id, in/out, timeline_in, speed, transform }
- ✅ Operations: Insert (I), Overwrite (O), Ripple Delete, Roll
- ✅ Fit to Fill and Place on Top - done: Edit > Fit to Fill (Shift+F11) puts all of the selected media between the In and Out marks at the speed that fits; Edit > Place on Top (F12, and the Cut page button) puts it on the first free track above the clips at the playhead, adding a track when needed
- ✅ Linked audio for J-cuts and L-cuts - done: a video's sound gets its own clip on an audio track, linked to the picture; Clip > Link Clips (Ctrl+L), Unlink Audio and Video, Timeline > Linked Selection (Ctrl+Shift+L)
- ✅ Trim with mouse + JKL playback
- ✅ Freeze Frame and Reverse Clip - done: Clip > Retime Controls > Freeze Frame (Shift+R) holds the frame under the playhead for the clip's whole length (silent); Reverse Clip plays picture and sound backwards, and splits and trims keep the frames they still show
- ✅ Paste Insert - done: Edit > Paste Insert (Ctrl+Shift+V) pastes at the playhead and pushes the rest of those tracks later
- ✅ Slip and Slide - done: Trim > Slip Clip (, and .) shows other footage in the same place; Trim > Slide Clip (Alt+, and Alt+.) moves a clip between its neighbours, which grow or shrink to fill
- ✅ Undo/Redo with command pattern
- ✅ Several timelines per project - done: Timeline > New Timeline (Ctrl+Alt+N), Switch Timeline (Ctrl+Alt+.), Delete Timeline; the timeline name over the Edit page's timeline viewer lists them; each keeps its own tracks, markers and In/Out, and all are saved in the project
- ✅ Compound clips - done: Timeline > Create New Compound Clip (Alt+G) puts the selected clips into one clip on the lowest video track among them (its clips kept in a timeline of their own, saved with the project); its picture, sound, opacity, grade and transform work like any clip's, and Decompose in Place puts its clips back where it was, trimmed to what it showed

#### Notes from the early versions

- Clip Attributes and Render in Place - done: Clip > Clip Attributes... (rename a clip; see its track, media, type, start, end, duration, source in, speed, nodes, effects and link) and Clip > Render in Place (renders the clip with its grade, effects, transform and speed in the background to a ProRes file in %APPDATA%\Picasso Suite\Rendered Clips, imports it and swaps the clip's footage for it; opacity and blend stay live; one undo)
- Trim options - done: Trim > Dynamic Trim Mode (Alt+W, because W is Go to Out: picks the edit nearest the playhead; play and stop, or scrub, and the edit rolls to the playhead), Loop Trim (after a trim or roll the edit plays around in a loop), Asymmetric Trimming (dragging an edit moves one side only and ripples the track), Ripple Trim Previous / Next (the same as Ripple Start / End). Not yet: Trim Editor window, JKL keys while in dynamic trim
- Multicam - done: Clip > New Multicam Clip... (or the media pool's right-click menu) makes a multicam clip of 2 to 16 videos, each with the frame that shows the shared sync moment; the Multicam window (Clip > Multicam Viewer, or the Multicam button above the Edit timeline) places it on the timeline, shows the angles, and a click on one (or keys 1 to 9) cuts the video there and carries on with that camera at the same moment; sync frames can be changed there; one undo per switch. Not yet: syncing by timecode or waveform, live angle previews, switching sound

#### Done

- [x] Editing: cut/trim/ripple/roll/slip/slide, Dynamic Trim, Loop Trim, Asymmetric Trimming, locks, clip colours, compound clips, multicam, speed changes and ramps, keyframes, effects, titles with Text+ looks
- [x] Fixes: cut with linked clips, looped video showing the offline picture
- [x] Timeline: Delete Track from the track header's right-click menu; selection arrow and loop icons redrawn as in Resolve
- [x] Cut page: timeline with clips as in Resolve (blue overview bar, film strip and waveform at the bottom, red V1/A1, red playhead)
- [x] Cut page: the grey lead-in before a track's first clip
- [x] Cut page: the track buttons beside the tracks (lock, solo, mute, picture) act on the selected clip's track, undo and are saved with the project; solo silences the other tracks and picture off keeps a video track out of the program
- [x] Cut page: the height arrows of the track button row
- [x] Playback: the timelines keep the width of a second at every frame rate (a 60 fps project ran 2.5 times faster across them); the Cut page's lower timeline keeps the playhead in the middle; the Edit page's source viewer decodes apart from the timeline, so it no longer blinks or slows playback of the same clip; long clips draw only their film strip and waveform on screen
- [x] Editing: Edit > Paste Mix to Current Track (the sound of the copied clips on the current sound track, at the playhead, as one undo)
- [x] Edit timeline: the track headers' lock, mute and solo buttons take clicks; bigger names and buttons; the tracks that do not fit are scrolled to (wheel and a bar at the right edge) instead of squeezed
- [x] Editing: Audio > Auto Align Clips > Based on Timecode (the start timecode read from the file, drop-frame counted, turned to the project's frame rate; one undo)
- [x] Editing: Clip > Auto Align Clips > Based on Waveform (GCC-PHAT on the voice band; the earliest clip stays, one undo step, refused when no sound is clearly shared)
- [x] Timeline: dragging a clip above the top or below the bottom track makes a new track for it, and a linked picture and sound move together (one undo step)
- [x] Multicam: common-range placement, manual or timecode synchronization, waveform synchronization with real local video audio from the first minute, up to 16 live decoded angle previews and picture-only or picture-plus-linked-sound switching; undo and persistence.
- [x] Editing: native Trim Editor with two actual source images, handle-aware roll preview/Apply/Undo, JKL dynamic trim, detached live timeline with transport, waveform alignment with different source speeds, reversed and frozen clips (within supported local media and timing bounds).

#### Progress

- ✅ Cut: true picture Source Tape navigation and end-of-timeline append, audio-only append, smart insert and independent ripple overwrite, Undo and actual source texture.
- ✅ Cut/Edit: genuine Blade mode with click-to-split linked A/V at the same frame, snapping, lock refusal and one Undo; switching modes clears stale trim gestures.
- ✅ Cut: source In/Out/Clear drives true marked-range append and smart insert; synchronized ripple overwrite retains linked video/sound source offsets and shifts later linked clips atomically. Actual GUI entrypoints, native save and Undo, locks and irregular links guarded.

### Phase 3: Render & Effects - v0.3.0

**Milestones:** 43 done, 3 open. Progress lines: 9.

#### Plan

- ✅ Compositor: layer stack with blend modes (wgpu shader) **Differs from the plan: composited on the processor, not by a wgpu shader.**
- ✅ Transitions - done: Effects > Video Transitions > Cross Dissolve and Dip to Color (to black), Audio Transitions > Cross Fade, Remove Transition, and Timeline > Add Transition to All Edits (Ctrl+T); one second long, centred on the cut nearest the playhead, drawn as a box over the cut; the sounds of the two clips cross-fade
- ✅ Transform effect: GPU shader **Differs from the plan: done on the processor; no GPU shader.**
- ✅ Opacity + Crop
- ✅ Frame cache LRU (RAM + disk) - done: viewer pictures in RAM (1 GB), slow ones also on disk (4 GB); Playback > Delete Render Cache

#### Notes from the early versions

- Titles - done: Effects > Titles > Text adds a "Basic Title" on a free track above the playhead; the Edit page Inspector edits its words, size, colour, place and bold (drawn with Noto Sans through ab_glyph)
- Keyframes, Text+ and effects - done: keyframes for opacity, position X/Y, zoom and rotation (the Inspector's diamonds add or take away a keyframe at the playhead, arrows go to the one before or after, a changed value of an animated property becomes a keyframe; linear or eased; they follow splits and trims and show as diamonds on the timeline clips; Clear keyframes); Text+ titles (Effects > Titles > Text+, and a Text+ section for every title: alignment, tracking, line spacing, opacity, outline, drop shadow with softness, background box with padding); video effects after the grade (Gaussian Blur, Sharpen, Mosaic, Invert Colors, Black and White, Sepia, Glow, Vignette, Film Grain) from Effects > OpenFX / Picasso FX, the Inspector and the Effects page's tools, each with a strength, on/off, order and removal; the Effects page's mask tools add power windows

#### Done

- [x] Editing: Timeline > New Effects Clip (`Alt+Shift+E`; a transparent clip on a free video track whose grade, effects, transform, opacity and blend mode apply to the composite of the tracks below; one undo, adds no timeline; written to OpenTimelineIO, left out of XML and AAF)
- [x] Effects: Green Screen and Blue Screen keys (**Picasso FX > Key**: chroma plane distance, soft edge, spill removal; the strength is the tolerance)
- [x] Effects: Box, Radial, Zoom, Tilt-Shift and Lens Blur, Noise Reduction and Unsharp Mask; Transitions: Blur Dissolve
- [x] Effects: 20 more (Exposure, Posterize, Vibrance, Duotone, Flicker, Luma Key, Twirl, Bulge, Pinch, Kaleidoscope, Mirror Split, Tile, Camera Shake, Scanlines, Halftone, Hexagon and Dot Pixelate, Pencil Sketch, Abstraction, Prism), each driven by its strength
- [x] Effects that read other frames: Echo, Strobe, Motion Trails, Smear, Motion Blur, Deflicker, Color Stabilizer, Frame Replacer, Automatic Dirt Removal
- [x] Effects know the project's frame rate (Flicker, Camera Shake, Ripple, Wave); a reversed clip keeps its pitch
- [x] Repair and finishing effects: Despill, Gamut Limiter, Contrast Pop, Fringe Fix and Defringe, False Color, Dehaze, Deband, Dead Pixel Fixer, Beauty; and stylise effects: Colored Border, Chromatic Aberration, Edge Detect, Emboss, Stroke, Watercolor, Stylize
- [x] Keys: Red, Magenta, Cyan and Yellow Screen, HSL Key for six hues, 3D Keyer in four colour sets, Matte Shrink, Grow and Soften
- [x] Sharpen effects: Sharpen Edges and Soften and Sharpen (with Sharpen and Unsharp Mask, four ways to sharpen)
- [x] Transform effects: Feathered Crop (four edges and each side) and Collage 2x2, 3x3, 4x4
- [x] Warp effects: Lens Barrel and Pincushion, Ripple, Wave, Vertical Wave, Horizontal and Vertical Bow, Square Bulge and Pinch, Corner Pin from four sides
- [x] Light effects: Light Rays, Bloom, Halation, Lens Flare, Aperture Diffraction, Lens Reflections (one strength each; light also shows over clear areas)
- [x] Texture effects: Fast Noise, Texture Pop, Detail Recovery, Analog Damage, Film Damage, JPEG Damage (one strength each, repeatable per frame)
- [x] Generators: 21 (four-colour, vertical, diagonal and radial gradients; full-field and EBU bars, grey ramp and scale, 100 mV steps, YCbCr ramp, three BT.2111 HDR bar patterns; noise, colour noise, noise gradient, grid, windows, countdown, timecode burn-in)
- [x] Transitions: 50 wipes, irises and shapes (Wipe, Push, Band, Center, Clock, Radial, Spiral, Venetian Blind, X; eighteen irises with their direction variants; boxes, heart, stars with 4, 5 and 6 points, triangles), one arrival field each, drawn on every core
- [x] Motion transitions: Slide Out in four directions, Barn Door (vertical and horizontal, opening and reversed) and Split (horizontal and vertical, apart and reversed)
- [x] Dissolves: Additive Dissolve (the pictures add up in the middle), Non-Additive Dissolve (the brighter wins) and Smooth Cut (a morph along the motion between the two pictures, found by block matching, 32 ms for a 1080p frame)
- [x] Transitions: 29 more (**More Transitions**: flashes, zooms, rotations, glitch, shake, circles, flip, slices, warps, tunnel, burn, slides, pans, fall, film strip, wipe, paint, swing), drawn on the processor on every core
- [x] Tracking: `picasso-track` (point tracker, planar tracker, homographies, stabilisation analysis), the maths only
- [x] Effects: 22 more (**Picasso FX > Glitch**: Block, Digital and Scanline Glitch, RGB Split; **Film and Light**: Film Burn, Light Leak, Super 8, VHS and CRT, Star Filter, Bokeh Dream, Sparkle; **Zoom and Pulse**: Infinite Zoom, Shockwave, Zoom Punch; **Paint**: Oil Paint, Neon Edges; **Grade**: Cinematic Grade, Hue Shift, Brightness, Contrast, Gamma, Saturation)
- [x] Transitions: 18 looks made of noise, cells and light (**Video Transitions > Looks**: Interference Blast, Bubbles, Zoom Swirl, Honeycomb, Ink Bleed, Kaleidoscope Spin, Lens Flare Wipe, Liquid Smudge, Luma Fade, Digital Rain, Particle Wind, Pixel Swap, Plasma Burn, Radial Zoom Blur, RGB Displacement, Triangle Mosaic, VHS Roll, Shatter)
- [x] Keyframes: 34 curves to the next keyframe (Straight, Jump, Smooth, Ease, Sine, Quad, Cubic, Quart, Quint, Expo, Circ, Back, Elastic and Bounce, each in, out and in-out), chosen from the ~ button beside a keyframe in the Inspector; the value stays inside what the property can be when a curve overshoots
- [x] Effects: 12 Looks (**Picasso FX > Looks**: Cinematic, Dream, Neon Night, Retro Tape, Sunset Leak, Bling, Glitch Cut, Anime Punch, Beat Drop, RGB Rave, Slow-Mo Drop, Snap), stacks of effects added to a clip in one click
- [x] Titles: 17 ways to come in (fade, slides, rise, drop, zooms, pop, stamp, spin, blur, wipe, typewriter, flicker, glitch), set in the Inspector's Text+ section with a duration
- [x] Tracking: use `picasso-track` in the interface: a Track button for Match Move and Stabilization in the Inspector on the Edit page, and window tracking on the Color page
- [x] Effects: effect bundles (`.picef` files, a zip of effect templates, titles, transitions and LUTs) installed from File > Import > Effect Bundle or dropped on the window, read within size limits like every other file (at most 256 entries, 16 MB an entry and 64 MB read, entries that name a place outside the bundle, a device or a control character refused, LUTs parsed and checked), and offered in the Effect Bundles window and the Inspector's presets
- [x] Edit: a docked Effects Library in place of the Bins and Media Pool (the top-left **Effects** button toggles it; Video Transitions, Titles, Generators, Effects, Looks and Audio FX, searched by name, each added with one undo step)
- [x] Effects: Storm Flash (a pale glow in the top of the picture and now and then a bolt of light; Picasso FX > Film and Light) and Downbeat Jolt (the picture shakes on the beat and settles; Picasso FX > Zoom and Pulse), written in Rust on Picasso's own technology (the processor effect engine of `picasso-color`, so they run on every machine, in the viewer and in an export)
- [x] Generators: Studio Bars (ECR 1-1978: 75 % bars, reversed strip, -I, white, +Q and PLUGE row) and Tenfold Grey, drawn by Picasso's own generator code
- [x] Plugins: OpenFX groundwork in the `picasso-ofx` crate: finding `.ofx.bundle` binaries, listing the plugins of a binary in a disposable child process, and describing and rendering one frame of a CPU Filter effect there (developer commands `--list`, `--inspect`, `--describe` and `--render`)
- [x] Keys: custom picked RGB/HSL/3D key colours with tolerance, softness and spill removal, Picture/Matte/Status views. Single sampled key colour per effect, with editable Inspector controls.
- [x] Effects: Color Palette (2–8 actual image colours), spatial Dust Buster and Patch Replacer with picked regions and feather, rendered in the same engine for preview and export.
- [x] Plugins: explicitly selected CPU Filter OpenFX on clips, static Inspector parameters, isolated native worker, blend control, real preview/export and persistence by identifier without executable path. Missing/unapproved plugins are reported and export is refused rather than silently skipping the effect.
- [x] Transitions: motion blur, border, feather, colour and reverse on Slide Out, Split and Barn Door; Wipe Reverse; shared editable settings are applied by the renderer instead of only the preview.
- [x] Graphics: Drop Shadow, actual frame-holding Stop Motion, configurable edge Wipe, Dip to Color with editable midpoint, lower-third and scrolling titles, existing Effects Clip as adjustment clip, and seven real transparent camera overlays plus Night Vision image grade. Native equivalents, not proprietary preset clones or live telemetry.
- [x] Titles: real per-letter/per-word stagger, entry and exit animations, karaoke, neon, chrome and handwritten styles, preview/export and OTIO Picasso metadata; original OFL font licence retained.
- [x] Looks: actual beat-marker-triggered punch/jolt keyframes and editable flash overlays with strength and atomic Undo, custom native effect-stack presets, and three picture+editable-title templates. Real renderer comparison and roundtrip undo verified.
- [x] Effects: bounded ordered temporal staging samples the complete preceding stack, including actual nested picture/title frames and earlier adjustment-track composites; preview and export share the order. Memory limits are explicit rather than silently dropping effects.
- [x] Match Move and planar four-corner Surface Tracker: real point/planar analysis, persistent measured tracks, stabilize or transfer motion to an overlapping overlay, actual compositor output; collage columns, rows, spacing, rounded corners and stretch/contain/cover. Not a deformable 3D surface.
- [x] Warper 3×3 and free Corner Pin: 9/4 draggable viewer vertices, normalized saved points, topology protection, numeric editing, undo and actual PNG composite. Existing simultaneous tracking transformations may require numeric editing.
- [x] Generators: real persisted editable noise/grid, line widths/feather, countdown start, gradient angle and colours; clip-local generator settings and RGB keyframes use curve engine, Inspector, save/split and actual preview/export.
- [x] Transitions: actual type/duration, reverse, shutter, border/feather, strength, direction/axis, zoom, angle, repeat bands/cells, density and intrinsic colours where applicable; pixel audit across all 115 kinds and exact endpoints. Native semantics, not proprietary Resolve shaders.
- [x] Keyframes: editable graph and cubic Bézier handles, shape-preserving cutting, OFX, generator, track audio FX and native video effect scalar amount/numeric parameters; effect insert/reorder/remove and exact-prefix append preserve valid associations, ambiguous replacement explicitly clears them. Mesh vertex animation and interchange of native automation are not claimed.

#### Progress

- ✅ Spectra: bounded real split/merge topology, six merge modes, alpha and scalar animation, saved project/PNG and Undo.
- ✅ OpenFX: actual native Byte/Short/Float CPU Filter and General Source/Output processing with isolated worker and pinned depth.
- ✅ OpenFX: standard bounded CPU MultiThread and mutex suite, real IsIdentity; Windows GNU and WASM host compilation.
- ✅ Spectra/OpenFX: real bounded previous/next frame requests in chained native CPU effects, including adjustment lower composites; actual preview/export, three pixel depths. No unrestricted temporal/GPU/multi-input promise.
- ✅ Spectra/OpenFX: one explicit named CPU General RGBA auxiliary still input from the Media Pool, optional disconnected state, dependency protection and saved routing, Byte/Short/Float and exact preview/PNG export. No arbitrary live auxiliary tracks, GPU or combined temporal+auxiliary claims.
- ✅ OpenFX: actual CPU General plugin combines measured adjacent Source frames and one explicitly approved same-time RGBA auxiliary still, Byte/Short/Float, strict output comparison and persisted route. Missing/unapproved inputs and off-time auxiliary requests fail; GPU and unrestricted inputs remain open.
- ✅ Titles: nine native clip-local typography keyframe lanes (size, X/Y, opacity, letter and line spacing, RGB), real independent pixel changes, exact save/reload and split parity; shared media unaffected. Real Inspector diamond key captures the actual value and Undo restores the previous lane.
- ✅ OpenFX standard CPU Output alpha: premultiplied and opaque output metadata negotiated, actual native Byte/Short/Float conversion to straight alpha before compositing, transparent/opaque and PNG=viewer tests; no GPU/other plugin parity.
- ✅ OpenFX bounded integer in-canvas Output RoD and input ROI: real lower-left offset and full row stride, transparent pixels outside declared region, cropped identity, proper overlap and disjoint/invalid ROI handling, actual Byte/Short/Float Studio preview/export. Fractional, out-of-canvas or unrestricted tiled regions rejected.

#### Open

- [ ] Effects: 67 built-in effects now have 218 individually pixel-verified named parameters including keys, HSL/3D, radius/centre, dots/colours, Tilt-Shift band and Lens Blur highlights, film/analog, light/tints, repair, border/stroke/emboss/crop, with preserved old defaults and native scalar automation. Remaining effect-specific control depth and proprietary parity remain open
- [ ] More effects and looks: real local Depth Anything V2 Small relative-depth fog, depth view and depth-guided defocus, and real MediaPipe single-frame landmark-based masked Face Retouch, now verified. Foreground alpha cutout enables a Behind Subject composition workflow. Bounded independently analysed temporal depth/relighting and face-retouch frames now work; temporally coherent depth/face tracking, advanced face deformation/props and the remaining effect templates are still open. Native Audio Spectrum Bars and Waveform Line now use actual bounded top-level timeline audio before track FX; motion-compensated Motion Smoothing now interpolates fractional retimes. Normal-forward nested compound DSP and optional pitch preservation now work; retimed/reversed live DSP clock maps now work; remaining native-rate conversion and other AI effects remain pending
- [ ] Plugins: CPU Filter host-driven animated numeric/held discrete parameters, persisted keyframes, clip splits, real preview/export and Spectra graph has a bounded two-branch split/merge topology, six real merge modes and an editable serial prefix/suffix. Filter and General Source/Output CPU plugins support pinned Byte, Short and Float native RGBA buffers, standard bounded single-CPU MultiThread suite with mutexes and genuine IsIdentity source pass-through; preview/export stays RGBA8. Real bounded previous/next frame sampling through chained native CPU effects and adjustment composites now works. One named General RGBA auxiliary still input now works, including simultaneous bounded ±1 Source temporal sampling with the approved same-time auxiliary; standard premultiplied/opaque Output alpha conversion and integer in-canvas Output RoD/ROI now genuinely render; unrestricted live additional inputs, graph, arbitrary temporal range/state, other contexts, GPU, commercial plugins and native macOS/Windows remain open

### Phase 4: Color MVP - v0.4.0

**Milestones:** 8 done, 1 open. Progress lines: 6.

#### Plan

- ✅ Primary corrector: Lift/Gamma/Gain/Offset as 3D math (not wheels UI first)
- ✅ Scopes: Waveform (compute shader), Vectorscope, Histogram **Differs from the plan: measured on the processor, not by a compute shader.**
- ✅ LUT (.cube) loader + apply
- ✅ Node graph UI (simplified: Serial nodes only for MVP) - done: up to 16 serial nodes per clip, applied in order; Color > Nodes > Add Serial Node (Alt+S), Enable/Disable Current Node (Ctrl+D); right-click a node to reset, remove its LUT or delete it

#### Notes from the early versions

- Gallery stills - done: Color > Grab Still (Ctrl+Alt+G, or the gallery's grab button) keeps a picture of the frame and its clip's nodes in the project; the gallery shows them (1.1.1, 1.2.1 ...); double-click or Apply Grade gives the grade to the clip at the playhead, Play Still shows the still beside the picture, Delete Still removes it
- Qualifier and power windows - done: Color page palettes Qualifier (HSL key with soft edges, picker on the viewer, invert, clean black/white, blur) and Window (linear, circle and gradient windows, up to eight per node, on/off, invert, size, pan, tilt, rotate and softness, dragged, sized and turned on the viewer); Highlight shows the key (graded part in colour, the rest grey)
- Parallel and layer nodes - done: Color > Nodes > Add Parallel Node (Alt+P) and Add Layer Mixer (Alt+L); a parallel node grades the same input as the node before it and its change is added to the result, a layer node grades the running picture and lays the result over it; both have a Mix strength (right-click a node > Node Mode, Mix); the graph tags them

#### Done

- [x] Colour: serial, parallel, layer and outside nodes, qualifier and power windows, LUTs, gallery stills, scopes
- [x] Color page: Curves - Custom panel with a live histogram and editable Y, R, G and B curves (points added, dragged and removed; intensity and soft clip act on the picture; saved per node), the lower half on Resolve's proportions, wheels redrawn
- [x] Color page: the mini timeline strip shows the clips of up to three picture tracks
- [x] Color page: the mini timeline's ruler does not repeat a time on an empty or short timeline
- [x] Color: the Hue vs Hue, Hue vs Sat, Hue vs Lum, Lum vs Sat, Sat vs Sat and Sat vs Lum curves (drag on the graph; a histogram of the keyed value behind it, an intensity and a reset for each; saved per node, old projects load straight); hue-keyed curves leave greys alone
- [x] Performance: the Color page's scopes and curve histogram are measured on a thread of their own
- [x] Color: gallery still comparison in full split, draggable horizontal and vertical wipe with actual reference textures; display only.
- [x] Project: graded-clip Lightbox with selection/filter; native detached review and clean-feed viewports (actual Linux windows verified); editable reel, scene, take, camera, keywords and description, persistent with undo and CSV exchange. External display-specific placement remains part of platform validation.

#### Progress

- ✅ Color: Log Wheels, six SDR tonal zones, RGB mixer, hue/saturation mesh, Key output, CST, live RGB scopes and reference-still Shot Match.
- ✅ Color: optional float serial grading, 24 persisted node keyframe parameters, actual preview/export parity, and direct access to Power Window Tracker, sizing, blur and motion effects.
- ✅ Media/Color: actual PQ/HLG 10-bit input mapped with RGBA64 precision to SDR, and native 16-bit SDR still grading/PNG export with actual adjacent 16-bit sample preservation; full HDR mastering remains open.
- ✅ Color: compatible serial, parallel, layer and RGB branches carry float precision, including per-pixel HSL selection, Clean Black/White and Node Key Output gain/offset/invert. Independent PNG16 pixels distinguish adjacent original samples otherwise identical after 8-bit conversion; preview, persistence and Undo tests. Spatial masks, qualifier blur, depth, HDR composition remain open.
- ✅ Native HDR: clip-local real BT.2020 linear-light exposure, RGB balance and saturation on original matching PQ/HLG 10-bit sources. Independent FFmpeg decoded both transfer functions, per-cut precision, neutral exact path, save/split/Undo, source preservation and refusal of ordinary SDR delivery with active native HDR grades. Actual Color panel Apply and MCP metadata/review/SDR refusal tested. Not unrestricted HDR grading/composition or HDR display.
- ✅ Native HDR reference: actual high-depth, tagged original PQ/HLG frame decoded, graded, then tone-mapped into a bounded SDR reference image (source cap, 1280×720 output, native color calculation verification and timestamp selection). Not an HDR monitor or pixel-exact downsized master.

#### Open

- [ ] Color: RGB Splitter/Combiner, editable closed polygon/B-spline masks (up to 32 points, feather and invert) and gallery split/wipe now function; real editable brush-mask paths and transparent animated particles now work. Node-local Log Wheels, six SDR tonal zones, RGB mixer, 18-point hue/saturation mesh, Key output gain/offset/invert, D65 SDR Color Space Transform (Rec.709, Display P3, Rec.2020, five transfer curves), RGB waveform/IRE and chroma target references now render and persist; opt-in high-precision float carry across compatible serial/parallel/layer/RGB grade graphs, including per-pixel HSL selection and Key Output; 24 per-node animated parameters, Linear/Hold/Smooth; editable reference-still Shot Match; local U²-NetP single-frame soft foreground matte and imported grayscale matte. Geometric tracking of saved subject mattes now follows measured point/planar motion on actual frames, including bidirectional reference, scale/rotation and invalidation on source changes; not semantic resegmentation. PQ/HLG 10-bit ingest now uses RGBA64 before SDR tone mapping; genuine native SDR PNG16 input/grade/output, optional official LibRaw Bayer DNG → PNG16 derivative with WB/exposure/half-size/highlight controls and actual bounded source metadata, independently reanalysed 2–24 frame foreground sequence and alpha cutout verified. Constrained native tagged HDR 10-bit cuts/trims and clip-local linear-light exposure/RGB balance/saturation to FFV1/HEVC now work; actual bounded high-depth decoded SDR reference available, full ordinary viewer remains SDR; full end-to-end HDR grades/composition/display, direct camera sensor/RAW video controls, object-instance Magic Mask and unrestricted particle node simulation remain open

### Phase 5: Audio MVP (Fairlight Lite) - v0.5.0

**Milestones:** 11 done, 0 open. Progress lines: 3.

#### Plan

- ✅ Mixer: per-track gain + pan + meter
- ✅ Clip audio gain + fade in/out
- ✅ Export mixdown

#### Notes from the early versions

- Monitoring - done: solo (S) on the Audio and Deliver pages, Bus 1 level and mute, the speaker volume, mute and DIM (-20 dB) change what is heard, never the project or an export
- Audio page with clips - done: picture in the viewer, only sound tracks on the timeline, A1/B1 headers with level, lock, record arm, solo, mute and a meter, numbered meters, mixer strips with R S M
- Loudness - done: the Audio page's Loudness panel measures what is played as ITU-R BS.1770 / EBU R 128 define it (K-weighting, momentary, short-term, short max, gated integrated, loudness range per EBU Tech 3342), in LU against -23 LUFS, with Pause and Reset; the Control Room shows the highest true peak (estimated by 4x oversampling)
- Audio effects and recording - done: each sound track has an EQ (low shelf, mid bell with Q, high shelf; RBJ cookbook biquads) and a compressor (threshold, ratio, attack, release, make-up; stereo-linked) that the mix, playback and exports go through; the Audio FX window (Effects > Audio FX > EQ / Dynamics, the Inspector, a click or right click on a mixer strip's curve) draws the EQ curve and the compressor's transfer curve, and the strips show the real curve; recording: R arms sound tracks, the record button (or the Cut and Edit pages' voice-over button, which arms a track itself) records from the default input device while the timeline plays, and stopping writes the take to a WAV file in the app's Recordings folder and lays it over the armed tracks where recording began

#### Done

- [x] Audio: per-track EQ and compressor, recording from the default microphone, voice-over, normalize, loudness (BS.1770), Bounce Mix to Track
- [x] Audio: Clip > Enable / Disable Audio Scrubbing (a tenth of a second of the mix at each new place of a playhead dragged by the ruler, on every timeline; kept in the preferences); Audio > Bounce Selected Tracks
- [x] Audio: clips played faster or slower keep their pitch (WSOLA time stretch, forward clips from 0.1x to 16x)
- [x] Audio: 29 sound effects per track (**Effects > Audio FX**: Space, Texture, Transmission, Utility and Voice groups, up to eight in a chain after the EQ and compressor, switched, ordered and set in the track's Audio FX window)
- [x] Audio: Mark > Add Markers on Beats (spectral-flux onsets, tempo by autocorrelation, a beat grid with the first beat of each bar in another colour; hits only where there is no steady tempo)
- [x] Audio: fade curves (Straight, Even power, Midway, Late rise, Early rise, Silk) for the fade in and out of a clip and for crossfades, set in the Inspector, kept with the clip and applied by the mixer and the export
- [x] Audio: Clip > Dip Music Under Voice and Clip > Remove Voice Dip (the selected clips go down 12 dB where the clips on the other tracks are loud, with a ramp down before and up after, kept with the clip in frames of the timeline, applied by the mixer and the export, one undo step), built on Picasso's own technology (the Rust mixer of `picasso-audio`, the command and undo system of `picasso-core`, and a level detector that needs no model download)
- [x] Audio: real selected recording-device ID remembered locally, additional PCM input formats, final partial recording blocks kept; adjustable Voice Dip level, sensitivity and ramps/hold; local full-chain audio FX presets with undo.
- [x] Beat: async local source analysis, marker-aware snap, nearest-beat and selected-clips batch cuts with undo; Decibel BPM and estimated 4/4 grid, reverse/speed mapping, frozen pictures cut to existing beat markers (frozen audio is silent).
- [x] Audio: Voice Dip uses a genuine local WebRTC-derived neural VAD with stationary-spectrum guard, plus adjustable dip level, ramps, hold and sensitivity. Speech fixture positive and pure tone/chord/noise/silence negative; not a universal singing/dialogue separator.
- [x] Audio: per-track selectable mono/stereo input channels on one physical capture device; persistent named stereo output/submix buses with acyclic nested routing, gain, balance and mute; actual ADR, audio FX cache, link groups, loop jog, track FX automation and opt-in post-clip tails. Virtual multichannel capture and PCM24 export matching preview verified. Per-bus EQ/dynamics/native DSP with automation, tails and preview/PCM export/cache parity verified. Independent physical output devices remain separate scope. Native forward/reverse/retimed compound playback retains inner track/bus effects; bounce if reversing previously rendered effect tails is required.

#### Progress

- ✅ Decibel: actual summed bus EQ, compressor, native insert effects, automation, tail and pre-bus cache/preview/export parity.
- ✅ Decibel: normal-forward compound inner track/bus DSP, instance isolation, opt-in pitch preservation at retime, actual PCM24 preview/export. Cut continuous native Source Tape audition at measured sample boundaries, verified with a virtual ALSA device.
- ✅ Decibel: normal and retimed/reversed compound interior live track/bus DSP, source-clock automation remapping and independent instance processing. Actual PCM24 export equals preview at four rates/directions and native timeline reverse/speed/Undo passed. Live inserts are not reversed rendered tails.

### Phase 6: Deliver and Interchange - v0.6.0

**Milestones:** 13 done, 3 open. Progress lines: 7.

#### Plan

- ✅ Export pipeline: Timeline -> Encoder
- ✅ Presets: H264 YouTube, H265, ProRes 422 (via ffmpeg), WAV
- ✅ Render queue + progress

#### Notes from the early versions

- Subtitles - done: Deliver > Subtitle Settings > Export Subtitle writes the timeline's titles as SRT, WebVTT or IMSC1 next to the render (As a separate file); Burn into video keeps them in the picture
- Deliver with clips - done: the clip strip (number, track, picture, codec such as "H.264 High L4.0", the clip at the playhead outlined in red), V/A track headers with on/off, solo and mute, Edit-style clips and the render range bar

#### Shown but not working at 0.2.1 (historical; much of it has been done since)

- Audio: the "Bus 1 -> Auto" output choice; choosing the input device; the automation buttons beside the transport; the tool row's range, edit, waveform zoom and track height modes
- Deliver: "As embedded captions" for subtitles (needs a container that carries them)
- Color: splitter/combiner nodes; the viewer's split and wipe; window tracking; magic mask
- Menus still planned: project libraries, archives, AAF/XML timeline export, media management, Paste Mix, timeline in a new window, audio scrubbing, auto align, effects clips, more OpenFX, effects search, splitter/combiner nodes, Lightbox, ADR, bounces, audio effect cache, audio link groups, loop jog, layouts, dual screen, clean feed, tutorials, update check, metadata import/export
- Page buttons still planned: sync; live sources; transform overlay; split screen wipe; source viewer sound
- Titles: animated text (Text+ looks are done)
- Transitions: wipes and other dip colours; dragging a transition's edges; Speed Ramp

#### Done

- [x] Deliver: H.264, H.265, ProRes, WAV, PNG sequence, render queue, subtitles
- [x] Deliver: Render Settings preset list with Resolve's presets, icons and resolution submenus
- [x] Deliver: renders start at 60 frames per second (Timeline Frame Rate and the other rates stay in the list)
- [x] Deliver: AV1 (MP4), VP9 (WebM), DNxHR LB to 444 (QuickTime), lossless FFV1 (Matroska) and MP3; 10-bit H.264, H.265, AV1 and VP9
- [x] Deliver: graphics card encoders (NVIDIA NVENC, Intel Quick Sync, AMD AMF, Apple VideoToolbox, VA-API) for H.264, H.265 and AV1, checked at start so those without a card are greyed out
- [x] Deliver: MXF preset (FFmpeg's MXF muxer: MPEG-2/DNxHD/H.264 video, 48 kHz PCM audio) and Pro Tools renders baked .wav audio plus an AAF that references it (absolute stem paths; not yet opened in Pro Tools)
- [x] Interchange: OpenTimelineIO export (File > Export > Timeline: OpenTimelineIO)
- [x] Interchange: Final Cut Pro 7 XML and Premiere XML export (`xmeml` 5: tracks, clips by file, gaps, dissolves, speed, reverse, freeze, markers), from File > Export > Timeline: XML and the Final Cut Pro 7 and Premiere XML presets
- [x] Interchange: AAF export (`picasso-aaf`: composition with timecode, V/A tracks of clips, fillers and dissolves; a master clip and a linked file source for each file, with its address), from File > Export > Timeline: AAF and the AVID AAF preset; read back with pyaaf2, not yet tried in Media Composer, Pro Tools or Premiere
- [x] Interchange: OpenTimelineIO import (File > Import > Timeline, or a dropped `.otio`): a new timeline, clips matched to the pool by path then name, missing files imported or kept offline, gaps, dissolves, speed, reverse, freeze, markers, any frame rate
- [x] Import: `.edl`, `.otio`, `.srt` and `.vtt` files dropped on the window open as they do from File > Import
- [x] Interchange: Final Cut Pro 7 / Premiere / Resolve XML and AAF import (File > Import > Timeline, or a dropped `.xml` or `.aaf`): a new timeline, clips matched to the pool by path then name, files imported or kept offline, gaps, dissolves, speed, reverse and freeze (XML), stereo pairs heard once, any frame rate; an imported picture and its sound are linked, so the sound is heard once (OTIO too)
- [x] Interchange: AAF marker names and positions import/export with independently read pyaaf2 fixtures; OTIO nested normal-speed video sequences import/export as editable compound clips, XML nested sequence import with trim and cycle checks.

#### Progress

- ✅ Interchange: constant-speed nested audio/video OTIO/XML, independent retimed nested picture AAF, mixed multilayer OTIO/XML sample/pixel roundtrips and limited mixed still-picture/sound AAF slots.
- ✅ Media: genuine local IMF CPL import with package-path security, exact picture/audio source samples and explicit incomplete-package backup refusal.
- ✅ Deliver: constrained 1080p24 App2E SDR IMF authoring with actual local OpenJPEG/CineCert/Photon, native GUI + bridge CLI, independently validated CPL/PKL/ASSETMAP/MXF and decoded pixels/PCM, no overwrite.
- ✅ Deliver: original tagged PQ or HLG BT.2020 10-bit native cuts/trims/exposure to FFV1 lossless or software HEVC Main10; independent exact source YUV planes and independently verified chroma/exposure, bit depth and tags. Standard SDR render cannot claim HDR by metadata alone. General HDR grades/composition/monitor remain separate.
- ✅ Interchange: genuine normal-speed multi-track nested AAF with 2 picture and 2 sound lanes, explicit verified embedded sound slots, no duplicate audio; independent pyaaf2 slot/trim/length check and actual Studio preview pixels/mixed samples roundtrip. Arbitrary composite and audio timewarp remain open.
- ✅ Interchange: standard AAF mono/stereo constant gain import and stereo rational-amplitude export, with independent pyaaf2 property/slot/gap validation and actual Studio decoded PCM mix roundtrip. Inactive placements retain timing as filler; unsupported transitions are not silently replaced by dissolves. Variable gain and native audio-only retiming remain open.
- ✅ IMF App2E SDR multilingual package: native mix and explicit independently prepared 48 kHz stereo PCM24 alternate audio masters (tested EN/PT), actual CPL distinct language/MCA labels, independently decoded exact disjoint PCM, Photon validation of six actual package members. GUI/CLI and duplicate/length/format/cancel/no-overwrite gates passed. Not automatic language synthesis, subtitles or unrestricted IMF profiles.

#### Open

- [ ] Deliver/Media: genuine IMF CPL import/playback from local package assets now verified against independent FFmpeg FATE JPEG2000/PCM media, exact frame/sample positions, repetitions, safe asset resolution and portable-copy guards. Genuine local constrained IMF App2E 1080p24 SDR authoring/export (CPL, PKL, ASSETMAP, reversible JPEG2000 and stereo PCM24) now independently Photon-validated through the GUI and CLI. Explicit native mix + prepared alternate 48k stereo PCM24 audio masters with EN/PT MCA language labels now independently Photon-validated; broader IMF profiles, subtitles and a Pro Tools AAF tried in Pro Tools remain open
- [ ] Interchange: try the AAF in Media Composer, Pro Tools and Premiere, and the XML in Final Cut Pro 7, Premiere and Resolve (CI checks every export with pyaaf2 and an XML parser, and the AAF reader reads an Avid-style file written by pyaaf2; the editors themselves need testers)
- [ ] Interchange: constant video speed/reverse/freeze AAF import/export verified independently in pyaaf2; pre-conformed master EDL and portable `.picbin` exchange work; editable normal-speed XML nested video export and bridge native JSON/SQLite OTIO/XML export work; normal-speed single-picture-slot nested AAF now verified in independent pyaaf2; normal-speed audio-only native/OTIO/XML/AAF compounds and Picasso-specific AAF marker colour tags now work; native and OTIO/XML constant-speed forward/reverse nested audio/video now render (compound varispeed, not pitch preservation); nested AAF picture speed/reverse/freeze independently verified. Mixed 2-video/2-audio compounds editable in OTIO/XML with exact preview pixels/mixed samples after roundtrip; limited normal-speed one-picture-still + sound mixed AAF lower CompositionMob with independently verified separate slots. Normal-speed neutral multilayer motion and verified embedded-audio AAF now roundtrip; standard constant AAF mono/stereo gain import and rational-amplitude stereo export now verified in independent pyaaf2 and real decoded native PCM mix, with inactive filler timing and unsupported transitions no longer silently substituted; arbitrary composite operations, variable gain, AAF audio-only speed changes, transition-adjacent retiming and proprietary editor validation still open

### Phase 7: Cross-Platform Polish - v0.7.0 -> v1.0

**Milestones:** 44 done, 7 open. Progress lines: 18.

#### Plan

- ⬜ Windows: DX12 + Media Foundation fallback - DX12 done: the window draws with DirectX 12 on Windows (WGPU_BACKEND overrides it); the Deliver page shows the graphics card and interface under System **DirectX 12 is done; there is no Media Foundation fallback.**
- ⬜ macOS: Metal + VideoToolbox hwaccel **Built into the universal app; not yet validated on a Mac.**
- ⬜ Linux: Vulkan + VAAPI/NVDEC, AppImage/Flatpak **Vulkan, VA-API, AppImage and Flatpak work; NVDEC and other cards are not verified.**
- ✅ WASM: Browser demo (proxy 720p only, no raw 4K) - done: the browser build keeps imported pictures at most 1280x720 (a 4K still is scaled down on import); video and sound need the desktop app
- ✅ Performance: proxy workflow (1/2, 1/4 res) - done: Playback > Timeline Proxy Mode (1/2, 1/4, 1/8)

#### Notes from the early versions

- Menus, batch 4 - done: Color > Nodes > Add Outside Node (a node that grades what the current node's qualifier and windows leave out); Timeline > Create Timeline Using Bin (the media the pool shows, one after another, in a new timeline); Audio > Bounce Mix to Track (mixes the whole timeline in the background to a WAV in %APPDATA%\Picasso Suite\Bounces and lays it on a new sound track)
- Menus, batch 1 - done: Mark Timeline In/Out, Select Nearest Edit Point (V), Position Lock, Selection Follows Playhead, New Timeline Using Selected Clips, Decompose Nested Timeline, Change Clip Speed (Ctrl+R) and Change Clip Duration windows, New Compound Clip, Timecode Window, Show Inspector / Audio Mixer / Meters, the Show Panel entries, Effects page (Shift+5), Play Around In / Out, Playback Resolution, Add Serial Before, Label Node, Previous / Next Node Graph, Highlight, Edit Index, Manual (F1), Welcome window; Cut page: Cut at Markers, Transitions, Titles, Effects, Speed, Mixer, Link, viewer quality, overlays, sound mute, In/Out points, preview, play backwards
- Menus, batch 2 - done: Lock Clip (a locked clip cannot be moved, trimmed, cut or deleted; a padlock shows on it), Set Clip Color (16 colours), Normalize Audio Levels (sample peak to a target), Recent Projects, EDL export and import (CMX 3600, clips matched to the pool by name, into a new timeline), subtitle import (SRT, WebVTT, as titles on a new track) and export (SRT), Create Subtitle Track / Region, Add to Media Pool as Stills, System Preferences; the media pool's search, sort (name, type, duration, date added) and list view on the Media, Cut and Edit pages
- Menus, batch 3 - done: bins (New Bin, rename, delete, Move to Bin from a clip's right-click menu, the bin list on the Edit page, the Cut page's bin buttons), smart bins (name contains / type), File > Import > Folder as Bin; the Edit page's source viewer plays, scrubs and loops on its own (silently); Match Frame (F) both ways; Trim Mode (T; dragging a clip slips it, dragging an edge ripples the track) and Selection Mode (A); Speed Ramp (from one speed to another in 2 to 64 steps, linear or eased; the clip and its linked sound are cut into pieces of rising or falling speed and the track ripples); Retime Clip
- Fixed: cutting at the playhead with linked clips said "the cut must be inside the clip"; looping a video showed the magenta offline pattern and flickered (the decoder failed after reading the end of the file)

#### Done

- [x] Interface at 1080p: page bar with labels, labelled top toolbars on every page, Cut page, Color's lower half, Deliver (see the changelog)
- [x] Security: media paths from project and Resolve files cannot open network shares or FFmpeg addresses; project databases are read with an untrusted schema; Resolve import is capped
- [x] Performance: measured at 0.2-0.4 ms of interface work per frame on every page when idle (`PICASSO_PERF`); while a 1080p clip plays, 2.4 ms on Cut, 3.1 ms on Edit and about 4 ms on Color (videos decoded at the viewer's size, scopes measured 20 times a second)
- [x] Performance: grading of per-channel nodes (wheels, curves, soft clip) turned into 8-bit tables, up to 14 times faster
- [x] Help: Check for Updates reads the latest GitHub release and installs it for the Windows zip, macOS app, Flatpak, .deb and .rpm (a build from source opens the release page)
- [x] Fixes: Media and Deliver no longer flash black when opened; clips dropped anywhere on the Cut page's timelines land on a track; dragging the playhead no longer flashes black
- [x] Keyboard Customization: every command's keys can be changed, a taken key is moved after asking, saved in the preferences
- [x] Linux: files dragged from the file manager reach the media pool on Wayland desktops (the window opens through XWayland); the window is grouped with its launcher and icon; the packages open project files and offer "Open With" for video; .deb and .rpm name the window libraries they need; the Flatpak reads drives under `/media` and `/run/media`
- [x] Linux: every release's .deb and .rpm are installed and started on Ubuntu 22.04 and 24.04, Debian 12, Fedora and openSUSE Tumbleweed, opening the window on all but openSUSE
- [x] Linux: ARM64 (aarch64) .deb, .rpm and AppImage, installed and started on Ubuntu 24.04 and Fedora for ARM; an AppImage for x86_64 too, which Check for Updates replaces in place; icons from 16 to 256 pixels
- [x] Development: tests on every pull request; a test keeps `Menu-Status.md` in step with the menus; publishing waits for every package and the install tests
- [x] Linux: ARM64 Flatpak (`-aarch64.flatpak`), built on an ARM64 runner by the release workflow, with Check for Updates picking the Flatpak of the computer's processor; built there, not started on ARM hardware yet
- [x] Linux: the Flathub manifest (`packaging/flathub`) builds FFmpeg 7.1 and its codecs, then the program, from source on x86_64 and aarch64 (about 20 minutes in the `flathub` workflow), which also runs Flathub's linter
- [x] Graphics: `picasso-suite --graphics-check` (every adapter draws a test picture and is read back; tried on an AMD card with Vulkan, DirectX 12 and OpenGL, and run on Mesa's software Vulkan in the Linux install tests) and a "Graphics report" issue form for people to send theirs
- [x] Releases: release candidates (`v0.3.0-rc1`) are published as pre-releases with their version's notes, and Check for Updates does not offer them
- [x] Development: `PICASSO_PERF=pages picasso-suite [--place] <files>` shows each page in turn and prints its switch frame and frame times, with the time between frames (tried with twelve 1080p and 4K clips: every page under 1.5 ms a frame once shown, the first visit under 14 ms)
- [x] Status: the README shows how much is made as a picture and a table (`scripts/status.py` draws `docs/status.svg` from `Menu-Status.md` and this file; run it after changing either)
- [x] Interface: the panels on every page are resized by dragging the dividers between them (double click resets), kept in the preferences; panels keep at least two fifths of their usual size, and their text, icons and buttons shrink with them. Not yet: the Color palettes (the wheels have a fixed size), and the Deliver settings form only scrolls in a narrow column instead of shrinking
- [x] Workspace: Layout > Save Layout and Load Layout keep the sizes of the panels on every page under a name (`layouts/<name>.txt` in the data folder); Reset UI Layout puts the dividers back too
- [x] Interface: the second page tab is called Photo, and `--page=` opens every page by its tab's name
- [x] Timecode: the readouts on the Cut, Color and Deliver pages start at 01:00:00:00 like the rulers
- [x] Development: CI fails when the status picture or the README's numbers are out of date
- [x] Security: project databases are refused when reading them takes more than 5 seconds (a query built to run for ever), and Resolve files are read on a thread of their own with their media imported in the background
- [x] Performance: the viewer's picture is put together on a thread of its own (1080p playback: Edit 3.0 to 1.35 ms a frame, Cut 2.2 to 0.66, Color 3.9 to 2.3); scrubbing drops a picture nobody wants any more and shows the key frame meanwhile (4K, 2-second GOP: 370 to 200 ms after letting go)
- [x] Interface: long clip names are cut with an ellipsis in the source viewer's header
- [x] Help: Check for Updates installs as root without pkexec, and openSUSE's zypper is told the release's rpm is unsigned; `picasso-suite --update-from <package>` and `--version`
- [x] Help: Help > Export Log File saves the session log, kept in memory (nothing written while the program runs); a crash writes a crash report, which the next export includes
- [x] macOS: a universal app (Apple silicon and Intel, built on both and joined with lipo), from 0.5.0 and added to 0.3.0 and 0.4.0 (`macos-universal` workflow)
- [x] Graphics: `--graphics-check` says whether video decodes on the graphics card, and why not (on Linux, a missing VA-API driver); no false CUDA and VA-API errors at start; the .deb and .rpm recommend Intel's VA-API driver too
- [x] Performance: a decoded picture is no longer copied twice, a picture asked for again is not converted again (footage slower than the project), the hue/sat/lum curves are sampled once a picture; 4K 60 fps pictures take 7 ms, not 15 (Ryzen 9 5950X)
- [x] Interface: "Exit Picasso Suite?" when the window is closed with unsaved changes (Exit without saving, or Save Project and then exit), in the same box as the frame rate question
- [x] Interface: Help > Language: the menus and the pages in Español, Português, Français, Deutsch, Italiano, Nederlands, Polski, Türkçe, Svenska, Norsk, Русский, Українська, Ελληνικά, Dansk, Suomi, Bahasa Indonesia, Čeština, Slovenčina, Română, Magyar, Hrvatski, Bosanski, Српски, Català, Eesti, Latviešu, Lietuvių, Íslenska, Lëtzebuergesch, Shqip, Filipino, Tiếng Việt, 한국어, বাংলা, ไทย, 中文, 日本語, العربية and हिन्दी, English (Default) first, kept for the next start; a translation is never wider than the English, a long word is a short form (`scripts/i18n`)
- [x] Security: the updater downloads over HTTPS only, takes only a plain package file name from GitHub and works in a private folder nobody can guess; the optimised media index can only name files inside its folder
- [x] Fixes: the Edit page's Inspector scrolls with the wheel (it shared an id with another list; a test now checks that no page draws two widgets with one id); its Effects button opens the Inspector instead of jumping to Spectra; menus open on the Media and Deliver pages; exports no longer read back one frame short
- [x] Development: the tests that make a video or a tone with ffmpeg each write a file of their own, so the whole suite no longer fails at random when they run at the same time
- [x] Linux: the program no longer closes when the X server cannot list the monitors (`RandrBadCrtc` on Intel graphics made winit panic, even at the start; it logs a warning and carries on), from a copy of winit 0.30.13 in `third_party/winit`
- [x] Hardware: VA-API encoders and decoding try every graphics card and the low-power mode, not only the default card
- [x] Edit: with the Inspector open the timeline viewer stays in the centre column; the transport icons of the timeline viewer have their tooltips
- [x] Interface: the page tabs Fusion and Fairlight are called Spectra and Decibel (same icons; `--page=spectra` and `--page=decibel`)
- [x] Interface: System Preferences > Interface > Largest size (Fit window, or 100% to 200% of the system scale) keeps the interface from growing past a size in a big window, with the layout centred (issue #66)
- [x] Stability: desktop hardware encoder discovery is joined before process exit; no unnecessary GPU-driver probe in headless editor/test instances.
- [x] Platforms: the WebAssembly target compiles again with unsupported native actions explicitly guarded, local software scopes and existing browser still-image functionality. Linux graphics check verified actual AMD Radeon RX 7800 XT Vulkan rendering, readback and VA-API decode; actual WebGL2 startup and all eight workspaces now open in the browser; real generated Color Bars and Source Tape preview/playback verified. Other GPU and advanced browser media/export validation remain open.
- [x] Interface density: all eight real interface pages with labelled top/side tools rendered and visually reviewed at 960×540 and 3840×2160 physical pixels. Actual native Linux desktop captures also verified previously; 16 captures in `docs/screenshots/1.0-professional-2027-01-01/`.
- [x] Performance: Optimised Media menu, complete optimised-media management controls/status/help and dynamic messages translated in all 39 supported non-English languages using the existing localization pipeline; Cancel and variable frame rate Read as it is retained.

#### Progress

- ✅ Linux hardware: AMD RX 7800 XT Vulkan/VA-API decode and actual H.264 VA-API export; clean failure on absent encoders.
- ✅ Professional Color Portuguese labels and local inference dependency notices across packaging recipes.
- ✅ Actual GitHub updater discovery; Flathub Cargo source list generated and validated, desktop/AppStream passed, malformed-source linter error removed.
- ✅ Actual browser startup (WebGL2), all eight workspace tabs, generated Color Bars preview and Cut Source Tape navigation/playback; no new runtime errors after fixing the desktop autosave clock.
- ✅ Hardware: real AMD VA-API H.264, HEVC 8/10-bit and AV1 8/10-bit encode and independent decode; not end-to-end HDR rendering.
- ✅ Interface: all 39 non-English menu tables cover newly added commands with width/glyph validation; four-language new workflow captions; Arabic translated paragraph soft-wrap reading order corrected, no full RTL layout claim.
- ✅ Browser: self-contained still bundles preserve actual imported 720p-proxy pixels, native app reopens with safely materialized still copies; bounded offline validation and explicit no external media.
- ✅ Interface: persisted, conflict-free Picasso, Resolve-style essentials and Beginner-safe shortcut profiles with explicit replacement; eight workspace lessons with actionable controls, Photo shortcut and Portuguese tutorial text. All 317 menu keys and new profile strings localized in 39 non-English languages.
- ✅ Browser: marked 1–24-frame actual PNG sequence ZIP with rational frame rate and original frame indices, bounded proxy sizes, incremental progress/cancel, exact synthetic pixel tests and actual browser-download/ZIP/PNG verification. Browser audio/video-file delivery remains open.
- ✅ Interface: guided-workflow command finder searches real menu paths, localized or English labels and current shortcuts; contextual availability enforced, actual GUI click and Undo tested. Search UI is translated in Portuguese, Spanish, French and German; English fallback elsewhere.
- ✅ Linux AppImage updater: per-update private same-filesystem staging, actual size/digest checks when published metadata supplies them, ELF architecture/SquashFS extent validation, atomic replacement and recoverable previous image. Actual CLI disposable native and wrong-architecture/truncated images verified; CI regression prepared, not externally run. No actual installed copy changed.
- ✅ Lightweight normal local packages: explicit guard refuses accidental local model weights, runtime folders or credential artifacts in staged Linux/Web build; historical package preserved and abort regression passed. Models are optional and separate from distribution.
- ✅ Dependency security: upgraded the exact locked SQLite, JSON, rustix and ZIP dependency families; Candle ZIP backport preserves upstream source and license, with an actual detached tensor/archive roundtrip. Repeated local RustSec scan (database 2026-12-31) reports zero known vulnerability, unsoundness or yanked findings. Three unmaintained dependencies remain explicitly disclosed; strict audit is not entirely clean.
- ✅ HDR security: native output staging, alias prevention and late cancellation/changed-destination preservation verified on actual HDR render; ordinary decoder rejects playlist indirection and nonregular inputs.
- ✅ RAW security: private input copy, trusted converter verification, bounded metadata/raster and no-clobber publication; malformed input and native UI/Undo regression tests pass. Converter is not OS-confined.
- ✅ OpenFX security: binary hash and identity pinned, unapproved and modified executable refusal verified, bounded worker response and ordinary Unix child cleanup. Third-party plugins remain trusted native code.
- ✅ Interchange security: arbitrary foreign source paths remain offline until explicit media mapping/relink, actual DRP parse/convert and native portable archive hostile path/link/CRC/duplicate fixtures passed; no silent arbitrary file probing.
- ✅ Update security: strict bounded ZIP traversal/links/collision checks, transactional desktop replacement/rollback fixture, exact release asset metadata and native Linux package identity validation. 21 focused final-lock tests and real local package identity check passed; no actual installation or external platform validation.

#### Open

- [ ] Help: in-app interactive workflow tutorials now function; Check for Updates: actual GitHub latest-release/package discovery passed on this Linux PC; the release workflow now updates the .deb, .rpm, macOS app, Windows folder and Flatpak in place on every build (`--update-from`), and its actual disposable native AppImage update now verified locally, including rollback backup and malformed/wrong-architecture refusal; first wider external workflow run is still to come (0.6.0's Flatpak test failed because the build container has no `flatpak-session-helper`); the download from GitHub itself is only tried on Windows
- [ ] Platforms: native macOS Metal and other Linux Vulkan devices; WebAssembly builds and actually opens on WebGL2, all eight workspaces open, generated image and Source Tape play in the browser. Actual browser self-contained still bundles now save/reopen with 720p proxy copies and no external media paths, including exact byte roundtrip and native app recovery. Browser bounded PNG sequence ZIP works; browser video/audio-file editing/delivery and other advanced export remain open; the AMD Linux Vulkan/VA-API check passed.
- [ ] Linux: native Wayland drag and drop: not possible yet. eframe 0.37 uses winit 0.30.13, which takes no files dropped on a Wayland window; winit's own work on it (rust-windowing/winit#4773 is open, #4009 was closed unmerged) is in no release, 0.31 is a beta. Until then the window opens through XWayland. Writing it here against Wayland's data device would be a second, untestable copy of what winit will do. Meanwhile the XWayland path is made sturdier (a copy of winit 0.30.13 with its X11 drop reader changed, `third_party/winit`: each file of a drag is read on its own, a drop that comes before the file manager's list waits for it, and every failure is a warning in the session log; File > Media Management says so on Wayland). It compiles for Linux and its list reading is tested, but it has not been tried on a Wayland desktop: a tester with Nautilus and a large batch is needed, and the session log says which cause it was if files are still lost
- [ ] Linux: Flathub submission, for the project's owner: the generated Cargo-source list now covers all 514 lockfile checksums, desktop/AppStream validation passed, and the actual local linter no longer reports malformed sources. A pull request to flathub/flathub with the manifest remains required. The linter's findings on it: the id `io.github.fabox_os.PicassoSuite` does not match the repository's name (`appid-url-not-reachable`: it looks for github.com/fabox-os/picassosuite, the repository is Picasso-Suite; changing the id would make it a new app for people with the current Flatpak, so the id stays and the request for an exception is written in `packaging/flathub/README.md`); the X11 + Wayland sockets (exception text in `packaging/flathub/README.md`); and a newer runtime (26.08)
- [ ] Graphics: Vulkan on real cards: the check and the report form exist; the NVIDIA, Intel, AMD (Linux, Mesa), Apple and ARM GPUs need people to run `--graphics-check` and send it in
- [ ] Hardware: actual Linux AMD RX 7800 XT Vulkan/VA-API decode and H.264 VA-API export now verified in Picasso; unavailable NVIDIA/Intel/Apple/AMF paths return a clean error without a stale file. Real HEVC 8/10-bit and AV1 8/10-bit VA-API encoding also independently decoded; other devices, codecs and native macOS/Windows remain to validate
- [ ] Interface: more translations: the text of dialogs, tooltips and status messages (the menus and about 190 pieces of text of the pages are done in all thirty-nine languages; all new menu entries cover the 39 non-English languages and advanced Portuguese, Spanish, French and German workflow captions), Arabic translated paragraph wrapping now corrected; three shortcut profiles and eight lessons (full Portuguese text), new menu/preset strings across all 39 locales; real contextual menu command finder with English/localized paths and actual shortcuts, Portuguese/Spanish/French/German search labels and Portuguese local speech setup; full mirrored RTL workspace, remaining dialog/tooltips/status text and more languages remain open

### Phase 8: AI and MCP - added after the original plan

**Milestones:** 1 done, 1 open. Progress lines: 24.

#### Done

- [x] Subtitles: Timeline > Create Subtitles from Audio (Whisper run in pure Rust on the processor, six models from Tiny to Small downloaded and checked when first wanted, language chosen or heard, words per subtitle, a window with progress and a stop button; one undo step)

#### Progress

- ✅ Local AI: explicitly supplied U²-NetP single-frame soft mask, real isolated CPU worker, static persisted raster and imported grayscale matte. Temporal subject tracking remains open.
- ✅ Speech: optional offline Parakeet TDT with genuine model token timing, local interpreter selection/check and actual public-domain speech inference.
- ✅ Subject matte geometric tracking through measured video frames, reference preservation, export equality and source-change invalidation.
- ✅ MCP: real local provider-independent stdio tool server, transactional native projects, snapshot save, preview/undo, interchange and bounded MP4 export; Help setup and copied config. Desktop opens explicit saved snapshots; no automatic live editing or remote listener.
- ✅ Color AI: true local bounded foreground resegmentation of 2–24 independently analysed frames, optional alpha cutout, actual preview/PNG equality, persistence/Undo; no named-object tracking.
- ✅ Speech: optional offline Faster-Whisper Large V3 Turbo/CT2, real model-aligned word timestamps, actual clip and marked timeline subtitle creation/Undo; local user-selected runtime/model, no downloads.
- ✅ Color AI: actual offline Depth Anything V2 Small relative-depth fog/view/defocus and MediaPipe single-frame masked face retouch, persisted editable nodes, preview/PNG match, no identity recognition.
- ✅ Speech: actual anonymous Sherpa-ONNX two-speaker segmentation and native timeline subtitle creation with both labels, ambiguity guard and Undo.
- ✅ MCP: bounded Linux isolated source-video MP4/MOV inspection and real frame PNG preview, explicit rejection of unsafe paths and unsupported containers.
- ✅ Color AI: bounded 2–12-frame relative depth/fog/defocus/gradient relighting and 2–24-frame MediaPipe face-retouch masks using real independent inference on each frame; saved editable node, source invalidation, split, undo/redo and matching PNG. Not temporally coherent 3D or identity tracking.
- ✅ MCP: real isolated MP4/MOV import with probe and first-frame decode, native metadata/duration, timeline/clip inspection, compound editorial actions and serial color keyframes; the native compositor returns a bounded timestamp-seek review PNG of actual edited video, no frame-accurate delivery or unsandboxed fallback.
- ✅ Speech: actual local Faster-Whisper CT2 independent sample-clock benchmark across chunk seam, 14/14 words, conservative long local silence margin correction; mean absolute boundary error 395→263 ms, worst 2,000→510 ms. Timings remain model estimates.
- ✅ MCP: practical workspace-scoped media discovery and availability, verified still and PCM WAV import, native project and multi-timeline transactions, actual bins/compounds/multicam/timecode, timeline gap inspection and captions as editable native titles with SRT/WebVTT exchange. Real contact sheet and lossless PNG output.
- ✅ MCP Color/Spectra: 172 actual built-in effects with default/editable controls, 115 actual transitions, native grades/curves/geometric masks, branch modes, title/keyframe and safe node inspection; pixel/Undo/persistence tests and actual stdio wire validation. External plugins and opaque LUT/raster/model data are not exposed.
- ✅ MCP Decibel: 29 actual effects, bus/routing/groups/fades/voice dip/automation, native source-validated WAV mix measurement with the real mixer and pre-roll, matched separately rendered PCM24 samples. No arbitrary codecs/hardware access.
- ✅ MCP interchange: actual scoped OTIO/XML/AAF import/inspect/export, explicit reference mapping and fingerprint, offline empty locator, Undo and independently parsed native snapshots. No external path opening or proprietary editor parity claim.
- ✅ MCP delivery: full scoped short exact-CFR MP4/MOV picture decode in an isolated Linux process, actual reversed-frame H.264 native delivery and independent output verification; real isolated audio-source PCM measurements. Explicit bounds, no unsafe fallback.
- ✅ Desktop AI review: clean exported base fingerprint, explicit new request file from actual stdio MCP server, preview without mutation, review approved native edits and one atomic Undo; actual GUI Apply-button and real bridge-to-GUI regression passed, including a compact scrollable setup with long-path Copy/Review controls reachable at 1280×720. No background listener or auto-modification.
- ✅ MCP real delivery and native clip sound: validated bounded native stereo PCM24 WAV export, actual approved PCM WAV mix muxed as verified stereo AAC with exact native H.264 frames; sounding embedded video/non-PCM audio refused. Individual Inspector/MCP source-audio toggle preserves picture and prevents duplicate linked sound, with one Undo. Independent real H.264/AAC frequency/pixel/sample verification and native WAV bytes matched.
- ✅ MCP delivery: explicit `scoped_av_mix` adds one verified contiguous zero-origin 48 kHz mono/stereo AAC or PCM16/24 embedded stream from the same approved MP4/MOV source snapshot; native mix, independently decoded AAC signal and exact picture output verified. Other codecs, rates and timing structures fail explicitly.
- ✅ MCP speech: launch-time opt-in trusted local CTranslate2/Whisper runtime and model, no network/unsandboxed fallback; real native selected PCM mix to model-aligned frame cues through actual stdio, explicit native caption creation/Undo, original source bytes unchanged. No model downloaded or automatically enabled.
- ✅ Local MCP speech: explicit `scoped_av_mix` processes original verified embedded AAC/PCM MP4/MOV audio on the native timeline without a WAV sidecar, genuine isolated Faster-Whisper result, editable cues, dry-run, Apply/Undo and original-source/snapshot cleanup verified. Default strict WAV mode unchanged and no automatic model download.
- ✅ Cloud subtitles: API-key opt-in, explicit scoped audio consent and actual native caption placement/Undo using a deterministic HTTPS contract fixture. Cancellation/changed consent/key echo and bounded-response regressions passed; no actual paid request, user audio upload, or automatic local model installation.
- ✅ MCP filesystem security: descriptor-anchored local reads, private bounded snapshots, scoped directory listings and no-clobber outputs. Actual symlink substitution regression, isolated MP4/MOV inspection and preview, real edited video/PCM-AAC delivery and locally configured speech-to-editable-captions tests passed.

#### Open

- [ ] Subtitles from speech: exact local timeline In/Out mix with offline DSP warm-up, bounded overlapping chunks up to two hours, local user-supplied unsharded Whisper Tiny–Large/Turbo validation and real weighted-logit temperature retry/cancellation. Actual optional offline Parakeet TDT inference with model token times and durations merged into genuine word/cue intervals verified; GUI model folder and Python runtime selection/check with machine preference. Whisper native segment times and explicitly estimated shorter word cuts supported. Real local Faster-Whisper Large V3 Turbo CT2 inference and attention-aligned word timestamps now tested in the native subtitle clip/marked timeline flow; real optional offline anonymous diarization with Sherpa-ONNX segmentation and embeddings (automatic and fixed count, ambiguous cues unlabelled) tested. Independent sample-clock synthetic alignment benchmark passed (14/14 words, mean boundary error 263 ms, worst 510 ms after silence correction); explicitly enabled locally isolated MCP speech-to-caption cues with actual Faster-Whisper model and native caption creation/Undo now verified; broad real-speech alignment validation, GPU and complete translations remain open

---

## Status summary - 0.9.2

| Phase | Done | Open | Progress lines |
|---|---:|---:|---:|
| 0. Foundation | 6 | 0 | 0 |
| 1. Media Engine MVP | 11 | 0 | 3 |
| 2. Timeline Edit MVP | 15 | 0 | 3 |
| 3. Render & Effects | 43 | 3 | 9 |
| 4. Color MVP | 8 | 1 | 6 |
| 5. Audio MVP (Fairlight Lite) | 11 | 0 | 3 |
| 6. Deliver and Interchange | 13 | 3 | 7 |
| 7. Cross-Platform Polish | 44 | 7 | 18 |
| 8. AI and MCP | 1 | 1 | 24 |
| **Total** | **152** | **15** | **73** |

---

## 4. Clean Room Rules for Contributors

1.  Never look at DaVinci Resolve decompiled code, patents for implementation details, or leaked source.
2.  Only describe behavior: "When user drags clip X to timeline, Y happens"
3.  Implement algorithms from academic papers (e.g., color science from OCIO, trimming from EDL spec)
4.  Document source of every effect math

## 5. Definition of Done for MVP v1.0

Can import any file Linux throws at it, cut a 10-min YouTube video with J-cuts, color correct with scopes, mix 2 audio tracks, export H264 1080p without crashing. That's Resolve's 80% use-case.

If you achieve this, you have beaten Resolve on Linux for indie users.


---

# Picasso Suite - Perfect Match Menu Spec
# DaVinci Resolve 19 Real Menu Structure - 1:1 Mapping

> Source: DaVinci Resolve 19 Reference Manual + UI tree analysis. Clean-room functional description of public menu structure.

## Top Menu Bar (from screenshot) - Exact Match

Your current bar: `Picasso Suite | File | Edit | Trim | Timeline | Clip | Mark | View | Playback | Effects | Color | Audio | Workspace | Help`
This IS exactly Resolve's bar. Keep it.

---

## 1. File Menu - Complete Real Structure

```
File
├── New Project Library...
├── Open Project Library...
├── Show Current Project Library in File Explorer / Finder
├── ---
├── Project Manager (Shift+1)
├── New Project (Ctrl+N / Cmd+N)
├── Open Project...
├── Import Project...
├── Export Project...
├── Restore Project Archive...
├── ---
├── Save Project (Ctrl+S)
├── Save Project As... (Ctrl+Shift+S)
├── Save Copy As...
├── Revert to Last Saved Version
├── ---
├── Import
│   ├── File > Import Media... (Ctrl+I)
│   ├── Folder... (as Bin)
│   ├── Timeline > Import AAF, EDL, XML... (Shift+Cmd+I)
│   ├── Timeline > Import Pre-conformed EDL...
│   ├── Subtitle...
│   ├── Metadata to Media Pool...
│   └── Bin... (Import .drb)
├── Export
│   ├── AAF, XML... (Export Timeline)
│   ├── Subtitle...
│   ├── Bin...
│   └── Metadata from Media Pool...
├── Media Management... (Ctrl+M)
├── ---
├── Project Settings... (Shift+9)
├── System Preferences... (Ctrl+,)
├── ---
├── Quick Export... (Ctrl+Shift+E)
├── ---
└── Quit / Exit (Ctrl+Q)
```

## 2. Edit Menu

```
Edit
├── Undo (Ctrl+Z)
├── Redo (Ctrl+Shift+Z / Ctrl+Y)
├── ---
├── Cut (Ctrl+X)
├── Copy (Ctrl+C)
├── Paste (Ctrl+V)
├── Paste Insert (Ctrl+Shift+V)
├── Paste Mix to Current Track
├── Duplicate (Alt+C) / Duplicate Clip
├── Delete Selected (Backspace / Delete)
├── Delete Selected with Ripple (Shift+Backspace)
├── ---
├── Select All (Ctrl+A)
├── Deselect All (Ctrl+Shift+A)
├── Select Forward / Select Clips Forward
├── Find... (Ctrl+F)
├── ---
├── Project Manager > (recent projects)
└── Preferences > Keyboard Customization (Ctrl+Alt+K)
```

## 3. Trim Menu

```
Trim
├── Select Nearest Edit Point (V)
├── Trim Mode (T)
├── Dynamic Trim Mode (W)
├── Ripple Start (Ctrl+[)
├── Ripple End (Ctrl+])
├── Ripple Trim Previous / Next
├── Trim Start / End
├── Extend Edit (E)
├── Slip Clip (S) / Slip Mode
├── Slide Clip
├── ---
├── Loop Trim
├── Asymmetric Trimming
└── Trim Editor (show)
```

## 4. Timeline Menu

```
Timeline
├── New Timeline... (Ctrl+N)
├── New Timeline Using Selected Clips
├── Create New Compound Clip... (Alt+G)
├── Decompose in Place > (Decompose Compound / Nested)
├── ---
├── Create Timeline Using Bin...
├── Import Timeline...
├── Export Timeline...
├── ---
├── Set Timeline Resolution / Frame Rate (in Project Settings link)
├── Timeline Settings >
│   ├── Snap (N)
│   ├── Linked Selection (Ctrl+Shift+L)
│   ├── Position Lock
│   └── Selection Follows Playhead
├── ---
├── Add Marker (M) / Add Marker with dialog (Alt+M)
├── Delete All Markers
├── ---
├── Create Subtitle Track
├── Create Subtitle Region
├── Add Transition to All Edits (Ctrl+T default = Cross Dissolve)
├── ---
├── Switch Timeline (Ctrl+, / .)
├── Open Timeline in New Window
└── Delete Timeline
```

## 5. Clip Menu

```
Clip
├── Enable Clip (D)
├── Lock Clip
├── ---
├── Add to Media Pool as Stills / PowerGrade / etc
├── Change Clip Speed... (Ctrl+R)
├── Change Clip Duration...
├── Retime Controls (Ctrl+Shift+R)
│   ├── Retime Clip
│   ├── Freeze Frame
│   ├── Speed Ramp
│   └── Reverse Clip
├── ---
├── Create New Compound Clip
├── Decompose in Place
├── ---
├── Link Clips (Ctrl+L)
├── Unlink Audio and Video
├── ---
├── Enable / Disable Audio Scrubbing
├── Auto Align Clips > Based on Timecode / Waveform
├── ---
├── Normalize Audio
├── Render in Place > (Render Fusion Effects, etc)
├── New Fusion Clip
├── New Compound Clip
└── Clip Attributes... (Alt+G in Media Pool)
```

## 6. Mark Menu

```
Mark
├── Mark In (I)
├── Mark Out (O)
├── Mark Clip (X)
├── Mark Timeline In/Out
├── ---
├── Clear In (Alt+I)
├── Clear Out (Alt+O)
├── Clear In and Out (Alt+X)
├── ---
├── Add Marker (M)
├── Add Marker and Show Dialog (Alt+M)
├── Modify Marker...
├── Delete Marker at Current Position
├── Delete All Markers in Timeline / Clip
├── ---
├── Go to Previous Marker (Shift+Up)
├── Go to Next Marker (Shift+Down)
├── ---
└── Set Clip Color > (8 colors + default)
```

## 7. View Menu

```
View
├── Show Current Frame on Playback
├── Safe Area Overlay
├── Show Grid / Guides
├── ---
├── Show Toolbar
├── Show Full Screen Viewer (P / Cmd+F)
├── Show Cinema Viewer (Ctrl+F)
├── ---
├── Viewer Overlays >
│   ├── Transform / Crop / Dynamic Zoom
│   ├── Safe Area / Center Crosshair
│   ├── Checkerboard Background (Alpha)
│   └── Show All Overlays
├── ---
├── Timecode Window
├── Show Scopes (Shift+H on Color)
├── ---
├── Show Audio Meters
├── Show Audio Mixer
└── Show Inspector (top right)
```

## 8. Playback Menu

```
Playback
├── Play Forward (Space / L)
├── Play Reverse (J)
├── Stop (K)
├── ---
├── Play Around Current Frame ( / )
├── Play In to Out
├── Play Around In / Around Out
├── Loop Playback (Ctrl+W)
├── ---
├── Go to First Frame (Home)
├── Go to Last Frame (End)
├── Go to In (Q) / Go to Out (W)
├── Previous Frame (Left Arrow)
├── Next Frame (Right Arrow)
├── Previous Edit Point (Up)
├── Next Edit Point (Down)
├── ---
├── Timeline Playback > Half / Quarter Res
├── Fusion Memory Cache
├── Timeline Proxy Mode > Half / Quarter / Eighth
└── Delete Render Cache
```

## 9. Effects Menu (New in Resolve 19)

```
Effects
├── Video Transitions > (Cross Dissolve, Dip to Color, etc)
├── Audio Transitions > (Cross Fade 0dB, etc)
├── OpenFX > (Blur, Color, Distort, etc)
├── Fairlight FX > (EQ, Dynamics, etc)
├── Resolve FX > (Color, Blur, Light, Stylize, etc)
├── Fusion Effects >
├── Generators > (Solid Color, etc)
├── Titles > (Text, Text+, etc)
├── ---
├── Effects Library Search
└── Add Tool (Fusion)
```

## 10. Color Menu

```
Color
├── Reset All Grades and Nodes (Shift+Home)
├── Reset Current Node Grade
├── Enable/Disable Current Node (Ctrl+D)
├── Grab Still (Ctrl+Alt+G)
├── Play Still (with wipe)
├── ---
├── Nodes >
│   ├── Add Serial Node (Alt+S / S)
│   ├── Add Serial Before
│   ├── Add Parallel Node (Alt+P)
│   ├── Add Layer Mixer (Alt+L)
│   ├── Add Splitter / Combiner
│   ├── Add Corrector / Outside / etc
│   └── Label Node
├── ---
├── Timeline > Previous / Next Node Graph
├── ---
├── LUT > Apply LUT from list
├── Gallery > (PowerGrades, Stills)
├── ---
├── Scopes On/Off
├── Highlight > Blue (Qualifier highlight)
└── Lightbox
```

## 11. Audio Menu (Fairlight)

```
Audio
├── ADR > (Automated Dialogue Replacement)
├── ---
├── Bounce Mix to Track
├── Bounce Selected Tracks
├── ---
├── Cache Audio Effects
├── ---
├── Fairlight Link > Link Group / Decompose
├── Loop Jog
└── Show Audio Timeline / Mixer
```

## 12. Workspace Menu

```
Workspace
├── Full Screen Viewer (P)
├── Show Panel in Workspace >
│   ├── Media Pool
│   ├── Effects Library / Effects
│   ├── Inspector
│   ├── Mixer
│   ├── Metadata
│   ├── Edit Index
│   ├── Sound Library
│   └── etc
├── Layout > Reset UI Layout / Save Layout / Load Layout
├── Switch to Page >
│   ├── Media (Shift+2)
│   ├── Cut (Shift+3)
│   ├── Edit (Shift+4)
│   ├── Fusion (Shift+5)
│   ├── Color (Shift+6)
│   ├── Fairlight (Shift+7)
│   └── Deliver (Shift+8)
├── Dual Screen On/Off
└── Video Clean Feed
```

## 13. Help Menu

```
Help
├── DaVinci Resolve Reference Manual (Shift+? / F1)
├── DaVinci Resolve Training
├── Keyboard Customization (Alt+Cmd+K)
├── ---
├── Check for Updates...
├── Welcome Dialog
├── ---
└── About DaVinci Resolve
```

## Bottom Page Navigation (from screenshot - exact)

```
Bottom bar:
[ Media ] [ Cut ] [ Edit ] [ Fusion ] [ Color ] [ Fairlight ] [ Deliver ]
Icons: 
Media = two reels, Cut = razor, Edit = timeline, Fusion = nodes, Color = color wheel, Fairlight = fader, Deliver = rocket

Your screenshot shows:
- Master (Bin)
- No clips in media pool - placeholder text: "Add clips with Import, or drop files here"
- Viewer centered: "New Project" + timecode 00:00:00:00
- Timeline ruler with TCG 00:00:00:00
- Transport: |< << < [] > >> >| loop etc
```

## Implementation Priority for Perfect Match

Phase 1: Implement File > Import Media, Project Settings, Save
Phase 2: Edit > Undo/Redo, Copy/Paste, Select All
Phase 3: Timeline > New Timeline, Mark > Mark In/Out, Clip > Enable/Disable
Phase 4: Playback > JKL, Go to In/Out
Phase 5: Workspace > Switch to Page (even if pages are placeholders)

This is the 1:1 skeleton Resolve users expect muscle-memory wise.
