# OpenFX CPU Filter and General host

The CPU effects host is connected to video clips in the Edit and Spectra Inspectors,
the timeline viewer and final exports. The editor supports host-sampled parameter
keyframes. This is a bounded native desktop subset of OpenFX, not full plugin
compatibility. GPU, plugin-native animated suites, unrestricted temporal/sequential access and
other contexts (Generator, Transition, Reader/Writer, Paint and Retimer) remain pending, so the full roadmap item is incomplete. Bounded Source sampling at the adjacent timeline frames can be combined with one explicitly approved same-time General RGBA still auxiliary input.

## Using native filters in the editor

1. Select a video clip on the Edit page and open its Inspector’s effects controls,
   or open Spectra and choose **OpenFX…** beside the serial graph.
2. Expand **OpenFX · CPU Effects** and choose a trusted `.ofx` binary (often inside
   an installed `.ofx.bundle/Contents/<architecture>` directory). This action
   explicitly runs descriptor code in a disposable process; native code has the
   user's permissions, not a security sandbox.
3. Add a discovered supported CPU filter. Edit its numeric, Boolean or choice
   parameters, enable/disable, move it earlier, reset or remove it. Each edit is
   undoable and saved; one clip may hold four native filters, applied after the
   built-in effects and before its placement transform. Click the diamond beside
   a parameter to key it at the playhead. Numeric values interpolate linearly
   (Integer values round per frame); Boolean/Choice values hold their selected
   value. Editing an already animated parameter creates or updates the current
   key. Removing the last key preserves the displayed parameter value.
4. Approve the same installed plugin again after reopening a project. A project
   stores its identifier, major version and parameter overrides/keys, never an
   executable path or an automatic approval. A changed binary must be explicitly
   selected again. Missing/failed filters are visibly bypassed in the timeline
   viewer, do not enter the persistent preview cache, and fail blocking exports.
   Retry is explicit to avoid launching a crashing plugin on every frame.

The preview's and export's compositor share the same implementation. Each frame
uses a fresh isolated worker and a 2 second preview or 10 second export timeout.
Real-time playback of heavy native filters is not guaranteed. Compound thumbnails
and the raw source monitor omit OFX filters because those views render on the UI
thread; the compound's actual timeline and final export do process them. The 64
MiB RGBA8 limit also limits high-resolution rendering, e.g. some 8K frames.
The browser build cannot execute native OpenFX; enabled filters prevent blocking
exports there and the timeline viewer shows the bypass warning. The settings
are native-project data; OTIO, AAF and XML interchange do not translate these
plugin parameters to other editors.

## Supported contract

- Image-effect API V1, **Filter** and **General** contexts with **Source** and **Output** clips. One named General RGBA auxiliary still is accepted, with an explicit user route; further inputs are rejected. Filter is preferred when both are supported unless the context is explicitly pinned. The selected context is shown in metadata and pinned to the inspected identity for every subsequent render.
- Full-frame native Byte/Short/Float RGBA, **straight alpha**, square pixels, bottom row first, positive packed row stride, render scale 1, no fields. Project preview/export remains RGBA8.
- Double, Integer, Boolean and Choice parameters. The worker treats each supplied
  frame's sampled parameter values as static; the editor evaluates saved animation
  per frame before calling the worker. Page/Group definitions are layout metadata,
  not editable values. At most 128 keys per parameter and 1024 keys per filter;
  split/trim preserves the original interpolation.
- Property V1, Parameter V1, ImageEffect V1 and Memory V1 suites. Unknown suites
  or versions return null. Unavailable required suites appear in action errors.
- Separate descriptor/instance property sets, clips and parameters. Overrides
  are validated and set before CreateInstance; each request has a fresh instance.
- Load, Describe, DescribeInContext, CreateInstance, clip preferences, region of
  definition, BeginSequenceRender, Render, EndSequenceRender, DestroyInstance
  and Unload. Optional actions may return ReplyDefault; Render must return OK.
- EndSequenceRender/DestroyInstance/Unload run on ordinary render failures, as
  appropriate to the completed lifecycle. Crashes/timeouts terminate the worker.

Limits: dimensions 1–8192, maximum 64 MiB per frame, 32 parameters (including
layout groups), 64 properties per set, 16 values per property, 2048 bytes per
property string, 255 bytes per parameter name, 16 KiB request JSON and 256 KiB
native metadata. Individual suite allocations are capped at 64 MiB and tracked
for cleanup; image-memory buffers have 16-byte alignment.

Callbacks run on the worker thread; the bounded single-CPU Multithread suite and mutexes are supported, but callbacks from arbitrary plugin-created threads are unsupported. Source `GetFramesNeeded`/image fetches may sample the current and adjacent ±1 frames staged by the native compositor; the approved auxiliary still is available only at the current time. Missing required inputs, off-time auxiliary requests, other contexts, GPU, unsupported parameter suites and unbounded temporal/sequential access fail explicitly. Parameters are host-sampled per call, report zero native plugin keys, and reject plugin-side setting of keyframes. Derivatives/integrals of static Double values are supported. Property reset is explicitly unsupported.

The host negotiates standard Output straight/premultiplied/opaque alpha and converts to the native compositor’s straight RGBA8 boundary at the original negotiated plane precision. Nonempty integer-aligned Output RoD contained in the canvas is supported, including actual offset data pointer, full backing stride, cropped identity and transparent outside pixels; overlapping supplied input ROI may return the full supplied plane, disjoint/invalid requests fail. Fractional, empty/expanded or out-of-canvas output bounds remain unsupported. Standard IsIdentity Source pass-through is supported; no unrestricted ROI optimization, plugin-native animated parameter suites, colour conversion, persistent plugin cache,
or licensing bypass is implemented. Unlicensed render errors propagate.
An original reference filter passing tests is not a compatibility guarantee for
commercial plugins; many require additional suites or pixel formats.

## Commands

```sh
cargo run -p picasso-ofx -- --describe /path/Filter.ofx [INDEX]
cargo run -p picasso-ofx -- --render /path/Filter.ofx request.json input.rgba output.rgba
```

Example `request.json` for a 3×2 image (24 packed RGBA bytes):

```json
{
  "plugin_index": 0,
  "width": 3,
  "height": 2,
  "time": 7.5,
  "frame_rate": 30.0,
  "parameters": { "mix": 0.5 }
}
```

Time is in OFX frame units, not seconds. The simple CLI example supplies just the current frame; the native editor can additionally stage bounded Source neighbors and one approved same-time still. Parameter
names come from `--describe`; its `context` is `filter` or `general`. Rust or JSON requests may set `context` to that value to pin it; omitting it negotiates Filter first, then General. Unknown names, invalid enum values, non-integral
integer values and out-of-range numbers are rejected. Input bytes must exactly
match dimensions. The CLI writes output only after a successful worker result.

Rust callers use `cpu::describe` and `cpu::render`, passing the worker-capable
executable and a timeout. `RenderedFrame` contains effect metadata and pixels.
The worker protocol uses bounded request/metadata files and raw pixel files in
one private temporary directory per call, rather than JSON-encoding pixels.
The common process runner retains crash/timeout handling and bounded diagnostics
from the inventory implementation. This remains process containment, **not a
security sandbox**: plugins execute with the current user's permissions.

The narrowly scoped Rust FFI calls a C bridge compiled by `cc`; C is needed for
the OFX variadic parameter-suite ABI. The bridge uses pinned official SDK headers,
and native pointers are confined to the worker. Host storage outlives library
unload, including native finalizers. WASM does not compile the C bridge and
reports that native hosting is required.

## Validation

```sh
cargo test -p picasso-ofx
cargo clippy -p picasso-ofx --all-targets -- -D warnings
```

The editor integration test also starts the actual `picasso-suite` executable as
its worker, creates a clip and runs a freshly compiled reference filter through
the timeline compositor and the PNG sequence exporter. It checks matching
pixels, numeric and discrete animation, undo, project persistence without executable
paths, exact split interpolation, missing/failed plugin handling, compounds and
replacement of a registered binary. A separately built General-only reference effect also goes through the actual Studio preview, export and saved-project reapproval workflow.

```sh
cargo test -p picasso-suite --test openfx_pipeline
```

Linux integration tests compile an original C reference filter with GCC against
those same official ABI declarations. They verify metadata/choice options,
parameter-dependent pixel values, alpha and row order, action ordering, memory
alignment, static value/time queries, rejection of unsupported features, cleanup
on failure, and containment of native crashes/hangs. Inventory regressions remain
covered. Windows/macOS builds and real third-party plugin compatibility remain
unverified. The integration test exercises the actual native executable and
compositor on Linux; commercial plugins and native Windows/macOS execution require
separate verification.
