# OpenFX CPU Filter host

This second milestone builds on the discovery/inventory PR. It adds a developer
API and commands for describing a filter and rendering one frame in an isolated
worker. The experimental editor integration is documented separately in
[openfx-editor.md](openfx-editor.md).
The OpenFX roadmap item remains incomplete.

## Supported contract

- Image-effect API V1, **Filter** context, exactly **Source** and **Output** clips.
- Full-frame RGBA8, **straight alpha**, square pixels, bottom row first,
  positive row stride (`width * 4`), render scale 1, no fields.
- Static Double, Integer, Boolean and Choice parameters. Page/Group definitions
  are accepted as layout metadata; they are not editable values.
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

Callbacks run on the worker thread. No threading suite is provided; callbacks
from plugin-created threads are unsupported. GPU-only, temporal/sequential,
non-Filter, extra-input, float-only and unsupported-parameter effects fail
explicitly. Temporal image fetches fail; parameters are constant across time,
report zero keys, and reject setting keyframes. Derivatives/integrals of static
Double values are supported. Property reset is explicitly unsupported.

The host negotiates clip preferences and rejects changes to the fixed pixel
contract. An expanded/cropped output region is rejected. No identity shortcut,
ROI optimization, animated controls, colour conversion, persistent plugin cache,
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

Time is in OFX frame units, not seconds. Only the supplied frame exists. Parameter
names come from `--describe`; unknown names, invalid enum values, non-integral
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

Linux integration tests compile an original C reference filter with GCC against
those same official ABI declarations. They verify metadata/choice options,
parameter-dependent pixel values, alpha and row order, action ordering, memory
alignment, static value/time queries, rejection of unsupported features, cleanup
on failure, and containment of native crashes/hangs. Inventory regressions remain
covered. Windows/macOS builds and real third-party plugin compatibility remain
unverified. Full workspace/editor validation still requires its dependencies.
