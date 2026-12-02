# Asset Library

On desktop, open **Asset Library** in the Edit or Audio page's top toolbar.
The Color page's LUT window also has **Browse Asset Library**.

Choose **Browse**, or paste a folder path and press **Add folder**. Files are linked
in place; originals are not copied or modified. **Linked folders** contains the root
list and **Remove** controls. Removing a root only unlinks it.

## Scan depth and progress

**Deep scan subfolders** is on by default and includes every nested subfolder.
Turn it off to scan only files directly inside each linked root. Changing depth
rescans the library. Roots and depth are remembered between launches; existing
root-list settings migrate with Deep scan enabled to preserve their behavior.

**Rescan** finds new or removed files. A scan runs in the background and shows
folder, entry and asset counts. **Cancel scan** keeps the last completed catalogue;
it never publishes an incomplete replacement. Closing the window also requests
cancellation. Cancellation takes effect between filesystem operations. Existing
results stay browsable while a replacement is scanned, and new results appear
when it finishes. Cancelled or interrupted scans can be restarted with **Rescan**.

## Browsing large libraries

- Use **Folders** to choose a root and drill down through its subfolders. **Up one
  folder** goes back; **All folders** searches the complete catalogue. Only folders
  containing supported assets (directly or below them) appear. Folder counts include
  descendants. Narrow windows put navigation under **Browse folders**.
- Search matches all words against file names, folder names and category names.
  The type selector narrows results within the chosen folder. Its counts are folder
  totals; the matching-results count also reflects the search.
- Sort by **Name**, **Folder** or **Largest first**. **Clear filters** resets the
  search, type and folder. Rows show compact filenames and a folder column where
  space permits; hover a row or select it to see its complete path.
- Wide windows show preview/import controls beside the list. Smaller windows stack
  them below it. Previews are still loaded only for the selected asset.

File and folder lists draw only visible rows. Folder/type totals and sorted orders
are built once on the scan worker, not by walking the catalogue every frame.
Search results are cached until the query, folder, type or sort changes. Changing
filters clears a selection that is no longer visible.

## Supported actions

| Kind | Preview | Action |
|---|---|---|
| CUBE LUT | Original/graded colour ramps | Apply to the selected clip/node, as one undoable edit |
| Video, overlays, film textures, transition clips | A still from the middle | Import into Media Pool |
| WAV, MP3 and other supported sound | Audition up to 15 seconds, with Stop | Import into Media Pool |
| PNG/JPEG | Image | Import into Media Pool |
| DRFX and SETTING | Compatibility explanation | Catalogue only; effect rendering is not implemented |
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
partial results and inaccessible folders are reported. The limit is for the whole
catalogue, not each root; link a narrower set of roots to scan a different subset.
Previews are made on demand by one worker at a time. Image/LUT reads are capped at 32 MiB. Media bytes are not
read during the catalogue scan, and the browser build does not expose this library.

## Validation

Scanner tests include shallow/deep traversal, overlapping roots, cancellation,
progress, cached folder counts, sorting/filtering and a synthetic 50,000-asset index.
They can run without the application's dependencies:

```sh
rustc --edition 2021 --test crates/picasso-ui/src/asset_catalog.rs -o /tmp/picasso-assets-test
/tmp/picasso-assets-test
```

With the project's FFmpeg/build dependencies installed:

```sh
cargo test -p picasso-ui asset -- --test-threads=1
cargo test -p picasso-ui library_lut -- --test-threads=1
```

UI regression tests also cover settings migration, keeping the previous catalogue
on cancellation, clearing obsolete indices/selections, ignoring previews from a
replaced catalogue, and painting narrow/wide layouts with the application theme.
