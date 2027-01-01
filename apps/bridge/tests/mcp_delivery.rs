#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used, clippy::expect_used)]
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
};
struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
struct Client {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    next: u64,
}
impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Client {
    fn new(root: &Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_picasso-bridge"))
            .args(["mcp", "--workspace"])
            .arg(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let input = child.stdin.take().unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        Self {
            child,
            input,
            output,
            next: 1,
        }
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
        let v: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(v["id"], id);
        v
    }
    fn tool(&mut self, name: &str, args: Value, error: bool) -> Value {
        let v = self.request("tools/call", json!({"name":name,"arguments":args}));
        assert_eq!(v["result"]["isError"], error, "{v}");
        serde_json::from_str(v["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
    }
}
/// Original synthetic frames and test tone; no protected music or footage involved.
fn fixture(path: &Path, fps: u32) {
    let mut ff = Command::new("/usr/bin/ffmpeg")
        .args([
            "-v",
            "error",
            "-nostdin",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
            "-s",
            "64x64",
            "-r",
            &fps.to_string(),
            "-i",
            "pipe:0",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=1000:sample_rate=48000:duration=1",
            "-frames:v",
            "12",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-bf",
            "0",
            "-video_track_timescale",
            "24000",
            "-c:a",
            "aac",
            "-shortest",
        ])
        .arg(path)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = ff.stdin.take().unwrap();
    for i in 0..12u8 {
        input
            .write_all(&[20 + i * 15, 40, 180 - i * 10].repeat(64 * 64))
            .unwrap();
    }
    drop(input);
    assert!(ff.wait().unwrap().success());
}
fn decode_rgb(path: &Path) -> Vec<u8> {
    let result = Command::new("/usr/bin/ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(path)
        .args([
            "-map", "0:v:0", "-an", "-pix_fmt", "rgb24", "-f", "rawvideo", "pipe:1",
        ])
        .output()
        .unwrap();
    assert!(result.status.success());
    result.stdout
}
#[test]
#[ignore = "requires working Linux bubblewrap, ffmpeg, ffprobe and prlimit"]
fn actual_mcp_edited_footage_delivery_and_pcm() {
    let root = Temp(
        std::env::temp_dir().join(format!("picasso-mcp-delivery-test-{}", std::process::id())),
    );
    std::fs::create_dir(&root.0).unwrap();
    let source = root.0.join("source.mp4");
    fixture(&source, 24);
    let mut c = Client::new(&root.0);
    c.request("initialize",json!({"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"delivery test","version":"1"}}));
    let advertised = c.request("tools/list", json!({}));
    assert!(advertised["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .any(|v| v["name"] == "export_edited_footage"));
    let project = c.tool("create_project", json!({"name":"Exact footage"}), false);
    let rev = project["revision"].as_u64().unwrap();
    let track = c.tool("list_tracks", json!({}), false)["items"][0]["id"]
        .as_u64()
        .unwrap();
    let imported = c.tool(
        "import_video",
        json!({"revision":rev,"path":"source.mp4","name":"Original timed frames"}),
        false,
    );
    let rev = imported["revision"].as_u64().unwrap();
    let media = imported["result"]["media"].as_u64().unwrap();
    let edit=c.tool("apply_edits",json!({"revision":rev,"edits":[{"command":"add_clip","track":track,"media":media,"start":0,"duration":12}]}),false);
    let clip = edit["operations"][0]["clip"].as_u64().unwrap();
    let rev = edit["revision"].as_u64().unwrap();
    let edit = c.tool(
        "apply_edits",
        json!({"revision":rev,"edits":[{"command":"set_reverse","clip":clip,"reverse":true}]}),
        false,
    );
    let revision = edit["revision"].as_u64().unwrap();
    let request = json!({"revision":revision,"path":"edited.mp4","start":2,"end":6,"width":64,"height":64,"audio_mode":"silent"});
    let output = c.tool("export_edited_footage", request.clone(), false);
    assert_eq!(output["frames"], 4);
    assert_eq!(output["verified_cfr"], true);
    assert_eq!(output["audio"], false);
    let result = decode_rgb(&root.0.join("edited.mp4"));
    let native = decode_rgb(&source);
    assert_eq!(result.len(), 4 * 64 * 64 * 3);
    assert_eq!(native.len(), 12 * 64 * 64 * 3);
    for i in 0..4 {
        let n = 9 - i;
        let o = i * 64 * 64 * 3 + 32 * 64 * 3 + 32 * 3;
        let s = n * 64 * 64 * 3 + 32 * 64 * 3 + 32 * 3;
        for k in 0..3 {
            assert!(
                (i16::from(result[o + k]) - i16::from(native[s + k])).abs() < 12,
                "edited frame {i}, source {n}: {:?} vs {:?}",
                &result[o..o + 3],
                &native[s..s + 3]
            );
        }
    }
    let before = std::fs::read(root.0.join("edited.mp4")).unwrap();
    c.tool("export_edited_footage", request, true);
    assert_eq!(before, std::fs::read(root.0.join("edited.mp4")).unwrap());
    let audio = c.tool(
        "analyse_media_pcm",
        json!({"path":"source.mp4","start_ms":0,"duration_ms":300}),
        false,
    );
    assert_eq!(audio["sample_rate"], 48000);
    assert!(audio["decoded_frames"].as_u64().unwrap() > 10000);
    for channel in audio["channels"].as_array().unwrap() {
        let peak = channel["peak_dbfs"].as_f64().unwrap();
        assert!(peak < -10. && peak > -35., "{channel}");
        assert_eq!(channel["sample_count_at_or_above_full_scale"], 0);
    }
    c.tool(
        "export_edited_footage",
        json!({"revision":revision,"path":"not-silent.mp4","start":0,"end":3,"audio_mode":"mix"}),
        true,
    );
    assert!(!root.0.join("not-silent.mp4").exists());
    std::os::unix::fs::symlink(&source, root.0.join("linked.mp4")).unwrap();
    c.tool(
        "analyse_media_pcm",
        json!({"path":"linked.mp4","start_ms":0,"duration_ms":100}),
        true,
    );
    fixture(&root.0.join("different-rate.mp4"), 25);
    let other = c.tool(
        "import_video",
        json!({"revision":revision,"path":"different-rate.mp4","name":"Wrong FPS"}),
        false,
    );
    let rev = other["revision"].as_u64().unwrap();
    let media = other["result"]["media"].as_u64().unwrap();
    let edited=c.tool("apply_edits",json!({"revision":rev,"edits":[{"command":"add_clip","track":track,"media":media,"start":12,"duration":6}]}),false);
    let rev = edited["revision"].as_u64().unwrap();
    c.tool("export_edited_footage",json!({"revision":rev,"path":"wrong-rate.mp4","start":12,"end":18,"width":64,"height":64,"audio_mode":"silent"}),true);
    assert!(!root.0.join("wrong-rate.mp4").exists());
    assert!(!std::fs::read_dir(&root.0).unwrap().any(|e| e
        .unwrap()
        .file_name()
        .to_string_lossy()
        .starts_with(".picasso-delivery-")));
}

fn pcm_fixture(path: &Path) {
    let frames = 48_000u32;
    let size = frames * 4;
    let mut wav = Vec::with_capacity(size as usize + 44);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(size + 36).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&48000u32.to_le_bytes());
    wav.extend_from_slice(&192000u32.to_le_bytes());
    wav.extend_from_slice(&4u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&size.to_le_bytes());
    for i in 0..frames {
        for hz in [440., 660.] {
            let x = (0.5 * 32767. * (std::f64::consts::TAU * hz * f64::from(i) / 48000.).sin())
                .round() as i16;
            wav.extend_from_slice(&x.to_le_bytes());
        }
    }
    std::fs::write(path, wav).unwrap();
}
fn audio_pcm(path: &Path) -> Vec<f32> {
    let out = Command::new("/usr/bin/ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(path)
        .args([
            "-map",
            "0:a:0",
            "-ac",
            "2",
            "-ar",
            "48000",
            "-c:a",
            "pcm_f32le",
            "-f",
            "f32le",
            "pipe:1",
        ])
        .output()
        .unwrap();
    assert!(out.status.success());
    out.stdout
        .chunks_exact(4)
        .map(|p| f32::from_le_bytes([p[0], p[1], p[2], p[3]]))
        .collect()
}
fn tone_power(data: &[f32], channel: usize, hz: f64) -> f64 {
    let (a, b) = data
        .chunks_exact(2)
        .enumerate()
        .fold((0., 0.), |(a, b), (i, s)| {
            let angle = std::f64::consts::TAU * hz * i as f64 / 48000.;
            (
                a + f64::from(s[channel]) * angle.cos(),
                b + f64::from(s[channel]) * angle.sin(),
            )
        });
    a * a + b * b
}
#[test]
#[ignore = "requires actual Linux sandbox, ffmpeg, ffprobe and prlimit"]
fn actual_mcp_pcm_mix_mux_rejects_embedded_and_delivers_verified_aac() {
    let root =
        Temp(std::env::temp_dir().join(format!("picasso-mcp-mux-test-{}", std::process::id())));
    std::fs::create_dir(&root.0).unwrap();
    fixture(&root.0.join("source.mp4"), 24);
    pcm_fixture(&root.0.join("approved.wav"));
    let mut c = Client::new(&root.0);
    c.request("initialize",json!({"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"mux test","version":"1"}}));
    let p = c.tool(
        "create_project",
        json!({"name":"Native PCM plus footage"}),
        false,
    );
    let rev = p["revision"].as_u64().unwrap();
    let vt = c.tool("list_tracks", json!({}), false)["items"][0]["id"]
        .as_u64()
        .unwrap();
    let imported = c.tool(
        "import_video",
        json!({"revision":rev,"path":"source.mp4","name":"Video with embedded tone"}),
        false,
    );
    let rev = imported["revision"].as_u64().unwrap();
    let media = imported["result"]["media"].as_u64().unwrap();
    let edited=c.tool("apply_edits",json!({"revision":rev,"edits":[{"command":"add_clip","track":vt,"media":media,"start":0,"duration":12}]}),false);
    let clip = edited["operations"][0]["clip"].as_u64().unwrap();
    let rev = edited["revision"].as_u64().unwrap();
    // Deliberately sounding embedded media cannot slip through as silence.
    let rejected=c.tool("export_edited_footage",json!({"revision":rev,"path":"unsupported.mp4","start":2,"end":6,"width":64,"height":64,"audio_mode":"scoped_pcm_mix"}),true);
    assert!(rejected.to_string().contains("WAV"), "{rejected}");
    assert!(!root.0.join("unsupported.mp4").exists());
    // Explicit embedded mode must use the actual first audio stream on the same
    // immutable picture snapshot; verify signal independently, not only metadata.
    let embedded=c.tool("export_edited_footage",json!({"revision":rev,"path":"embedded.mp4","start":2,"end":6,"width":64,"height":64,"audio_mode":"scoped_av_mix"}),false);
    assert_eq!(embedded["audio_verification"]["native_pcm_frames"],8000);
    let actual=audio_pcm(&root.0.join("embedded.mp4"));
    assert!((actual.len()/2).abs_diff(8000)<=1025);
    for ch in 0..2 {
      assert!(tone_power(&actual,ch,1000.)>100.*tone_power(&actual,ch,440.));
      assert!(tone_power(&actual,ch,1000.)>100.*tone_power(&actual,ch,660.));
    }
    let video=decode_rgb(&root.0.join("embedded.mp4"));
    let native=decode_rgb(&root.0.join("source.mp4"));
    for i in 0..4 {
        let a=i*64*64*3+32*64*3+32*3;
        let b=(i+2)*64*64*3+32*64*3+32*3;
        for k in 0..3 {assert!((i16::from(video[a+k])-i16::from(native[b+k])).abs()<12);}
    }

    let edited=c.tool("apply_edits",json!({"revision":rev,"edits":[{"command":"set_clip_sound","clip":clip,"sound":false},{"command":"add_track","kind":"audio"}]}),false);
    let at = edited["operations"][1]["track"].as_u64().unwrap();
    let rev = edited["revision"].as_u64().unwrap();
    let imported = c.tool(
        "import_pcm_wav",
        json!({"revision":rev,"path":"approved.wav","name":"Approved dual-channel test tone"}),
        false,
    );
    let rev = imported["revision"].as_u64().unwrap();
    let media = imported["result"]["media"].as_u64().unwrap();
    let edited=c.tool("apply_edits",json!({"revision":rev,"edits":[{"command":"add_clip","track":at,"media":media,"start":0,"duration":12},{"command":"set_track_mix","track":at,"gain_db":-6.0,"pan":0.25}]}),false);
    let rev = edited["revision"].as_u64().unwrap();
    let request = json!({"revision":rev,"path":"muxed.mp4","start":2,"end":6,"width":64,"height":64,"audio_mode":"scoped_pcm_mix"});
    let result = c.tool("export_edited_footage", request.clone(), false);
    assert_eq!(result["audio"], true);
    assert_eq!(result["verified_cfr"], true);
    assert_eq!(result["audio_verification"]["verified"], true);
    assert_eq!(result["audio_verification"]["native_pcm_frames"], 8000);
    let output = root.0.join("muxed.mp4");
    let actual = audio_pcm(&output);
    assert!((actual.len() / 2).abs_diff(8000) <= 1025);
    assert!(
        tone_power(&actual, 0, 440.) > 10. * tone_power(&actual, 0, 1000.),
        "approved left tone, not embedded video tone"
    );
    assert!(
        tone_power(&actual, 1, 660.) > 10. * tone_power(&actual, 1, 1000.),
        "approved right tone, not embedded video tone"
    );
    let video = decode_rgb(&output);
    let native = decode_rgb(&root.0.join("source.mp4"));
    assert_eq!(video.len(), 4 * 64 * 64 * 3);
    for i in 0..4 {
        let a = i * 64 * 64 * 3 + 32 * 64 * 3 + 32 * 3;
        let b = (i + 2) * 64 * 64 * 3 + 32 * 64 * 3 + 32 * 3;
        for k in 0..3 {
            assert!((i16::from(video[a + k]) - i16::from(native[b + k])).abs() < 12);
        }
    }
    let before = std::fs::read(&output).unwrap();
    c.tool("export_edited_footage", request, true);
    assert_eq!(std::fs::read(&output).unwrap(), before);
    assert!(!std::fs::read_dir(&root.0).unwrap().any(|e| e
        .unwrap()
        .file_name()
        .to_string_lossy()
        .starts_with(".picasso-delivery-")));
}
