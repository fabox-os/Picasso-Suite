# Picasso Suite MCP (local editing bridge)

The `picasso-bridge mcp` command implements Model Context Protocol over standard input/output. It is an **MCP server**, not an AI model and not a cloud service. Any compatible MCP host can use the tools with its configured model; Picasso does not need an API key, account or provider integration. The server does not listen on a socket or send data to a provider. The host may send tool results to the model you selected, including an explicit picture preview. For cloud-first editing, put the provider API key in your compatible MCP client; no model weights are bundled. Direct opt-in desktop cloud subtitles are separate, see [AI workflows](ai-workflows.md).

**Local build:** the verified Linux host advertises 61 tools without speech opt-in, or 62 with the explicitly configured local speech runtime; 97 native edit commands. Platform-dependent isolated media and explicitly configured speech tools are conditional. The actual `tools/list` and `list_edit_commands` responses are authoritative; this does not imply unrestricted video/AI/provider compatibility.

## Start

In the desktop app, open **Help > AI Editing / MCP Setup…**, select your workspace and the bridge executable (Picasso detects an installed sibling binary or the Linux system bridge when present; AppImage users should select a permanent installed bridge, not a temporary mount path), and copy the generated configuration into your compatible AI host. The dialog provides **Open saved snapshot…**, **Export review base…** and **Review edit request…**. These require explicit user action; no project is changed automatically and no listener is started. The dialog keeps its width compact, provides tooltips for long paths and scrollable review actions (actual 1280×720 regression passed).

Build the bridge with the same native FFmpeg setup as the desktop app:

```sh
cargo build --release -p picasso-bridge
./target/release/picasso-bridge mcp --workspace /absolute/path/to/your/edit-workspace
```

The workspace must already exist. Put a **copy** of the project and any media you want to register into it. If the bridge is packaged alongside the normal desktop executable, use that executable's absolute path instead. The MCP client starts the process, so don't launch a second copy manually.

Typical stdio-host configuration (check your particular host's configuration location/schema):

```json
{
  "mcpServers": {
    "picasso": {
      "command": "/absolute/path/to/picasso-bridge",
      "args": ["mcp", "--workspace", "/absolute/path/to/edit-workspace"]
    }
  }
}
```

On Windows use the absolute path to `picasso-bridge.exe` and JSON-escaped backslashes in the configuration, but slash-separated workspace-relative tool paths. No environment token or secret is needed.

### Optional local speech recognition (Linux)

The default bridge does **not** expose transcription. In the desktop MCP setup, expand **Optional local speech recognition**, explicitly enable it and choose a trusted dedicated virtual environment's `bin/python` and an already-installed Faster-Whisper CTranslate2 model folder. Copy the configuration; no model is downloaded and nothing runs until a compatible host launches the bridge and explicitly calls a tool. For manual host setup, add these environment values inside the existing `picasso` server object:

```json
"env": {
  "PICASSO_MCP_ASR_PYTHON": "/absolute/trusted/venv/bin/python",
  "PICASSO_MCP_ASR_MODEL": "/absolute/trusted/installed-ct2-model"
}
```

The server checks fixed Linux isolation tools, dedicated runtime and model structure. `speech_recognition_status` reports readiness without revealing runtime paths or claiming inference passed. If launch configuration is valid, `transcribe_timeline_audio` accepts the current `revision`, absolute timeline frame `start`/exclusive `end`, optional supported `language` and `max_words` (1–15; default 8). It renders the actual bounded scoped stereo 48 kHz PCM16/24 WAV timeline mix (default `scoped_pcm_mix`), or explicitly selected `audio_mode: "scoped_av_mix"` with the same verified short contiguous zero-origin 48 kHz embedded AAC/PCM MP4/MOV audio as delivery, downmixes locally and runs the trusted model with no network or access to other project files. Range ≤15 seconds within the first 60 seconds; broader speech workflows use desktop Auto Subtitles. Actual model-aligned word timestamps are rounded to absolute timeline frame cues; review the transcript before explicitly calling `create_caption_track`. Transcription itself is read-only. Caption creation is one undoable native edit. The configured AI host may receive returned caption text, so only select audio you intend to share with that host. No request may choose an executable or model path or bypass isolation.

## Editing workflow

1. Call `open_project` with a workspace-relative `.picasso` path or `create_project` to start a new one.
2. Use `inspect_project`, `list_tracks`, `list_clips`, `inspect_clip`, `list_media`, `list_timelines`, and `list_markers`. Lists are paginated; IDs are native numeric IDs. `list_workspace_media` can list one explicitly chosen workspace folder; `inspect_media` reports a relative path only when the file is in scope. Absolute paths outside the workspace are not returned or opened.
3. Plan a change using `preview_edits` with the current revision. Use `list_edit_commands` to obtain the paged exact argument schemas; `edit_timeline`, `edit_audio`, `edit_color`, and `edit_project_media` expose domain-specific transactions with explicit `dry_run: true` or `false`. The native commands include explicit clip-native HDR grade metadata (`set_hdr_grade` with `exposure` -400..400 hundredths stop, `balance` 3 RGB hundredths-stop values -200..200, `saturation` 0..200 percent; ordinary SDR MCP preview/delivery refuses a non-neutral native HDR grade, use desktop Native PQ/HLG Deliver), placement of an exact source range, linked ripple overwrite, insert/overwrite, move, trim, split, slip, ripple delete, opacity, speed/reverse/freeze, roll/slide, fit-to-fill, place-on-top, linked edits, track lock/mute/solo/mix, timeline switching, serial color nodes and animation keys, markers and more. All positions are timeline frames and ends are exclusive.
4. After reviewing the simulated result, use `apply_edits` with the same revision and operations. It is a single undo step; failure leaves the project unchanged. Stale revisions are refused. Subsequent changes must use the returned revision. `undo` and `redo` operate on in-memory edit history.
5. Call `save_project` with a **new** relative filename, e.g. `AI-edit-01.picasso`. The bridge writes a native SQLite project with retained media metadata, without touching your original. Open it in Picasso Suite to continue normal editing. Save a snapshot before replacing the current in-memory project; unsaved edits cannot be discarded without an explicit option. Use `inspect_interchange`, `import_interchange` and `export_interchange` for OTIO, FCP XML and AAF. Import requires a current revision and fingerprint and explicit reference-to-media-ID mappings. Unmatched locators stay offline and are not opened.

Example transaction, using IDs returned from inspection:

```json
{
  "revision": 3,
  "edits": [
    {"command": "split", "clip": 17, "at": 96},
    {"command": "set_marker", "frame": 96, "name": "Review cut", "color": 2}
  ]
}
```

The server is independent of the desktop's currently open project. It does not remotely access the GUI, autosave into it, or synchronize concurrent edits. Its undo history belongs to that server process.

### Review AI edits in the desktop

1. Save your existing project (no unsaved changes, Position Lock off) and choose a dedicated workspace in **Help > AI Editing / MCP Setup**.
2. Select **Export review base…** to make a new native base snapshot in that workspace.
3. Ask the MCP host to `open_project` on that exact base copy, `preview_edits` and then `export_edit_request` with `{revision,path,edits}`. Do not apply edits to the MCP base first. The output must be a new `.picasso-edit.json` file.
4. In Picasso choose **Review edit request…**; the file is validated against the clean desktop project fingerprint, current revision and native command allowlist. Inspect before/after timeline stats, native command details and affected IDs/names.
5. Click **Apply reviewed edits** only when satisfied. All accepted changes apply in one native Undo step. A stale base or dirty/locked project is refused.

The hash identifies a particular canonical project state, not a signature or authentication credential. There is no network listener, auto-loading or unattended remote modification. Opaque plugins, file/path changes, raw LUT/raster/model data, device access and unsupported commands cannot be handed off. Save a separate snapshot for workflows that need imported assets or unsupported handoff commands.

## Media and actual output

`register_media` registers an explicitly named regular workspace file (video, audio or still image). Specify its declared duration in timeline frames; the server does not open arbitrary video/audio containers and does not claim codec or duration validation. The native editor can inspect the resulting media link.

For generated/still-image projects, `preview_frame` returns the **actual rendered PNG** as standard MCP image content. `export_video` creates a **silent H.264 MP4** through Picasso's native exporter. Its range is bounded to 240 frames and ten seconds, at up to 1280 × 720, with a timed render callback. Generated/still rendering supports native effects but rejects external OpenFX plugins; all loaded PNG/JPEG stills must be valid scoped files, with a bounded decoded-size budget. For Linux isolated video review and actual bounded movie delivery see below. Use Desktop Deliver for arbitrary footage, audio or plugin rendering.

### Tool families and actual control

| Workflow | Representative tools |
| --- | --- |
| Discover and import | `list_workspace_media`, `inspect_media`, `check_project_media`, `import_still`, `import_pcm_wav`, `import_video` (Linux isolate), `register_media` (declared only) |
| Native editing | `list_edit_commands`, `edit_timeline`, `edit_project_media`, `inspect_timeline`, `list_compounds`, `list_bins`, `list_multicams`, `resolve_timecode_sync`, `list_timeline_gaps` |
| Color / Spectra | `edit_color`, `inspect_color_node`, `inspect_keyframes`, `list_video_effects` (172 native effects), `list_generators` (31 generators); 115 actual transition types |
| Decibel | `edit_audio`, `list_audio_buses`, `inspect_audio_bus`, `inspect_track_audio`, `list_audio_effects` (29 real effects), `analyse_timeline_mix`, `export_timeline_wav` |
| Captions | `create_caption_track`, `import_caption_file`, `export_caption_file`, `list_titles`; explicit text/timestamps, native editable clips, no automatic transcription claim |
| Transfer | `inspect_interchange`, `import_interchange`, `export_interchange`, `export_timeline`, `save_project`, `export_edit_request` |
| Review and delivery | `preview_frame`, `preview_timeline_video`, `review_contact_sheet`, `export_frame_png`, `export_video`, `export_edited_footage`, `export_timeline_wav`, `analyse_media_pcm`; read-only contact sheets return real pixels |

For native audio mixing and WAV registration, `import_pcm_wav` independently validates ordinary uncompressed stereo PCM16/24 WAV at 48 kHz and derives actual sample duration. `analyse_timeline_mix` runs the real native mixer over only validated scoped WAV sources, including native track/bus effects, automation and pre-roll. Range ≤15 seconds, start within first 60 seconds, 16 inputs/64 MiB total; no arbitrary other codecs, hardware access or raw audio returned. Exact sample peak/RMS, integrated loudness, estimated true peak and clipping are reported, not invented. `export_timeline_wav` delivers that actual bounded native mix as a new PCM24 stereo WAV; verified byte-for-byte against independently rendered full and trimmed native exports. The Inspector Sound section and native MCP `set_clip_sound` enable or suppress an individual clip’s source audio without hiding its picture or duplicating linked audio. `analyse_media_pcm` is different: isolated source-audio peak/RMS, not mixed timeline.

`create_caption_track` accepts 1–128 explicitly supplied plain-text, ordered nonoverlapping frame intervals and creates native title clips on a dedicated video track, with one Undo. SRT/VTT import accepts plain UTF-8 timestamps/text, nearest project frame, refuses malformed/overlapping/unsupported styled cues. Export a selected title track to a new SRT/VTT file with optional range. This does not transcribe speech; the app's separate local speech workflow remains available.

A safe Color-node inspection flags omitted LUT/raster/depth/animation or unsupported payloads. `set_grade` is a full replacement: omitted values reset; avoid replacing a node when `replacement_complete` is false unless loss of those components is intended. Use keyframe commands for animation and the native UI for external/opaque features.

### Optional isolated source-video tools (Linux)

When the fixed system executables `/usr/bin/bwrap`, `/usr/bin/ffprobe`, `/usr/bin/ffmpeg` and `/usr/bin/prlimit` exist, the server additionally advertises `inspect_video`, `preview_video_frame`, `import_video`, `preview_timeline_video`, `export_edited_footage`, and `analyse_media_pcm`. Explicitly name a non-empty MP4/MOV file up to 64 MiB in the workspace; isolated inspection and preview use a private snapshot copied from an already-opened regular file, not a mutable user pathname; the optional tools return actual stream facts and a decoded PNG picture at a specified time in milliseconds. Each decoder subprocess runs in a new mount/user/PID/network namespace containing the selected media file and read-only system executables/libraries. The mux step binds only the private verified video and native WAV outputs plus the designated private output file. FFmpeg uses only the MOV/MP4 demuxer and local file protocol; external data references are disabled. The decoder is bounded by a 20-second wall limit, 15-second CPU limit, 1.5 GiB address-space limit and bounded stdout. If the host refuses sandboxing or a decode fails, the tool errors; it never falls back to unconfined decoding. `import_video` verifies the actual stream metadata and decodes the first frame before registering the video and its timeline-frame length; it does not certify every frame or audio stream. `preview_timeline_video` uses the real Picasso compositor to show a reviewed edit including scoped MP4/MOV footage, native transforms, grades and effects. Limited to six source-frame decodes, 16 video media items, approximate FFmpeg timestamp seeking and a 640-pixel preview (no audio or external plugins). It is **not** frame-accurate delivery/export. `export_edited_footage` separately verifies complete CFR timestamps matching project FPS, zero-origin, progressive square-pixel unrotated SDR source and uses the real native compositor for bounded short MP4/MOV footage, no seek approximation. Up to 240 output frames/10 seconds, four sources, 1280×720, private bounded snapshots. Select `audio_mode: "silent"` explicitly for video only, or `audio_mode: "scoped_pcm_mix"` for the native stereo 48 kHz PCM WAV mix (same audio restrictions as `export_timeline_wav`); approved separate WAV sources only, sounding embedded video/non-PCM audio rejected in that mode. `audio_mode: "scoped_av_mix"` adds an explicitly verified single zero-origin contiguous mono/stereo 48 kHz AAC or PCM16/24 embedded stream from the same approved MP4/MOV snapshot. Other rates, gaps, ambiguous/multiple streams and unsupported codecs are refused; no silently discarded sound. The verified native video is muxed with the actual PCM mix as AAC using the isolated fixed-command runtime; output picture, audio streams, duration and decoded audio are checked. No silent fallback. Unavailable/isolation failures are explicit. No system package is installed by Picasso.

## Security and practical limits

- No remote server, shell command, plugin execution, provider credential storage, or unrestricted filesystem browsing tool.
- Explicit workspace root at launch; project/registered media/output names are restricted to ordinary relative paths, existing directories, no traversal or symlink components. A local workspace is intended to be controlled by the user, not concurrently modified by an untrusted process.
- Saves/exports use new paths only. Rendering uses a disposable sibling directory, then publishes without replacing existing output.
- Project/input/request/undo memory budgets and paginated output limit work. There are no background uploads or downloads.
- The model sees only the tool results you request through your MCP host. Review edit previews before applying; model-generated editing plans may be wrong.
- There is no unattended live desktop remote control, general arbitrary file read, cloud generation, or complete DaVinci Resolve API compatibility. Reviewed desktop edit handoff is an explicit user action.

## Verification

Run the wire-level integration test with the normal FFmpeg build environment:

```sh
cargo test -p picasso-bridge --tests
cargo test -p picasso-bridge --test mcp
```

It launches the actual bridge executable over stdin/stdout, negotiates MCP, enumerates tools, checks transaction rollback and stale revisions, performs edits and undo/redo, saves and reopens a native project, exports OTIO, checks path isolation, and exercises native picture/video rendering. On supported Linux hosts the optional actual isolated decoder regression can additionally be run with `cargo test -p picasso-bridge --test mcp mcp_isolated_video_inspect_and_preview -- --ignored`.
