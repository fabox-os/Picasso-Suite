//! Bounded lossless PNG sequence, suitable for generated/still projects in the browser.
//! Each `step` renders just one frame, so the browser's UI returns between frames.
use picasso_core::{MediaSource, Project};
use picasso_render::MediaCache;
use std::io::{Cursor, Write};
const MAX_FRAMES: u64 = 24;
const MAX_BYTES: usize = 32 * 1024 * 1024;

pub(crate) struct Sequence {
    project: Project,
    cache: MediaCache,
    writer: zip::ZipWriter<Cursor<Vec<u8>>>,
    start: u64,
    next: u64,
    end: u64,
    width: u32,
    height: u32,
    bytes: usize,
}
impl Sequence {
    pub(crate) fn new(project: Project, cache: MediaCache) -> Result<Self, String> {
        let length = project.duration();
        let start = project.mark_in.unwrap_or(0).min(length);
        let end = project.mark_out.unwrap_or(length).min(length);
        if end <= start || end - start > MAX_FRAMES {
            return Err(
                "Mark a non-empty In/Out range of up to 24 frames for browser PNG sequence export."
                    .into(),
            );
        }
        if project.media.iter().any(|m| {
            matches!(
                m.source,
                MediaSource::Video { .. } | MediaSource::Audio { .. }
            )
        }) || project
            .tracks
            .iter()
            .chain(project.timelines.iter().flat_map(|t| t.tracks.iter()))
            .flat_map(|t| &t.clips)
            .any(|c| !c.ofx_effects.is_empty())
        {
            return Err("Browser PNG sequence requires generated media or embedded stills, without audio, video files or external plugins.".into());
        }
        if project.width == 0 || project.height == 0 {
            return Err("Invalid project format".into());
        }
        // Fit to 640 × 360 without stretching and never upscale.
        let factor = (640.0 / f64::from(project.width))
            .min(360.0 / f64::from(project.height))
            .min(1.0);
        let width = (f64::from(project.width) * factor).round().max(1.0) as u32;
        let height = (f64::from(project.height) * factor).round().max(1.0) as u32;
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let header=serde_json::to_vec_pretty(&serde_json::json!({"format":"Picasso PNG sequence 1","timeline":project.timeline_name,"start_frame":start,"end_frame_exclusive":end,"fps":{"num":project.fps.num,"den":project.fps.den},"width":width,"height":height,"audio":false,"filename_pattern":"frame-%012d.png"})).map_err(|e|e.to_string())?;
        writer
            .start_file(
                "sequence.json",
                zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Stored),
            )
            .map_err(|e| e.to_string())?;
        writer.write_all(&header).map_err(|e| e.to_string())?;
        Ok(Self {
            project,
            cache,
            writer,
            start,
            next: start,
            end,
            width,
            height,
            bytes: header.len(),
        })
    }
    pub(crate) fn progress(&self) -> f32 {
        (self.next - self.start) as f32 / (self.end - self.start) as f32
    }
    pub(crate) fn step(&mut self) -> Result<bool, String> {
        if self.next == self.end {
            return Ok(true);
        }
        let (frame, exact) = picasso_render::render_frame_exact(
            &self.project,
            &self.cache,
            self.next,
            self.width,
            self.height,
        )
        .map_err(|e| e.to_string())?;
        if !exact {
            return Err(
                "A source or effect cannot produce the requested frame; no archive was saved."
                    .into(),
            );
        }
        let png = picasso_render::encode_png(&frame).map_err(|e| e.to_string())?;
        self.bytes = self.bytes.saturating_add(png.len());
        if self.bytes > MAX_BYTES {
            return Err("Browser sequence exceeds the 32 MiB output budget.".into());
        }
        self.writer
            .start_file(
                format!("frame-{:012}.png", self.next),
                zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Stored),
            )
            .map_err(|e| e.to_string())?;
        self.writer.write_all(&png).map_err(|e| e.to_string())?;
        self.next += 1;
        Ok(self.next == self.end)
    }
    pub(crate) fn finish(self) -> Result<Vec<u8>, String> {
        if self.next != self.end {
            return Err("Sequence is not finished".into());
        }
        self.writer
            .finish()
            .map(|w| w.into_inner())
            .map_err(|e| e.to_string())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use picasso_core::{Command, Outcome};
    use std::io::Read;
    #[test]
    fn browser_png_sequence_is_real_numbered_lossless_and_bounded() {
        let mut p = Project::start("Web sequence");
        let t = p.tracks[0].id;
        let Outcome::Media(red) = Command::AddMedia {
            name: "Red".into(),
            source: MediaSource::Solid { rgb: [220, 12, 30] },
            length: None,
            default_duration: 2,
        }
        .apply(&mut p)
        .expect("add") else {
            panic!("media")
        };
        let Outcome::Media(blue) = Command::AddMedia {
            name: "Blue".into(),
            source: MediaSource::Solid { rgb: [12, 20, 225] },
            length: None,
            default_duration: 2,
        }
        .apply(&mut p)
        .expect("add") else {
            panic!("media")
        };
        for (start, media) in [(0, red), (2, blue)] {
            Command::AddClip {
                track: t,
                media,
                start,
                duration: Some(2),
                with_sound: false,
            }
            .apply(&mut p)
            .expect("clip");
        }
        p.mark_in = Some(1);
        p.mark_out = Some(3);
        let mut sequence = Sequence::new(p.clone(), MediaCache::new()).expect("sequence");
        assert_eq!(sequence.progress(), 0.0);
        assert!(!sequence.step().expect("frame1"));
        assert_eq!(sequence.progress(), 0.5);
        assert!(sequence.step().expect("frame2"));
        let bytes = sequence.finish().expect("zip");
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).expect("archive");
        assert_eq!(zip.len(), 3);
        for (name, rgb) in [
            ("frame-000000000001.png", [220, 12, 30]),
            ("frame-000000000002.png", [12, 20, 225]),
        ] {
            let mut png = Vec::new();
            zip.by_name(name)
                .expect("entry")
                .read_to_end(&mut png)
                .expect("bytes");
            let frame = image::load_from_memory(&png).expect("PNG").to_rgb8();
            assert_eq!((frame.width(), frame.height()), (640, 360));
            assert_eq!(frame.get_pixel(320, 180).0, rgb);
        }
        p.mark_in = Some(3);
        p.mark_out = Some(1);
        assert!(Sequence::new(p, MediaCache::new()).is_err());
    }
}
