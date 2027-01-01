//! Which clips sound at which sample, and adding them up.

use std::collections::HashMap;

use picasso_core::{MediaId, MediaSource, Project, MIN_GAIN_DB};

use crate::stretch::TimeStretch;

/// The sample rate of the mix.
pub const SAMPLE_RATE: u32 = 48_000;

/// Tracks whose level is measured; later tracks are mixed but not metered.
pub const METERED_TRACKS: usize = 64;

/// One clip that makes sound: where it sits on the timeline, what part of its file it plays and
/// how loud it is.
#[derive(Clone, Debug, PartialEq)]
pub struct ClipSound {
    pub media: MediaId,
    pub path: String,
    /// Index of the clip's track in the project.
    pub track: usize,
    /// A compound instance may route this leaf to a private intermediate bus, while the
    /// track index remains the outer track for stems and clip selection.
    pub route_override: Option<usize>,
    /// First sample on the timeline.
    pub start: u64,
    /// Number of samples.
    pub len: u64,
    /// First sample of the file that is played.
    pub source_in: u64,
    /// Samples of the file played per sample of the timeline (2.0 is twice as fast).
    pub speed: f32,
    /// Keep the pitch when the speed is not 1.0 (the sound is time-stretched). Off: the sound is
    /// resampled like tape, so a faster clip sounds higher. A reversed clip is stretched on the
    /// sound read backwards.
    pub preserve_pitch: bool,
    /// The clip's gain times its track's gain, as a factor.
    pub gain: f32,
    /// What the track's pan leaves of each channel (1.0 is all of it).
    pub left: f32,
    pub right: f32,
    /// Samples over which the sound rises at the start and falls at the end.
    pub fade_in: u64,
    pub fade_out: u64,
    /// How the two fades go.
    pub fade_curve: picasso_core::FadeCurve,
    /// Played backwards, from the end of what the clip uses.
    pub reverse: bool,
    /// Voice dip: where the sound is taken down.
    pub voice_dip: Option<VoiceDipPlan>,
    /// Fades and voice dips projected from nested clip timelines onto this leaf's output.
    pub mapped_envelopes: Vec<MappedEnvelope>,
}

/// One nested clip's gain envelope in its original timeline, evaluated at the real output time.
#[derive(Clone, Debug, PartialEq)]
pub struct MappedEnvelope {
    out_start: f64,
    origin: f64,
    rate: f64,
    clip_start: f64,
    duration: f64,
    fade_in: f64,
    fade_out: f64,
    curve: picasso_core::FadeCurve,
    voice_dip: Option<VoiceDipPlan>,
}

impl MappedEnvelope {
    fn gain(&self, output: u64) -> f32 {
        let local = self.origin + (output as f64 - self.out_start) * self.rate
            - if self.rate < 0.0 { 1.0 } else { 0.0 };
        let at = (local - self.clip_start).clamp(0.0, self.duration);
        let mut gain = 1.0f32;
        if self.fade_in > 0.0 {
            gain = gain.min(self.curve.gain((at / self.fade_in) as f32));
        }
        if self.fade_out > 0.0 {
            gain = gain.min(
                self.curve
                    .gain(((self.duration - at) / self.fade_out) as f32),
            );
        }
        if let Some(dip) = &self.voice_dip {
            gain *= picasso_core::voice_dip::voice_dip_factor(
                &dip.dips,
                dip.gain,
                dip.attack,
                dip.release,
                local.max(0.0).round() as u64,
            );
        }
        gain
    }
}

/// The voice dip of a clip's sound (`picasso_core::VoiceDip`) in samples of the timeline.
#[derive(Clone, Debug, PartialEq)]
pub struct VoiceDipPlan {
    /// (first sample, end sample) of each dip, in order.
    pub dips: Vec<(u64, u64)>,
    /// The factor at the bottom of a dip.
    pub gain: f32,
    pub attack: u64,
    pub release: u64,
}

impl VoiceDipPlan {
    /// The voice dip `voice_dip` of a clip, in samples.
    pub fn of(project: &Project, voice_dip: &picasso_core::VoiceDip) -> Self {
        let samples = |f: u64| frames_to_samples(project, f);
        Self {
            dips: voice_dip
                .dips
                .iter()
                .map(|&(a, b)| (samples(a), samples(b)))
                .collect(),
            gain: voice_dip.gain(),
            attack: samples(voice_dip.attack),
            release: samples(voice_dip.release),
        }
    }
}

impl ClipSound {
    /// A clip at full level, centred, without fades.
    pub fn plain(media: MediaId, path: &str, start: u64, len: u64, source_in: u64) -> Self {
        Self {
            media,
            path: path.to_string(),
            track: 0,
            route_override: None,
            start,
            len,
            source_in,
            speed: 1.0,
            preserve_pitch: false,
            gain: 1.0,
            left: 1.0,
            right: 1.0,
            fade_in: 0,
            fade_out: 0,
            fade_curve: picasso_core::FadeCurve::Straight,
            reverse: false,
            voice_dip: None,
            mapped_envelopes: Vec::new(),
        }
    }

    /// How much of the sound is left `at` samples into the clip: the fades, as a factor.
    fn envelope(&self, at: u64) -> f32 {
        let mut e = 1.0f32;
        if at < self.fade_in {
            e = e.min(self.fade_curve.gain(at as f32 / self.fade_in as f32));
        }
        let remaining = self.len.saturating_sub(at);
        if remaining < self.fade_out {
            e = e.min(
                self.fade_curve
                    .gain(remaining as f32 / self.fade_out as f32),
            );
        }
        if let Some(voice_dip) = &self.voice_dip {
            e *= picasso_core::voice_dip::voice_dip_factor(
                &voice_dip.dips,
                voice_dip.gain,
                voice_dip.attack,
                voice_dip.release,
                self.start.saturating_add(at),
            );
        }
        for nested in &self.mapped_envelopes {
            e *= nested.gain(self.start.saturating_add(at));
        }
        e
    }
}

/// Every sounding clip of a project, a snapshot for the audio thread.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BusPlan {
    pub id: u64,
    pub parent: Option<usize>,
    pub gain: [f32; 2],
    pub fx: picasso_core::TrackFx,
    /// Optional compound-instance boundary/envelope, evaluated after internal inserts.
    pub clip_gate: Option<((u64,u64),MappedEnvelope)>,
    /// Meter the outer track after its instance-local summing graph.
    pub meter_track: Option<usize>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AudioPlan {
    pub clips: Vec<ClipSound>,
    /// The EQ and dynamics of each track, by its index in the project.
    pub tracks: Vec<picasso_core::TrackFx>,
    /// Child-before-parent stereo output buses. Empty means all tracks route to Main.
    pub buses: Vec<BusPlan>,
    pub track_outputs: Vec<Option<usize>>,
}

/// Gives the samples of a file, never waiting: what is not decoded yet is silence.
pub trait SampleSource {
    /// Adds `gain` times the stereo samples of `media`, starting at `source_sample` of the file,
    /// to `out` (interleaved, so `out.len() / 2` samples). Returns false when some of them were
    /// not available yet (they were left silent).
    fn add_samples(
        &self,
        media: MediaId,
        path: &str,
        source_sample: u64,
        gain: f32,
        out: &mut [f32],
    ) -> bool;
}

/// Where timeline frame `frames` is, in samples of the mix.
pub fn frames_to_samples(project: &Project, frames: u64) -> u64 {
    let fps = project.fps;
    let n = u128::from(frames) * u128::from(SAMPLE_RATE) * u128::from(fps.den)
        / u128::from(fps.num.max(1));
    u64::try_from(n).unwrap_or(u64::MAX)
}

/// Decibels as a factor; the quietest setting is silence.
fn db_to_gain(db: f32) -> f32 {
    if db <= MIN_GAIN_DB {
        0.0
    } else {
        10f32.powf(db / 20.0)
    }
}

/// The clips of `project` that make sound: enabled clips on unmuted tracks (only the soloed
/// ones when any track is soloed) whose media is a video or an audio file and whose sound is
/// on (a picture whose sound has a linked clip of its own is silent), with their gain, fades
/// and the pan of their track. (Whether such a file has sound is only known when it is
/// decoded.)
pub fn plan(project: &Project) -> AudioPlan {
    let mut clips = Vec::new();
    let mut buses: Vec<_> = project.audio_buses.iter().collect();
    let depth = |id: u64| {
        let mut next = Some(id);
        let mut n = 0usize;
        while let Some(id) = next {
            if n > picasso_core::project::MAX_AUDIO_BUSES {
                break;
            }
            next = project.audio_bus(id).and_then(|b| b.parent);
            n += 1;
        }
        n
    };
    buses.sort_by_key(|b| std::cmp::Reverse(depth(b.id)));
    let index = |id| buses.iter().position(|b| b.id == id);
    let mut bus_plans: Vec<BusPlan> = buses
        .iter()
        .map(|b| BusPlan {
            id: b.id,
            parent: b.parent.and_then(index),
            gain: b.gain(),
            fx: b.fx.clone(),
            ..Default::default()
        })
        .collect();
    let mut track_outputs: Vec<Option<usize>> = project
        .tracks
        .iter()
        .map(|t| t.audio_output.and_then(index))
        .collect();
    let mut graph_tracks = vec![None; project.tracks.len()];
    let mut nested_dsp_required=HashMap::new();
    // Solo: when any track is soloed, the others fall silent.
    let soloed = project.any_soloed();
    for (index, track) in project
        .tracks
        .iter()
        .enumerate()
        .filter(|(_, t)| !t.muted && (!soloed || t.solo))
    {
        // A balance control: the pan lowers the channel it points away from.
        let left = if track.pan > 0.0 {
            1.0 - track.pan
        } else {
            1.0
        };
        let right = if track.pan < 0.0 {
            1.0 + track.pan
        } else {
            1.0
        };
        // A frozen clip holds a picture; it has no sound.
        for (ci, clip) in track
            .clips
            .iter()
            .enumerate()
            .filter(|(_, c)| c.enabled && c.sound && !c.freeze)
        {
            let Some(item) = project.media(clip.media) else {
                continue;
            };
            let path = match &item.source {
                MediaSource::Video { path } | MediaSource::Audio { path } => path,
                MediaSource::Compound { timeline, .. } => {
                    let audio = clip.audio.sanitized(clip.duration);
                    let gain = db_to_gain(audio.gain_db) * db_to_gain(track.gain_db);
                    let outer = Outer {
                        index,
                        gain,
                        left,
                        right,
                        route: None,
                        pitch_lock: false,
                    };
                    let identity = AudioMap::identity(project, clip);
                    let map = identity.through(project, clip);
                    let envelopes = vec![mapped_envelope(project, clip, identity)];
                    // Only expand a DSP graph when it is needed. Old plain/retimed projects
                    // retain their exact affine mapping. Live DSP follows the mapped source clock.
                    // A bounded fallback keeps audio audible.
                    if *nested_dsp_required.entry(*timeline).or_insert_with(||nested_has_dsp(project,*timeline,1)) {
                        let before_buses=bus_plans.len();
                        let before_clips=clips.len();
                        let old_output=track_outputs[index];
                        let existing=graph_tracks[index];
                        let parent=existing.or_else(|| add_virtual_bus(&mut bus_plans,BusPlan{
                            parent:old_output, gain:[1.0;2], fx:track.fx.clone(),meter_track:Some(index),..Default::default()
                        }));
                        let expanded=parent.and_then(|parent| {
                            let stage=add_virtual_bus(&mut bus_plans,BusPlan{
                                parent:Some(parent),gain:[gain*left,gain*right],
                                clip_gate:Some(((identity.start.round() as u64,identity.end.round() as u64),envelopes[0].clone())),..Default::default()
                            })?;
                            nested_dsp_sounds(project,*timeline,map,(index,stage,clip.audio.compound_pitch_lock),1,&mut bus_plans,&mut clips).then_some(parent)
                        });
                        if let Some(parent)=expanded {
                            graph_tracks[index]=Some(parent);
                            track_outputs[index]=Some(parent);
                            continue;
                        }
                        bus_plans.truncate(before_buses);
                        clips.truncate(before_clips);
                    }
                    nested_sounds(project, *timeline, map, &Outer{pitch_lock:clip.audio.compound_pitch_lock,..outer}, &envelopes, 1, &mut clips);
                    continue;
                }
                _ => continue,
            };
            let audio = clip.audio.sanitized(clip.duration);
            // A transition at either end: the sound plays on past the cut and cross-fades.
            let before = ci
                .checked_sub(1)
                .and_then(|i| track.clips.get(i))
                .and_then(|l| picasso_core::transition_frames(l, clip));
            let after = track
                .clips
                .get(ci + 1)
                .and_then(|r| picasso_core::transition_frames(clip, r));
            let (early, late) = if clip.reverse {
                (0, 0)
            } else {
                (
                    before.map_or(0, |f| (f / 2).min(clip.source_in).min(clip.start)),
                    after.map_or(0, |f| f - f / 2),
                )
            };
            clips.push(ClipSound {
                media: clip.media,
                path: path.clone(),
                track: index,
                route_override: None,
                start: frames_to_samples(project, clip.start - early),
                len: frames_to_samples(project,clip.end().saturating_add(late)).saturating_sub(frames_to_samples(project,clip.start-early)),
                source_in: frames_to_samples(
                    project,
                    clip.source_in - clip.source_frames(early).min(clip.source_in),
                ),
                speed: clip.speed,
                preserve_pitch: true,
                gain: db_to_gain(audio.gain_db) * db_to_gain(track.gain_db),
                left,
                right,
                fade_in: frames_to_samples(
                    project,
                    before.map_or(audio.fade_in, |f| f.max(audio.fade_in)),
                ),
                fade_out: frames_to_samples(
                    project,
                    after.map_or(audio.fade_out, |f| f.max(audio.fade_out)),
                ),
                fade_curve: audio.fade_curve,
                reverse: clip.reverse,
                voice_dip: clip
                    .voice_dip
                    .as_ref()
                    .map(|d| VoiceDipPlan::of(project, d)),
                mapped_envelopes: Vec::new(),
            });
        }
    }
    sort_buses(&mut bus_plans,&mut track_outputs,&mut clips);
    AudioPlan {
        clips,
        buses: bus_plans,
        track_outputs,
        // A muted (or not soloed) track must not emit FX-generated noise or a stale tail.
        tracks: project
            .tracks
            .iter()
            .enumerate()
            .map(|(index,t)| {
                if graph_tracks[index].is_some() { Default::default() }
                else if !t.muted && (!soloed || t.solo) && t.gain_db > MIN_GAIN_DB {
                    t.fx.clone()
                } else {
                    Default::default()
                }
            })
            .collect(),
    }
}

/// What a compound clip passes on to the sounds inside it.
struct Outer {
    index: usize,
    gain: f32,
    left: f32,
    right: f32,
    route: Option<usize>,
    pitch_lock: bool,
}

/// Continuous affine mapping from the final output sample boundaries to a nested timeline's
/// sample boundaries. A negative slope reverses playback. We round only final leaf boundaries,
/// not every nesting step, so nested speed changes compose rather than drift.
#[derive(Clone, Copy)]
struct AudioMap {
    start: f64,
    end: f64,
    origin: f64,
    rate: f64,
}
impl AudioMap {
    fn at(self, t: f64) -> f64 {
        self.origin + (t - self.start) * self.rate
    }
    fn identity(project: &Project, clip: &picasso_core::Clip) -> Self {
        let start = frames_to_samples(project, clip.start) as f64;
        Self {
            start,
            end: frames_to_samples(project,clip.end()) as f64,
            origin: start,
            rate: 1.0,
        }
    }
    /// Restrict this output interval to the part inside a nested clip's local timeline interval.
    fn crop(self, a: f64, b: f64) -> Option<Self> {
        if !(self.rate.is_finite() && self.rate != 0.0) {
            return None;
        }
        let ga = self.start + (a - self.origin) / self.rate;
        let gb = self.start + (b - self.origin) / self.rate;
        let start = self.start.max(ga.min(gb));
        let end = self.end.min(ga.max(gb));
        (end > start).then_some(Self {
            start,
            end,
            origin: self.at(start),
            rate: self.rate,
        })
    }
    /// Compose the existing mapping with the selected clip's source offset/rate/direction.
    fn through(self, project: &Project, clip: &picasso_core::Clip) -> Self {
        let start = frames_to_samples(project, clip.start) as f64;
        let duration = frames_to_samples(project,clip.end()) as f64 - start;
        let speed = f64::from(clip.speed);
        let direction = if clip.reverse { -speed } else { speed };
        let source = frames_to_samples(project, clip.source_in) as f64
            + if clip.reverse { duration * speed } else { 0.0 };
        Self {
            origin: source + (self.origin - start) * direction,
            rate: self.rate * direction,
            ..self
        }
    }
}

fn mapped_envelope(project: &Project, clip: &picasso_core::Clip, map: AudioMap) -> MappedEnvelope {
    let audio = clip.audio.sanitized(clip.duration);
    MappedEnvelope {
        out_start: map.start,
        origin: map.origin,
        rate: map.rate,
        clip_start: frames_to_samples(project, clip.start) as f64,
        duration: frames_to_samples(project,clip.end()).saturating_sub(frames_to_samples(project,clip.start)) as f64,
        fade_in: frames_to_samples(project, audio.fade_in) as f64,
        fade_out: frames_to_samples(project, audio.fade_out) as f64,
        curve: audio.fade_curve,
        voice_dip: clip
            .voice_dip
            .as_ref()
            .map(|d| VoiceDipPlan::of(project, d)),
    }
}

/// Flatten nested source intervals to real editable leaf clips. Compounds use constant-rate
/// varispeed (including reverse) on their sound when retimed; ordinary file clips inside a
/// normal-speed compound retain the usual pitch-preserving playback. No audio is fabricated.
fn nested_sounds(
    project: &Project,
    timeline: u64,
    map: AudioMap,
    to: &Outer,
    envelopes: &[MappedEnvelope],
    depth: u32,
    clips: &mut Vec<ClipSound>,
) {
    if depth > 8 || !map.rate.is_finite() || map.rate == 0.0 || clips.len() >= 100_000 {
        return;
    }
    let Some(tracks) = project.timeline_tracks(timeline) else {
        return;
    };
    let soloed = tracks.iter().any(|t| t.solo);
    for track in tracks.iter().filter(|t| !t.muted && (!soloed || t.solo)) {
        let bus = project.bus_gain(track.audio_output);
        let left = to.left
            * bus[0]
            * if track.pan > 0.0 {
                1.0 - track.pan
            } else {
                1.0
            };
        let right = to.right
            * bus[1]
            * if track.pan < 0.0 {
                1.0 + track.pan
            } else {
                1.0
            };
        for clip in track
            .clips
            .iter()
            .filter(|c| c.enabled && c.sound && !c.freeze)
        {
            if clips.len() >= 100_000 {
                return;
            }
            let clip_start = frames_to_samples(project, clip.start) as f64;
            let clip_end = frames_to_samples(project,clip.end()) as f64;
            let Some(cropped) = map.crop(clip_start, clip_end) else {
                continue;
            };
            let Some(item) = project.media(clip.media) else {
                continue;
            };
            let audio = clip.audio.sanitized(clip.duration);
            let gain = to.gain * db_to_gain(audio.gain_db) * db_to_gain(track.gain_db);
            let mut mapped_envelopes = envelopes.to_vec();
            mapped_envelopes.push(mapped_envelope(project, clip, cropped));
            let through = cropped.through(project, clip);
            match &item.source {
                MediaSource::Video { path } | MediaSource::Audio { path } => {
                    let start = cropped.start.round() as u64;
                    let end = cropped.end.round() as u64;
                    if end <= start {
                        continue;
                    }
                    let lo = through
                        .at(start as f64)
                        .min(through.at(end as f64))
                        .max(0.0);
                    let speed = through.rate.abs() as f32;
                    if !speed.is_finite() || speed <= 0.0 {
                        continue;
                    }
                    clips.push(ClipSound {
                        media: clip.media,
                        path: path.clone(),
                        track: to.index,
                        route_override: to.route,
                        start,
                        len: end - start,
                        source_in: lo.round() as u64,
                        speed,
                        preserve_pitch: to.pitch_lock || map.rate == 1.0,
                        gain,
                        left,
                        right,
                        fade_in: 0,
                        fade_out: 0,
                        fade_curve: audio.fade_curve,
                        reverse: through.rate < 0.0,
                        voice_dip: None,
                        mapped_envelopes,
                    });
                }
                MediaSource::Compound { timeline, .. } => {
                    let to = Outer {
                        index: to.index,
                        gain,
                        left,
                        right,
                        route: to.route,
                        pitch_lock: to.pitch_lock || clip.audio.compound_pitch_lock,
                    };
                    nested_sounds(
                        project,
                        *timeline,
                        through,
                        &to,
                        &mapped_envelopes,
                        depth + 1,
                        clips,
                    );
                }
                _ => {}
            }
        }
    }
}

const MAX_NESTED_AUDIO_NODES:usize=256;

fn add_virtual_bus(buses:&mut Vec<BusPlan>,mut node:BusPlan)->Option<usize>{
    if buses.len()>=MAX_NESTED_AUDIO_NODES{return None;}
    let mut id=u64::MAX-buses.len() as u64;
    while buses.iter().any(|b|b.id==id){id=id.saturating_sub(1);}
    node.id=id;
    let at=buses.len();
    buses.push(node);
    Some(at)
}

fn sort_buses(buses:&mut Vec<BusPlan>,outputs:&mut [Option<usize>],clips:&mut [ClipSound]){
    let depth=|mut i:usize|{
        let mut depth=0;
        while let Some(next)=buses.get(i).and_then(|b|b.parent){
            depth+=1;if depth>buses.len(){break;} i=next;
        }
        depth
    };
    let mut order:Vec<_>=(0..buses.len()).collect();
    order.sort_by_key(|i|std::cmp::Reverse(depth(*i)));
    let mut remap=vec![0;order.len()];
    for (new,&old) in order.iter().enumerate(){remap[old]=new;}
    let original=std::mem::take(buses);
    *buses=order.into_iter().map(|old|{
        let mut node=original[old].clone();
        node.parent=node.parent.and_then(|p|remap.get(p).copied());
        node
    }).collect();
    for route in outputs.iter_mut().chain(clips.iter_mut().map(|c|&mut c.route_override)){
        *route=route.and_then(|i|remap.get(i).copied());
    }
}

fn nested_has_dsp(project:&Project,timeline:u64,_depth:u32)->bool{
    let mut pending=vec![timeline];
    let mut visited=std::collections::HashSet::new();
    while let Some(timeline)=pending.pop(){
        if !visited.insert(timeline){continue;}
        let Some(tracks)=project.timeline_tracks(timeline)else{continue;};
        for track in tracks.iter().filter(|t|!t.muted){
            if !track.fx.is_plain(){return true;}
            let mut route=track.audio_output;
            for _ in 0..picasso_core::project::MAX_AUDIO_BUSES {
                let Some(bus)=route.and_then(|id|project.audio_bus(id)) else{break;};
                if !bus.fx.is_plain(){return true;}
                route=bus.parent;
            }
            for clip in track.clips.iter().filter(|c|c.enabled&&c.sound){
                if let Some(MediaSource::Compound{timeline,..})=project.media(clip.media).map(|m|&m.source){
                    if !visited.contains(timeline){pending.push(*timeline);}
                }
            }
        }
    }
    false
}

/// Internal inserts run in playback time (including delays and reverbs); automation
/// follows the compound source clock in either direction and at any finite rate.
fn instance_fx(fx:&picasso_core::TrackFx,map:AudioMap)->picasso_core::TrackFx{
    let mut fx=fx.clone();
    let start=map.start.round().max(0.0) as u64;
    let end=map.end.round().max(0.0) as u64;
    let correction=if map.rate<0.0 {1.0} else {0.0};
    let local_at=|output:u64| (map.at(output as f64)-correction).round().max(0.0) as u64;
    for lane in &mut fx.automation{
        let first=lane.value_at(local_at(start));
        let last=lane.value_at(local_at(end));
        let mut keys:Vec<_>=lane.keys.iter().filter_map(|key|{
            let output=map.start+(key.sample as f64+correction-map.origin)/map.rate;
            let sample=output.round().max(0.0) as u64;
            (output>=start as f64 && output<=end as f64).then_some(picasso_core::AudioFxKey{sample,value:key.value})
        }).collect();
        keys.sort_by_key(|key|key.sample);
        keys.dedup_by_key(|key|key.sample);
        // Only add an anchor if a source key was cropped; otherwise constant endpoint
        // extrapolation already preserves the original lane and the key limit.
        if lane.keys.iter().any(|key| map.start+(key.sample as f64+correction-map.origin)/map.rate<start as f64) {
            if let Some(value)=first{
                if keys.first().is_none_or(|key|key.sample!=start) {
                    keys.insert(0,picasso_core::AudioFxKey{sample:start,value});
                }
            }
        }
        if lane.keys.iter().any(|key| map.start+(key.sample as f64+correction-map.origin)/map.rate>end as f64) {
            if let Some(value)=last{
                if keys.last().is_none_or(|key|key.sample!=end) {
                    keys.push(picasso_core::AudioFxKey{sample:end,value});
                }
            }
        }
        lane.keys=keys;
    }
    fx
}

fn nested_bus_route(project:&Project,id:Option<u64>,destination:usize,map:AudioMap,buses:&mut Vec<BusPlan>,local:&mut HashMap<u64,usize>,depth:usize)->Option<usize>{
    let Some(id)=id else{return Some(destination);};
    if depth>picasso_core::project::MAX_AUDIO_BUSES{return None;}
    if let Some(index)=local.get(&id){return Some(*index);}
    let bus=project.audio_bus(id)?;
    let parent=nested_bus_route(project,bus.parent,destination,map,buses,local,depth+1)?;
    let index=add_virtual_bus(buses,BusPlan{parent:Some(parent),gain:bus.gain(),fx:instance_fx(&bus.fx,map),..Default::default()})?;
    local.insert(id,index);
    Some(index)
}

/// Instance-local processing graph: each inner track and bus receives its own FX state; the
/// outer clip level/fades are applied to the combined child output, then the outer track inserts.
fn nested_dsp_sounds(project:&Project,timeline:u64,map:AudioMap,(owner,destination,pitch_lock):(usize,usize,bool),depth:u32,buses:&mut Vec<BusPlan>,clips:&mut Vec<ClipSound>)->bool{
    if depth>8 || !map.rate.is_finite() || map.rate==0.0 || clips.len()>=100_000{return false;}
    let Some(tracks)=project.timeline_tracks(timeline)else{return false;};
    let mut local=HashMap::new();
    let solo=tracks.iter().any(|t|t.solo);
    for track in tracks.iter().filter(|t|!t.muted&&(!solo||t.solo)){
        if !track.clips.iter().any(|c|c.enabled&&c.sound&&!c.freeze&&map.crop(frames_to_samples(project,c.start) as f64,frames_to_samples(project,c.end()) as f64).is_some()){continue;}
        let Some(parent)=nested_bus_route(project,track.audio_output,destination,map,buses,&mut local,0)else{return false;};
        let Some(track_bus)=add_virtual_bus(buses,BusPlan{parent:Some(parent),gain:[1.0;2],fx:instance_fx(&track.fx,map),..Default::default()})else{return false;};
        let balance=[1.0-track.pan.max(0.0),1.0+track.pan.min(0.0)];
        for clip in track.clips.iter().filter(|c|c.enabled&&c.sound&&!c.freeze){
            if clips.len()>=100_000{return false;}
            let first=frames_to_samples(project,clip.start) as f64;
            let Some(crop)=map.crop(first,frames_to_samples(project,clip.end()) as f64)else{continue;};
            let Some(item)=project.media(clip.media)else{continue;};
            let start=crop.start.round() as u64;let end=crop.end.round() as u64;
            if end<=start{continue;}
            let through=crop.through(project,clip);
            let audio=clip.audio.sanitized(clip.duration);
            let gain=db_to_gain(audio.gain_db)*db_to_gain(track.gain_db);
            let envelope=mapped_envelope(project,clip,crop);
            match &item.source{
                MediaSource::Video{path}|MediaSource::Audio{path}=>{
                    let speed=through.rate.abs() as f32;
                    if speed<=0.0||!speed.is_finite(){continue;}
                    clips.push(ClipSound{media:clip.media,path:path.clone(),track:owner,route_override:Some(track_bus),start,len:end-start,
                        source_in:through.at(start as f64).min(through.at(end as f64)).max(0.0).round() as u64,
                        speed,preserve_pitch:pitch_lock || map.rate==1.0,gain,left:balance[0],right:balance[1],fade_in:0,fade_out:0,fade_curve:audio.fade_curve,
                        reverse:through.rate<0.0,voice_dip:None,mapped_envelopes:vec![envelope]});
                }
                MediaSource::Compound{timeline,..}=>{
                    let Some(stage)=add_virtual_bus(buses,BusPlan{parent:Some(track_bus),gain:[gain*balance[0],gain*balance[1]],clip_gate:Some(((start,end),envelope)),..Default::default()})else{return false;};
                    if !nested_dsp_sounds(project,*timeline,through,(owner,stage,pitch_lock || clip.audio.compound_pitch_lock),depth+1,buses,clips){return false;}
                }
                _=>{}
            }
        }
    }
    true
}

/// Mixes blocks of the timeline. It keeps its buffer between blocks, so mixing does not
/// allocate once the buffer is big enough.
pub struct Mixer {
    scratch: Vec<f32>,
    /// The file's samples before they are resampled to another speed.
    source_buf: Vec<f32>,
    /// The loudest left and right sample of each track in the last block mixed.
    pub track_peaks: [[f32; 2]; METERED_TRACKS],
    /// The tracks with effects are mixed here first, then shaped, then added to the mix.
    track_bufs: Vec<Vec<f32>>,
    /// Intermediate stereo sums, processed once in topological order.
    bus_bufs: Vec<Vec<f32>>,
    bus_bounds: Vec<Option<(u64,u64)>>,
    bus_dsp: Vec<(u64, crate::dsp::TrackDsp)>,
    /// First audible sample and final sample of each track, reused between blocks.
    track_bounds: Vec<Option<(u64, u64)>>,
    last_end: Option<u64>,
    /// The effects' memory, by track index.
    pub track_dsp: Vec<crate::dsp::TrackDsp>,
    /// Time stretchers of the clips that keep their pitch, with the block they were last used in.
    stretchers: HashMap<StretchKey, (TimeStretch, u64)>,
    block: u64,
}

/// Which clip a stretcher belongs to: its file, track, place, start in the file and speed.
type StretchKey = (MediaId, usize, u64, u64, u32);

/// Speeds the pitch is kept for; outside them (a freeze, a blur of sound) the clip plays like tape.
const STRETCH_SPEEDS: std::ops::RangeInclusive<f32> = 0.1..=16.0;

impl Default for Mixer {
    fn default() -> Self {
        Self {
            scratch: Vec::new(),
            source_buf: Vec::new(),
            track_peaks: [[0.0; 2]; METERED_TRACKS],
            track_bufs: Vec::new(),
            bus_bufs: Vec::new(),
            bus_bounds: Vec::new(),
            bus_dsp: Vec::new(),
            track_bounds: Vec::new(),
            last_end: None,
            track_dsp: Vec::new(),
            stretchers: HashMap::new(),
            block: 0,
        }
    }
}

impl Mixer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Rebuild the relevant recent effect history before a trimmed offline render. The warm-up
    /// is never written to output; it is bounded by the track decay limit and can be cancelled.
    /// Real-time seeks do not invoke this blocking path.
    pub fn warm_up(
        &mut self,
        plan: &AudioPlan,
        source: &impl SampleSource,
        from: u64,
        mut proceed: impl FnMut() -> bool,
    ) -> bool {
        if from == 0 {
            return true;
        }
        let seconds = plan
            .tracks
            .iter()
            .enumerate()
            .filter(|(index, fx)| {
                !fx.is_plain()
                    && plan
                        .clips
                        .iter()
                        .any(|clip| clip.track == *index && clip.start < from)
            })
            .map(|(_, fx)| fx.natural_tail_seconds().max(0.5))
            .fold(0.0f64, f64::max)
            + plan.buses.iter().filter(|bus| !bus.fx.is_plain() && bus.gain != [0.0;2])
                .map(|bus| bus.fx.natural_tail_seconds().max(0.5)).sum::<f64>();
        if seconds == 0.0 {
            return true;
        }
        const BLOCK: u64 = 4800;
        let warm = (seconds * f64::from(SAMPLE_RATE)).ceil() as u64;
        let mut at = from.saturating_sub(warm) / BLOCK * BLOCK;
        let mut scratch = vec![0.0; BLOCK as usize * 2];
        while at < from {
            if !proceed() {
                return false;
            }
            let count = (from - at).min(BLOCK);
            self.mix(plan, source, at, &mut scratch[..count as usize * 2]);
            at += count;
        }
        true
    }

    /// Mixes the timeline from sample `from` into `out` (interleaved stereo; it is overwritten).
    /// Returns false when some sound was not decoded yet.
    pub fn mix(
        &mut self,
        plan: &AudioPlan,
        source: &impl SampleSource,
        from: u64,
        out: &mut [f32],
    ) -> bool {
        self.mix_cached(plan,source,from,out,&[])
    }

    /// Cached tracks are post-insert / pre-bus. Route them through the same live bus DSP
    /// after summing, never cache a nonlinear bus independently for each source track.
    pub(crate) fn mix_cached(&mut self, plan:&AudioPlan, source:&impl SampleSource, from:u64, out:&mut [f32], cached:&[(usize,Vec<f32>)]) -> bool {
        out.fill(0.0);
        self.block = self.block.wrapping_add(1);
        self.track_peaks = [[0.0; 2]; METERED_TRACKS];
        // A seek must not play echo/reverb memory from an unrelated timeline position.
        if self.last_end.is_some_and(|last| last != from) {
            for dsp in &mut self.track_dsp {
                *dsp = Default::default();
            }
            for (_,dsp) in &mut self.bus_dsp { *dsp = Default::default(); }
            self.stretchers.clear();
        }
        self.last_end = Some(from.saturating_add((out.len() / 2) as u64));
        self.track_bounds.clear();
        self.track_bounds.resize(plan.tracks.len(), None);
        for clip in &plan.clips {
            if clip.gain <= 0.0 || clip.len == 0 {
                continue;
            }
            if let Some(bounds) = self.track_bounds.get_mut(clip.track) {
                let end = clip.start.saturating_add(clip.len);
                *bounds = Some(bounds.map_or((clip.start, end), |(first, last)| {
                    (first.min(clip.start), last.max(end))
                }));
            }
        }
        // Tracks with effects get a buffer of their own (kept between blocks).
        let shaped = |t: usize| plan.tracks.get(t).is_some_and(|f| !f.is_plain());
        if self.track_bufs.len() < plan.tracks.len() {
            self.track_bufs.resize_with(plan.tracks.len(), Vec::new);
            self.track_dsp
                .resize_with(plan.tracks.len(), crate::dsp::TrackDsp::default);
        }
        for (t, buf) in self.track_bufs.iter_mut().enumerate() {
            if shaped(t) {
                buf.clear();
                buf.resize(out.len(), 0.0);
            }
        }
        self.bus_bufs.resize_with(plan.buses.len(), Vec::new);
        self.bus_bounds.clear();
        self.bus_bounds.resize(plan.buses.len(), None);
        self.bus_dsp.resize_with(plan.buses.len(), || (0,Default::default()));
        for (i,bus) in plan.buses.iter().enumerate() {
            if self.bus_dsp[i].0 != bus.id {
                self.bus_dsp[i] = (bus.id,Default::default());
            }
        }
        for buf in &mut self.bus_bufs {
            buf.clear();
            buf.resize(out.len(), 0.0);
        }
        let frames = (out.len() / 2) as u64;
        let to = from.saturating_add(frames);
        let mut complete = true;
        let merge_bounds = |old: Option<(u64,u64)>, first:u64,last:u64|
            Some(old.map_or((first,last), |(a,b)| (a.min(first),b.max(last))));
        for (t, route) in plan.track_outputs.iter().enumerate() {
            if let (Some(bus),Some((first,last)))=(route.and_then(|i| self.bus_bounds.get_mut(i)), self.track_bounds.get(t).copied().flatten()) {
                let tail = if to >= last { plan.tracks.get(t).map_or(0, |f| (f.natural_tail_seconds()*f64::from(SAMPLE_RATE)).ceil() as u64) } else {0};
                *bus=merge_bounds(*bus,first,last.saturating_add(tail));
            }
        }
        for clip in &plan.clips{
            if clip.gain<=0.0 || clip.len==0{continue;}
            if let Some(bounds)=clip.route_override.and_then(|i|self.bus_bounds.get_mut(i)){
                *bounds=merge_bounds(*bounds,clip.start,clip.start.saturating_add(clip.len));
            }
        }
        let is_cached = |track:usize| cached.iter().any(|(t,_)| *t==track);
        for clip in &plan.clips {
            if is_cached(clip.track) { continue; }
            let end = clip.start.saturating_add(clip.len);
            if clip.start >= to || end <= from {
                continue;
            }
            // The part of the block this clip covers.
            let first = clip.start.max(from);
            let last = end.min(to);
            let dst = ((first - from) * 2) as usize;
            let n = ((last - first) * 2) as usize;
            let target: &mut [f32] = if let Some(index)=clip.route_override {
                let Some(bus)=self.bus_bufs.get_mut(index)else{continue;};
                if let Some(bounds)=self.bus_bounds.get_mut(index){ *bounds=merge_bounds(*bounds,clip.start,end); }
                bus
            } else { match self.track_bufs.get_mut(clip.track) {
                Some(buf) if shaped(clip.track) => buf,
                _ => plan
                    .track_outputs
                    .get(clip.track)
                    .copied()
                    .flatten()
                    .and_then(|bus| self.bus_bufs.get_mut(bus))
                    .map_or(&mut *out, |buf| buf.as_mut_slice()),
            }};
            let Some(window) = target.get_mut(dst..dst + n) else {
                continue;
            };
            self.scratch.clear();
            self.scratch.resize(n, 0.0);
            // Where in the file the first sample of this part comes from.
            let at = clip.source_in as f64 + (first - clip.start) as f64 * f64::from(clip.speed);
            let (base, frac) = (at.floor() as u64, (at - at.floor()) as f32);
            let stretch =
                clip.preserve_pitch && clip.speed != 1.0 && STRETCH_SPEEDS.contains(&clip.speed);
            // The product of nested rates can exceed a single clip's 20x maximum. Read sparse
            // sample pairs at high rates rather than allocating a huge contiguous source window.
            if clip.speed > picasso_core::MAX_SPEED {
                let speed = f64::from(clip.speed);
                for (i, frame) in self.scratch.chunks_exact_mut(2).enumerate() {
                    let offset = (first - clip.start) as f64 + i as f64;
                    let position = if clip.reverse {
                        clip.source_in as f64 + clip.len as f64 * speed - offset * speed - 1.0
                    } else {
                        clip.source_in as f64 + offset * speed
                    };
                    let position = position.max(clip.source_in as f64);
                    let mut pair = [0.0f32; 4];
                    complete &= source.add_samples(
                        clip.media,
                        &clip.path,
                        position.floor() as u64,
                        1.0,
                        &mut pair,
                    );
                    let frac = position.fract() as f32;
                    for channel in 0..2 {
                        frame[channel] = pair[channel] * (1.0 - frac) + pair[channel + 2] * frac;
                    }
                }
            } else if clip.reverse && !stretch {
                // Read the stretch of the file the part spans, then walk it from its end.
                let samples = n / 2;
                let speed = f64::from(clip.speed);
                let total = clip.len as f64 * speed;
                let hi = clip.source_in as f64 + total - (first - clip.start) as f64 * speed;
                let lo = (hi - samples as f64 * speed).max(clip.source_in as f64);
                let base = lo.floor() as u64;
                let wanted = (hi - base as f64).ceil() as usize + 2;
                self.source_buf.clear();
                self.source_buf.resize(wanted * 2, 0.0);
                complete &=
                    source.add_samples(clip.media, &clip.path, base, 1.0, &mut self.source_buf);
                let top = hi - base as f64 - 1.0;
                for (i, frame) in self.scratch.chunks_exact_mut(2).enumerate() {
                    let x = (top - i as f64 * speed).max(0.0);
                    let (i0, w) = (x as usize, x.fract() as f32);
                    for (c, v) in frame.iter_mut().enumerate() {
                        let a = self.source_buf.get(i0 * 2 + c).copied().unwrap_or(0.0);
                        let b = self.source_buf.get(i0 * 2 + 2 + c).copied().unwrap_or(a);
                        *v = a * (1.0 - w) + b * w;
                    }
                }
            } else if stretch {
                // Time-stretched: the pitch stays while the clip runs faster or slower. A
                // reversed clip is stretched on the sound read backwards: sample `j` of that
                // sound is the file's sample `top - j`, so going forward in it is going back in
                // the file.
                let key = (
                    clip.media,
                    clip.track,
                    clip.start,
                    clip.source_in,
                    clip.speed.to_bits(),
                );
                let entry = self
                    .stretchers
                    .entry(key)
                    .or_insert_with(|| (TimeStretch::new(), 0));
                entry.1 = self.block;
                let speed = f64::from(clip.speed);
                let reversed = clip.reverse;
                let origin = if reversed { 0.0 } else { clip.source_in as f64 };
                let top = (clip.source_in as f64 + clip.len as f64 * speed).round() as i64 - 1;
                let mut got_all = true;
                let mut fetch = |first: i64, buf: &mut [f32]| {
                    // Before the start of the file there is silence.
                    let skip = if first < 0 {
                        (first.unsigned_abs() as usize).min(buf.len() / 2)
                    } else {
                        0
                    };
                    got_all &= source.add_samples(
                        clip.media,
                        &clip.path,
                        first.max(0) as u64,
                        1.0,
                        &mut buf[skip * 2..],
                    );
                };
                let mut backwards = Vec::new();
                let mut read = |first: i64, buf: &mut [f32]| {
                    if !reversed {
                        fetch(first, buf);
                        return;
                    }
                    let frames = buf.len() / 2;
                    backwards.clear();
                    backwards.resize(buf.len(), 0.0);
                    fetch(top - first - (frames as i64 - 1), &mut backwards);
                    for (i, frame) in buf.chunks_exact_mut(2).enumerate() {
                        let from = (frames - 1 - i) * 2;
                        frame.copy_from_slice(&backwards[from..from + 2]);
                    }
                };
                entry.0.render(
                    (first - clip.start) as i64,
                    &mut self.scratch,
                    &|o| origin + o as f64 * speed,
                    &mut read,
                );
                complete &= got_all;
            } else if clip.speed == 1.0 && frac == 0.0 {
                complete &=
                    source.add_samples(clip.media, &clip.path, base, 1.0, &mut self.scratch);
            } else {
                // Read what the part spans, then take samples from it `speed` apart.
                let samples = n / 2;
                let wanted = (frac + samples as f32 * clip.speed).ceil() as usize + 2;
                self.source_buf.clear();
                self.source_buf.resize(wanted * 2, 0.0);
                complete &=
                    source.add_samples(clip.media, &clip.path, base, 1.0, &mut self.source_buf);
                for (i, frame) in self.scratch.chunks_exact_mut(2).enumerate() {
                    let x = frac + i as f32 * clip.speed;
                    let (i0, w) = (x as usize, x.fract());
                    for (c, v) in frame.iter_mut().enumerate() {
                        let a = self.source_buf.get(i0 * 2 + c).copied().unwrap_or(0.0);
                        let b = self.source_buf.get(i0 * 2 + 2 + c).copied().unwrap_or(a);
                        *v = a * (1.0 - w) + b * w;
                    }
                }
            }
            let mut peak = [0.0f32; 2];
            for (i, (frame, dry)) in window
                .chunks_exact_mut(2)
                .zip(self.scratch.chunks_exact(2))
                .enumerate()
            {
                let level = clip.gain * clip.envelope(first - clip.start + i as u64);
                let (l, r) = (dry[0] * level * clip.left, dry[1] * level * clip.right);
                frame[0] += l;
                frame[1] += r;
                peak[0] = peak[0].max(l.abs());
                peak[1] = peak[1].max(r.abs());
            }
            if let Some(p) = self.track_peaks.get_mut(clip.track) {
                p[0] = p[0].max(peak[0]);
                p[1] = p[1].max(peak[1]);
            }
        }
        let block = self.block;
        self.stretchers.retain(|_, v| v.1 == block);
        for (t, fx) in plan.tracks.iter().enumerate() {
            if is_cached(t) { continue; }
            if fx.is_plain() {
                if let Some(d) = self.track_dsp.get_mut(t) {
                    d.reduction_db = 0.0;
                }
                continue;
            }
            let (Some(buf), Some(dsp)) = (self.track_bufs.get_mut(t), self.track_dsp.get_mut(t))
            else {
                continue;
            };
            let Some((first, last)) = self.track_bounds.get(t).copied().flatten() else {
                *dsp = Default::default();
                continue;
            };
            // Process zero input during the bounded decay. Do not feed or hear effects on an
            // empty track, before its first clip, or indefinitely after the last clip (vinyl
            // noise and similar effects could otherwise play through an unrelated video's tail).
            let block_end = from.saturating_add(frames);
            // No need to scan parameter keyframes for the conservative decay bound while audio
            // is still inside the track's edit. Only the terminal block and tail need it.
            let tail = if block_end >= last {
                (fx.natural_tail_seconds() * f64::from(SAMPLE_RATE)).ceil() as u64
            } else {
                0
            };
            let stop = last.saturating_add(tail);
            if from >= stop || block_end <= first {
                *dsp = Default::default();
                continue;
            }
            let begin = first.saturating_sub(from).min(frames) as usize * 2;
            let end = stop.saturating_sub(from).min(frames) as usize * 2;
            let Some(part) = buf.get_mut(begin..end) else {
                continue;
            };
            dsp.process_at(fx, from.saturating_add((begin / 2) as u64), part);
            let fade = (tail / 10).min(u64::from(SAMPLE_RATE) / 20);
            let fade_start = stop.saturating_sub(fade);
            let mut peak = [0.0f32; 2];
            let target = plan
                .track_outputs
                .get(t)
                .copied()
                .flatten()
                .and_then(|bus| self.bus_bufs.get_mut(bus))
                .map_or(&mut *out, |buf| buf.as_mut_slice());
            for (i, (o, v)) in target[begin..end].iter_mut().zip(part.iter()).enumerate() {
                let at = from.saturating_add(((begin + i) / 2) as u64);
                let gain = if fade > 0 && at >= fade_start {
                    stop.saturating_sub(at + 1) as f32 / fade as f32
                } else {
                    1.0
                };
                let value = v * gain;
                *o += value;
                peak[i % 2] = peak[i % 2].max(value.abs());
            }
            if let Some(p) = self.track_peaks.get_mut(t) {
                *p = peak;
            }
            if block_end >= stop {
                *dsp = Default::default();
            }
        }
        // Post-insert cached samples are added to their actual destinations before bus DSP,
        // with pre-bus track metering. This is equivalent to processing those tracks live.
        if let Some(offset)=usize::try_from(from).ok().and_then(|n| n.checked_mul(2)) {
            for (track,samples) in cached {
                let Some(samples)=samples.get(offset..) else {continue;};
                let target=plan.track_outputs.get(*track).copied().flatten().and_then(|i|self.bus_bufs.get_mut(i)).map_or(&mut *out,|buf|buf.as_mut_slice());
                let mut peak=[0.0f32;2];
                for (i,(dst,sample)) in target.iter_mut().zip(samples).enumerate() {
                    *dst+=*sample;
                    peak[i%2]=peak[i%2].max(sample.abs());
                }
                if let Some(p)=self.track_peaks.get_mut(*track) {*p=peak;}
            }
        }
        // Every bus processes the combined input once, then routes its post-insert stereo sum.
        for (i,bus) in plan.buses.iter().enumerate() {
            let (done,later)=self.bus_bufs.split_at_mut(i+1);
            let current=&mut done[i];
            let dsp=&mut self.bus_dsp[i].1;
            if bus.gain == [0.0;2] { *dsp=Default::default(); continue; }
            if let Some((first,last))=self.bus_bounds[i] {
                let tail=if to>=last { (bus.fx.natural_tail_seconds()*f64::from(SAMPLE_RATE)).ceil() as u64 } else {0};
                let stop=last.saturating_add(tail);
                if let Some(parent)=bus.parent.filter(|p| *p>i && *p<plan.buses.len()) {
                    let (first,stop)=bus.clip_gate.as_ref().map_or((first,stop),|((a,b),_)|(first.max(*a),stop.min(*b)));
                    if first<stop{self.bus_bounds[parent]=merge_bounds(self.bus_bounds[parent],first,stop);}
                }
                if !bus.fx.is_plain() {
                    if from>=stop || to<=first {
                        *dsp=Default::default();
                        current.fill(0.0);
                        continue;
                    }
                    let begin=first.saturating_sub(from).min(frames) as usize*2;
                    let end=stop.saturating_sub(from).min(frames) as usize*2;
                    current[..begin].fill(0.0);
                    current[end..].fill(0.0);
                    dsp.process_at(&bus.fx,from.saturating_add((begin/2) as u64),&mut current[begin..end]);
                    let fade=(tail/10).min(u64::from(SAMPLE_RATE)/20);
                    if fade>0 {
                        let fade_start=stop.saturating_sub(fade);
                        for (j,v) in current[begin..end].iter_mut().enumerate() {
                            let at=from.saturating_add(((begin+j)/2) as u64);
                            if at>=fade_start { *v*=stop.saturating_sub(at+1) as f32/fade as f32; }
                        }
                    }
                    if to>=stop { *dsp=Default::default(); }
                } else { *dsp=Default::default(); }
            } else if !bus.fx.is_plain() {
                *dsp=Default::default();
                current.fill(0.0);
                continue;
            }
            let target=match bus.parent {
                None=>&mut *out,
                Some(parent) if parent>i && parent<plan.buses.len()=>later[parent-i-1].as_mut_slice(),
                Some(_)=>continue,
            };
            let mut peak=[0.0f32;2];
            for (j,(o,v)) in target.iter_mut().zip(current.iter()).enumerate() {
                let at=from.saturating_add((j/2) as u64);
                let gate=bus.clip_gate.as_ref().map_or(1.0,|((a,b),env)|if at>=*a&&at<*b{env.gain(at)}else{0.0});
                let value=*v*bus.gain[j%2]*gate;
                *o+=value;
                peak[j%2]=peak[j%2].max(value.abs());
            }
            if let Some(p)=bus.meter_track.and_then(|t|self.track_peaks.get_mut(t)){*p=peak;}
        }
        complete
    }
}

/// Mixes one block with a fresh [`Mixer`] (for tests and one-off use).
pub fn mix_block(plan: &AudioPlan, source: &impl SampleSource, from: u64, out: &mut [f32]) -> bool {
    Mixer::new().mix(plan, source, from, out)
}

/// Why a mixdown stopped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MixdownError {
    /// `progress` asked to stop.
    Cancelled,
    /// `sink` failed (the file could not be written).
    Sink(String),
}

/// Mixes the timeline from sample `from` up to `to` in blocks and hands each block (interleaved
/// stereo) to `sink`. `progress` gets the samples done and the total, and returns false to stop.
/// Returns the number of samples mixed.
pub fn mixdown(
    plan: &AudioPlan,
    source: &impl SampleSource,
    from: u64,
    to: u64,
    mut sink: impl FnMut(&[f32]) -> Result<(), String>,
    mut progress: impl FnMut(u64, u64) -> bool,
) -> Result<u64, MixdownError> {
    const BLOCK: u64 = 4800;
    let total = to.saturating_sub(from);
    let mut mixer = Mixer::new();
    let mut block = Vec::new();
    let mut done = 0;
    if total > 0 && !mixer.warm_up(plan, source, from, || progress(0, total)) {
        return Err(MixdownError::Cancelled);
    }
    while done < total {
        let n = BLOCK.min(total - done);
        block.clear();
        block.resize((n * 2) as usize, 0.0);
        mixer.mix(plan, source, from + done, &mut block);
        sink(&block).map_err(MixdownError::Sink)?;
        done += n;
        if !progress(done, total) {
            return Err(MixdownError::Cancelled);
        }
    }
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;
    use picasso_core::{ClipAudio, Command, Outcome};

    #[test]
    fn compound_insert_automation_follows_cropped_forward_and_reverse_source_clock() {
        let mut fx=picasso_core::TrackFx::default();
        fx.automation.push(picasso_core::AudioFxLane {
            effect:0,knob:0,kind:picasso_core::AudioEffectKind::Limiter,
            keys:vec![
                picasso_core::AudioFxKey{sample:0,value:0.0},
                picasso_core::AudioFxKey{sample:1000,value:10.0},
                picasso_core::AudioFxKey{sample:2000,value:20.0},
                picasso_core::AudioFxKey{sample:3000,value:30.0},
            ],
        });
        for map in [
            AudioMap{start:500.0,end:1500.0,origin:500.0,rate:2.0},
            AudioMap{start:500.0,end:1500.0,origin:2501.0,rate:-2.0},
            AudioMap{start:500.0,end:1500.0,origin:100.0,rate:0.5},
            AudioMap{start:500.0,end:1500.0,origin:600.0,rate:-0.5},
        ] {
            let mapped=instance_fx(&fx,map);
            for output in (500..=1500).step_by(25) {
                let source=(map.at(output as f64)-if map.rate<0.0 {1.0}else{0.0}).round().max(0.0) as u64;
                let expected=fx.automation[0].value_at(source).unwrap();
                let actual=mapped.automation[0].value_at(output).unwrap();
                assert!((actual-expected).abs()<0.011,"rate {} sample {output}: {actual} vs {expected}",map.rate);
            }
            assert!(mapped.automation[0].keys.len()<=picasso_core::MAX_AUDIO_FX_KEYS);
        }
    }

    /// A source where every file is a constant: its media id as the sample value.
    struct Constant;

    impl SampleSource for Constant {
        fn add_samples(&self, media: MediaId, _: &str, _: u64, gain: f32, out: &mut [f32]) -> bool {
            for s in out.iter_mut() {
                *s += media.0 as f32 * gain;
            }
            true
        }
    }

    /// A source whose sample at position n is the number n, in both channels.
    struct Ramp;

    impl SampleSource for Ramp {
        fn add_samples(&self, _: MediaId, _: &str, from: u64, gain: f32, out: &mut [f32]) -> bool {
            for (i, frame) in out.chunks_exact_mut(2).enumerate() {
                frame[0] += (from + i as u64) as f32 * gain;
                frame[1] += (from + i as u64) as f32 * gain;
            }
            true
        }
    }

    /// A source that has nothing decoded.
    struct Nothing;

    impl SampleSource for Nothing {
        fn add_samples(&self, _: MediaId, _: &str, _: u64, _: f32, _: &mut [f32]) -> bool {
            false
        }
    }

    fn video(p: &mut Project, name: &str) -> MediaId {
        let Outcome::Media(m) = (Command::AddMedia {
            name: name.into(),
            source: MediaSource::Video {
                path: format!("{name}.mp4"),
            },
            length: Some(1000),
            default_duration: 48,
        })
        .apply(p)
        .unwrap() else {
            panic!()
        };
        m
    }

    fn left(out: &[f32]) -> Vec<f32> {
        out.chunks_exact(2).map(|f| f[0]).collect()
    }

    #[test]
    fn only_enabled_clips_on_unmuted_tracks_that_are_video_make_sound() {
        let mut p = Project::new("t");
        let v = video(&mut p, "a");
        let solid = {
            let Outcome::Media(m) = (Command::AddMedia {
                name: "s".into(),
                source: MediaSource::ColorBars,
                length: None,
                default_duration: 48,
            })
            .apply(&mut p)
            .unwrap() else {
                panic!()
            };
            m
        };
        let (v1, v2) = (p.tracks[0].id, p.tracks[1].id);
        let add = |p: &mut Project, track, media, start| {
            let Outcome::Clip(c) = (Command::AddClip {
                track,
                media,
                start,
                duration: None,
                with_sound: false,
            })
            .apply(p)
            .unwrap() else {
                panic!()
            };
            c
        };
        let c1 = add(&mut p, v1, v, 0);
        add(&mut p, v1, solid, 100);
        add(&mut p, v2, v, 0);
        assert_eq!(plan(&p).clips.len(), 2, "the bars have no sound");
        Command::SetClipEnabled {
            clip: c1,
            enabled: false,
        }
        .apply(&mut p)
        .unwrap();
        assert_eq!(plan(&p).clips.len(), 1);
        p.tracks[1].muted = true;
        assert!(plan(&p).clips.is_empty());
    }

    #[test]
    fn solo_silences_the_tracks_that_are_not_soloed() {
        let mut p = Project::new("t");
        let m = video(&mut p, "a");
        let (v1, v2) = (p.tracks[0].id, p.tracks[1].id);
        for track in [v1, v2] {
            Command::AddClip {
                track,
                media: m,
                start: 0,
                duration: None,
                with_sound: false,
            }
            .apply(&mut p)
            .unwrap();
        }
        assert_eq!(plan(&p).clips.len(), 2);
        Command::SetTrackSolo {
            track: v2,
            solo: true,
        }
        .apply(&mut p)
        .unwrap();
        let mix = plan(&p);
        assert_eq!(mix.clips.len(), 1, "only the soloed track is heard");
        assert_eq!(mix.clips[0].track, 1);
        Command::SetTrackSolo {
            track: v2,
            solo: false,
        }
        .apply(&mut p)
        .unwrap();
        assert_eq!(plan(&p).clips.len(), 2, "unsoloing brings the rest back");
        // Mute still wins over solo.
        Command::SetTrackSolo {
            track: v2,
            solo: true,
        }
        .apply(&mut p)
        .unwrap();
        Command::SetTrackMuted {
            track: v2,
            muted: true,
        }
        .apply(&mut p)
        .unwrap();
        assert!(plan(&p).clips.is_empty());
    }

    #[test]
    fn a_clip_is_placed_in_samples_at_the_project_rate() {
        let mut p = Project::new("t");
        let m = video(&mut p, "a");
        let v1 = p.tracks[0].id;
        Command::AddClip {
            track: v1,
            media: m,
            start: 24,
            duration: Some(48),
            with_sound: false,
        }
        .apply(&mut p)
        .unwrap();
        let c = &plan(&p).clips[0];
        // 24 fps: 24 frames are one second.
        assert_eq!((c.start, c.len, c.source_in), (48_000, 96_000, 0));
    }

    #[test]
    fn the_plan_carries_gain_fades_and_pan() {
        let mut p = Project::new("t");
        let m = video(&mut p, "a");
        let v1 = p.tracks[0].id;
        let Outcome::Clip(clip) = (Command::AddClip {
            track: v1,
            media: m,
            start: 0,
            duration: Some(48),
            with_sound: false,
        })
        .apply(&mut p)
        .unwrap() else {
            panic!()
        };
        Command::SetClipAudio {
            clip,
            audio: ClipAudio {
                gain_db: -6.0,
                fade_in: 12,
                fade_out: 24,
                ..ClipAudio::default()
            },
        }
        .apply(&mut p)
        .unwrap();
        Command::SetTrackMix {
            track: v1,
            gain_db: -6.0,
            pan: 0.5,
        }
        .apply(&mut p)
        .unwrap();
        let c = &plan(&p).clips[0];
        // -6 dB twice is about a quarter; the pan lowers the left channel by half.
        assert!((c.gain - 0.2512).abs() < 0.001, "{}", c.gain);
        assert_eq!((c.left, c.right), (0.5, 1.0));
        assert_eq!((c.fade_in, c.fade_out), (24_000, 48_000));
        // The quietest setting is silence, not a very quiet sound.
        Command::SetTrackMix {
            track: v1,
            gain_db: -60.0,
            pan: 0.0,
        }
        .apply(&mut p)
        .unwrap();
        assert_eq!(plan(&p).clips[0].gain, 0.0);
    }

    #[test]
    fn a_block_gets_only_the_part_each_clip_covers_and_overlaps_add_up() {
        let mut half = ClipSound::plain(MediaId(10), "", 6, 10, 0);
        half.gain = 0.5;
        let plan = AudioPlan {
            clips: vec![ClipSound::plain(MediaId(1), "", 4, 4, 0), half],
            ..Default::default()
        };
        // Samples 2..12 (10 samples, 20 numbers).
        let mut out = vec![9.9; 20];
        assert!(mix_block(&plan, &Constant, 2, &mut out));
        // 2,3: nothing. 4,5: clip 1. 6,7: clip 1 + clip 2. 8..11: clip 2.
        assert_eq!(
            left(&out),
            [0.0, 0.0, 1.0, 1.0, 6.0, 6.0, 5.0, 5.0, 5.0, 5.0]
        );
    }

    #[test]
    fn fades_follow_the_clip_not_the_block() {
        let mut c = ClipSound::plain(MediaId(1), "", 0, 10, 0);
        c.fade_in = 4;
        c.fade_out = 5;
        let plan = AudioPlan {
            clips: vec![c],
            ..Default::default()
        };
        // The same samples mixed as one block and as two blocks are the same.
        let mut whole = vec![0.0; 20];
        mix_block(&plan, &Constant, 0, &mut whole);
        let mut parts = vec![0.0; 20];
        let mut mixer = Mixer::new();
        mixer.mix(&plan, &Constant, 0, &mut parts[..8]);
        mixer.mix(&plan, &Constant, 4, &mut parts[8..]);
        assert_eq!(whole, parts);
        let l = left(&whole);
        // Rising over 4 samples, flat, then falling over the last 5.
        assert_eq!(l[0], 0.0);
        assert!((l[2] - 0.5).abs() < 1e-6);
        assert_eq!(l[4], 1.0);
        assert_eq!(l[5], 1.0);
        assert!((l[7] - 0.6).abs() < 1e-6 && (l[9] - 0.2).abs() < 1e-6);
    }

    #[test]
    fn the_voice_dip_follows_the_timeline_not_the_clip_and_the_block() {
        // The clip starts at sample 4; the dip is samples 10 to 14 of the timeline, with a ramp
        // of 2 down and 2 up, to a quarter.
        let mut c = ClipSound::plain(MediaId(1), "", 4, 20, 0);
        c.voice_dip = Some(VoiceDipPlan {
            dips: vec![(10, 14)],
            gain: 0.25,
            attack: 2,
            release: 2,
        });
        let plan = AudioPlan {
            clips: vec![c],
            ..Default::default()
        };
        // 30 stereo samples, mixed as one block and as two.
        let mut whole = vec![0.0; 60];
        mix_block(&plan, &Constant, 0, &mut whole);
        let mut parts = vec![0.0; 60];
        let mut mixer = Mixer::new();
        mixer.mix(&plan, &Constant, 0, &mut parts[..28]);
        mixer.mix(&plan, &Constant, 14, &mut parts[28..]);
        assert_eq!(whole, parts);
        let l = left(&whole);
        // Silence before the clip, then full level up to the ramp (at 8), halfway down at 9.
        assert_eq!(l[3], 0.0);
        assert_eq!(l[7], 1.0);
        assert!((l[9] - 0.625).abs() < 1e-6, "{}", l[9]);
        assert_eq!((l[10], l[13], l[14]), (0.25, 0.25, 0.25));
        assert!((l[15] - 0.625).abs() < 1e-6, "{}", l[15]);
        assert_eq!(l[16], 1.0);
        // Without the dips the clip is as before.
        let mut plain = vec![0.0; 60];
        let free = AudioPlan {
            clips: vec![ClipSound::plain(MediaId(1), "", 4, 20, 0)],
            ..Default::default()
        };
        mix_block(&free, &Constant, 0, &mut plain);
        assert_eq!(left(&plain)[12], 1.0);
    }

    #[test]
    fn a_clip_with_a_voice_dip_in_the_project_is_planned_with_it() {
        let mut p = Project::new("t");
        let m = video(&mut p, "a");
        let v1 = p.tracks[0].id;
        let Outcome::Clip(clip) = (Command::AddClip {
            track: v1,
            media: m,
            start: 0,
            duration: None,
            with_sound: false,
        })
        .apply(&mut p)
        .unwrap() else {
            panic!()
        };
        assert_eq!(plan(&p).clips[0].voice_dip, None);
        Command::SetVoiceDip {
            clip,
            voice_dip: Some(picasso_core::VoiceDip {
                dips: vec![(30, 60)],
                reduce_db: -6.0,
                attack: 3,
                release: 6,
            }),
        }
        .apply(&mut p)
        .unwrap();
        let voice_dip = plan(&p).clips[0]
            .voice_dip
            .clone()
            .expect("the clip is dipped");
        // In samples: frames times samples per frame.
        let per_frame = frames_to_samples(&p, 1);
        assert_eq!(voice_dip.dips, vec![(30 * per_frame, 60 * per_frame)]);
        assert_eq!(
            (voice_dip.attack, voice_dip.release),
            (3 * per_frame, 6 * per_frame)
        );
        assert!((voice_dip.gain - 0.501_187).abs() < 1e-4);
        // Taking it away, or setting dips that are all empty, clears it.
        Command::SetVoiceDip {
            clip,
            voice_dip: None,
        }
        .apply(&mut p)
        .unwrap();
        assert_eq!(plan(&p).clips[0].voice_dip, None);
        Command::SetVoiceDip {
            clip,
            voice_dip: Some(picasso_core::VoiceDip {
                dips: vec![(5, 5)],
                reduce_db: -6.0,
                attack: 0,
                release: 0,
            }),
        }
        .apply(&mut p)
        .unwrap();
        assert_eq!(plan(&p).clips[0].voice_dip, None);
    }

    #[test]
    fn a_fade_follows_its_curve() {
        use picasso_core::FadeCurve;
        // A fade in over 10 samples of a constant sound at full level: the left channel is the
        // gain of the shape at each sample.
        let run = |shape: FadeCurve| {
            let mut c = ClipSound::plain(MediaId(1), "", 0, 20, 0);
            c.fade_in = 10;
            c.fade_curve = shape;
            let plan = AudioPlan {
                clips: vec![c],
                ..Default::default()
            };
            let mut out = vec![0.0; 40];
            mix_block(&plan, &Constant, 0, &mut out);
            left(&out)
        };
        let linear = run(FadeCurve::Straight);
        assert!((linear[5] - 0.5).abs() < 1e-6);
        let equal = run(FadeCurve::EvenPower);
        assert!(
            (equal[5] - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-4,
            "{}",
            equal[5]
        );
        let slow = run(FadeCurve::LateRise);
        assert!(
            slow[5] < 0.2 && slow[9] < linear[9],
            "{} {}",
            slow[5],
            slow[9]
        );
        // After the fade every shape is at full level, and at the start at none.
        for shape in FadeCurve::ALL {
            let l = run(shape);
            assert_eq!(l[0], 0.0, "{shape:?}");
            assert_eq!(l[12], 1.0, "{shape:?}");
        }
        // A fade out reads the shape backwards: the last sample is the quietest.
        let mut c = ClipSound::plain(MediaId(1), "", 0, 20, 0);
        c.fade_out = 10;
        c.fade_curve = FadeCurve::EvenPower;
        let plan = AudioPlan {
            clips: vec![c],
            ..Default::default()
        };
        let mut out = vec![0.0; 40];
        mix_block(&plan, &Constant, 0, &mut out);
        let l = left(&out);
        assert_eq!(l[9], 1.0);
        assert!(
            (l[15] - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-4,
            "{}",
            l[15]
        );
        assert!(l[19] < 0.2);
    }

    #[test]
    fn pan_and_the_meters_apply_per_track() {
        let mut a = ClipSound::plain(MediaId(1), "", 0, 4, 0);
        a.left = 0.5;
        a.track = 0;
        let mut b = ClipSound::plain(MediaId(2), "", 0, 4, 0);
        b.track = 2;
        b.gain = 0.5;
        let plan = AudioPlan {
            clips: vec![a, b],
            ..Default::default()
        };
        let mut out = vec![0.0; 8];
        let mut mixer = Mixer::new();
        mixer.mix(&plan, &Constant, 0, &mut out);
        // Left: 1 * 0.5 + 2 * 0.5; right: 1 + 1.
        assert_eq!(&out[..2], &[1.5, 2.0]);
        assert_eq!(mixer.track_peaks[0], [0.5, 1.0]);
        assert_eq!(mixer.track_peaks[1], [0.0, 0.0]);
        assert_eq!(mixer.track_peaks[2], [1.0, 1.0]);
    }

    #[test]
    fn missing_sound_is_silence_and_is_reported() {
        let plan = AudioPlan {
            clips: vec![ClipSound::plain(MediaId(1), "", 0, 100, 0)],
            ..Default::default()
        };
        let mut out = vec![1.0; 8];
        assert!(!mix_block(&plan, &Nothing, 0, &mut out));
        assert!(out.iter().all(|s| *s == 0.0));
        // Beyond the clip nothing is missing.
        assert!(mix_block(&plan, &Nothing, 1000, &mut out));
    }

    #[test]
    fn a_mixdown_is_the_same_as_mixing_in_one_go() {
        let mut c = ClipSound::plain(MediaId(3), "", 100, 12_000, 0);
        c.fade_in = 500;
        c.fade_out = 700;
        let plan = AudioPlan {
            clips: vec![c],
            ..Default::default()
        };
        let mut mixed = Vec::new();
        let mut reports = Vec::new();
        let n = mixdown(
            &plan,
            &Constant,
            0,
            15_000,
            |block| {
                mixed.extend_from_slice(block);
                Ok(())
            },
            |done, total| {
                reports.push((done, total));
                true
            },
        )
        .unwrap();
        assert_eq!((n, mixed.len()), (15_000, 30_000));
        let mut whole = vec![0.0; 30_000];
        mix_block(&plan, &Constant, 0, &mut whole);
        assert_eq!(mixed, whole);
        assert_eq!(reports.last(), Some(&(15_000, 15_000)));
        // A stop request and a failing sink both end it.
        let stop = mixdown(&plan, &Constant, 0, 15_000, |_| Ok(()), |d, _| d < 5000);
        assert_eq!(stop, Err(MixdownError::Cancelled));
        let fail = mixdown(
            &plan,
            &Constant,
            0,
            15_000,
            |_| Err("disk full".into()),
            |_, _| true,
        );
        assert_eq!(fail, Err(MixdownError::Sink("disk full".into())));
    }

    /// A 440 Hz tone.
    struct Tone;

    impl SampleSource for Tone {
        fn add_samples(&self, _: MediaId, _: &str, from: u64, gain: f32, out: &mut [f32]) -> bool {
            for (i, frame) in out.chunks_exact_mut(2).enumerate() {
                let n = (from + i as u64) as f64;
                let v =
                    (2.0 * std::f64::consts::PI * 440.0 * n / f64::from(SAMPLE_RATE)).sin() as f32;
                frame[0] += v * gain;
                frame[1] += v * gain;
            }
            true
        }
    }

    /// Zero crossings per second of the left channel.
    fn hertz(out: &[f32]) -> f64 {
        let left: Vec<f32> = out.chunks_exact(2).map(|f| f[0]).collect();
        let up = left
            .windows(2)
            .filter(|w| w[0] < 0.0 && w[1] >= 0.0)
            .count();
        up as f64 * f64::from(SAMPLE_RATE) / left.len() as f64
    }

    #[test]
    fn a_faster_clip_keeps_its_pitch_unless_asked_to_play_like_tape() {
        let mut clip = ClipSound::plain(MediaId(1), "", 0, 96_000, 10_000);
        clip.speed = 1.5;
        let play = |preserve: bool| {
            let mut c = clip.clone();
            c.preserve_pitch = preserve;
            let plan = AudioPlan {
                clips: vec![c],
                ..Default::default()
            };
            let mut mixer = Mixer::new();
            let mut all = Vec::new();
            // the way playback asks for it: block after block
            for b in 0..10 {
                let mut out = vec![0.0; 4800 * 2];
                mixer.mix(&plan, &Tone, 20_000 + b * 4800, &mut out);
                all.extend(out);
            }
            all
        };
        assert!((hertz(&play(true)) - 440.0).abs() < 15.0);
        assert!((hertz(&play(false)) - 660.0).abs() < 15.0);
    }

    #[test]
    fn a_reversed_faster_clip_keeps_its_pitch_unless_asked_to_play_like_tape() {
        let mut clip = ClipSound::plain(MediaId(1), "", 0, 96_000, 10_000);
        clip.speed = 1.5;
        clip.reverse = true;
        let play = |preserve: bool| {
            let mut c = clip.clone();
            c.preserve_pitch = preserve;
            let plan = AudioPlan {
                clips: vec![c],
                ..Default::default()
            };
            let mut mixer = Mixer::new();
            let mut all = Vec::new();
            for b in 0..10 {
                let mut out = vec![0.0; 4800 * 2];
                mixer.mix(&plan, &Tone, 20_000 + b * 4800, &mut out);
                all.extend(out);
            }
            all
        };
        assert!(
            (hertz(&play(true)) - 440.0).abs() < 15.0,
            "{}",
            hertz(&play(true))
        );
        assert!((hertz(&play(false)) - 660.0).abs() < 15.0);
        // Slower too, and never silent or with the wrong level.
        let mut slow = clip.clone();
        slow.speed = 0.75;
        slow.preserve_pitch = true;
        let plan = AudioPlan {
            clips: vec![slow],
            ..Default::default()
        };
        let mut mixer = Mixer::new();
        let mut all = Vec::new();
        for b in 0..10 {
            let mut out = vec![0.0; 4800 * 2];
            mixer.mix(&plan, &Tone, 20_000 + b * 4800, &mut out);
            all.extend(out);
        }
        assert!((hertz(&all) - 440.0).abs() < 15.0, "{}", hertz(&all));
        let peak = all.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!((0.8..=1.2).contains(&peak), "peak {peak}");
    }

    #[test]
    fn a_reversed_stretched_clip_plays_the_file_backwards() {
        /// A ramp that rises with the file: sample n is n / 200000.
        struct Ramp;
        impl SampleSource for Ramp {
            fn add_samples(
                &self,
                _: MediaId,
                _: &str,
                from: u64,
                gain: f32,
                out: &mut [f32],
            ) -> bool {
                for (i, frame) in out.chunks_exact_mut(2).enumerate() {
                    let v = (from + i as u64) as f32 / 200_000.0;
                    frame[0] += v * gain;
                    frame[1] += v * gain;
                }
                true
            }
        }
        let mut clip = ClipSound::plain(MediaId(1), "", 0, 48_000, 10_000);
        clip.speed = 2.0;
        clip.reverse = true;
        clip.preserve_pitch = true;
        let plan = AudioPlan {
            clips: vec![clip],
            ..Default::default()
        };
        let mut mixer = Mixer::new();
        let mut all = Vec::new();
        for b in 0..10 {
            let mut out = vec![0.0; 4800 * 2];
            mixer.mix(&plan, &Ramp, b * 4800, &mut out);
            all.extend(out);
        }
        // Played backwards the ramp falls: the start is higher than the end.
        let left: Vec<f32> = all.chunks_exact(2).map(|f| f[0]).collect();
        let mean = |r: std::ops::Range<usize>| left[r.clone()].iter().sum::<f32>() / r.len() as f32;
        assert!(
            mean(4000..8000) > mean(40000..44000) + 0.1,
            "{} vs {}",
            mean(4000..8000),
            mean(40000..44000)
        );
    }

    #[test]
    fn a_stretcher_lives_only_while_its_clip_is_heard() {
        let mut clip = ClipSound::plain(MediaId(1), "", 0, 96_000, 10_000);
        clip.speed = 1.5;
        clip.preserve_pitch = true;
        let plan = AudioPlan {
            clips: vec![clip],
            ..Default::default()
        };
        let mut mixer = Mixer::new();
        let mut out = vec![0.0; 4800 * 2];
        mixer.mix(&plan, &Tone, 0, &mut out);
        assert_eq!(mixer.stretchers.len(), 1);
        // a block where the clip is not heard drops its stretcher
        mixer.mix(&plan, &Tone, 200_000, &mut out);
        assert!(mixer.stretchers.is_empty());
    }

    #[test]
    fn speed_resamples_like_tape() {
        let mut fast = ClipSound::plain(MediaId(1), "", 10, 100, 100);
        fast.speed = 2.0;
        let mut slow = ClipSound::plain(MediaId(1), "", 10, 100, 100);
        slow.speed = 0.5;
        for (clip, expected) in [
            // Timeline sample 10 + i is file sample 100 + i * speed.
            (fast, [100.0, 102.0, 104.0, 106.0]),
            (slow, [100.0, 100.5, 101.0, 101.5]),
        ] {
            let plan = AudioPlan {
                clips: vec![clip],
                ..Default::default()
            };
            let mut out = vec![0.0; 8];
            mix_block(&plan, &Ramp, 10, &mut out);
            assert_eq!(left(&out), expected);
        }
    }

    #[test]
    fn a_transition_cross_fades_the_sounds() {
        let mut p = Project::new("t");
        let m = video(&mut p, "v");
        let v1 = p.tracks[0].id;
        for start in [0, 48] {
            Command::AddClip {
                track: v1,
                media: m,
                start,
                duration: Some(48),
                with_sound: false,
            }
            .apply(&mut p)
            .unwrap();
        }
        let (first, second) = (p.tracks[0].clips[0].id, p.tracks[0].clips[1].id);
        Command::SlipClip {
            clip: second,
            source_in: 100,
        }
        .apply(&mut p)
        .unwrap();
        Command::SetTransition {
            clip: second,
            transition: Some(picasso_core::Transition {
                kind: picasso_core::TransitionKind::CrossDissolve,
                frames: 24,
                settings: Default::default(),
            }),
        }
        .apply(&mut p)
        .unwrap();
        let sounds = plan(&p).clips;
        let f = |n| frames_to_samples(&p, n);
        let a = sounds.iter().find(|s| s.start == 0).unwrap();
        assert_eq!(
            (a.len, a.fade_out),
            (f(60), f(24)),
            "the first plays 12 frames on"
        );
        let b = sounds.iter().find(|s| s.start != 0).unwrap();
        assert_eq!(
            (b.start, b.len, b.source_in, b.fade_in),
            (f(36), f(60), f(88), f(24)),
            "the second starts 12 frames early, from 12 frames earlier in its file"
        );
        let _ = first;
    }

    #[test]
    fn a_compound_clip_is_heard_where_its_clips_are() {
        let mut p = Project::new("t");
        let m = video(&mut p, "v");
        let v1 = p.tracks[0].id;
        let Outcome::Clip(inner) = (Command::AddClip {
            track: v1,
            media: m,
            start: 24,
            duration: Some(48),
            with_sound: false,
        })
        .apply(&mut p)
        .unwrap() else {
            panic!()
        };
        let Outcome::Clip(compound) = (Command::CreateCompound {
            clips: vec![inner],
            name: "C".into(),
        })
        .apply(&mut p)
        .unwrap() else {
            panic!()
        };
        // Trimmed by 12 frames at the start, the compound clip plays the clip from its 12th
        // frame, at the trimmed start.
        Command::TrimStart {
            clip: compound,
            start: 36,
        }
        .apply(&mut p)
        .unwrap();
        let sounds = plan(&p).clips;
        assert_eq!(sounds.len(), 1);
        let s = &sounds[0];
        assert_eq!(
            (s.start, s.len, s.source_in),
            (
                frames_to_samples(&p, 36),
                frames_to_samples(&p, 36),
                frames_to_samples(&p, 12)
            )
        );
    }

    #[test]
    fn a_reversed_clip_plays_from_its_end() {
        let mut c = ClipSound::plain(MediaId(1), "", 10, 100, 100);
        c.reverse = true;
        let plan = AudioPlan {
            clips: vec![c.clone()],
            ..Default::default()
        };
        let mut out = vec![0.0; 8];
        mix_block(&plan, &Ramp, 10, &mut out);
        assert_eq!(left(&out), [199.0, 198.0, 197.0, 196.0]);
        // In pieces, at another speed, it is the same as in one go.
        c.speed = 1.5;
        let plan = AudioPlan {
            clips: vec![c],
            ..Default::default()
        };
        let mut whole = vec![0.0; 240];
        mix_block(&plan, &Ramp, 0, &mut whole);
        let mut parts = vec![0.0; 240];
        let mut mixer = Mixer::new();
        for (k, chunk) in parts.chunks_mut(14).enumerate() {
            mixer.mix(&plan, &Ramp, (k * 7) as u64, chunk);
        }
        for (a, b) in whole.iter().zip(&parts) {
            assert!((a - b).abs() < 1e-3, "{a} {b}");
        }
        assert!((whole[20] - 249.0).abs() < 1e-3, "{}", whole[20]);
    }

    #[test]
    fn a_fast_clip_mixed_in_pieces_is_the_same_as_in_one_go() {
        let mut c = ClipSound::plain(MediaId(1), "", 3, 50, 7);
        c.speed = 1.37;
        let plan = AudioPlan {
            clips: vec![c],
            ..Default::default()
        };
        let mut whole = vec![0.0; 120];
        mix_block(&plan, &Ramp, 0, &mut whole);
        let mut parts = vec![0.0; 120];
        let mut mixer = Mixer::new();
        for (k, chunk) in parts.chunks_mut(14).enumerate() {
            mixer.mix(&plan, &Ramp, (k * 7) as u64, chunk);
        }
        for (a, b) in whole.iter().zip(&parts) {
            assert!((a - b).abs() < 1e-3, "{a} {b}");
        }
    }

    #[test]
    fn a_picture_whose_sound_has_its_own_clip_is_not_heard_twice() {
        let mut p = Project::new("t");
        let Ok(picasso_core::Outcome::Media(m)) = (Command::AddMedia {
            name: "v".into(),
            source: MediaSource::Video {
                path: "v.mp4".into(),
            },
            length: Some(1000),
            default_duration: 48,
        })
        .apply(&mut p) else {
            panic!()
        };
        let v1 = p.tracks[0].id;
        Command::AddClip {
            track: v1,
            media: m,
            start: 0,
            duration: None,
            with_sound: true,
        }
        .apply(&mut p)
        .unwrap();
        let plan = plan(&p);
        assert_eq!(plan.clips.len(), 1, "only the sound clip plays");
        assert_eq!(
            p.tracks[plan.clips[0].track].kind,
            picasso_core::TrackKind::Audio
        );
    }

    #[test]
    fn bus_limiter_processes_the_summed_input_once_and_automation_is_block_independent() {
        let mut a=ClipSound::plain(MediaId(1),"",0,1600,0);
        let mut b=a.clone();a.track=0;b.track=1;a.gain=0.4;b.gain=0.4;
        let mut fx=picasso_core::TrackFx::default();
        let mut limiter=picasso_core::AudioEffect::new(picasso_core::AudioEffectKind::Limiter);
        limiter.params[0]=6.0; limiter.params[1]=-6.0;
        fx.chain.push(limiter);
        assert!(fx.set_effect_key(0,0,0,0.0));
        assert!(fx.set_effect_key(0,0,1200,12.0));
        let plan=AudioPlan{clips:vec![a.clone(),b],tracks:vec![Default::default(),Default::default()],
            track_outputs:vec![Some(0),Some(0)],buses:vec![BusPlan{id:1,parent:None,gain:[1.0;2],fx:fx.clone(),..Default::default()}]};
        let mut actual=vec![0.0;3200];
        let mut m=Mixer::new();
        m.mix(&plan,&Constant,0,&mut actual[..266]);
        m.mix(&plan,&Constant,133,&mut actual[266..]);
        // A single equivalent track receives the sum before its nonlinear limiter.
        a.gain=0.8;
        let expected_plan=AudioPlan{clips:vec![a],tracks:vec![fx],..Default::default()};
        let mut expected=vec![0.0;3200];
        mix_block(&expected_plan,&Constant,0,&mut expected);
        assert!(actual.iter().zip(&expected).all(|(a,b)|(a-b).abs()<1e-5));
        assert!(actual.iter().any(|v|(*v-0.8).abs()>0.05));
    }

    #[test]
    fn nested_stereo_buses_sum_once_and_route_post_fx_without_leaking_to_main() {
        let mut a = ClipSound::plain(MediaId(1), "", 0, 100, 0);
        let mut b = ClipSound::plain(MediaId(2), "", 0, 100, 0);
        let mut c = ClipSound::plain(MediaId(3), "", 0, 100, 0);
        a.track = 0;
        b.track = 1;
        c.track = 2;
        let mut fx = picasso_core::TrackFx::default();
        let mut limiter = picasso_core::AudioEffect::new(picasso_core::AudioEffectKind::Limiter);
        limiter.params[1] = -6.0;
        fx.chain.push(limiter);
        let isolated = AudioPlan {
            clips: vec![a.clone()],
            tracks: vec![fx.clone()],
            ..Default::default()
        };
        let mut effected = vec![0.0; 200];
        mix_block(&isolated, &Constant, 0, &mut effected);
        assert!(effected.iter().any(|v| (*v - 1.0).abs() > 1e-3));
        let mut plan = AudioPlan {
            clips: vec![a, b, c],
            tracks: vec![fx, Default::default(), Default::default()],
            buses: vec![
                BusPlan {
                    id: 1,
                    parent: Some(1),
                    gain: [0.5, 0.25],
                fx: Default::default(),
                    ..Default::default()
                },
                BusPlan {
                    id: 2,
                    parent: None,
                    gain: [0.5, 1.0],
                fx: Default::default(),
                    ..Default::default()
                },
            ],
            track_outputs: vec![Some(0), Some(1), None],
        };
        let mut out = vec![0.0; 200];
        mix_block(&plan, &Constant, 0, &mut out);
        // Left: (effected*.5+2)*.5+3; right: (effected*.25+2)+3.
        for (frame, wet) in out.chunks_exact(2).zip(effected.chunks_exact(2)) {
            assert!((frame[0] - ((wet[0] * 0.5 + 2.0) * 0.5 + 3.0)).abs() < 1e-5);
            assert!((frame[1] - (wet[1] * 0.25 + 2.0 + 3.0)).abs() < 1e-5);
        }
        let mut split = vec![0.0; 200];
        let mut m = Mixer::new();
        m.mix(&plan, &Constant, 0, &mut split[..66]);
        m.mix(&plan, &Constant, 33, &mut split[66..]);
        assert_eq!(out, split);
        plan.buses[1].gain = [0.0, 0.0];
        mix_block(&plan, &Constant, 0, &mut out);
        assert!(
            out.iter().all(|v| (*v - 3.0).abs() < 1e-5),
            "muted submix leaked or direct signal duplicated"
        );
    }

    #[test]
    fn a_track_with_an_eq_is_shaped_and_the_others_are_not() {
        // Two steady (DC) sounds on two tracks; the low shelf of the first lifts it by 4x.
        let mut a = ClipSound::plain(MediaId(1), "a", 0, 48_000, 0);
        a.track = 0;
        let mut b = ClipSound::plain(MediaId(2), "b", 0, 48_000, 0);
        b.track = 1;
        let lifted = picasso_core::TrackFx {
            eq: picasso_core::Equalizer {
                enabled: true,
                low_gain: 12.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut plan = AudioPlan {
            clips: vec![a.clone()],
            tracks: vec![lifted, Default::default()],
            ..Default::default()
        };
        let mut mixer = Mixer::new();
        let mut out = vec![0.0f32; 9600];
        for block in 0..4 {
            mixer.mix(&plan, &Constant, block * 4800, &mut out);
        }
        let v = out[out.len() - 2];
        assert!((v - 1.0 * 3.98).abs() < 0.1, "{v}");
        // The other track is left as it is (a fresh mixer: the first track's filter still
        // rings down after its sound ends).
        plan.clips = vec![b];
        Mixer::new().mix(&plan, &Constant, 0, &mut out);
        assert_eq!(out[0], 2.0);
    }
}
