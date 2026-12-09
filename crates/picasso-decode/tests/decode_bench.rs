//! Decode throughput bench: `cargo test -p picasso-decode --test decode_bench -- --ignored --nocapture`
//! with a video path in DECODE_BENCH (or the two files it defaults to).

use std::path::PathBuf;
use std::time::Instant;

use picasso_decode::{DecodeError, VideoDecoder};

fn bench(path: &PathBuf) {
    let mut d = match VideoDecoder::open(path) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("{}: cannot open: {e}", path.display());
            return;
        }
    };
    let reduce: u32 = std::env::var("DECODE_REDUCE")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(2);
    // Warm up: open + first frames carry start-up costs.
    for i in 0..10 {
        let _ = d.frame_at_reduced(i * 33_333, reduce);
    }
    let frames = 120;
    let start = Instant::now();
    let mut ok = 0;
    for i in 10..10 + frames {
        match d.frame_at_reduced(i * 33_333, reduce) {
            Ok(_) => ok += 1,
            Err(DecodeError::Cancelled) => {}
            Err(e) => {
                eprintln!("{}: decode error at frame {i}: {e}", path.display());
                break;
            }
        }
    }
    let secs = start.elapsed().as_secs_f64();
    eprintln!(
        "{}: {ok} frames in {secs:.2}s = {:.1} fps ({:.2} ms/frame), fell_back={}",
        path.display(),
        ok as f64 / secs,
        secs * 1000.0 / ok.max(1) as f64,
        d.fell_back()
    );
}

#[test]
#[ignore]
fn decode_bench() {
    let files: Vec<PathBuf> = std::env::var("DECODE_BENCH")
        .map(|v| v.split(';').map(PathBuf::from).collect())
        .unwrap_or_else(|_| {
            vec![
                std::env::temp_dir().join("picasso-bench/4k_hevc.mp4"),
                std::env::temp_dir().join("picasso-bench/1080_h264.mp4"),
            ]
        });
    for f in files {
        bench(&f);
    }
}
