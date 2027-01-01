#![allow(clippy::unwrap_used)] // Test-only assertions on wire and fixture results.
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

struct Client {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    next: u64,
}
impl Client {
    fn new(root: &std::path::Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_picasso-bridge"))
            .arg("mcp")
            .arg("--workspace")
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
    fn tool(&mut self, name: &str, args: Value, expect_error: bool) -> Value {
        let v = self.request("tools/call", json!({"name":name,"arguments":args}));
        assert_eq!(v["result"]["isError"], expect_error, "{v}");
        serde_json::from_str(v["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
    }
}
impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn stdio_mcp_real_project_transaction_and_scope() {
    let root = Temp(std::env::temp_dir().join(format!("picasso-mcp-{}", std::process::id())));
    std::fs::create_dir(&root.0).unwrap();
    let mut c = Client::new(&root.0);
    assert_eq!(c.request("tools/list", json!({}))["error"]["code"], -32002);
    let init=c.request("initialize",json!({"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"test","version":"1"}}));
    assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
    writeln!(
        c.input,
        "{}",
        json!({"jsonrpc":"2.0","method":"notifications/initialized"})
    )
    .unwrap();
    let tools = c.request("tools/list", json!({}));
    assert!(tools["result"]["tools"].as_array().unwrap().len() >= 14);
    let p = c.tool("create_project", json!({"name":"Local MCP edit"}), false);
    let rev = p["revision"].as_u64().unwrap();
    let tracks = c.tool("list_tracks", json!({}), false);
    let track = tracks["items"][0]["id"].as_u64().unwrap();
    let add = json!({"revision":rev,"edits":[{"command":"add_media","name":"Red slate","source":{"kind":"solid","rgb":[210,20,20]},"default_duration":48}]});
    let preview = c.tool("preview_edits", add.clone(), false);
    let media = preview["operations"][0]["media"].as_u64().unwrap();
    assert_eq!(c.tool("list_media", json!({}), false)["total"], 0);
    let applied = c.tool("apply_edits", add, false);
    let rev = applied["revision"].as_u64().unwrap();
    assert_eq!(applied["operations"][0]["media"], media);
    let bad = json!({"revision":rev,"edits":[{"command":"add_clip","track":track,"media":media,"start":0,"duration":48},{"command":"split","clip":999999,"at":5}]});
    c.tool("apply_edits", bad, true);
    assert_eq!(c.tool("list_clips", json!({}), false)["total"], 0);
    assert_eq!(c.tool("inspect_project", json!({}), false)["revision"], rev);
    let applied=c.tool("apply_edits",json!({"revision":rev,"edits":[{"command":"add_clip","track":track,"media":media,"start":0,"duration":48},{"command":"set_marker","frame":12,"name":"Cut here","color":2}]}),false);
    let clip = applied["operations"][0]["clip"].as_u64().unwrap();
    let rev = applied["revision"].as_u64().unwrap();
    c.tool(
        "apply_edits",
        json!({"revision":rev-1,"edits":[{"command":"delete","clip":clip}]}),
        true,
    );
    let applied = c.tool(
        "apply_edits",
        json!({"revision":rev,"edits":[{"command":"split","clip":clip,"at":12}]}),
        false,
    );
    let rev = applied["revision"].as_u64().unwrap();
    assert_eq!(c.tool("list_clips", json!({}), false)["total"], 2);
    let undo = c.tool("undo", json!({"revision":rev}), false);
    assert_eq!(c.tool("list_clips", json!({}), false)["total"], 1);
    let redo = c.tool("redo", json!({"revision":undo["revision"]}), false);
    assert_eq!(c.tool("list_clips", json!({}), false)["total"], 2);
    let rev = redo["revision"].as_u64().unwrap();
    // Standard MCP image content contains a genuinely rendered PNG of the edited timeline.
    let response = c.request(
        "tools/call",
        json!({"name":"preview_frame","arguments":{"revision":rev,"frame":0}}),
    );
    assert_eq!(response["result"]["isError"], false, "{response}");
    let image_content = &response["result"]["content"][1];
    assert_eq!(image_content["type"], "image");
    let png = picasso_core::base64::decode(image_content["data"].as_str().unwrap()).unwrap();
    let picture = image::load_from_memory(&png).unwrap().to_rgb8();
    let pixel = picture.get_pixel(picture.width() / 2, picture.height() / 2);
    assert!(
        pixel[0] > 180 && pixel[1] < 40 && pixel[2] < 40,
        "{pixel:?}"
    );
    let rendered = c.tool(
        "export_video",
        json!({"revision":rev,"path":"preview.mp4","start":0,"end":12,"width":160,"height":90}),
        false,
    );
    assert_eq!(rendered["frames"], 12);
    let movie = root.0.join("preview.mp4");
    let facts = picasso_media::MediaMetadata::probe_video(0, &movie).unwrap();
    assert_eq!((facts.width, facts.height), (Some(160), Some(90)));
    assert!(facts.duration_us.unwrap() > 400_000);
    let original_mp4 = std::fs::read(&movie).unwrap();
    c.tool(
        "export_video",
        json!({"revision":rev,"path":"preview.mp4","start":0,"end":12}),
        true,
    );
    assert_eq!(std::fs::read(&movie).unwrap(), original_mp4);
    c.tool(
        "save_project",
        json!({"revision":rev,"path":"../escape.picasso"}),
        true,
    );
    c.tool(
        "save_project",
        json!({"revision":rev,"path":"/tmp/escape.picasso"}),
        true,
    );
    c.tool("apply_edits",json!({"revision":rev,"edits":[{"command":"add_media","name":"Leak","source":{"kind":"video","path":"/etc/passwd"},"default_duration":10}]}),true);
    c.tool(
        "save_project",
        json!({"revision":rev,"path":"final.picasso"}),
        false,
    );
    let bytes = std::fs::read(root.0.join("final.picasso")).unwrap();
    let (text, _) = picasso_media::from_bytes(&bytes).unwrap();
    let native = picasso_core::Project::from_json(&text).unwrap();
    assert_eq!(native.duration(), 48);
    assert_eq!(native.tracks[0].clips.len(), 2);
    c.tool(
        "save_project",
        json!({"revision":rev,"path":"final.picasso"}),
        true,
    );
    c.tool(
        "export_timeline",
        json!({"revision":rev,"path":"timeline.otio","format":"otio"}),
        false,
    );
    assert!(root.0.join("timeline.otio").is_file());
    assert_eq!(std::fs::read(root.0.join("final.picasso")).unwrap(), bytes);
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(root.0.join("final.picasso"), root.0.join("linked.picasso"))
            .unwrap();
        c.tool("open_project", json!({"path":"linked.picasso"}), true);
    }
    c.tool("open_project", json!({"path":"final.picasso"}), false);
    assert_eq!(c.tool("list_clips", json!({}), false)["total"], 2);
    // Scoped stills are loaded through the native image decoder, never via an external path.
    let frame = picasso_render::Frame {
        width: 2,
        height: 2,
        rgba: [20, 200, 30, 255].repeat(4),
    };
    std::fs::write(
        root.0.join("still.png"),
        picasso_render::encode_png(&frame).unwrap(),
    )
    .unwrap();
    let rev = c.tool("inspect_project", json!({}), false)["revision"]
        .as_u64()
        .unwrap();
    let reg=c.tool("register_media",json!({"revision":rev,"path":"still.png","kind":"image","name":"Green still","duration_frames":12}),false);
    let rev = reg["revision"].as_u64().unwrap();
    let still = reg["result"]["media"].as_u64().unwrap();
    let placed=c.tool("apply_edits",json!({"revision":rev,"edits":[{"command":"overwrite_clip","track":track,"media":still,"start":0,"duration":12}]}),false);
    let rev = placed["revision"].as_u64().unwrap();
    let response = c.request(
        "tools/call",
        json!({"name":"preview_frame","arguments":{"revision":rev,"frame":0}}),
    );
    assert_eq!(response["result"]["isError"], false, "{response}");
    let png =
        picasso_core::base64::decode(response["result"]["content"][1]["data"].as_str().unwrap())
            .unwrap();
    let picture = image::load_from_memory(&png).unwrap().to_rgb8();
    let pixel = picture.get_pixel(picture.width() / 2, picture.height() / 2);
    assert!(
        pixel[1] > 170 && pixel[0] < 50 && pixel[2] < 50,
        "{pixel:?}"
    );
    // Registration of an ordinary video file is allowed, but arbitrary-container rendering is not.
    let reg=c.tool("register_media",json!({"revision":rev,"path":"preview.mp4","kind":"video","name":"Imported movie","duration_frames":12}),false);
    let rev = reg["revision"].as_u64().unwrap();
    c.tool("preview_frame", json!({"revision":rev,"frame":0}), true);
    // Professional native editing controls are not fake schema entries.
    let p = c.tool(
        "open_project",
        json!({"path":"final.picasso","discard_unsaved":true}),
        false,
    );
    let rev = p["revision"].as_u64().unwrap();
    let clip_list = c.tool("list_clips", json!({}), false);
    let right = clip_list["items"][1]["id"].as_u64().unwrap();
    let edit=c.tool("apply_edits",json!({"revision":rev,"edits":[
        {"command":"set_grade","clip":right,"grade":{"saturation":0.0}},
        {"command":"add_effect","clip":right,"kind":"Vignette"},
        {"command":"set_transition","clip":right,"transition":{"kind":"CrossDissolve","frames":4}},
        {"command":"set_clip_transform","clip":right,"transform":{"x":0.1,"y":0.0,"scale_x":1.0,"scale_y":1.0,"rotation":0.0,"crop_left":0.0,"crop_right":0.0,"crop_top":0.0,"crop_bottom":0.0}},
        {"command":"add_media","name":"Title","source":{"kind":"title","text":"Local title","bold":true,"size":80},"default_duration":12}
    ]}),false);
    let rev = edit["revision"].as_u64().unwrap();
    let title = edit["operations"][4]["media"].as_u64().unwrap();
    let added = c.tool(
        "apply_edits",
        json!({"revision":rev,"edits":[{"command":"add_track","kind":"video"}]}),
        false,
    );
    let rev = added["revision"].as_u64().unwrap();
    let overlay = added["operations"][0]["track"].as_u64().unwrap();
    let title_edit=c.tool("apply_edits",json!({"revision":rev,"edits":[{"command":"add_clip","track":overlay,"media":title,"start":0,"duration":12}]}),false);
    let rev = title_edit["revision"].as_u64().unwrap();
    c.tool(
        "save_project",
        json!({"revision":rev,"path":"creative.picasso"}),
        false,
    );
    let (text, _) =
        picasso_media::from_bytes(&std::fs::read(root.0.join("creative.picasso")).unwrap())
            .unwrap();
    let project = picasso_core::Project::from_json(&text).unwrap();
    let c = project.clip(picasso_core::ClipId(right)).unwrap().1;
    assert_eq!(c.grade.saturation, 0.0);
    assert_eq!(c.effects.len(), 1);
    assert_eq!(c.transition.unwrap().frames, 4);
    assert_eq!(c.transform.x, 0.1);
    assert!(matches!(
        project.media(picasso_core::MediaId(title)).unwrap().source,
        picasso_core::MediaSource::Title(_)
    ));
}

/// Optional real sandbox test: the host must support a working unprivileged bubblewrap namespace
/// and system FFmpeg/prlimit. CI without them should not silently switch to an unsafe decoder.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires Linux bubblewrap, ffmpeg, ffprobe and prlimit"]
fn mcp_isolated_video_inspect_and_preview() {
    let root = Temp(std::env::temp_dir().join(format!("picasso-mcp-video-{}", std::process::id())));
    std::fs::create_dir(&root.0).unwrap();
    let mut c = Client::new(&root.0);
    c.request("initialize",json!({"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"test","version":"1"}}));
    let advertised = c.request("tools/list", json!({}));
    assert!(advertised["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .any(|v| v["name"] == "inspect_video"));
    let p = c.tool(
        "create_project",
        json!({"name":"Video sandbox test"}),
        false,
    );
    let rev = p["revision"].as_u64().unwrap();
    let track = c.tool("list_tracks", json!({}), false)["items"][0]["id"]
        .as_u64()
        .unwrap();
    let applied=c.tool("apply_edits",json!({"revision":rev,"edits":[{"command":"add_media","name":"Blue","source":{"kind":"solid","rgb":[20,35,220]},"default_duration":12}]}),false);
    let rev = applied["revision"].as_u64().unwrap();
    let media = applied["operations"][0]["media"].as_u64().unwrap();
    let applied=c.tool("apply_edits",json!({"revision":rev,"edits":[{"command":"add_clip","track":track,"media":media,"start":0,"duration":12}]}),false);
    let rev = applied["revision"].as_u64().unwrap();
    c.tool(
        "export_video",
        json!({"revision":rev,"path":"local.mp4","start":0,"end":12,"width":160,"height":90}),
        false,
    );
    let data = c.tool("inspect_video", json!({"path":"local.mp4"}), false);
    assert_eq!(data["isolated"], true);
    let stream = &data["metadata"]["streams"][0];
    assert_eq!(stream["codec_name"], "h264");
    assert_eq!(stream["width"], 160);
    assert_eq!(stream["height"], 90);
    let imported = c.tool(
        "import_video",
        json!({"revision":rev,"path":"local.mp4","name":"Real video"}),
        false,
    );
    assert_eq!(imported["media_verified"], true);
    assert_eq!(imported["duration_frames"], 12);
    let rev = imported["revision"].as_u64().unwrap();
    let imported_id = imported["result"]["media"].as_u64().unwrap();
    assert_eq!(
        c.tool("list_media", json!({}), false)["items"][1]["facts"]["width"],
        160
    );
    let edited = c.tool(
        "apply_edits",
        json!({"revision":rev,"edits":[{"command":"new_timeline","name":"Footage edit"}]}),
        false,
    );
    let rev = edited["revision"].as_u64().unwrap();
    let timelines = c.tool("list_timelines", json!({}), false);
    assert_eq!(timelines["total"], 2);
    let track = c.tool("list_tracks", json!({}), false)["items"][0]["id"]
        .as_u64()
        .unwrap();
    let edited=c.tool("apply_edits",json!({"revision":rev,"edits":[{"command":"add_clip","track":track,"media":imported_id,"start":0,"duration":12},{"command":"set_track_mix","track":track,"gain_db":-6.0,"pan":0.25}]}),false);
    let rev = edited["revision"].as_u64().unwrap();
    let review = c.request(
        "tools/call",
        json!({"name":"preview_timeline_video","arguments":{"revision":rev,"frame":0}}),
    );
    assert_eq!(review["result"]["isError"], false, "{review}");
    let status: Value =
        serde_json::from_str(review["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(status["preview_only"], true);
    let png =
        picasso_core::base64::decode(review["result"]["content"][1]["data"].as_str().unwrap())
            .unwrap();
    let image = image::load_from_memory(&png).unwrap().to_rgb8();
    let px = image.get_pixel(image.width() / 2, image.height() / 2);
    assert!(px[2] > 180 && px[0] < 50 && px[1] < 70, "{px:?}");
    let clip = edited["operations"][0]["clip"].as_u64().unwrap();
    let edited=c.tool("apply_edits",json!({"revision":rev,"edits":[{"command":"add_serial_node","clip":clip,"after":0},{"command":"set_grade_key","clip":clip,"node":1,"param":"saturation","at":3,"value":1.0,"curve":"smooth"},{"command":"set_reverse","clip":clip,"reverse":true}]}),false);
    let rev = edited["revision"].as_u64().unwrap();
    let clip_view = c.tool("inspect_clip", json!({"clip":clip}), false);
    assert_eq!(clip_view["node_count"], 2);
    assert_eq!(
        clip_view["nodes"][1]["animated_parameters"][0]["param"],
        "saturation"
    );
    assert_eq!(clip_view["nodes"][1]["animated_parameters"][0]["keys"], 1);
    assert_eq!(clip_view["reverse"], true);
    c.tool(
        "save_project",
        json!({"revision":rev,"path":"footage.picasso"}),
        false,
    );
    let (text, metadata) =
        picasso_media::from_bytes(&std::fs::read(root.0.join("footage.picasso")).unwrap()).unwrap();
    let project = picasso_core::Project::from_json(&text).unwrap();
    assert_eq!(project.timeline_name, "Footage edit");
    assert_eq!(project.tracks[0].gain_db, -6.0);
    assert!(project.tracks[0].clips[0].reverse);
    assert_eq!(metadata.len(), 1);
    assert_eq!(metadata[0].width, Some(160));
    c.tool(
        "import_video",
        json!({"revision":rev,"path":"missing.mp4","name":"Missing"}),
        true,
    );
    assert_eq!(c.tool("inspect_project", json!({}), false)["revision"], rev);
    let response = c.request(
        "tools/call",
        json!({"name":"preview_video_frame","arguments":{"path":"local.mp4","time_ms":100}}),
    );
    assert_eq!(response["result"]["isError"], false, "{response}");
    let image_content = &response["result"]["content"][1];
    let png = picasso_core::base64::decode(image_content["data"].as_str().unwrap()).unwrap();
    let picture = image::load_from_memory(&png).unwrap().to_rgb8();
    let pixel = picture.get_pixel(picture.width() / 2, picture.height() / 2);
    assert!(
        pixel[2] > 180 && pixel[0] < 50 && pixel[1] < 70,
        "{pixel:?}"
    );
    c.tool("inspect_video", json!({"path":"../local.mp4"}), true);
    c.tool(
        "inspect_video",
        json!({"path":root.0.join("local.mp4")}),
        true,
    );
    c.tool(
        "preview_video_frame",
        json!({"path":"local.mp4","time_ms":9_000_000}),
        true,
    );
    std::os::unix::fs::symlink(root.0.join("local.mp4"), root.0.join("link.mp4")).unwrap();
    c.tool("inspect_video", json!({"path":"link.mp4"}), true);
    std::fs::write(
        root.0.join("fake.mp4"),
        b"http://127.0.0.1:8080/stream.m3u8\n",
    )
    .unwrap();
    c.tool("inspect_video", json!({"path":"fake.mp4"}), true);
}

#[test]
fn workspace_discovery_actual_stills_review_and_domain_workflow() {
    let root =
        Temp(std::env::temp_dir().join(format!("picasso-mcp-domain-{}", std::process::id())));
    std::fs::create_dir(&root.0).unwrap();
    let asset = root.0.join("source.png");
    image::RgbImage::from_pixel(8, 4, image::Rgb([230, 20, 20]))
        .save(&asset)
        .unwrap();
    std::fs::write(root.0.join("secret.env"), b"not for media discovery").unwrap();
    std::fs::write(root.0.join(".hidden.png"), b"not for media discovery").unwrap();
    std::fs::create_dir(root.0.join("clips")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&asset, root.0.join("alias.png")).unwrap();
    let mut c = Client::new(&root.0);
    c.request("initialize",json!({"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"domain-test","version":"1"}}));
    let listed = c.request("tools/list", json!({}));
    let tools = listed["result"]["tools"].as_array().unwrap();
    let names: std::collections::BTreeSet<_> =
        tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(names.len(), tools.len(), "duplicate MCP tool names");
    assert!(names.len() >= 40, "{} names", names.len());
    assert!(
        serde_json::to_vec(&listed).unwrap().len() < 512 * 1024,
        "tool schema listing exceeds request budget"
    );
    let list = c.tool("list_workspace_media", json!({}), false);
    assert_eq!(list["total"], 2);
    assert!(list["items"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["path"] == "source.png"));
    assert!(list["items"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["path"] == "clips"));
    c.tool("list_workspace_media", json!({"folder":"../"}), true);
    let p = c.tool("create_project", json!({"name":"MCP domain test"}), false);
    let rev = p["revision"].as_u64().unwrap();
    let commands = c.tool(
        "list_edit_commands",
        json!({"category":"project_media","search":"set_format"}),
        false,
    );
    assert_eq!(commands["total"], 1);
    let setup = json!({"revision":rev,"dry_run":true,"edits":[{"command":"set_format","width":640,"height":360,"fps":{"num":24,"den":1}},{"command":"add_media","name":"Blue generated card","source":{"kind":"solid","rgb":[20,25,230]},"default_duration":6}]});
    let planned = c.tool("edit_project_media", setup.clone(), false);
    assert_eq!(planned["preview"], true);
    assert_eq!(c.tool("list_media", json!({}), false)["total"], 0);
    let mut apply = setup;
    apply["dry_run"] = json!(false);
    let edited = c.tool("edit_project_media", apply, false);
    let rev = edited["revision"].as_u64().unwrap();
    let blue = edited["operations"][1]["media"].as_u64().unwrap();
    let still = c.tool(
        "import_still",
        json!({"revision":rev,"path":"source.png","name":"Actual red image","duration_frames":6}),
        false,
    );
    assert_eq!(still["decoded_verified"], true);
    assert_eq!(still["width"], 8);
    assert_eq!(still["height"], 4);
    let rev = still["revision"].as_u64().unwrap();
    let red = still["result"]["media"].as_u64().unwrap();
    let m = c.tool("inspect_media", json!({"media":red}), false);
    assert_eq!(m["media"]["file_status"], "scoped_file_present");
    assert_eq!(m["media"]["facts"]["width"], 8);
    let check = c.tool("check_project_media", json!({}), false);
    assert_eq!(check["generated_or_compound"], 1);
    assert_eq!(check["scoped_present"], 1);
    assert_eq!(check["revision"], rev);
    let track = c.tool("list_tracks", json!({}), false)["items"][0]["id"]
        .as_u64()
        .unwrap();
    let edited=c.tool("edit_timeline",json!({"revision":rev,"dry_run":false,"edits":[{"command":"add_clip","track":track,"media":red,"start":0,"duration":6},{"command":"add_clip","track":track,"media":blue,"start":6,"duration":6}]}),false);
    let rev = edited["revision"].as_u64().unwrap();
    let red_clip = edited["operations"][0]["clip"].as_u64().unwrap();
    let result = c.request(
        "tools/call",
        json!({"name":"review_contact_sheet","arguments":{"revision":rev,"frames":[0,6]}}),
    );
    assert_eq!(result["result"]["isError"], false, "{result}");
    let bmp =
        picasso_core::base64::decode(result["result"]["content"][1]["data"].as_str().unwrap())
            .unwrap();
    let bmp = image::load_from_memory(&bmp).unwrap().to_rgb8();
    let left = bmp.get_pixel(bmp.width() / 4, bmp.height() / 2);
    let right = bmp.get_pixel(bmp.width() * 3 / 4, bmp.height() / 2);
    assert!(left[0] > 210 && left[2] < 40, "{left:?}");
    assert!(right[2] > 210 && right[0] < 40, "{right:?}");
    c.tool(
        "export_frame_png",
        json!({"revision":rev,"frame":6,"path":"frame.png"}),
        false,
    );
    let image = image::open(root.0.join("frame.png")).unwrap().to_rgb8();
    assert_eq!(image.dimensions(), (640, 360));
    assert_eq!(image.get_pixel(320, 180).0, [20, 25, 230]);
    let original = std::fs::read(root.0.join("frame.png")).unwrap();
    c.tool(
        "export_frame_png",
        json!({"revision":rev,"frame":0,"path":"frame.png"}),
        true,
    );
    assert_eq!(std::fs::read(root.0.join("frame.png")).unwrap(), original);
    c.tool("edit_color",json!({"revision":rev,"dry_run":false,"edits":[{"command":"split","clip":red_clip,"at":3}]}),true);
    c.tool(
        "edit_timeline",
        json!({"revision":rev,"edits":[{"command":"split","clip":red_clip,"at":3}]}),
        true,
    );
    c.tool("apply_edits",json!({"revision":rev,"edits":[{"command":"set_format","width":640,"height":360,"fps":{"num":24,"den":1,"injected":true}}]}),true);
    assert_eq!(c.tool("inspect_project", json!({}), false)["revision"], rev);
    c.tool(
        "save_project",
        json!({"revision":rev,"path":"base.picasso"}),
        false,
    );
    let request=c.tool("export_edit_request",json!({"revision":rev,"path":"split.picasso-edit.json","edits":[{"command":"split","clip":red_clip,"at":3}]}),false);
    assert_eq!(request["applied"], false);
    assert_eq!(request["command_count"], 1);
    assert_eq!(c.tool("list_clips", json!({}), false)["total"], 2);
    let envelope = picasso_core::edit_handoff::parse(
        &std::fs::read(root.0.join("split.picasso-edit.json")).unwrap(),
    )
    .unwrap();
    let (text, _) =
        picasso_media::from_bytes(&std::fs::read(root.0.join("base.picasso")).unwrap()).unwrap();
    let project = picasso_core::Project::from_json(&text).unwrap();
    let _ = picasso_core::edit_handoff::review(&project, &envelope).unwrap();
}

#[test]
fn actual_pcm_caption_generator_and_keyframe_workflow() {
    let root =
        Temp(std::env::temp_dir().join(format!("picasso-mcp-captions-{}", std::process::id())));
    std::fs::create_dir(&root.0).unwrap();
    // Original local test tone (no music); strict PCM16 stereo, exactly two seconds.
    let samples = 96_000u32;
    let bytes = samples * 4;
    let mut wav = Vec::new();
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(bytes + 36).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&48000u32.to_le_bytes());
    wav.extend_from_slice(&192000u32.to_le_bytes());
    wav.extend_from_slice(&4u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&bytes.to_le_bytes());
    for i in 0..samples {
        let v =
            (8192.0 * (i as f64 * std::f64::consts::TAU * 440.0 / 48000.0).sin()).round() as i16;
        wav.extend_from_slice(&v.to_le_bytes());
        wav.extend_from_slice(&v.to_le_bytes());
    }
    std::fs::write(root.0.join("tone.wav"), wav).unwrap();
    std::fs::write(root.0.join("captions.srt"),"1\n00:00:00,042 --> 00:00:00,500\nOlá, mundo!\n\n2\n00:00:00,750 --> 00:00:01,500\nUma segunda legenda.\n\n").unwrap();
    let mut c = Client::new(&root.0);
    c.request("initialize",json!({"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"caption-audio","version":"1"}}));
    let p = c.tool(
        "create_project",
        json!({"name":"Actual audio captions"}),
        false,
    );
    let rev = p["revision"].as_u64().unwrap();
    let audio = c.tool(
        "import_pcm_wav",
        json!({"revision":rev,"path":"tone.wav","name":"Original test tone"}),
        false,
    );
    assert_eq!(audio["samples_per_channel"], 96000);
    assert_eq!(audio["bits"], 16);
    assert_eq!(audio["duration_frames"], 48);
    let rev = audio["revision"].as_u64().unwrap();
    let media = audio["result"]["media"].as_u64().unwrap();
    let tracks = c.tool("list_tracks", json!({}), false);
    let track = tracks["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["kind"] == "audio")
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    let placed=c.tool("apply_edits",json!({"revision":rev,"edits":[{"command":"add_clip","track":track,"media":media,"start":0,"duration":48}]}),false);
    let rev = placed["revision"].as_u64().unwrap();
    let analysis = c.tool(
        "analyse_timeline_mix",
        json!({"revision":rev,"start":0,"end":24}),
        false,
    );
    let peak = analysis["measurement"]["sample_peak_linear"][0]
        .as_f64()
        .unwrap();
    assert!((peak - 0.25).abs() < 0.003, "{analysis}");
    let wav = c.tool(
        "export_timeline_wav",
        json!({"revision":rev,"start":0,"end":24,"path":"mixed.wav"}),
        false,
    );
    assert_eq!(wav["samples_per_channel"], 48000);
    let rendered = std::fs::read(root.0.join("mixed.wav")).unwrap();
    assert_eq!(&rendered[0..4], b"RIFF");
    assert_eq!(rendered.len(), 44 + 48000 * 6);
    assert_eq!(u16::from_le_bytes([rendered[34], rendered[35]]), 24);
    c.tool(
        "export_timeline_wav",
        json!({"revision":rev,"start":0,"end":24,"path":"mixed.wav"}),
        true,
    );
    let preview = c.tool(
        "import_caption_file",
        json!({"revision":rev,"dry_run":true,"path":"captions.srt"}),
        false,
    );
    assert_eq!(preview["caption_count"], 2);
    assert_eq!(preview["cues"][0]["start"], 1);
    assert_eq!(c.tool("list_clips", json!({}), false)["total"], 1);
    let applied = c.tool(
        "import_caption_file",
        json!({"revision":rev,"dry_run":false,"path":"captions.srt"}),
        false,
    );
    let rev = applied["revision"].as_u64().unwrap();
    let caption_track = applied["track"].as_u64().unwrap();
    let gaps = c.tool("list_timeline_gaps", json!({"track":caption_track}), false);
    assert!(gaps["items"]
        .as_array()
        .unwrap()
        .iter()
        .any(|g| g["start"] == 12 && g["end"] == 18));
    c.tool(
        "export_caption_file",
        json!({"revision":rev,"track":caption_track,"path":"captions-out.vtt"}),
        false,
    );
    let out = std::fs::read_to_string(root.0.join("captions-out.vtt")).unwrap();
    assert!(out.starts_with("WEBVTT"));
    assert!(out.contains("Olá, mundo!"));
    let repeat = c.tool(
        "import_caption_file",
        json!({"revision":rev,"dry_run":true,"path":"captions-out.vtt"}),
        false,
    );
    assert_eq!(repeat["cues"][0]["start"], 1);
    assert_eq!(repeat["cues"][1]["start"], 18);
    c.tool("create_caption_track",json!({"revision":rev,"dry_run":false,"cues":[{"start":0,"end":8,"text":"First"},{"start":7,"end":12,"text":"Overlapping"}]}),true);
    let list = c.tool("list_generators", json!({}), false);
    let g = list["generators"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["kind"] == "vertical_gradient")
        .unwrap();
    let palette = g["default_colors"].clone();
    assert!(list["generators"].as_array().unwrap().len() >= 20);
    let edited=c.tool("edit_project_media",json!({"revision":rev,"dry_run":false,"edits":[{"command":"add_media","name":"Native gradient","source":{"kind":"generator","pattern":"vertical_gradient","colors":palette},"default_duration":24}]}),false);
    let rev = edited["revision"].as_u64().unwrap();
    let generated = edited["operations"][0]["media"].as_u64().unwrap();
    let t = c.tool("list_tracks", json!({}), false)["items"][0]["id"]
        .as_u64()
        .unwrap();
    let placed=c.tool("apply_edits",json!({"revision":rev,"edits":[{"command":"add_clip","track":t,"media":generated,"start":0,"duration":24}]}),false);
    let rev = placed["revision"].as_u64().unwrap();
    let clip = placed["operations"][0]["clip"].as_u64().unwrap();
    let edited=c.tool("edit_color",json!({"revision":rev,"dry_run":false,"edits":[{"command":"set_grade_key","clip":clip,"node":0,"param":"saturation","at":0,"value":1.0,"curve":"linear"},{"command":"set_grade_key","clip":clip,"node":0,"param":"saturation","at":12,"value":0.0,"curve":"smooth"}]}),false);
    let rev = edited["revision"].as_u64().unwrap();
    let node = c.tool("inspect_color_node", json!({"clip":clip,"node":0}), false);
    assert_eq!(node["details"]["replacement_complete"], false);
    let keys = c.tool("inspect_keyframes", json!({"clip":clip,"node":0}), false);
    assert_eq!(keys["total"], 2);
    assert_eq!(keys["items"][1]["key"]["at"], 12);
    assert_eq!(keys["revision"], rev);
}

#[test]
fn actual_mcp_marked_range_and_ripple_overwrite_are_atomic() {
    let root=Temp(std::env::temp_dir().join(format!("picasso-mcp-range-{}",std::process::id())));
    std::fs::create_dir(&root.0).unwrap();
    let mut c=Client::new(&root.0);
    c.request("initialize",json!({"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"range-test","version":"1"}}));
    writeln!(c.input,"{}",json!({"jsonrpc":"2.0","method":"notifications/initialized"})).unwrap();
    let rev=c.tool("create_project",json!({"name":"Native source range"}),false)["revision"].clone();
    let track=c.tool("list_tracks",json!({}),false)["items"][0]["id"].clone();
    let made=c.tool("apply_edits",json!({"revision":rev,"edits":[
        {"command":"add_media","name":"Red","source":{"kind":"solid","rgb":[220,0,0]},"default_duration":30},
        {"command":"add_media","name":"Blue","source":{"kind":"solid","rgb":[0,0,220]},"default_duration":30}]}),false);
    let red=made["operations"][0]["media"].clone(); let blue=made["operations"][1]["media"].clone();
    let placed=c.tool("edit_timeline",json!({"revision":made["revision"],"dry_run":false,"edits":[
        {"command":"place_source_range","track":track,"media":red,"start":0,"source_in":3,"duration":5},
        {"command":"place_source_range","track":track,"media":red,"start":5,"source_in":1,"duration":5}]}),false);
    let first=placed["operations"][0]["clip"].clone();
    let before=c.tool("list_clips",json!({}),false);
    assert_eq!(before["items"][0]["source_in"],3);
    let request=json!({"revision":placed["revision"],"dry_run":true,"edits":[{"command":"ripple_overwrite","clip":first,"media":blue,"source_in":2,"duration":8}]});
    c.tool("edit_timeline",request.clone(),false);
    assert_eq!(c.tool("list_clips",json!({}),false),before);
    let mut applied=request; applied["dry_run"]=json!(false);
    let changed=c.tool("edit_timeline",applied,false);
    let after=c.tool("list_clips",json!({}),false);
    assert_eq!(after["items"][0]["media"],blue);assert_eq!(after["items"][0]["source_in"],2);assert_eq!(after["items"][1]["start"],8);
    let undone=c.tool("undo",json!({"revision":changed["revision"]}),false);
    assert_eq!(c.tool("list_clips",json!({}),false)["items"],before["items"]);
    c.tool("save_project",json!({"revision":undone["revision"],"path":"base.picasso"}),false);
    c.tool("export_edit_request",json!({"revision":undone["revision"],"path":"range.picasso-edit.json","edits":[{"command":"ripple_overwrite","clip":first,"media":blue,"source_in":2,"duration":8}]}),false);
    assert!(root.0.join("range.picasso-edit.json").is_file());
}

#[test]
fn actual_mcp_native_hdr_metadata_edit_is_reviewable_and_sdr_render_refuses() {
    let root=Temp(std::env::temp_dir().join(format!("picasso-mcp-hdr-{}",std::process::id())));
    std::fs::create_dir(&root.0).unwrap();
    let mut c=Client::new(&root.0);
    c.request("initialize",json!({"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"hdr-edit-test","version":"1"}}));
    writeln!(c.input,"{}",json!({"jsonrpc":"2.0","method":"notifications/initialized"})).unwrap();
    let rev=c.tool("create_project",json!({"name":"Native HDR metadata transaction"}),false)["revision"].clone();
    let track=c.tool("list_tracks",json!({}),false)["items"][0]["id"].clone();
    let made=c.tool("apply_edits",json!({"revision":rev,"edits":[{"command":"add_media","name":"Synthetic slate","source":{"kind":"solid","rgb":[120,40,20]},"default_duration":6}]}),false);
    let media=made["operations"][0]["media"].clone();
    let generated=c.tool("apply_edits",json!({"revision":made["revision"],"edits":[{"command":"add_clip","track":track,"media":media,"start":0,"duration":6}]}),false);
    let generated_clip=generated["operations"][0]["clip"].clone();
    // Real valid movie for testing metadata operations only. Independent native tagged PQ/HLG
    // render fixtures validate actual grade pixels; this SDR movie must not be relabeled HDR.
    c.tool("export_video",json!({"revision":generated["revision"],"path":"source.mp4","start":0,"end":6,"width":64,"height":64}),false);
    let original=std::fs::read(root.0.join("source.mp4")).unwrap();
    let created=c.tool("register_media",json!({"revision":generated["revision"],"path":"source.mp4","kind":"video","name":"Original video","duration_frames":6}),false);
    let video=created["result"]["media"].clone();
    let added=c.tool("apply_edits",json!({"revision":created["revision"],"edits":[{"command":"add_clip","track":track,"media":video,"start":6,"duration":6}]}),false);
    let clip=added["operations"][0]["clip"].clone();
    let grade=json!({"exposure":125,"balance":[-10,20,30],"saturation":85});
    c.tool("apply_edits",json!({"revision":added["revision"],"edits":[{"command":"set_hdr_grade","clip":generated_clip,"grade":grade}]}),true);
    c.tool("save_project",json!({"revision":added["revision"],"path":"base.picasso"}),false);
    let request=json!({"command":"set_hdr_grade","clip":clip,"grade":grade});
    c.tool("export_edit_request",json!({"revision":added["revision"],"path":"hdr.picasso-edit.json","edits":[request]}),false);
    let edited=c.tool("edit_color",json!({"revision":added["revision"],"dry_run":false,"edits":[request]}),false);
    assert_eq!(c.tool("inspect_clip",json!({"clip":clip}),false)["native_hdr_grade"],grade);
    let rejected=c.tool("preview_frame",json!({"revision":edited["revision"],"frame":6}),true);
    assert!(rejected["error"].as_str().unwrap().contains("native HDR"),"{rejected}");
    c.tool("apply_edits",json!({"revision":edited["revision"],"edits":[{"command":"set_hdr_grade","clip":clip,"grade":{"exposure":401,"balance":[0,0,0],"saturation":100}}]}),true);
    assert_eq!(c.tool("inspect_project",json!({}),false)["revision"],edited["revision"]);
    c.tool("undo",json!({"revision":edited["revision"]}),false);
    assert_eq!(c.tool("inspect_clip",json!({"clip":clip}),false)["native_hdr_grade"],json!({"exposure":0,"balance":[0,0,0],"saturation":100}));
    assert_eq!(std::fs::read(root.0.join("source.mp4")).unwrap(),original);
}
