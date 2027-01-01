//! Test the actual MCP stdio endpoint: launch opt-in, scoped audio, real local captions,
//! review and transactional placement. The real model is optional and never downloaded.
#![allow(clippy::unwrap_used)]
#![cfg(target_os = "linux")]
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
};
struct Client {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    next: u64,
}
impl Client {
    fn new(root: &Path, enabled: bool) -> Self {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_picasso-bridge"));
        cmd.args(["mcp", "--workspace"])
            .arg(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        if !enabled {
            cmd.env_remove("PICASSO_MCP_ASR_PYTHON")
                .env_remove("PICASSO_MCP_ASR_MODEL");
        }
        let mut child = cmd.spawn().unwrap();
        let input = child.stdin.take().unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        let mut c = Self {
            child,
            input,
            output,
            next: 1,
        };
        let init=c.request("initialize",json!({"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"asr-wire-test","version":"1"}}));
        assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
        writeln!(
            c.input,
            "{}",
            json!({"jsonrpc":"2.0","method":"notifications/initialized"})
        )
        .unwrap();
        c
    }
    fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next;
        self.next += 1;
        writeln!(
            self.input,
            "{}",
            json!({"jsonrpc":"2.0","id":id,"method":method,"params":params})
        )
        .unwrap();
        self.input.flush().unwrap();
        let mut line = String::new();
        self.output.read_line(&mut line).unwrap();
        let result: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(result["id"], id);
        result
    }
    fn tool(&mut self, name: &str, args: Value) -> Value {
        let r = self.request("tools/call", json!({"name":name,"arguments":args}));
        assert_eq!(r["result"]["isError"], false, "{r}");
        serde_json::from_str(r["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
    }
}
impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
struct Directory(PathBuf);
impl Directory {
    fn new(label: &str) -> Self {
        let p =
            std::env::temp_dir().join(format!("picasso-mcp-asr-{label}-{}", std::process::id()));
        std::fs::create_dir(&p).unwrap();
        Self(p)
    }
}
impl Drop for Directory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn speech_tool_is_not_advertised_without_explicit_launch_opt_in() {
    let root = Directory::new("disabled");
    let mut client = Client::new(&root.0, false);
    assert_eq!(
        client.tool("speech_recognition_status", json!({}))["configured"],
        false
    );
    let list = client.request("tools/list", json!({}));
    assert!(
        !list["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["name"] == "transcribe_timeline_audio")
    );
}

#[test]
#[ignore = "requires explicit trusted local CT2 runtime/model and independent 16 kHz PCM fixture"]
fn actual_stdio_speech_to_reviewed_editable_captions() {
    let root = Directory::new("real");
    let raw = std::fs::read(std::env::var_os("PICASSO_MCP_ASR_TEST_PCM").unwrap()).unwrap();
    // Independently generated word-clock fixture: speech begins two seconds in.
    let mono: Vec<_> = raw
        .chunks_exact(4)
        .take(6 * 16000)
        .map(|p| f32::from_le_bytes(p.try_into().unwrap()))
        .collect();
    assert_eq!(mono.len(), 96000);
    let stereo: Vec<_> = mono.iter().flat_map(|x| [*x; 6]).collect();
    let mut wav =
        picasso_audio::wav_header(picasso_audio::WavFormat::Pcm16, 48000, 288000).unwrap();
    picasso_audio::encode_wav(picasso_audio::WavFormat::Pcm16, &stereo, &mut wav);
    std::fs::write(root.0.join("speech.wav"), &wav).unwrap();
    let mut c = Client::new(&root.0, true);
    let status = c.tool("speech_recognition_status", json!({}));
    assert_eq!(status["configured"], true, "{status}");
    assert_eq!(status["network_isolation_required"], true);
    let list = c.request("tools/list", json!({}));
    assert!(
        list["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["name"] == "transcribe_timeline_audio")
    );
    let p = c.tool("create_project", json!({"name":"Actual local captions"}));
    let imported = c.tool(
        "import_pcm_wav",
        json!({"revision":p["revision"],"path":"speech.wav","name":"Original dialogue fixture"}),
    );
    let media = imported["result"]["media"].as_u64().unwrap();
    let duration = imported["duration_frames"].as_u64().unwrap();
    let frame = duration / 6;
    let tracks = c.tool("list_tracks", json!({}));
    let track = tracks["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["kind"] == "audio")
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    let placed=c.tool("apply_edits",json!({"revision":imported["revision"],"edits":[{"command":"add_clip","track":track,"media":media,"start":frame,"duration":duration,"with_sound":false}]}));
    let rev = placed["revision"].as_u64().unwrap();
    // No runtime/model/path can be inserted into a request.
    let bad=c.request("tools/call",json!({"name":"transcribe_timeline_audio","arguments":{"revision":rev,"start":frame,"end":frame+duration,"python":"/bin/sh"}}));
    assert_eq!(bad["result"]["isError"], true, "{bad}");
    let result = c.tool(
        "transcribe_timeline_audio",
        json!({"revision":rev,"start":frame,"end":frame+duration,"language":"en","max_words":2}),
    );
    eprintln!("{result}");
    assert_eq!(result["revision"], rev);
    let cues = result["cues"].as_array().unwrap();
    assert!(cues.len() >= 2);
    let text = cues
        .iter()
        .map(|r| r["text"].as_str().unwrap())
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    assert!(
        text.contains("video") && text.contains("editing") && text.contains("timing"),
        "{text}"
    );
    assert!(cues[0]["start"].as_u64().unwrap().abs_diff(frame * 3) <= frame / 2);
    assert_eq!(c.tool("list_clips", json!({}))["total"], 1);
    let preview = c.tool(
        "create_caption_track",
        json!({"revision":rev,"dry_run":true,"cues":cues}),
    );
    assert_eq!(preview["caption_count"], cues.len());
    assert_eq!(preview["revision"], rev);
    assert_eq!(c.tool("list_clips", json!({}))["total"], 1);
    let applied = c.tool(
        "create_caption_track",
        json!({"revision":rev,"dry_run":false,"cues":cues}),
    );
    assert_eq!(applied["caption_count"], cues.len());
    assert_eq!(c.tool("list_clips", json!({}))["total"], cues.len() + 1);
    c.tool("undo", json!({"revision":applied["revision"]}));
    assert_eq!(c.tool("list_clips", json!({}))["total"], 1);
    assert_eq!(std::fs::read(root.0.join("speech.wav")).unwrap(), wav);
}

#[test]
#[ignore = "requires explicit local CT2 runtime/model, independent speech fixture, Linux isolated ffmpeg/ffprobe"]
fn actual_stdio_verified_embedded_audio_to_editable_captions() {
    let root = Directory::new("embedded");
    let raw = std::fs::read(std::env::var_os("PICASSO_MCP_ASR_TEST_PCM").unwrap()).unwrap();
    let mono: Vec<_> = raw
        .chunks_exact(4)
        .take(6 * 16000)
        .map(|p| f32::from_le_bytes(p.try_into().unwrap()))
        .collect();
    assert_eq!(mono.len(), 96000);
    let stereo: Vec<_> = mono.iter().flat_map(|x| [*x; 6]).collect();
    let mut wav =
        picasso_audio::wav_header(picasso_audio::WavFormat::Pcm16, 48000, 288000).unwrap();
    picasso_audio::encode_wav(picasso_audio::WavFormat::Pcm16, &stereo, &mut wav);
    let audio = root.0.join("original.wav");
    let video = root.0.join("speech.mov");
    std::fs::write(&audio, &wav).unwrap();
    // Original generated speech carried by a real PCM audio stream in a short MOV.
    // The test deliberately does not register the separate WAV in the project.
    assert!(
        Command::new("/usr/bin/ffmpeg")
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-nostdin",
                "-f",
                "lavfi",
                "-i",
                "color=c=black:s=160x90:r=24:d=6",
                "-i"
            ])
            .arg(&audio)
            .args([
                "-map",
                "0:v:0",
                "-map",
                "1:a:0",
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "pcm_s16le",
                "-shortest",
                "-threads",
                "1"
            ])
            .arg(&video)
            .status()
            .unwrap()
            .success()
    );
    // Remove the separate fixture so there is no WAV sidecar that could supply fake speech.
    std::fs::remove_file(audio).unwrap();
    let original = std::fs::read(&video).unwrap();
    let mut c = Client::new(&root.0, true);
    assert_eq!(
        c.tool("speech_recognition_status", json!({}))["configured"],
        true
    );
    let p = c.tool("create_project", json!({"name":"Actual embedded ASR"}));
    let imported=c.tool("import_video",json!({"revision":p["revision"],"path":"speech.mov","name":"Real original embedded dialogue"}));
    let media = imported["result"]["media"].as_u64().unwrap();
    let duration = imported["duration_frames"].as_u64().unwrap();
    let frame = duration / 6;
    let tracks = c.tool("list_tracks", json!({}));
    let track = tracks["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["kind"] == "video")
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    let placed=c.tool("apply_edits",json!({"revision":imported["revision"],"edits":[
        {"command":"add_clip","track":track,"media":media,"start":frame,"duration":duration,"with_sound":false}
    ]}));
    let rev = placed["revision"].as_u64().unwrap();
    let before = c.tool("list_clips", json!({}))["total"].as_u64().unwrap();
    assert_eq!(before, 1);
    // Strict legacy mode refuses a sounding MOV rather than pretending it is WAV or silence.
    let strict=c.request("tools/call",json!({"name":"transcribe_timeline_audio",
        "arguments":{"revision":rev,"start":frame,"end":frame+duration,"language":"en","max_words":2}}));
    assert_eq!(strict["result"]["isError"], true, "{strict}");
    assert!(
        strict["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("WAV")
    );
    let result = c.tool(
        "transcribe_timeline_audio",
        json!({"revision":rev,"start":frame,"end":frame+duration,
        "language":"en","max_words":2,"audio_mode":"scoped_av_mix"}),
    );
    eprintln!("{result}");
    assert_eq!(result["revision"], rev);
    assert_eq!(result["audio_mode"], "scoped_av_mix");
    assert_eq!(result["embedded_source_count"], 1);
    assert_eq!(result["snapshot_source_count"], 1);
    let cues = result["cues"].as_array().unwrap();
    assert!(cues.len() >= 2);
    let text = cues
        .iter()
        .map(|r| r["text"].as_str().unwrap())
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    assert!(
        text.contains("video") && text.contains("editing") && text.contains("timing"),
        "{text}"
    );
    assert!(cues[0]["start"].as_u64().unwrap().abs_diff(frame * 3) <= frame / 2);
    assert!(
        cues.windows(2)
            .all(|p| p[0]["end"].as_u64().unwrap() <= p[1]["start"].as_u64().unwrap())
    );
    assert_eq!(c.tool("list_clips", json!({}))["total"], before);
    let preview = c.tool(
        "create_caption_track",
        json!({"revision":rev,"dry_run":true,"cues":cues}),
    );
    assert_eq!(preview["caption_count"], cues.len());
    assert_eq!(preview["revision"], rev);
    assert_eq!(c.tool("list_clips", json!({}))["total"], before);
    let applied = c.tool(
        "create_caption_track",
        json!({"revision":rev,"dry_run":false,"cues":cues}),
    );
    assert_eq!(
        c.tool("list_clips", json!({}))["total"],
        before + cues.len() as u64
    );
    c.tool("undo", json!({"revision":applied["revision"]}));
    assert_eq!(c.tool("list_clips", json!({}))["total"], before);
    assert_eq!(std::fs::read(&video).unwrap(), original);
    // Private decoder snapshots are job-local and removed after the request.
    assert_eq!(std::fs::read_dir(&root.0).unwrap().count(), 1);
}
