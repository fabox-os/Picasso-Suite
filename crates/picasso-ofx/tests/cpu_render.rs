#![cfg(target_os = "linux")]
use picasso_ofx::cpu::{EffectDescription, FrameRequest, ParameterKind};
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
        assert!(Command::new("gcc")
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
        ("context", "Filter context"),
        ("float", "byte pixels"),
        ("temporal", "Temporal"),
        ("string", "Unsupported parameter type"),
        ("preferences", "Unsupported clip preferences"),
        ("rod", "full-frame"),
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
