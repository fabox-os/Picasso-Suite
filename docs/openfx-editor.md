# OpenFX clip integration (experimental)

This builds on the CPU host PR. Select a video clip on the Edit page, open the
Inspector, and use **OpenFX filters**:

1. **Find installed plugins** lists standard OFX directories and OFX_PLUGIN_PATH.
   Listing does not load binaries. Alternatively choose a `.ofx` binary directly.
2. **Inspect** inventories a binary in a subprocess. **Add filter** describes a
   supported effect and attaches it to the originally selected clip. Inspection
   executes native code; use trusted plugins only.
3. Edit static numeric/Boolean/Choice parameters, reset them, bypass, remove, or
   move a native filter up in its stack. Edits use project commands and undo/redo.

Filters run after built-in effects/grades and before the clip transform. Native
filters can be ordered among themselves; interleaving them with built-ins is not
implemented. Clipboard paste and splits preserve settings; replacing a clip with
its rendered media clears filters that were baked into its pixels.

Settings include the binary path, effect identifier/index/version and a snapshot
of controls. Opening a project reads data only. **Authorize for this project
session** allows its binary to run; authorization is not saved and resets when a
new project is opened. Installed identifiers/versions are checked in the worker
before effect instantiation, so reordering or replacing plugins cannot silently
substitute another effect. Re-add an effect if the installed version changed.

Project schema version 2 prevents older Picasso builds from silently dropping
native filters. Version-1 projects still load; adding native settings upgrades
their version. Newly created projects use version 2. Versions before this change
cannot open version-2 files. Remove/bypass plugins in this build for browser use;
there is no automatic project downgrade.

## Rendering and failure behavior

The existing background compositor and exports use the same platform-independent
render hook. The native adapter runs each filter/frame in a disposable process,
converts between editor top-row-first and OFX bottom-row-first images, and only
publishes a complete successful result. The host checks both saved identifier
and version. Unsupported/missing/unauthorized plugins produce errors, and exports
stop without writing that frame. They are never silently skipped.

The first host only supports scale 1. Projects with enabled native filters render
at project resolution before preview downsampling, so pixel-unit controls match
export. This is expensive: fresh processes and frame-file IPC are a prototype,
not a real-time playback implementation. The CPU host's RGBA8/64-MiB/frame and
other limits still apply. Proxy inputs can still lower preview fidelity, as with
other effects.

Still-image exports, Gallery grabs and Add to Media Pool as Stills run in the
background when native filters are present. Project changes discard stale still
results. Authorization survives ordinary edits, while error queues are scoped to
the project revision so failures from obsolete render jobs do not stop a newer
project. Binary file stamps participate in the viewer cache hash.

Synchronous auxiliary media-pool/source previews do not execute native plugins.
Compound media thumbnails/source pictures with enabled filters inside them can
be unavailable in this slice; the main timeline viewer and exports handle those
nested filters. Browser builds can bypass saved filters in the Inspector, but
cannot host native code. GPU, animated controls and additional OFX formats/suites
remain outside this milestone. The roadmap item is not complete.

## Validation

```sh
cargo test -p picasso-core -p picasso-render -p picasso-ofx --features picasso-ofx/editor
cargo test -p picasso-ui openfx_ui
# Focused fallback without FFmpeg (uses a controller stub, not the full app):
cargo test --manifest-path scripts/openfx-inspector-check/Cargo.toml
cargo clippy -p picasso-core -p picasso-render -p picasso-ofx --features picasso-ofx/editor --all-targets -- -D warnings
```

The editor render tests compile an original spatial C filter and use the real
compositor/export sequence. They verify exact pixel values, vertical orientation,
preview downsampling at native coordinates, identical preview/export pixels,
permission reset on project reload, identity mismatch, bypass and nested clips.
Core tests cover serialization, undo and atomic invalid edits. Inspector tests
cover controls without code execution and stale asynchronous work.

Full desktop and cross-platform validation require the application's native
FFmpeg development dependencies. Focused Inspector tests can type-check the
actual egui module with a lightweight controller harness; that is not a full app
build or a manual GUI test. Commercial-plugin compatibility remains unverified.
