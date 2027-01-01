//! The real stdio endpoint advertises, validates and applies native Color/Spectra transactions.
#![allow(clippy::unwrap_used)]
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Write},
    path::PathBuf,
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
};
struct Client {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    next: u64,
}
impl Client {
    fn new(root: &std::path::Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_picasso-bridge"))
            .args(["mcp", "--workspace"])
            .arg(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let input = child.stdin.take().unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        let mut c = Self {
            child,
            input,
            output,
            next: 1,
        };
        let init=c.request("initialize",json!({"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"color-test","version":"1"}}));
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
        let r: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(r["id"], id);
        r
    }
    fn tool(&mut self, name: &str, a: Value, error: bool) -> Value {
        let r = self.request("tools/call", json!({"name":name,"arguments":a}));
        assert_eq!(r["result"]["isError"], error, "{r}");
        serde_json::from_str(r["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
    }
    fn pixel(&mut self, rev: u64, x: f32) -> [u8; 3] {
        let r = self.request(
            "tools/call",
            json!({"name":"preview_frame","arguments":{"revision":rev,"frame":0}}),
        );
        assert_eq!(r["result"]["isError"], false, "{r}");
        let data = r["result"]["content"][1]["data"].as_str().unwrap();
        let bytes = picasso_core::base64::decode(data).unwrap();
        let img = image::load_from_memory(&bytes).unwrap().to_rgb8();
        img.get_pixel((img.width() as f32 * x) as u32, img.height() / 2)
            .0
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
fn stdio_native_grade_window_and_effect_graph_are_real_and_transactional() {
    let root =
        Temp(std::env::temp_dir().join(format!("picasso-mcp-color-wire-{}", std::process::id())));
    std::fs::create_dir(&root.0).unwrap();
    let mut c = Client::new(&root.0);
    let schema = c.tool(
        "list_edit_commands",
        json!({"category":"color","search":"set_grade"}),
        false,
    );
    let items = schema["items"].as_array().unwrap();
    let spec = items.iter().find(|r| r["command"] == "set_grade").unwrap();
    assert_eq!(
        spec["schema"]["properties"]["grade"]["properties"]["windows"]["maxItems"],
        8
    );
    let catalog = c.tool(
        "list_video_effects",
        json!({"search":"Invert","limit":5}),
        false,
    );
    assert!(catalog["items"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["kind"] == "Invert"));
    let p = c.tool("create_project", json!({"name":"Native MCP color"}), false);
    let mut rev = p["revision"].as_u64().unwrap();
    let track = c.tool("list_tracks", json!({}), false)["items"][0]["id"]
        .as_u64()
        .unwrap();
    let add=c.tool("apply_edits",json!({"revision":rev,"edits":[{"command":"add_media","name":"Grey","source":{"kind":"solid","rgb":[90,100,110]},"default_duration":24}]}),false);
    rev = add["revision"].as_u64().unwrap();
    let media = add["operations"][0]["media"].as_u64().unwrap();
    let place=c.tool("apply_edits",json!({"revision":rev,"edits":[{"command":"add_clip","track":track,"media":media,"start":0,"duration":24}]}),false);
    rev = place["revision"].as_u64().unwrap();
    let clip = place["operations"][0]["clip"].as_u64().unwrap();
    let base = c.pixel(rev, 0.25);
    assert_eq!(base, [90, 100, 110]);
    let grade = json!({"command":"set_grade","clip":clip,"node":0,"grade":{"label":"Scoped MCP look","offset":[0.25,0,0],"windows":[{"shape":"Linear","center":[0.25,0.5],"size":[0.4,1],"softness":0}]}});
    let dry = c.tool(
        "edit_color",
        json!({"revision":rev,"dry_run":true,"edits":[grade.clone()]}),
        false,
    );
    assert_eq!(dry["revision"], rev);
    assert_eq!(c.pixel(rev, 0.25), base);
    let applied = c.tool(
        "edit_color",
        json!({"revision":rev,"dry_run":false,"edits":[grade.clone()]}),
        false,
    );
    rev = applied["revision"].as_u64().unwrap();
    assert!(c.pixel(rev, 0.25)[0] > base[0] + 20);
    assert_eq!(c.pixel(rev, 0.85), base);
    c.tool("edit_color",json!({"revision":rev,"dry_run":false,"edits":[{"command":"reset_nodes","clip":clip},{"command":"set_grade","clip":clip,"grade":{"windows":[{"shape":"Raster","raster":[15]}]}}]}),true);
    assert_eq!(c.tool("inspect_project", json!({}), false)["revision"], rev);
    assert!(c.pixel(rev, 0.25)[0] > base[0] + 20);
    let graph=c.tool("edit_color",json!({"revision":rev,"dry_run":false,"edits":[{"command":"reset_nodes","clip":clip},{"command":"add_effect","clip":clip,"kind":"Invert"},{"command":"add_effect","clip":clip,"kind":"Invert"},{"command":"set_spectra_branch","clip":clip,"branch":{"start":0,"split":1,"end":2,"mode":"crossfade","mix":50}}]}),false);
    rev = graph["revision"].as_u64().unwrap();
    assert_eq!(c.pixel(rev, 0.25), [165, 155, 145]);
    c.tool(
        "save_project",
        json!({"revision":rev,"path":"native-color.picasso"}),
        false,
    );
    let (text, _) =
        picasso_media::from_bytes(&std::fs::read(root.0.join("native-color.picasso")).unwrap())
            .unwrap();
    let project = picasso_core::Project::from_json(&text).unwrap();
    let (_track, clip) = project.clip(picasso_core::ClipId(clip)).unwrap();
    assert_eq!(clip.effects.len(), 2);
    assert!(clip.spectra_branch.is_some());
}
