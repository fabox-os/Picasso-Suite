# Asset Library

On desktop, open **Asset Library** in the Edit or Audio page's top toolbar.
The Color page's LUT window also has **Browse Asset Library**.

Choose **Browse**, or paste a folder path and press **Add folder**. Picasso scans
subfolders on a worker and links the files in place. It remembers the root folders
between launches and rescans them when the library first opens. **Rescan** finds
new or removed files. **Remove** unlinks a root; it does not delete anything.

Search matches all words against file names, folder names and category names.
Use the category buttons to narrow the results. Only visible list rows are drawn.

## Supported actions

| Kind | Preview | Action |
|---|---|---|
| CUBE LUT | Original/graded colour ramps | Apply to the selected clip/node, as one undoable edit |
| Video, overlays, film textures, transition clips | A still from the middle | Import into Media Pool |
| WAV, MP3 and other supported sound | Audition up to 15 seconds, with Stop | Import into Media Pool |
| PNG/JPEG | Image | Import into Media Pool |
| DRFX and SETTING | Compatibility explanation | Catalogue only; Fusion rendering is not implemented |
| ZIP | Extraction instructions | Catalogue only; extract the pack and add its folder |

After import, use the existing Media Pool/timeline workflow. This first version
does not drag assets directly onto the timeline, play animated video previews,
automatically choose blend modes or turn an MP4 into a two-input transition.

Video categories are inferred from folder names containing `transition`,
`overlay` or `texture`; other video goes in Videos. Original folder paths remain
searchable. macOS metadata and hidden entries are skipped. Directory and file
symlinks below a root are skipped; duplicate and overlapping roots are deduplicated.
Moving the source files requires rescanning or adding their new folder.

Scanning is limited to 32 roots, 50,000 assets and 200,000 filesystem entries;
partial results and inaccessible folders are reported. Previews are made on demand
by one worker at a time. Image/LUT reads are capped at 32 MiB. Media bytes are not
read during the catalogue scan, and the browser build does not expose this library.

## Validation

Scanner tests can run without the application's dependencies:

```sh
rustc --edition 2021 --test crates/picasso-ui/src/asset_catalog.rs -o /tmp/picasso-assets-test
/tmp/picasso-assets-test
```

With the project's FFmpeg/build dependencies installed:

```sh
cargo test -p picasso-ui asset -- --test-threads=1
cargo test -p picasso-ui library_lut -- --test-threads=1
```
