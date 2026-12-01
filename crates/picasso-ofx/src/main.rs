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
        _ => Err("Usage: picasso-ofx --list [ROOT ...] | --inspect BINARY.ofx".into()),
    }
}
