use std::{path::PathBuf, time::Duration};
fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            std::process::ExitCode::FAILURE
        }
    }
}
fn run() -> Result<(), String> {
    let mut args = std::env::args_os().skip(1);
    match args.next().and_then(|v| v.into_string().ok()).as_deref() {
        Some("--ofx-worker") => {
            let binary = args.next().ok_or("Missing worker binary")?;
            let response = args.next().ok_or("Missing response path")?;
            if args.next().is_some() {
                return Err("Unexpected worker argument".into());
            }
            picasso_ofx::worker_entry(&PathBuf::from(binary), &PathBuf::from(response))
        }
        Some("--ofx-cpu-worker") => {
            let binary = PathBuf::from(args.next().ok_or("Missing worker binary")?);
            let directory = PathBuf::from(args.next().ok_or("Missing worker directory")?);
            if args.next().is_some() { return Err("Unexpected worker argument".into()); }
            picasso_ofx::cpu::cpu_worker_entry(&binary, &directory)
        }
        Some("--describe") => {
            let binary = PathBuf::from(args.next().ok_or("Missing binary path")?);
            let index = args.next().map(|s| s.to_str().ok_or("Invalid plugin index")?.parse::<usize>().map_err(|_| "Invalid plugin index")).transpose()?.unwrap_or(0);
            if args.next().is_some() { return Err("Unexpected describe argument".into()); }
            let executable = std::env::current_exe().map_err(|e| e.to_string())?;
            let description = picasso_ofx::cpu::describe(&executable, &binary, index, Duration::from_secs(5))?;
            println!("{}", serde_json::to_string_pretty(&description).map_err(|e| e.to_string())?);
            Ok(())
        }
        Some("--render") => {
            let binary = PathBuf::from(args.next().ok_or("Missing binary path")?);
            let request = PathBuf::from(args.next().ok_or("Missing request JSON")?);
            let input = PathBuf::from(args.next().ok_or("Missing input RGBA path")?);
            let output = PathBuf::from(args.next().ok_or("Missing output RGBA path")?);
            if args.next().is_some() { return Err("Unexpected render argument".into()); }
            let request = picasso_ofx::cpu::read_frame_request(&request)?;
            let mut rgba = Vec::new();
            use std::io::Read;
            std::fs::File::open(input).map_err(|e| e.to_string())?.take(request.byte_len()? as u64 + 1).read_to_end(&mut rgba).map_err(|e| e.to_string())?;
            let executable = std::env::current_exe().map_err(|e| e.to_string())?;
            let result = picasso_ofx::cpu::render(&executable, &binary, request, &rgba, Duration::from_secs(5))?;
            std::fs::write(output, result.rgba).map_err(|e| e.to_string())?;
            Ok(())
        }
        Some("--inspect") => {
            let binary = args.next().ok_or("Missing binary path")?;
            if args.next().is_some() {
                return Err("Unexpected inspect argument".into());
            }
            let executable = std::env::current_exe().map_err(|e| e.to_string())?;
            let plugins =
                picasso_ofx::inspect(&executable, &PathBuf::from(binary), Duration::from_secs(5))?;
            println!(
                "{}",
                serde_json::to_string_pretty(&plugins).map_err(|e| e.to_string())?
            );
            Ok(())
        }
        Some("--list") => {
            let mut roots: Vec<_> = args.map(PathBuf::from).collect();
            if roots.is_empty() {
                roots = picasso_ofx::standard_roots();
            }
            let result = picasso_ofx::discover(&roots);
            for path in result.binaries {
                println!("{}", path.display());
            }
            for warning in result.warnings {
                eprintln!("{warning}");
            }
            Ok(())
        }
        _ => Err("Usage: picasso-ofx --list [ROOT ...] | --inspect BINARY.ofx | --describe BINARY.ofx [INDEX] | --render BINARY.ofx REQUEST.json INPUT.rgba OUTPUT.rgba".into()),
    }
}
