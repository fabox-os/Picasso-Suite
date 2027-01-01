#![cfg(target_os = "linux")]
use picasso_ofx::cpu::{EffectContext, EffectDescription, FrameRequest, ParameterKind, PixelDepth};
use std::{
    path::PathBuf,
    process::{Command, Output},
    sync::atomic::{AtomicU64, Ordering},
};

struct Fixture {
    root: PathBuf,
    binary: PathBuf,
}
impl Fixture {
    fn new() -> Result<Self, Box<dyn std::error::Error>> {
        Self::compile(false)
    }
    fn compile(temporal: bool) -> Result<Self, Box<dyn std::error::Error>> {
        Self::compile_aux(temporal, None)
    }
    fn compile_aux(temporal: bool, aux: Option<bool>) -> Result<Self, Box<dyn std::error::Error>> {
        Self::compile_all(temporal,aux,false)
    }
    fn compile_all(temporal: bool, aux: Option<bool>, aux_far:bool) -> Result<Self, Box<dyn std::error::Error>> {
        Self::compile_flags(temporal,aux,aux_far,&[])
    }
    fn compile_flags(temporal: bool, aux: Option<bool>, aux_far:bool, flags:&[&str]) -> Result<Self, Box<dyn std::error::Error>> {
        static SERIAL: AtomicU64 = AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "picasso-ofx-cpu-test-{}-{}",
            std::process::id(),
            SERIAL.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&root)?;
        let binary = root.join("Reference.ofx");
        let fixture = Self { root, binary };
        let package = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let mut compiler = Command::new("gcc");
        compiler.args(flags);
        if temporal {
            compiler.arg("-DREFERENCE_TEMPORAL_ONLY");
        }
        if aux_far {compiler.arg("-DREFERENCE_AUXILIARY_FAR");}
        if let Some(optional) = aux {
            compiler.arg(if optional {
                "-DREFERENCE_AUXILIARY_OPTIONAL"
            } else {
                "-DREFERENCE_AUXILIARY_REQUIRED"
            });
        }
        assert!(compiler
            .args(["-shared", "-fPIC", "-std=c11", "-Wall", "-Wextra", "-Werror"])
            .arg("-I")
            .arg(package.join("vendor/include"))
            .arg(package.join("tests/cpu_filter.c"))
            .arg("-o")
            .arg(&fixture.binary)
            .status()?
            .success());
        Ok(fixture)
    }
    fn render(
        &self,
        mode: &str,
        values: &[(&str, f64)],
    ) -> Result<Output, Box<dyn std::error::Error>> {
        let mut request = FrameRequest::new(3, 2);
        request.time = 7.5;
        request.frame_rate = 30.0;
        request
            .parameters
            .extend(values.iter().map(|(name, value)| ((*name).into(), *value)));
        std::fs::write(
            self.root.join("request.json"),
            serde_json::to_vec(&request)?,
        )?;
        std::fs::write(self.root.join("input.rgba"), INPUT)?;
        Ok(Command::new(env!("CARGO_BIN_EXE_picasso-ofx"))
            .arg("--render")
            .arg(&self.binary)
            .arg(self.root.join("request.json"))
            .arg(self.root.join("input.rgba"))
            .arg(self.root.join("output.rgba"))
            .env("PICASSO_OFX_CPU_MODE", mode)
            .env("PICASSO_OFX_CPU_LIFECYCLE", self.root.join("actions.log"))
            .output()?)
    }
    fn actions(&self) -> Result<String, std::io::Error> {
        std::fs::read_to_string(self.root.join("actions.log"))
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}
const INPUT: [u8; 24] = [
    0, 64, 255, 255, 10, 20, 30, 128, 255, 128, 0, 0, 1, 2, 3, 200, 40, 50, 60, 10, 200, 150, 100,
    255,
];
fn error(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn describes_parameters_via_real_suites() -> Result<(), Box<dyn std::error::Error>> {
    let f = Fixture::new()?;
    let output = Command::new(env!("CARGO_BIN_EXE_picasso-ofx"))
        .arg("--describe")
        .arg(&f.binary)
        .output()?;
    assert!(output.status.success(), "{}", error(&output));
    let description: EffectDescription = serde_json::from_slice(&output.stdout)?;
    assert_eq!(
        description.plugin.identifier,
        "org.picasso.reference.invert"
    );
    assert_eq!(description.label, "Invert \"mix\"\nReference");
    assert_eq!(description.context, EffectContext::Filter);
    assert_eq!(description.pixel_depth, PixelDepth::Byte);
    assert_eq!(description.parameters.len(), 4);
    let mix = &description.parameters[0];
    assert_eq!(mix.kind, ParameterKind::Double);
    assert_eq!(mix.default, 1.0);
    assert_eq!((mix.minimum, mix.maximum), (0.0, 1.0));
    assert_eq!(description.parameters[3].choices, ["RGB", "Red only"]);
    Ok(())
}
#[test]
fn renders_default_invert_and_preserves_alpha_and_row_order(
) -> Result<(), Box<dyn std::error::Error>> {
    let f = Fixture::new()?;
    let output = f.render("normal", &[])?;
    assert!(output.status.success(), "{}", error(&output));
    let expected: Vec<_> = INPUT
        .iter()
        .enumerate()
        .map(|(i, v)| if i % 4 == 3 { *v } else { 255 - v })
        .collect();
    assert_eq!(std::fs::read(f.root.join("output.rgba"))?, expected);
    let actions = f.actions()?;
    assert_eq!(
        actions.lines().collect::<Vec<_>>(),
        [
            "OfxActionLoad",
            "OfxActionDescribe",
            "OfxImageEffectActionDescribeInContext",
            "OfxActionCreateInstance",
            "OfxImageEffectActionGetClipPreferences",
            "OfxImageEffectActionGetRegionOfDefinition",
            "OfxImageEffectActionIsIdentity",
            "OfxImageEffectActionBeginSequenceRender",
            "OfxImageEffectActionRender",
            "OfxImageEffectActionEndSequenceRender",
            "OfxActionDestroyInstance",
            "OfxActionUnload"
        ]
    );
    Ok(())
}
#[test]
fn standard_identity_copies_same_source_and_rejects_unavailable_frames(
) -> Result<(), Box<dyn std::error::Error>> {
    let f = Fixture::new()?;
    let result = f.render("identity", &[])?;
    assert!(result.status.success(), "{}", error(&result));
    assert_eq!(std::fs::read(f.root.join("output.rgba"))?, INPUT);
    assert!(!f.actions()?.contains("OfxImageEffectActionRender\n"));
    for mode in ["identity-time", "identity-output"] {
        let result = f.render(mode, &[])?;
        assert!(!result.status.success());
        assert!(error(&result).contains("Identity refers to an unavailable input clip or frame"));
    }
    Ok(())
}
#[test]
fn actual_temporal_worker_uses_distinct_neighbors_and_rejects_missing_sample(
) -> Result<(), Box<dyn std::error::Error>> {
    use std::{path::Path, time::Duration};
    let fixture = Fixture::compile(true)?;
    let executable = Path::new(env!("CARGO_BIN_EXE_picasso-ofx"));
    let desc = picasso_ofx::cpu::describe(executable, &fixture.binary, 0, Duration::from_secs(5))?;
    assert!(desc.temporal_access);
    let mut request = FrameRequest::new(1, 1);
    request.time = 1.;
    request.source_range = Some([0., 2.]);
    request.neighbor_offsets = vec![-1, 1];
    let output = picasso_ofx::cpu::render_temporal(
        executable,
        &fixture.binary,
        request.clone(),
        &[100, 100, 100, 255],
        &[(-1, &[20, 40, 60, 255]), (1, &[220, 140, 80, 255])],
        Duration::from_secs(5),
    )?;
    assert_eq!(output.rgba, [120, 90, 70, 255]);
    request.neighbor_offsets = vec![-1];
    let e = picasso_ofx::cpu::render_temporal(
        executable,
        &fixture.binary,
        request,
        &[100, 100, 100, 255],
        &[(-1, &[20, 40, 60, 255])],
        Duration::from_secs(5),
    )
    .unwrap_err();
    assert!(e.contains("unavailable frames"), "{e}");
    Ok(())
}
#[test]
fn actual_general_auxiliary_worker_explicit_rgba_and_disconnected(
) -> Result<(), Box<dyn std::error::Error>> {
    use std::{path::Path, time::Duration};
    for optional in [false, true] {
        let f = Fixture::compile_aux(false, Some(optional))?;
        let exe = Path::new(env!("CARGO_BIN_EXE_picasso-ofx"));
        let timeout = Duration::from_secs(5);
        let desc = picasso_ofx::cpu::describe(exe, &f.binary, 0, timeout)?;
        assert_eq!(desc.context, EffectContext::General);
        let input = desc.auxiliary_input.unwrap();
        assert_eq!(input.name, "Overlay");
        assert_eq!(input.optional, optional);
        let mut r = FrameRequest::new(1, 1);
        let source = [10, 20, 30, 255];
        let overlay = [110, 120, 130, 128];
        let disconnected = picasso_ofx::cpu::render(exe, &f.binary, r.clone(), &source, timeout);
        if optional {
            assert_eq!(disconnected?.rgba, source);
        } else {
            assert!(disconnected
                .unwrap_err()
                .contains("Required auxiliary image"));
        }
        r.auxiliary_name = Some("Overlay".into());
        let actual = picasso_ofx::cpu::render_inputs(
            exe,
            &f.binary,
            r.clone(),
            &source,
            &[],
            Some(&overlay),
            timeout,
        )?;
        assert_eq!(actual.rgba, [60, 70, 80, 255]);
        r.auxiliary_name = Some("Mask".into());
        assert!(picasso_ofx::cpu::render_inputs(
            exe,
            &f.binary,
            r,
            &source,
            &[],
            Some(&overlay),
            timeout
        )
        .unwrap_err()
        .contains("Auxiliary input name"));
    }
    Ok(())
}
#[test]
fn general_context_renders_and_filter_remains_preferred() -> Result<(), Box<dyn std::error::Error>>
{
    let f = Fixture::new()?;
    for (mode, context) in [
        ("general", EffectContext::General),
        ("both", EffectContext::Filter),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_picasso-ofx"))
            .arg("--describe")
            .arg(&f.binary)
            .env("PICASSO_OFX_CPU_MODE", mode)
            .output()?;
        assert!(output.status.success(), "{}", error(&output));
        let description: EffectDescription = serde_json::from_slice(&output.stdout)?;
        assert_eq!(description.context, context);
        let output = f.render(mode, &[("mix", 0.5)])?;
        assert!(output.status.success(), "{}", error(&output));
        let expected: Vec<_> = INPUT
            .iter()
            .enumerate()
            .map(|(i, v)| if i % 4 == 3 { *v } else { 128 })
            .collect();
        assert_eq!(std::fs::read(f.root.join("output.rgba"))?, expected);
    }
    // A caller can pin the context observed when it approved the binary. Disagreement fails.
    let mut request = FrameRequest::new(3, 2);
    request.context = Some(EffectContext::General);
    std::fs::write(f.root.join("request.json"), serde_json::to_vec(&request)?)?;
    std::fs::write(f.root.join("input.rgba"), INPUT)?;
    let output = Command::new(env!("CARGO_BIN_EXE_picasso-ofx"))
        .arg("--render")
        .arg(&f.binary)
        .arg(f.root.join("request.json"))
        .arg(f.root.join("input.rgba"))
        .arg(f.root.join("output.rgba"))
        .output()?;
    assert!(!output.status.success());
    assert!(error(&output).contains("requested Filter or General context"));
    Ok(())
}

#[test]
fn native_short_float_and_byte_negotiate_real_formats_and_preserve_rgba(
) -> Result<(), Box<dyn std::error::Error>> {
    let f = Fixture::new()?;
    for (mode, depth) in [
        ("short", PixelDepth::Short),
        ("float", PixelDepth::Float),
        ("multi-depth", PixelDepth::Byte),
    ] {
        let description = Command::new(env!("CARGO_BIN_EXE_picasso-ofx"))
            .arg("--describe")
            .arg(&f.binary)
            .env("PICASSO_OFX_CPU_MODE", mode)
            .output()?;
        assert!(description.status.success(), "{}", error(&description));
        let metadata: EffectDescription = serde_json::from_slice(&description.stdout)?;
        assert_eq!(metadata.pixel_depth, depth);
        let output = f.render(mode, &[("mix", 1.0)])?;
        assert!(output.status.success(), "{}", error(&output));
        let expected: Vec<_> = INPUT
            .iter()
            .enumerate()
            .map(|(i, v)| if i % 4 == 3 { *v } else { 255 - v })
            .collect();
        assert_eq!(std::fs::read(f.root.join("output.rgba"))?, expected);
        let output = f.render(mode, &[("mix", 0.5)])?;
        assert!(output.status.success(), "{}", error(&output));
        let expected: Vec<_> = INPUT
            .iter()
            .enumerate()
            .map(|(i, v)| if i % 4 == 3 { *v } else { 128 })
            .collect();
        assert_eq!(std::fs::read(f.root.join("output.rgba"))?, expected);
    }
    let mut request = FrameRequest::new(3, 2);
    request.pixel_depth = Some(PixelDepth::Float);
    std::fs::write(f.root.join("request.json"), serde_json::to_vec(&request)?)?;
    std::fs::write(f.root.join("input.rgba"), INPUT)?;
    let output = Command::new(env!("CARGO_BIN_EXE_picasso-ofx"))
        .arg("--render")
        .arg(&f.binary)
        .arg(f.root.join("request.json"))
        .arg(f.root.join("input.rgba"))
        .arg(f.root.join("output.rgba"))
        .output()?;
    assert!(!output.status.success());
    assert!(error(&output).contains("requested byte, short or float"));
    let mut huge = FrameRequest::new(4096, 4096);
    huge.pixel_depth = Some(PixelDepth::Float);
    assert!(
        huge.byte_len().is_err(),
        "native memory budget is checked before spawn"
    );
    Ok(())
}

#[test]
fn parameter_changes_change_pixels() -> Result<(), Box<dyn std::error::Error>> {
    let f = Fixture::new()?;
    for (parameters, expected) in [
        (vec![("mix", 0.0)], INPUT.to_vec()),
        (
            vec![("mix", 0.5)],
            INPUT
                .iter()
                .enumerate()
                .map(|(i, v)| if i % 4 == 3 { *v } else { 128 })
                .collect(),
        ),
        (vec![("enabled", 0.0)], INPUT.to_vec()),
        (
            vec![("channels", 1.0), ("offset", 5.0)],
            INPUT
                .iter()
                .enumerate()
                .map(|(i, v)| {
                    if i % 4 == 0 {
                        (260u16 - u16::from(*v)).min(255) as u8
                    } else {
                        *v
                    }
                })
                .collect(),
        ),
    ] {
        let output = f.render("normal", &parameters)?;
        assert!(output.status.success(), "{}", error(&output));
        assert_eq!(std::fs::read(f.root.join("output.rgba"))?, expected);
    }
    Ok(())
}
#[test]
fn rejects_unsupported_capabilities() -> Result<(), Box<dyn std::error::Error>> {
    let f = Fixture::new()?;
    for (mode, expected) in [
        ("context", "Filter or General context"),
        ("extra-clip", "Effect must define Source and Output"),
        ("unsupported-depth", "requested byte, short or float"),
        ("nonfinite", "nonfinite pixel"),
        ("temporal", "Temporal"),
        ("string", "Unsupported parameter type"),
        ("preferences", "Unsupported clip preferences"),
        ("rod", "contained in the canvas"),
    ] {
        let output = f.render(mode, &[])?;
        assert!(!output.status.success(), "{mode}");
        assert!(
            error(&output).contains(expected),
            "{mode}: {}",
            error(&output)
        );
    }
    Ok(())
}
#[test]
fn rejects_unknown_out_of_range_and_fractional_integer_parameters(
) -> Result<(), Box<dyn std::error::Error>> {
    let f = Fixture::new()?;
    for parameter in [
        ("missing", 0.0),
        ("mix", 2.0),
        ("offset", 0.5),
        ("enabled", 2.0),
        ("channels", 2.0),
    ] {
        let output = f.render("normal", &[parameter])?;
        assert!(!output.status.success());
        assert!(
            error(&output).contains("invalid parameter value"),
            "{}",
            error(&output)
        );
    }
    Ok(())
}
#[test]
fn cleans_up_failed_and_unhandled_renders() -> Result<(), Box<dyn std::error::Error>> {
    for mode in ["render-fail", "render-default"] {
        let f = Fixture::new()?;
        let output = f.render(mode, &[])?;
        assert!(!output.status.success());
        assert!(error(&output).contains("Render failed"));
        assert!(f.actions()?.ends_with(
            "OfxImageEffectActionEndSequenceRender\nOfxActionDestroyInstance\nOfxActionUnload\n"
        ));
        assert!(!f.root.join("output.rgba").exists());
    }
    Ok(())
}
#[test]
fn contains_native_render_crashes() -> Result<(), Box<dyn std::error::Error>> {
    let f = Fixture::new()?;
    let output = f.render("crash", &[])?;
    assert!(!output.status.success());
    assert!(error(&output).contains("reference filter crashed"));
    assert!(!f.root.join("output.rgba").exists());
    Ok(())
}
#[test]
fn kills_hung_render_worker() -> Result<(), Box<dyn std::error::Error>> {
    let f = Fixture::new()?;
    let start = std::time::Instant::now();
    let output = f.render("hang", &[])?;
    assert!(!output.status.success());
    assert!(error(&output).contains("timed out"));
    assert!(start.elapsed().as_secs() < 15);
    assert!(!f.root.join("output.rgba").exists());
    Ok(())
}

#[test]
fn invalid_frame_lengths_fail_before_plugin_loading() -> Result<(), Box<dyn std::error::Error>> {
    let executable = std::env::current_exe()?;
    let error = picasso_ofx::cpu::render(
        &executable,
        std::path::Path::new("missing.ofx"),
        FrameRequest::new(3, 2),
        &[0; 23],
        std::time::Duration::from_secs(1),
    )
    .err()
    .ok_or("invalid frame unexpectedly succeeded")?;
    assert!(error.contains("byte count does not match"), "{error}");
    Ok(())
}

#[test]
fn actual_combined_temporal_still_uses_all_three_inputs_and_refuses_unavailable_times() -> Result<(),Box<dyn std::error::Error>> {
    use std::{path::Path,time::Duration};
    let executable=Path::new(env!("CARGO_BIN_EXE_picasso-ofx"));
    let timeout=Duration::from_secs(5);
    for optional in [false,true] {
        let fixture=Fixture::compile_aux(true,Some(optional))?;
        let desc=picasso_ofx::cpu::describe(executable,&fixture.binary,0,timeout)?;
        assert_eq!(desc.context,EffectContext::General);assert!(desc.temporal_access);
        assert_eq!(desc.auxiliary_input.unwrap().optional,optional);
        let mut r=FrameRequest::new(1,1);r.time=1.;r.source_range=Some([0.,2.]);r.neighbor_offsets=vec![-1,1];
        let input=[99,99,99,255];let previous=[20,40,60,255];let next=[220,140,80,255];let overlay=[110,120,130,128];
        let neighbors=[(-1,previous.as_slice()),(1,next.as_slice())];
        let disconnected=picasso_ofx::cpu::render_inputs(executable,&fixture.binary,r.clone(),&input,&neighbors,None,timeout);
        if optional {assert_eq!(disconnected?.rgba,[120,90,70,255]);}else{assert!(disconnected.unwrap_err().contains("Required auxiliary image"));}
        r.auxiliary_name=Some("Overlay".into());
        let result=picasso_ofx::cpu::render_inputs(executable,&fixture.binary,r.clone(),&input,&neighbors,Some(&overlay),timeout)?;
        assert_eq!(result.rgba,[115,105,100,255]);
        let far=Fixture::compile_all(true,Some(optional),true)?;
        assert!(picasso_ofx::cpu::render_inputs(executable,&far.binary,r.clone(),&input,&neighbors,Some(&overlay),timeout).unwrap_err().contains("Auxiliary still is only supplied"));
        r.neighbor_offsets=vec![-1];
        assert!(picasso_ofx::cpu::render_inputs(executable,&fixture.binary,r,&input,&neighbors[..1],Some(&overlay),timeout).unwrap_err().contains("unavailable frames"));
    }
    Ok(())
}

#[test]
fn actual_native_output_alpha_preferences_convert_before_quantization() -> Result<(),Box<dyn std::error::Error>> {
    use std::{path::Path,time::Duration};
    let exe=Path::new(env!("CARGO_BIN_EXE_picasso-ofx"));let timeout=Duration::from_secs(5);
    for (depth,flag) in [(PixelDepth::Byte,""),(PixelDepth::Short,"-DREFERENCE_SHORT_ONLY"),(PixelDepth::Float,"-DREFERENCE_FLOAT_ONLY")] {
        for (premult,mode) in [(true,"-DREFERENCE_PREMULT_OUTPUT"),(false,"-DREFERENCE_OPAQUE_OUTPUT")] {
            let mut flags=vec![mode];if !flag.is_empty(){flags.push(flag);}
            let f=Fixture::compile_flags(false,None,false,&flags)?;
            let desc=picasso_ofx::cpu::describe(exe,&f.binary,0,timeout)?;assert_eq!(desc.pixel_depth,depth);
            let mut request=FrameRequest::new(3,2);request.pixel_depth=Some(depth);
            let rendered=picasso_ofx::cpu::render(exe,&f.binary,request,&INPUT,timeout)?;
            for (i,pixel) in rendered.rgba.chunks_exact(4).enumerate(){
                let a=if premult {match i%3{0=>128,1=>0,_=>255}}else{255};assert_eq!(pixel[3],a);
                for c in 0..3{let expected=if a==0{0}else{INPUT[i*4+c]};assert!(pixel[c].abs_diff(expected)<=if depth==PixelDepth::Byte {1}else{0},"{depth:?} premult={premult} pixel {i}: {pixel:?}");}
            }
        }
    }
    Ok(())
}

#[test]
fn actual_native_bounded_output_region_roi_stride_and_identity() -> Result<(),Box<dyn std::error::Error>> {
    use std::{path::Path,time::Duration};
    let exe=Path::new(env!("CARGO_BIN_EXE_picasso-ofx"));let timeout=Duration::from_secs(5);
    for (depth,flag) in [(PixelDepth::Byte,""),(PixelDepth::Short,"-DREFERENCE_SHORT_ONLY"),(PixelDepth::Float,"-DREFERENCE_FLOAT_ONLY")] {
        for (opaque,identity) in [(false,false),(true,false),(false,true)] {
            let mut flags=vec!["-DREFERENCE_REGION_OUTPUT"];if !flag.is_empty(){flags.push(flag);}if opaque{flags.push("-DREFERENCE_OPAQUE_OUTPUT");}if identity{flags.push("-DREFERENCE_REGION_IDENTITY");}
            let f=Fixture::compile_flags(false,None,false,&flags)?;
            let mut request=FrameRequest::new(3,2);request.pixel_depth=Some(depth);
            let rendered=picasso_ofx::cpu::render(exe,&f.binary,request,&INPUT,timeout)?;
            let mut expected=vec![0;24];expected[16..20].copy_from_slice(if identity{&[40,50,60,10]}else if opaque{&[215,205,195,255]}else{&[215,205,195,10]});
            assert_eq!(rendered.rgba,expected,"{depth:?} opaque={opaque} identity={identity}");
        }
    }
    let fractional=Fixture::compile_flags(false,None,false,&["-DREFERENCE_REGION_OUTPUT","-DREFERENCE_FRACTIONAL_REGION"])?;
    assert!(picasso_ofx::cpu::render(exe,&fractional.binary,FrameRequest::new(3,2),&INPUT,timeout).unwrap_err().contains("Fractional output regions"));
    let empty=Fixture::compile_flags(false,None,false,&["-DREFERENCE_REGION_OUTPUT"])?;
    assert!(picasso_ofx::cpu::render(exe,&empty.binary,FrameRequest::new(1,1),&[1,2,3,255],timeout).unwrap_err().contains("contained in the canvas"));
    Ok(())
}
