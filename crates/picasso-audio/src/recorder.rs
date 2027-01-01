//! Recording sound from a selected input device (a microphone or a line in). The device's
//! callback hands fixed-size blocks of stereo samples to the interface through a bounded
//! channel, so it never allocates or waits; the interface gathers them.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};
use std::sync::Arc;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, Stream, StreamConfig};

/// Stereo frames in one block handed over.
const BLOCK_FRAMES: usize = 512;
/// Bounded queue (about 2.7 s at 48 kHz), also for a 16-channel input.
const QUEUE_BLOCKS: usize = 256;
const MAX_CAPTURE_CHANNELS: usize = picasso_core::project::MAX_RECORD_CHANNELS as usize;

type Block = ([f32; BLOCK_FRAMES * MAX_CAPTURE_CHANNELS], usize);

/// A native input device available to the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputDeviceInfo {
    pub id: String,
    pub name: String,
    pub channels: u16,
    pub is_default: bool,
}

/// Real input devices on the current system audio backend. IDs, rather than display names,
/// distinguish devices with duplicate names and can be saved between launches.
pub fn input_devices() -> Result<Vec<InputDeviceInfo>, String> {
    let host = cpal::default_host();
    let default = host.default_input_device().and_then(|d| d.id().ok());
    let mut list: Vec<_> = host
        .input_devices()
        .map_err(|e| e.to_string())?
        .take(256)
        .filter_map(|device| {
            let id = device.id().ok()?;
            let default_channels = device.default_input_config().map_or(0, |c| c.channels());
            let channels = device
                .supported_input_configs()
                .ok()
                .and_then(|configs| configs.map(|c| c.channels()).max())
                .unwrap_or(default_channels)
                .max(default_channels)
                .min(MAX_CAPTURE_CHANNELS as u16);
            Some(InputDeviceInfo {
                id: id.to_string(),
                name: device.description().ok()?.name().to_owned(),
                channels,
                is_default: default.as_ref() == Some(&id),
            })
        })
        .collect();
    let mut ids = std::collections::HashSet::new();
    list.retain(|d| ids.insert(d.id.clone()));
    list.sort_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
    Ok(list)
}

/// A recording in progress. Dropping it stops the device.
pub struct Recorder {
    _stream: Stream,
    blocks: Receiver<Block>,
    /// The device's sample rate.
    pub sample_rate: u32,
    /// Interleaved channels captured in each frame (default mode is stereo).
    pub channels: usize,
    /// The loudest sample since the level was last read, as `f32` bits.
    level: Arc<AtomicU32>,
    /// Blocks dropped because the interface fell behind.
    dropped: Arc<AtomicU64>,
}

impl Recorder {
    /// Starts recording from the default input device.
    pub fn start() -> Result<Self, String> {
        Self::start_on(None)
    }

    /// Starts recording on the selected input. Missing, invalid or disconnected selections fail
    /// explicitly instead of recording from an unexpected microphone.
    pub fn start_on(id: Option<&str>) -> Result<Self, String> {
        Self::start_capture(id, None)
    }

    /// One physical clock for separate track routes. Capture real device channels 1..required
    /// (never duplicate a nonexistent explicit input). Unavailable routes fail before recording.
    pub fn start_routed_on(id: Option<&str>, required: u16) -> Result<Self, String> {
        if required == 0 || required > MAX_CAPTURE_CHANNELS as u16 {
            return Err("invalid recording input channel".into());
        }
        Self::start_capture(id, Some(required))
    }

    fn start_capture(id: Option<&str>, required: Option<u16>) -> Result<Self, String> {
        let host = cpal::default_host();
        let device = match id {
            None => host
                .default_input_device()
                .ok_or("there is no sound input device (a microphone)")?,
            Some(id) => {
                let selected: cpal::DeviceId =
                    id.parse().map_err(|_| "invalid sound input device ID")?;
                if selected.host() != host.id() {
                    return Err("the selected input belongs to another audio backend; select an available device".into());
                }
                host.device_by_id(&selected).ok_or(
                    "the selected sound input is unavailable; reconnect it or choose another",
                )?
            }
        };
        let default = device.default_input_config().map_err(|e| e.to_string())?;
        let config = match required {
            Some(required) if default.channels() < required => {
                let rate = default.sample_rate();
                device
                    .supported_input_configs()
                    .map_err(|e| e.to_string())?
                    .filter(|c| c.channels() >= required)
                    .min_by_key(|c| c.channels())
                    .map(|c| {
                        let rate = rate.clamp(c.min_sample_rate(), c.max_sample_rate());
                        c.with_sample_rate(rate)
                    })
                    .ok_or_else(|| {
                        format!("the selected device does not offer input channel {required}")
                    })?
            }
            _ => default,
        };
        let channels = required.map_or(2, |_| {
            usize::from(config.channels()).min(MAX_CAPTURE_CHANNELS)
        });
        let (tx, rx) = sync_channel::<Block>(QUEUE_BLOCKS);
        let level = Arc::new(AtomicU32::new(0));
        let dropped = Arc::new(AtomicU64::new(0));
        let sample_rate = config.sample_rate();
        let format = config.sample_format();
        let config: StreamConfig = config.into();
        let stream = match format {
            SampleFormat::F32 => build::<f32>(&device, config, channels, tx, &level, &dropped),
            SampleFormat::I16 => build::<i16>(&device, config, channels, tx, &level, &dropped),
            SampleFormat::I32 => build::<i32>(&device, config, channels, tx, &level, &dropped),
            SampleFormat::U16 => build::<u16>(&device, config, channels, tx, &level, &dropped),
            SampleFormat::I8 => build::<i8>(&device, config, channels, tx, &level, &dropped),
            SampleFormat::U8 => build::<u8>(&device, config, channels, tx, &level, &dropped),
            SampleFormat::I24 => {
                build::<cpal::I24>(&device, config, channels, tx, &level, &dropped)
            }
            SampleFormat::U24 => {
                build::<cpal::U24>(&device, config, channels, tx, &level, &dropped)
            }
            SampleFormat::U32 => build::<u32>(&device, config, channels, tx, &level, &dropped),
            SampleFormat::I64 => build::<i64>(&device, config, channels, tx, &level, &dropped),
            SampleFormat::U64 => build::<u64>(&device, config, channels, tx, &level, &dropped),
            SampleFormat::F64 => build::<f64>(&device, config, channels, tx, &level, &dropped),
            other => Err(format!("the input format {other} is not supported")),
        }?;
        stream.play().map_err(|e| e.to_string())?;
        Ok(Self {
            _stream: stream,
            blocks: rx,
            sample_rate,
            channels,
            level,
            dropped,
        })
    }

    /// Moves what was recorded since the last call to the end of `out` (interleaved stereo).
    pub fn drain(&self, out: &mut Vec<f32>) {
        while let Ok((block, frames)) = self.blocks.try_recv() {
            out.extend_from_slice(&block[..frames * self.channels]);
        }
    }

    /// Stop the input stream before taking its final blocks, so a last completed callback is not
    /// dropped between draining and stopping the device.
    pub fn finish(self, out: &mut Vec<f32>) -> u64 {
        let Self {
            _stream,
            blocks,
            dropped,
            channels,
            ..
        } = self;
        drop(_stream);
        while let Ok((block, frames)) = blocks.try_recv() {
            out.extend_from_slice(&block[..frames * channels]);
        }
        dropped.load(Ordering::Relaxed)
    }

    /// The loudest sample since the last call (0 to 1).
    pub fn take_level(&self) -> f32 {
        f32::from_bits(self.level.swap(0, Ordering::Relaxed))
    }

    /// How many blocks were lost because they were not gathered in time.
    pub fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }
}

fn build<T>(
    device: &cpal::Device,
    config: StreamConfig,
    capture_channels: usize,
    tx: SyncSender<Block>,
    level: &Arc<AtomicU32>,
    dropped: &Arc<AtomicU64>,
) -> Result<Stream, String>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let channels = usize::from(config.channels).max(1);
    let level = level.clone();
    let dropped = dropped.clone();
    device
        .build_input_stream(
            config,
            move |data: &[T], _| {
                let peak = pack_channels(data, channels, capture_channels, |block| {
                    if let Err(TrySendError::Full(_)) = tx.try_send(block) {
                        dropped.fetch_add(1, Ordering::Relaxed);
                    }
                });
                level.fetch_max(peak.to_bits(), Ordering::Relaxed);
            },
            |e| tracing::warn!("recording: {e}"),
            None,
        )
        .map_err(|e| e.to_string())
}

/// Convert the callback's complete frames without allocation, including its partial final block.
#[cfg(test)]
fn pack_input<T>(data: &[T], channels: usize, send: impl FnMut(Block)) -> f32
where
    T: SizedSample,
    f32: FromSample<T>,
{
    pack_channels(data, channels, 2, send)
}

fn pack_channels<T>(
    data: &[T],
    channels: usize,
    capture_channels: usize,
    mut send: impl FnMut(Block),
) -> f32
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let channels = channels.max(1);
    let mut peak = 0.0f32;
    for chunk in data.chunks(BLOCK_FRAMES * channels) {
        let mut block: Block = ([0.0; BLOCK_FRAMES * MAX_CAPTURE_CHANNELS], 0);
        for frame in chunk.chunks_exact(channels) {
            for ch in 0..capture_channels {
                // In ordinary default stereo mode, mono is copied to both ears. An
                // explicit route is separately validated against the physical device.
                let v: f32 = (*frame.get(ch).unwrap_or(&frame[0])).to_sample();
                peak = peak.max(v.abs());
                block.0[block.1 * capture_channels + ch] = v;
            }
            block.1 += 1;
        }
        if block.1 != 0 {
            send(block);
        }
    }
    peak
}

/// Extract one track's stereo take from interleaved physical input frames.
pub fn route_stereo(
    samples: &[f32],
    channels: usize,
    route: Option<picasso_core::project::RecordingInput>,
) -> Result<Vec<f32>, String> {
    use picasso_core::project::RecordingInput;
    if channels == 0 || channels > MAX_CAPTURE_CHANNELS || !samples.len().is_multiple_of(channels) {
        return Err("invalid captured audio channels".into());
    }
    let (left, right) = match route {
        None => (0, usize::from(channels > 1)),
        Some(route) => {
            if route
                .required_channels()
                .is_none_or(|n| usize::from(n) > channels)
            {
                return Err("recording input is unavailable".into());
            }
            match route {
                RecordingInput::Mono { channel } => {
                    (usize::from(channel - 1), usize::from(channel - 1))
                }
                RecordingInput::Stereo { first } => (usize::from(first - 1), usize::from(first)),
            }
        }
    };
    Ok(samples
        .chunks_exact(channels)
        .flat_map(|frame| [frame[left], frame[right]])
        .collect())
}

/// A WAV file (32-bit float, stereo) of `samples` (interleaved) at `sample_rate`.
pub fn wav_file(samples: &[f32], sample_rate: u32) -> Option<Vec<u8>> {
    let frames = (samples.len() / 2) as u64;
    let mut out = crate::wav::header(crate::WavFormat::Float32, sample_rate, frames)?;
    crate::wav::encode(
        crate::WavFormat::Float32,
        &samples[..frames as usize * 2],
        &mut out,
    );
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_callback_keeps_every_frame_including_the_partial_final_block() {
        let mono: Vec<f32> = (0..(BLOCK_FRAMES + 13))
            .map(|n| n as f32 / 1000.0)
            .collect();
        let mut out = Vec::new();
        let mut sizes = Vec::new();
        let peak = pack_input(&mono, 1, |(block, frames)| {
            sizes.push(frames);
            out.extend_from_slice(&block[..frames * 2]);
        });
        assert_eq!(sizes, [BLOCK_FRAMES, 13]);
        assert_eq!(peak, mono[mono.len() - 1]);
        for (frame, sample) in out.chunks_exact(2).zip(&mono) {
            assert_eq!(frame, [*sample, *sample]);
        }
        assert_eq!(out.len(), mono.len() * 2);
        let surround = [0.2f32, -0.5, 0.9, 0.6, -0.8, 1.0, 0.2];
        out.clear();
        let peak = pack_input(&surround, 3, |(block, frames)| {
            out.extend_from_slice(&block[..frames * 2])
        });
        assert_eq!(out, [0.2, -0.5, 0.6, -0.8]);
        assert_eq!(peak, 0.8);
    }

    #[test]
    fn four_physical_input_channels_produce_distinct_synchronized_takes() {
        use picasso_core::project::RecordingInput;
        let source: Vec<f32> = (0..BLOCK_FRAMES + 7)
            .flat_map(|i| {
                let time = i as f32 * 0.0001;
                [time, -time, 0.4 + time, -0.5 - time]
            })
            .collect();
        let mut captured = Vec::new();
        pack_channels(&source, 4, 4, |(block, frames)| {
            captured.extend_from_slice(&block[..frames * 4])
        });
        assert_eq!(source, captured);
        let mono = route_stereo(&captured, 4, Some(RecordingInput::Mono { channel: 2 })).unwrap();
        let stereo = route_stereo(&captured, 4, Some(RecordingInput::Stereo { first: 3 })).unwrap();
        let default = route_stereo(&captured, 4, None).unwrap();
        for (((raw, m), s), d) in source
            .chunks_exact(4)
            .zip(mono.chunks_exact(2))
            .zip(stereo.chunks_exact(2))
            .zip(default.chunks_exact(2))
        {
            assert_eq!(m, [raw[1], raw[1]]);
            assert_eq!(s, [raw[2], raw[3]]);
            assert_eq!(d, [raw[0], raw[1]]);
        }
        assert!(route_stereo(&source, 4, Some(RecordingInput::Stereo { first: 4 })).is_err());
    }

    #[test]
    #[ignore = "requires PICASSO_TEST_RECORDING_INPUT pointing to a dedicated four-channel virtual capture device"]
    fn routed_test_input_really_opens_and_records_four_channels() {
        use picasso_core::project::RecordingInput;
        let id =
            std::env::var("PICASSO_TEST_RECORDING_INPUT").expect("explicit test capture input ID");
        let recorder =
            Recorder::start_routed_on(Some(&id), 4).expect("open explicit 4-channel input");
        let channels = recorder.channels;
        assert!(channels >= 4);
        let mut samples = Vec::new();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while samples.is_empty() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(5));
            recorder.drain(&mut samples);
        }
        let rate = recorder.sample_rate;
        let _dropped = recorder.finish(&mut samples);
        assert!(samples.len() >= channels && samples.len().is_multiple_of(channels));
        let one = route_stereo(
            &samples,
            channels,
            Some(RecordingInput::Mono { channel: 1 }),
        )
        .unwrap();
        let two = route_stereo(
            &samples,
            channels,
            Some(RecordingInput::Stereo { first: 3 }),
        )
        .unwrap();
        assert_eq!(one.len(), two.len());
        assert!(wav_file(&two, rate).is_some());
    }

    #[test]
    fn malformed_explicit_input_is_rejected_without_recording() {
        assert!(Recorder::start_on(Some("not-a-device-id")).is_err());
    }

    #[test]
    #[ignore = "requires PICASSO_TEST_RECORDING_INPUT pointing to a dedicated test capture device"]
    fn selected_test_input_really_opens_and_records_samples() {
        let id =
            std::env::var("PICASSO_TEST_RECORDING_INPUT").expect("explicit test capture input ID");
        let devices = input_devices().expect("enumerate input devices");
        assert!(devices.iter().any(|d| d.id == id), "{devices:?}");
        let recorder = Recorder::start_on(Some(&id)).expect("open the selected test device");
        let mut samples = Vec::new();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while samples.is_empty() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(5));
            recorder.drain(&mut samples);
        }
        let rate = recorder.sample_rate;
        let _dropped = recorder.finish(&mut samples);
        assert!(rate > 0);
        assert!(samples.len() >= 2 && samples.len() % 2 == 0);
        assert!(wav_file(&samples, rate).is_some());
    }

    #[test]
    fn a_take_is_written_as_a_wav_file() {
        let samples: Vec<f32> = (0..96).map(|i| i as f32 / 96.0).collect();
        let file = wav_file(&samples, 44_100).unwrap();
        assert_eq!(&file[..4], b"RIFF");
        assert_eq!(file.len(), 44 + 96 * 4);
        assert_eq!(
            u32::from_le_bytes([file[24], file[25], file[26], file[27]]),
            44_100
        );
    }
}
