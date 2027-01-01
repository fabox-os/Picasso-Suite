# Candle Core 0.9.2 — dependency-security maintenance patch

Upstream: https://github.com/huggingface/candle/tree/3b39794c14b1de8ba4c2d10d49354d557a415547/candle-core
Published crate: https://crates.io/crates/candle-core/0.9.2
Original crates.io archive SHA-256: `c15b675b80d994b2eadb20a4bbe434eabeb454eac3ee5e2b4cf6f147ee9be091`.
The upstream package declares `MIT OR Apache-2.0`; its supplied Apache-2.0 LICENSE is copied unmodified. Copyright and authorship of upstream code remain with the Candle contributors. The source, examples, tests, benches, original manifest and VCS metadata are preserved. Package-manager cache marker and generated upstream Cargo.lock are not included; Picasso's own workspace lock controls dependencies.

Picasso's maintenance changes, 2027-01-01:
- `Cargo.toml`: pin dependency `zip` to `=9.10.0` (still `default-features = false`) to remove versions affected by RustSec advisories including RUSTSEC-2026-0548, RUSTSEC-2026-0367, -0368, -0369 and -0429.
- `src/npy.rs`: adapt two `ZipFile::name` calls to the new fallible `Cow<str>` result, propagating errors instead of suppressing them.
- `src/pickle.rs`: adapt `ZipArchive::file_names` to its fallible iterator, propagating errors.

The inference/tensor implementation is untouched. Picasso's native Whisper engine accepts its bounded safetensors model format, not NPZ archives or PyTorch pickles. This local backport allows the existing 0.9 dependency family to remain pinned rather than introducing a larger, untested ML upgrade. Remove the patch after a separately validated upstream update.
