# OpenFX: discovery and inventory

The [CPU Filter and General host](openfx-cpu.md) now connects supported native filters to
clip settings, timeline preview and final export. This page describes the separate
`picasso-ofx` discovery and inventory tools. `--inspect` inventories binaries
without loading effect instances; `--describe` and `--render` explicitly opt into
hosting.

## What works

- Discover `.ofx.bundle` binaries in standard installation directories and
  `OFX_PLUGIN_PATH`, or directories supplied explicitly.
- Match Linux x86/x86-64, macOS and Windows x86/x86-64 bundle layouts.
  Other architectures report an unsupported layout instead of guessing.
- Deduplicate overlapping search roots, skip symlinks, and bound traversal
  to 16 directory levels and 100000 entries. Missing standard roots are normal.
  Skipped symlink roots, directories, bundles and binaries produce warnings.
- Explicitly inspect a binary in a fresh child process and return the
  identifiers, API versions and plugin versions of its exported plugins.
- Reject unsupported APIs, missing exports, missing required callbacks,
  null descriptors and excessive plugin counts.
- Stop and reap an unresponsive worker after five seconds. A crashed worker
  produces an error in the parent. Worker output is bounded and does not share
  stdout with native plugin logging. Failure messages include up to 8 KiB each
  from worker stderr and stdout. Both pipes are drained concurrently even after
  the capture cap, preventing noisy plugins from blocking on full pipes.
  After worker exit, waiting for diagnostic EOF is bounded to 100 ms per stream
  because a plugin descendant could retain a pipe; partial diagnostics are kept.

```sh
cargo run -p picasso-ofx -- --list
cargo run -p picasso-ofx -- --list /path/to/plugins
cargo run -p picasso-ofx -- --inspect /path/Filter.ofx.bundle/Contents/Linux-x86-64/Filter.ofx
cargo test -p picasso-ofx
```

Listing only visits files; it never loads a library. Inspection **executes native
plugin code**, including library initializers, in a child process with the current
user's permissions. This is crash/timeout containment, not a security sandbox.
Only inspect plugins you trust. No plugin binaries are loaded automatically when
opening a project. The editor's explicit trusted-binary selection uses the same
isolated workers, as described in [the CPU effects guide](openfx-cpu.md).

The inventory worker supplies the CPU host's descriptor suites so a standard
Property suite query during global `OfxSetHost` works. It does not invoke action
Load, Describe or CreateInstance. Successful inventory means the exported
descriptor is readable; it does **not** establish rendering compatibility or
licensing. Plugins requiring other suites can still fail inspection. There is no
persistent native plugin authorization or compatibility claim.

## ABI boundary

The narrow `worker` module allows unsafe Rust for the standard OpenFX C ABI and
`libloading`. It must execute only in a disposable subprocess, before GUI, audio
or GPU initialization. The discovery and parent-process code remain safe Rust.
The optional global `OfxSetHost` is called before the enumeration exports, with
stable host storage until library unload. All worker outcomes are serialized as
JSON to a private per-invocation directory, cleaned up by the parent.

The integration fixture is original C code compiled against the vendored official
`ofxCore.h`, pinned to the SDK commit documented in `vendor/README.md`. It verifies
ABI layout and initialization order instead of mirroring Rust structs. Linux
integration tests require GCC. Tests cover a valid descriptor, crashes, timeout,
invalid counts and null descriptors; discovery tests cover overlapping roots,
architecture selection and symlink cycles, bounded strings, crash diagnostics
and heavy simultaneous stdout/stderr output. Windows/macOS have not been built
or tested.

The `Contents/MacOS` path is confirmed by the official
[OpenFX packaging rules](https://openfx.readthedocs.io/en/latest/Reference/ofxPackaging.html),
including the v1.5 rule for both Intel and Apple Silicon. A platform-independent
mapping test checks both architectures; this does not replace a macOS build.

## Following milestones

The CPU hosting slice is documented in [openfx-cpu.md](openfx-cpu.md).
Inspector controls, clip attachment, project serialization and preview/export
integration remain future work, followed by more contexts/formats and GPU paths.

Do not mark the roadmap's OpenFX item complete until the editor can instantiate,
configure and render supported third-party effects in previews and exports.
