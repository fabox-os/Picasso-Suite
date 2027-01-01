//! Explicit, bounded Deepgram Nova-3 multilingual speech-to-text.
//! Official API: https://developers.deepgram.com/docs/pre-recorded-audio
//! https://developers.deepgram.com/reference/speech-to-text/listen-pre-recorded
//! No network request is made unless the caller deliberately invokes transcribe with
//! a user-authorized key and selected PCM. The opt-out parameter requests exclusion
//! from the provider's model-improvement program; it may affect the account's pricing.
use crate::{AsrError, Result, Transcript, cues::Segment};
use serde::Deserialize;
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};

pub const ENDPOINT: &str = "https://api.deepgram.com/v1/listen?model=nova-3&language=multi&punctuate=true&mip_opt_out=true";
pub const MAX_SECONDS: usize = 300;
const RATE: usize = 16000;
pub const MAX_SAMPLES: usize = MAX_SECONDS * RATE;
const MAX_RESPONSE: usize = 2 * 1024 * 1024;
const MAX_WORDS: usize = 10000;

/// The exact request payload. No Debug implementation or secret in a URL/argv.
/// Transport injection is intended for trusted desktop code and offline tests only.
pub struct Request<'a> {
    key: &'a str,
    pub wav: Vec<u8>,
}
impl Request<'_> {
    pub fn endpoint(&self) -> &'static str {
        ENDPOINT
    }
}
pub type Transport<'a> =
    dyn FnMut(&Request<'_>, &mut dyn FnMut(f32, &str) -> bool) -> Result<Vec<u8>> + 'a;

pub fn valid_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 512
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.~+/=".contains(&b))
}
fn mono_wav(pcm: &[f32]) -> Result<Vec<u8>> {
    if pcm.is_empty() || pcm.len() > MAX_SAMPLES || pcm.iter().any(|v| !v.is_finite()) {
        return Err(AsrError::msg(
            "Cloud speech requires finite selected mono audio up to five minutes",
        ));
    }
    let bytes = (pcm.len() * 2) as u32;
    let mut wav = Vec::with_capacity(44 + bytes as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(bytes + 36).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&(RATE as u32).to_le_bytes());
    wav.extend_from_slice(&(2 * RATE as u32).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&bytes.to_le_bytes());
    for v in pcm {
        wav.extend_from_slice(&((v.clamp(-1., 1.) * 32767.).round() as i16).to_le_bytes());
    }
    Ok(wav)
}

#[derive(Clone, Debug, PartialEq)]
pub struct TimedWord {
    pub start: f64,
    pub end: f64,
    pub text: String,
    pub confidence: f64,
}
#[derive(Deserialize)]
struct ApiResponse {
    results: ApiResults,
}
#[derive(Deserialize)]
struct ApiResults {
    channels: Vec<ApiChannel>,
}
#[derive(Deserialize)]
struct ApiChannel {
    alternatives: Vec<ApiAlternative>,
}
#[derive(Deserialize)]
struct ApiAlternative {
    transcript: String,
    words: Vec<ApiWord>,
}
#[derive(Deserialize)]
struct ApiWord {
    word: String,
    punctuated_word: Option<String>,
    start: f64,
    end: f64,
    confidence: f64,
}

/// Reject text-only, malformed, out-of-range or unordered results rather than inventing times.
pub fn parse_words(bytes: &[u8], seconds: f64) -> Result<Vec<TimedWord>> {
    if bytes.len() > MAX_RESPONSE
        || !seconds.is_finite()
        || seconds <= 0.
        || seconds > MAX_SECONDS as f64
    {
        return Err(AsrError::msg("Invalid or oversized cloud speech response"));
    }
    let response: ApiResponse = serde_json::from_slice(bytes)
        .map_err(|_| AsrError::msg("Deepgram returned an invalid timed transcription response"))?;
    if response.results.channels.len() != 1 {
        return Err(AsrError::msg("Expected one mono speech response channel"));
    }
    let Some(alternative) = response
        .results
        .channels
        .into_iter()
        .next()
        .and_then(|c| c.alternatives.into_iter().next())
    else {
        return Err(AsrError::msg(
            "Deepgram returned no transcription alternative",
        ));
    };
    if alternative.words.len() > MAX_WORDS
        || (alternative.words.is_empty() && !alternative.transcript.trim().is_empty())
    {
        return Err(AsrError::msg(
            "Deepgram returned text without bounded word timestamps",
        ));
    }
    let mut words = Vec::with_capacity(alternative.words.len());
    let mut previous = 0.;
    for word in alternative.words {
        let text = word
            .punctuated_word
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(word.word)
            .trim()
            .to_owned();
        if !word.start.is_finite()
            || !word.end.is_finite()
            || word.start < previous
            || word.end <= word.start
            || word.end > seconds + 0.05
            || word.start >= seconds
            || !word.confidence.is_finite()
            || !(0.0..=1.0).contains(&word.confidence)
            || text.is_empty()
            || text.len() > 128
            || text.chars().any(|c| c.is_control())
        {
            return Err(AsrError::msg(
                "Deepgram returned a malformed or out-of-range word interval",
            ));
        }
        previous = word.start;
        words.push(TimedWord {
            start: word.start,
            end: word.end.min(seconds),
            text,
            confidence: word.confidence,
        });
    }
    Ok(words)
}
/// Group real provider word boundaries, not proportional/estimated word cuts.
fn grouped(words: Vec<TimedWord>, max_words: usize) -> Transcript {
    let mut segments: Vec<Segment> = Vec::new();
    let mut n = 0;
    for word in words {
        if let Some(last) = segments.last_mut().filter(|last| {
            n < max_words && word.end - last.start <= 5.0 && word.start - last.end <= 0.8
        }) {
            last.text.push(' ');
            last.text.push_str(&word.text);
            last.end = last.end.max(word.end);
            n += 1;
        } else {
            segments.push(Segment {
                start: word.start,
                end: word.end,
                text: word.text,
            });
            n = 1;
        }
    }
    Transcript {
        language: None,
        segments,
    }
}

pub fn transcribe_with_transport(
    key: &str,
    pcm: &[f32],
    max_words: usize,
    progress: &mut dyn FnMut(f32, &str) -> bool,
    send: &mut Transport<'_>,
) -> Result<Transcript> {
    if !valid_key(key) {
        return Err(AsrError::msg("Enter a valid Deepgram API token"));
    }
    if !(1..=15).contains(&max_words) {
        return Err(AsrError::msg("Choose 1–15 words per caption"));
    }
    if !progress(0.0, "Preparing selected cloud audio") {
        return Err(AsrError::msg("cancelled"));
    }
    let wav = mono_wav(pcm)?;
    if !progress(0.2, "Sending selected audio to Deepgram") {
        return Err(AsrError::msg("cancelled"));
    }
    let response = send(&Request { key, wav }, progress)?;
    if !progress(0.95, "Validating Deepgram word timestamps") {
        return Err(AsrError::msg("cancelled"));
    }
    let transcript = grouped(
        parse_words(&response, pcm.len() as f64 / RATE as f64)?,
        max_words,
    );
    // A hostile response must not be able to write our authentication token into captions.
    if transcript
        .segments
        .iter()
        .any(|segment| segment.text.contains(key))
    {
        return Err(AsrError::msg(
            "Cloud speech response contained authorization material",
        ));
    }
    if !progress(1.0, "Done") {
        return Err(AsrError::msg("cancelled"));
    }
    Ok(transcript)
}

/// Real direct HTTPS request using the system-provided curl already required for optional
/// desktop downloads. The key is supplied through a private stdin header, never argv/env/file.
pub fn transcribe(
    key: &str,
    pcm: &[f32],
    max_words: usize,
    progress: &mut dyn FnMut(f32, &str) -> bool,
) -> Result<Transcript> {
    transcribe_with_transport(key, pcm, max_words, progress, &mut curl_send)
}
struct TempAudio(PathBuf);
impl TempAudio {
    fn new(wav: &[u8]) -> Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let root = std::env::temp_dir();
        for _ in 0..32 {
            let nonce = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |t| t.as_nanos());
            let path = root.join(format!(
                ".picasso-cloud-speech-{}-{nonce:x}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            let mut builder = std::fs::DirBuilder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            match builder.create(&path) {
                Ok(()) => {
                    let temp = Self(path);
                    let mut options = std::fs::OpenOptions::new();
                    options.create_new(true).write(true);
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::OpenOptionsExt;
                        options.mode(0o600);
                    }
                    let mut file = options.open(temp.0.join("selected.wav")).map_err(|_| {
                        AsrError::msg("Cannot create private cloud audio scratch file")
                    })?;
                    file.write_all(wav)
                        .and_then(|_| file.flush())
                        .map_err(|_| {
                            AsrError::msg("Cannot write private cloud audio scratch file")
                        })?;
                    return Ok(temp);
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(_) => {
                    return Err(AsrError::msg(
                        "Cannot allocate private cloud audio scratch folder",
                    ));
                }
            }
        }
        Err(AsrError::msg(
            "Cannot allocate private cloud audio scratch folder",
        ))
    }
}
impl Drop for TempAudio {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(self.0.join("selected.wav"));
        let _ = std::fs::remove_dir(&self.0);
    }
}

fn system_curl() -> Result<PathBuf> {
    #[cfg(windows)]
    let path = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .map(|p| p.join("System32/curl.exe"))
        .ok_or_else(|| AsrError::msg("Windows system curl is unavailable"))?;
    #[cfg(not(windows))]
    let path = PathBuf::from("/usr/bin/curl");
    if !path.is_file() {
        return Err(AsrError::msg(
            "Cloud subtitles require the system curl HTTPS client",
        ));
    }
    Ok(path)
}
fn curl_command(exe: &Path, temp: &Path) -> Command {
    let mut cmd = Command::new(exe);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    // Disable curlrc before all other flags; no redirect, no proxy, HTTPS verification on.
    // The local scratch WAV filename is fixed inside a unique private directory.
    // Do not inherit caller-controlled curl, TLS, proxy or dynamic loader configuration.
    cmd.env_clear();
    #[cfg(windows)]
    if let Some(root) = std::env::var_os("SystemRoot") {
        cmd.env("SystemRoot", root);
    }
    cmd.current_dir(temp)
        .args([
            "--disable",
            "--silent",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--no-location",
            "--max-redirs",
            "0",
            "--noproxy",
            "*",
            "--tlsv1.2",
            "--connect-timeout",
            "15",
            "--max-time",
            "120",
            "--max-filesize",
            "2097152",
            "--request",
            "POST",
            "--header",
            "@-",
            "--header",
            "Content-Type: audio/wav",
            "--header",
            "Accept: application/json",
            "--data-binary",
            "@selected.wav",
            "--write-out",
            "\n%{http_code}",
            ENDPOINT,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    cmd
}
fn status_body(data: &[u8], success: bool) -> Result<Vec<u8>> {
    if data.len() > MAX_RESPONSE + 4 {
        return Err(AsrError::msg("Deepgram response exceeded its size limit"));
    }
    let Some(split) = data.iter().rposition(|b| *b == b'\n') else {
        return Err(AsrError::msg("Cloud speech connection failed or timed out"));
    };
    let status = std::str::from_utf8(&data[split + 1..])
        .ok()
        .filter(|s| s.len() == 3)
        .and_then(|s| s.parse::<u16>().ok());
    match status {
        Some(200) if success && split <= MAX_RESPONSE => Ok(data[..split].to_vec()),
        Some(401 | 403) => Err(AsrError::msg(
            "Deepgram declined the API token or account permissions",
        )),
        Some(402) => Err(AsrError::msg(
            "Deepgram requires account balance or billing",
        )),
        Some(429) => Err(AsrError::msg("Deepgram rate limit reached; try later")),
        Some(300..=399) => Err(AsrError::msg(
            "Deepgram returned a redirect; no redirect was followed",
        )),
        Some(400..=499) => Err(AsrError::msg("Deepgram rejected the speech request")),
        Some(500..=599) => Err(AsrError::msg("Deepgram service temporarily unavailable")),
        _ => Err(AsrError::msg("Cloud speech connection failed or timed out")),
    }
}
fn curl_send(
    request: &Request<'_>,
    progress: &mut dyn FnMut(f32, &str) -> bool,
) -> Result<Vec<u8>> {
    let exe = system_curl()?;
    let temp = TempAudio::new(&request.wav)?;
    if !progress(0.2, "Ready to send selected audio to Deepgram") {
        return Err(AsrError::msg("cancelled"));
    }
    run_request(curl_command(&exe, &temp.0), request.key, progress)
}

fn run_request(
    mut command: Command,
    key: &str,
    progress: &mut dyn FnMut(f32, &str) -> bool,
) -> Result<Vec<u8>> {
    let mut child = command
        .spawn()
        .map_err(|_| AsrError::msg("Cannot start cloud HTTPS request"))?;
    let (Some(mut input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(AsrError::msg("Cannot open cloud request pipes"));
    };
    // Small bounded header, key validated before building request; no additional secret copy.
    let written = input
        .write_all(b"Authorization: Token ")
        .and_then(|_| input.write_all(key.as_bytes()))
        .and_then(|_| input.write_all(b"\n"));
    drop(input);
    if written.is_err() {
        let _ = child.kill();
        let _ = child.wait();
        return Err(AsrError::msg("Cannot submit cloud authorization header"));
    }
    let (tx, rx) = std::sync::mpsc::channel();
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let result = output
            .take((MAX_RESPONSE + 5) as u64)
            .read_to_end(&mut bytes);
        let _ = tx.send(result.map(|_| bytes));
    });
    let mut received = None;
    let started = Instant::now();
    let status = loop {
        if !progress(0.3, "Sending audio / waiting for Deepgram") {
            let _ = child.kill();
            let _ = child.wait();
            break Err(AsrError::msg("cancelled"));
        }
        if started.elapsed() > Duration::from_secs(125) {
            let _ = child.kill();
            let _ = child.wait();
            break Err(AsrError::msg(
                "Deepgram request timed out; the provider may already have recorded usage",
            ));
        }
        if received.is_none() {
            if let Ok(result) = rx.try_recv() {
                if result
                    .as_ref()
                    .is_ok_and(|bytes| bytes.len() > MAX_RESPONSE + 4)
                {
                    let _ = child.kill();
                    let _ = child.wait();
                    break Err(AsrError::msg("Deepgram response exceeded its size limit"));
                }
                received = Some(result);
            }
        }
        match child.try_wait() {
            Ok(Some(s)) => break Ok(s.success()),
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                break Err(AsrError::msg("Cloud speech request failed"));
            }
        }
    };
    reader
        .join()
        .map_err(|_| AsrError::msg("Cloud response reader failed"))?;
    let success = status?;
    let bytes = received
        .or_else(|| rx.recv().ok())
        .ok_or_else(|| AsrError::msg("Cloud response reader failed"))?
        .map_err(|_| AsrError::msg("Cloud response could not be read"))?;
    status_body(&bytes, success)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    const FIXTURE:&[u8]=br#"{"results":{"channels":[{"alternatives":[{"transcript":"Hello there!","words":[{"word":"hello","punctuated_word":"Hello","start":0.1,"end":0.4,"confidence":0.97},{"word":"there","punctuated_word":"there!","start":0.5,"end":0.9,"confidence":0.88}]}]}]}}"#;
    #[test]
    fn actual_documented_response_shape_keeps_word_times_and_confidence() {
        let words = parse_words(FIXTURE, 1.).unwrap();
        assert_eq!(words[0].start, 0.1);
        assert_eq!(words[1].end, 0.9);
        assert_eq!(words[1].confidence, 0.88);
        assert_eq!(words[1].text, "there!");
        let grouped = grouped(words, 2);
        assert_eq!(
            grouped.segments,
            vec![Segment {
                start: 0.1,
                end: 0.9,
                text: "Hello there!".into()
            }]
        );
        assert!(parse_words(br#"{"results":{"channels":[{"alternatives":[{"transcript":"invented timing","words":[]}]}]}}"#,1.).is_err());
        assert!(parse_words(FIXTURE, 0.5).is_err());
        assert!(parse_words(br#"{"results":{"channels":[{"alternatives":[{"transcript":"bad","words":[{"word":"bad","start":0.1,"end":0.5,"confidence":2.0}]}]}]}}"#,1.).is_err());
    }
    #[test]
    fn hostile_responses_cannot_persist_credentials_or_break_bounds() {
        let key = "fixture-secret-token";
        let pcm = vec![0.1; 16000];
        let echoed = br#"{"results":{"channels":[{"alternatives":[{"transcript":"fixture-secret-token","words":[{"word":"fixture-secret-token","punctuated_word":"fixture-secret-\u0074oken","start":0.1,"end":0.4,"confidence":0.97}]}]}]}}"#;
        let error = transcribe_with_transport(key, &pcm, 2, &mut |_, _| true, &mut |_, _| {
            Ok(echoed.to_vec())
        })
        .unwrap_err()
        .to_string();
        assert!(error.contains("authorization material"));
        assert!(!error.contains(key));
        assert!(parse_words(&vec![b'x'; MAX_RESPONSE + 1], 1.).is_err());
        assert!(status_body(&vec![b'x'; MAX_RESPONSE + 5], true).is_err());
        assert!(
            status_body(
                b"sensitive
200",
                false
            )
            .is_err()
        );
        assert!(parse_words(br#"{"results":{"channels":[{"alternatives":[{"transcript":"control","words":[{"word":"control\u0000","start":0.1,"end":0.4,"confidence":0.97}]}]}]}}"#,1.).is_err());
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn local_child_is_reaped_on_cancel_or_oversized_output_without_network() {
        let python = Path::new("/usr/bin/python3");
        assert!(python.is_file());
        let scratch = TempAudio::new(&[]).unwrap();
        let marker = scratch.0.join("child.pid");
        let make = |body: &str| {
            let code = format!(
                "import os,sys,time; open('child.pid','w').write(str(os.getpid())); assert sys.stdin.read() == 'Authorization: Token fixture-test-only\\n'; {body}"
            );
            let mut cmd = Command::new(python);
            cmd.current_dir(&scratch.0)
                .args(["-I", "-c", &code])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null());
            cmd
        };
        let started = Instant::now();
        let result = run_request(
            make("sys.stdout.buffer.write(b'x' * 2200000); sys.stdout.flush(); time.sleep(30)"),
            "fixture-test-only",
            &mut |_, _| true,
        );
        assert!(result.unwrap_err().to_string().contains("size limit"));
        assert!(started.elapsed() < Duration::from_secs(5));
        let pid = std::fs::read_to_string(&marker).unwrap();
        assert!(!Path::new("/proc").join(pid).exists());
        std::fs::remove_file(&marker).unwrap();
        let started = Instant::now();
        let result = run_request(make("time.sleep(30)"), "fixture-test-only", &mut |_, _| {
            started.elapsed() < Duration::from_millis(300)
        });
        assert_eq!(result.unwrap_err().to_string(), "cancelled");
        let pid = std::fs::read_to_string(&marker).unwrap();
        assert!(!Path::new("/proc").join(pid).exists());
        std::fs::remove_file(&marker).unwrap();
    }
    #[test]
    fn private_audio_scratch_contains_no_secret_and_is_removed() {
        let wav = mono_wav(&[0.25; 32]).unwrap();
        let temp = TempAudio::new(&wav).unwrap();
        let dir = temp.0.clone();
        let path = dir.join("selected.wav");
        assert_eq!(std::fs::read(&path).unwrap(), wav);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777,
                0o700
            );
            assert_eq!(
                std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        drop(temp);
        assert!(!dir.exists());
    }
    #[test]
    fn fixture_transport_is_bounded_and_no_secrets_in_command() {
        let pcm = vec![0.1; 16000];
        let key = "fixture-not-real";
        let mut calls = 0;
        let result =
            transcribe_with_transport(key, &pcm, 2, &mut |_, _| true, &mut |request, _| {
                calls += 1;
                assert_eq!(request.endpoint(), ENDPOINT);
                assert_eq!(request.wav.len(), 32044);
                assert_eq!(&request.wav[8..16], b"WAVEfmt ");
                assert_eq!(&request.wav[22..24], &1u16.to_le_bytes());
                assert_eq!(&request.wav[24..28], &16000u32.to_le_bytes());
                assert!(!request.endpoint().contains(key));
                Ok(FIXTURE.to_vec())
            })
            .unwrap();
        assert_eq!(calls, 1);
        assert_eq!(result.segments[0].text, "Hello there!");
        assert!(
            transcribe_with_transport(
                "bad\nHeader: injection",
                &pcm,
                2,
                &mut |_, _| true,
                &mut |_, _| panic!("invalid key sent")
            )
            .is_err()
        );
        assert!(
            transcribe_with_transport(key, &pcm, 2, &mut |_, _| false, &mut |_, _| panic!(
                "cancelled job sent"
            ))
            .is_err()
        );
        assert!(mono_wav(&[f32::NAN]).is_err());
        assert!(mono_wav(&[]).is_err());
        let cmd = curl_command(Path::new("/usr/bin/curl"), Path::new("/tmp"));
        let args = cmd
            .get_args()
            .map(|x| x.to_string_lossy())
            .collect::<Vec<_>>();
        assert_eq!(args[0], "--disable");
        assert!(args.contains(&"--no-location".into()));
        assert!(args.contains(&"@-".into()));
        assert!(
            !args
                .iter()
                .any(|s| s.contains(key) || s == "--location" || s == "--insecure")
        );
        assert!(
            status_body(b"sensitive response\n401", true)
                .unwrap_err()
                .to_string()
                .contains("token")
        );
        assert!(
            !status_body(b"sensitive response\n401", true)
                .unwrap_err()
                .to_string()
                .contains("sensitive")
        );
        assert!(status_body(b"{}\n302", true).is_err());
        assert_eq!(status_body(b"{}\n200", true).unwrap(), b"{}");
    }
}
