//! Bounded, read-only classic TIFF camera metadata. Only a declared CFA/LinearRaw IFD supplies
//! sensor raster facts; a JPEG thumbnail or arbitrary TIFF RGB image is never called sensor RAW.
use std::{
    io::{Read, Seek, SeekFrom},
    path::Path,
};
const MAX_IFDS: usize = 16;
const MAX_ENTRIES: usize = 512;
const MAX_VALUE: usize = 1024;
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RawHeader {
    pub make: Option<String>,
    pub model: Option<String>,
    pub dimensions: Option<(u32, u32)>,
    pub bits: Option<Vec<u16>>,
    pub cfa: Option<String>,
    pub dng_version: Option<String>,
    pub neutral: Option<Vec<f64>>,
    pub exposure_seconds: Option<f64>,
    pub aperture: Option<f64>,
    pub iso: Option<u32>,
}
impl RawHeader {
    pub fn camera(&self) -> String {
        [self.make.as_deref(), self.model.as_deref()]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" ")
    }
    /// Header-reported facts, not a reconstruction of EXIF entries absent from the source.
    pub fn description(&self) -> String {
        let mut lines = Vec::new();
        let camera = self.camera();
        if !camera.is_empty() {
            lines.push(format!("Camera: {camera}"));
        }
        if let Some((w, h)) = self.dimensions {
            lines.push(format!("Declared sensor raster: {w} × {h}"));
        }
        if let Some(bits) = &self.bits {
            lines.push(format!(
                "Stored sample bits: {}",
                bits.iter()
                    .map(u16::to_string)
                    .collect::<Vec<_>>()
                    .join("/")
            ));
        }
        if let Some(cfa) = &self.cfa {
            lines.push(format!("CFA: {cfa}"));
        }
        if let Some(v) = &self.dng_version {
            lines.push(format!("DNG version: {v}"));
        }
        if let Some(v) = &self.neutral {
            lines.push(format!(
                "AsShotNeutral: {}",
                v.iter()
                    .map(|n| format!("{n:.5}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        if let Some(s) = self.exposure_seconds {
            lines.push(format!("Exposure time: {s:.6} s"));
        }
        if let Some(f) = self.aperture {
            lines.push(format!("Aperture: f/{f:.2}"));
        }
        if let Some(iso) = self.iso {
            lines.push(format!("ISO: {iso}"));
        }
        lines.join("\n")
    }
}
#[derive(Clone, Copy)]
enum Endian {
    Little,
    Big,
}
impl Endian {
    fn u16(self, b: &[u8]) -> u16 {
        let a = [b[0], b[1]];
        match self {
            Self::Little => u16::from_le_bytes(a),
            Self::Big => u16::from_be_bytes(a),
        }
    }
    fn u32(self, b: &[u8]) -> u32 {
        let a = [b[0], b[1], b[2], b[3]];
        match self {
            Self::Little => u32::from_le_bytes(a),
            Self::Big => u32::from_be_bytes(a),
        }
    }
}
struct Entry {
    tag: u16,
    kind: u16,
    count: u32,
    inline: [u8; 4],
}
struct HeaderReader<R> {
    stream: R,
    len: u64,
    endian: Endian,
}
impl<R: Read + Seek> HeaderReader<R> {
    fn bytes(&mut self, offset: u64, len: usize) -> Result<Vec<u8>, String> {
        if offset
            .checked_add(len as u64)
            .is_none_or(|end| end > self.len)
        {
            return Err("RAW metadata points outside the source".into());
        }
        self.stream
            .seek(SeekFrom::Start(offset))
            .map_err(|e| e.to_string())?;
        let mut out = vec![0; len];
        self.stream
            .read_exact(&mut out)
            .map_err(|e| e.to_string())?;
        Ok(out)
    }
    fn value(&mut self, e: &Entry) -> Option<Vec<u8>> {
        let width = match e.kind {
            1 | 2 => 1,
            3 => 2,
            4 => 4,
            5 => 8,
            _ => return None,
        };
        let n = usize::try_from(e.count).ok()?.checked_mul(width)?;
        if n == 0 || n > MAX_VALUE {
            return None;
        }
        if n <= 4 {
            Some(e.inline[..n].to_vec())
        } else {
            self.bytes(u64::from(self.endian.u32(&e.inline)), n).ok()
        }
    }
    fn numbers(&mut self, e: &Entry) -> Option<Vec<u32>> {
        let b = self.value(e)?;
        Some(match e.kind {
            1 => b.into_iter().map(u32::from).collect(),
            3 => b
                .chunks_exact(2)
                .map(|p| u32::from(self.endian.u16(p)))
                .collect(),
            4 => b.chunks_exact(4).map(|p| self.endian.u32(p)).collect(),
            _ => return None,
        })
    }
    fn rationals(&mut self, e: &Entry) -> Option<Vec<f64>> {
        if e.kind != 5 {
            return None;
        }
        let b = self.value(e)?;
        b.chunks_exact(8)
            .map(|p| {
                let a = self.endian.u32(p);
                let d = self.endian.u32(&p[4..]);
                (d != 0).then_some(f64::from(a) / f64::from(d))
            })
            .collect()
    }
    fn text(&mut self, e: &Entry) -> Option<String> {
        if e.kind != 2 {
            return None;
        }
        let b = self.value(e)?;
        let text = std::str::from_utf8(b.split(|&v| v == 0).next()?)
            .ok()?
            .trim();
        if text.is_empty()
            || text.chars().any(super::unsafe_display_char)
            || text.chars().count() > 128
        {
            return None;
        }
        Some(text.to_owned())
    }
    fn ifd(&mut self, offset: u32) -> Result<(Vec<Entry>, u32), String> {
        if offset < 8 {
            return Err("Invalid RAW IFD offset".into());
        }
        let offset = u64::from(offset);
        let count = usize::from(self.endian.u16(&self.bytes(offset, 2)?));
        if count > MAX_ENTRIES {
            return Err("RAW IFD too many entries".into());
        }
        let b = self.bytes(offset + 2, count * 12 + 4)?;
        let mut entries = Vec::with_capacity(count);
        for p in b[..count * 12].chunks_exact(12) {
            entries.push(Entry {
                tag: self.endian.u16(p),
                kind: self.endian.u16(&p[2..]),
                count: self.endian.u32(&p[4..]),
                inline: [p[8], p[9], p[10], p[11]],
            });
        }
        Ok((entries, self.endian.u32(&b[count * 12..])))
    }
}
pub fn identify_header(path: &Path) -> Result<RawHeader, String> {
    let file = super::open_local_regular(path, super::MAX_INPUT)?;
    let facts = file.metadata().map_err(|e| e.to_string())?;
    parse(file, facts.len())
}
fn parse<R: Read + Seek>(mut stream: R, len: u64) -> Result<RawHeader, String> {
    let mut first = [0; 8];
    stream.read_exact(&mut first).map_err(|e| e.to_string())?;
    let endian = match &first[..4] {
        b"II*\0" => Endian::Little,
        b"MM\0*" => Endian::Big,
        _ => return Err("No supported classic TIFF camera header".into()),
    };
    let mut reader = HeaderReader {
        stream,
        len,
        endian,
    };
    let mut pending = vec![endian.u32(&first[4..])];
    let mut visited = Vec::new();
    let mut meta = RawHeader::default();
    let mut best_area = 0u64;
    // The camera IFD may live behind a preview IFD; EXIF and SubIFD offsets are bounded and
    // visited once. No strips/tiles, MakerNote blobs or arbitrary embedded URLs are read.
    while let Some(offset) = pending.pop() {
        if offset == 0 || visited.contains(&offset) {
            continue;
        }
        if visited.len() >= MAX_IFDS {
            return Err("RAW metadata IFD limit exceeded".into());
        }
        visited.push(offset);
        let (entries, next) = reader.ifd(offset)?;
        if next != 0 {
            pending.push(next);
        }
        let mut local = RawHeader::default();
        let mut width = None;
        let mut height = None;
        let mut photo = None;
        let mut repeat = None;
        let mut pattern = None;
        let mut plane = None;
        for e in &entries {
            match e.tag {
                271 => {
                    if meta.make.is_none() {
                        meta.make = reader.text(e);
                    }
                }
                272 => {
                    if meta.model.is_none() {
                        meta.model = reader.text(e);
                    }
                }
                50706 => {
                    if let Some(v) = reader.numbers(e).filter(|v| e.kind == 1 && v.len() == 4) {
                        meta.dng_version =
                            Some(v.iter().map(u32::to_string).collect::<Vec<_>>().join("."));
                    }
                }
                256 => {
                    width = reader
                        .numbers(e)
                        .and_then(|v| v.first().copied())
                        .filter(|v| *v > 0 && *v <= 200_000)
                }
                257 => {
                    height = reader
                        .numbers(e)
                        .and_then(|v| v.first().copied())
                        .filter(|v| *v > 0 && *v <= 200_000)
                }
                258 => {
                    local.bits = reader
                        .numbers(e)
                        .filter(|v| v.len() <= 8 && v.iter().all(|b| (1..=64).contains(b)))
                        .map(|v| v.into_iter().map(|b| b as u16).collect())
                }
                262 => photo = reader.numbers(e).and_then(|v| v.first().copied()),
                33421 => {
                    repeat = reader
                        .numbers(e)
                        .filter(|v| v.len() == 2 && v.iter().all(|x| (1..=8).contains(x)))
                }
                33422 => pattern = reader.numbers(e).filter(|v| e.kind == 1 && v.len() <= 64),
                50710 => plane = reader.numbers(e).filter(|v| e.kind == 1 && v.len() <= 8),
                50728 => {
                    if meta.neutral.is_none() {
                        meta.neutral = reader.rationals(e).filter(|v| {
                            (3..=4).contains(&v.len()) && v.iter().all(|x| *x > 0.0 && *x <= 1000.0)
                        });
                    }
                }
                33434 => {
                    if meta.exposure_seconds.is_none() {
                        meta.exposure_seconds = reader
                            .rationals(e)
                            .and_then(|v| v.first().copied())
                            .filter(|v| *v > 0. && *v <= 86400.);
                    }
                }
                33437 => {
                    if meta.aperture.is_none() {
                        meta.aperture = reader
                            .rationals(e)
                            .and_then(|v| v.first().copied())
                            .filter(|v| *v > 0. && *v <= 1024.);
                    }
                }
                34855 => {
                    if meta.iso.is_none() {
                        meta.iso = reader
                            .numbers(e)
                            .and_then(|v| v.first().copied())
                            .filter(|v| *v > 0 && *v <= 10_000_000);
                    }
                }
                330 | 34665 => {
                    if let Some(v) = reader
                        .numbers(e)
                        .filter(|v| e.kind == 4 && v.len() <= MAX_IFDS)
                    {
                        for offset in v {
                            if offset == 0 || visited.contains(&offset) || pending.contains(&offset)
                            {
                                continue;
                            }
                            if pending.len() + visited.len() >= MAX_IFDS {
                                return Err("RAW metadata IFD scheduling limit exceeded".into());
                            }
                            pending.push(offset);
                        }
                    }
                }
                _ => {}
            }
        }
        if matches!(photo, Some(32803 | 34892)) {
            if let (Some(w), Some(h)) = (width, height) {
                let area = u64::from(w) * u64::from(h);
                if area > best_area {
                    best_area = area;
                    meta.dimensions = Some((w, h));
                    meta.bits = local.bits;
                    meta.cfa = if photo == Some(34892) {
                        Some("LinearRaw (not mosaic)".into())
                    } else if let (Some(r), Some(p)) = (repeat, pattern) {
                        if p.len() == (r[0] * r[1]) as usize {
                            let colors = p
                                .iter()
                                .map(|&code| {
                                    match plane
                                        .as_ref()
                                        .and_then(|v| v.get(code as usize))
                                        .copied()
                                        .unwrap_or(code)
                                    {
                                        0 => "R".into(),
                                        1 => "G".into(),
                                        2 => "B".into(),
                                        n => format!("[{n}]"),
                                    }
                                })
                                .collect::<Vec<String>>();
                            Some(format!(
                                "{} × {} {}",
                                r[1],
                                r[0],
                                colors
                                    .chunks(r[1] as usize)
                                    .map(|row| row.join(""))
                                    .collect::<Vec<_>>()
                                    .join("/")
                            ))
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                }
            }
        }
    }
    if best_area == 0 {
        return Err("No declared CFA or LinearRaw sensor raster in supported TIFF header".into());
    }
    Ok(meta)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preview_is_not_sensor_and_exif_is_read_only_when_present() {
        let mut bytes = vec![0_u8; 400];
        bytes[..8].copy_from_slice(b"II*\0\x08\0\0\0");
        fn ifd(bytes: &mut [u8], offset: usize, entries: &[(u16, u16, u32, u32)]) {
            bytes[offset..offset + 2].copy_from_slice(&(entries.len() as u16).to_le_bytes());
            for (i, (tag, kind, count, value)) in entries.iter().enumerate() {
                let p = offset + 2 + i * 12;
                bytes[p..p + 2].copy_from_slice(&tag.to_le_bytes());
                bytes[p + 2..p + 4].copy_from_slice(&kind.to_le_bytes());
                bytes[p + 4..p + 8].copy_from_slice(&count.to_le_bytes());
                bytes[p + 8..p + 12].copy_from_slice(&value.to_le_bytes());
            }
        }
        // Large RGB preview with a smaller explicitly CFA raw subimage.
        ifd(
            &mut bytes,
            8,
            &[
                (256, 4, 1, 1000),
                (257, 4, 1, 800),
                (262, 3, 1, 2),
                (330, 4, 1, 100),
                (34665, 4, 1, 230),
            ],
        );
        ifd(
            &mut bytes,
            100,
            &[
                (256, 4, 1, 64),
                (257, 4, 1, 32),
                (258, 3, 1, 12),
                (262, 3, 1, 32803),
                (33421, 3, 2, 0x00020002),
                (33422, 1, 4, 0x02010100),
            ],
        );
        ifd(
            &mut bytes,
            230,
            &[(33434, 5, 1, 310), (33437, 5, 1, 318), (34855, 3, 1, 400)],
        );
        bytes[310..314].copy_from_slice(&1_u32.to_le_bytes());
        bytes[314..318].copy_from_slice(&125_u32.to_le_bytes());
        bytes[318..322].copy_from_slice(&56_u32.to_le_bytes());
        bytes[322..326].copy_from_slice(&10_u32.to_le_bytes());
        let meta = parse(std::io::Cursor::new(&bytes), bytes.len() as u64).unwrap();
        assert_eq!(meta.dimensions, Some((64, 32)));
        assert_eq!(meta.bits, Some(vec![12]));
        assert_eq!(meta.exposure_seconds, Some(1.0 / 125.));
        assert_eq!(meta.aperture, Some(5.6));
        assert_eq!(meta.iso, Some(400));
        bytes[314..318].fill(0);
        assert_eq!(
            parse(std::io::Cursor::new(&bytes), bytes.len() as u64)
                .unwrap()
                .exposure_seconds,
            None
        );
    }

    #[test]
    fn actual_dng_header_and_hostile_offsets() {
        let bytes = include_bytes!("../tests/fixtures/synthetic-bayer.dng");
        let facts = parse(std::io::Cursor::new(bytes), bytes.len() as u64).unwrap();
        assert_eq!(facts.dimensions, Some((64, 64)));
        assert_eq!(facts.bits, Some(vec![16]));
        assert_eq!(facts.cfa.as_deref(), Some("2 × 2 RG/GB"));
        assert_eq!(facts.dng_version.as_deref(), Some("1.4.0.0"));
        assert!(facts.make.is_some() && facts.model.is_some() && facts.neutral.is_some());
        assert_eq!(facts.iso, None);
        assert_eq!(facts.exposure_seconds, None);
        assert_eq!(facts.aperture, None);
        let mut hostile = bytes.to_vec();
        hostile[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(parse(std::io::Cursor::new(&hostile), hostile.len() as u64).is_err());
        assert!(parse(std::io::Cursor::new(b"not TIFF"), 8).is_err());
        let mut rgb = bytes.to_vec();
        let n = u16::from_le_bytes([rgb[8], rgb[9]]) as usize;
        for i in 0..n {
            let p = 10 + i * 12;
            if u16::from_le_bytes([rgb[p], rgb[p + 1]]) == 262 {
                rgb[p + 8..p + 10].copy_from_slice(&2_u16.to_le_bytes());
            }
        }
        assert!(parse(std::io::Cursor::new(&rgb), rgb.len() as u64).is_err());
        // An invalid optional maker string is absent, not a fabricated unknown brand.
        let mut bad_optional = bytes.to_vec();
        for i in 0..n {
            let p = 10 + i * 12;
            if u16::from_le_bytes([bad_optional[p], bad_optional[p + 1]]) == 271 {
                bad_optional[p + 8..p + 12].copy_from_slice(&u32::MAX.to_le_bytes());
            }
        }
        assert_eq!(
            parse(
                std::io::Cursor::new(&bad_optional),
                bad_optional.len() as u64
            )
            .unwrap()
            .make,
            None
        );
        let mut bidi = bytes.to_vec();
        for i in 0..n {
            let p = 10 + i * 12;
            if u16::from_le_bytes([bidi[p], bidi[p + 1]]) == 271 {
                let offset = u32::from_le_bytes(bidi[p + 8..p + 12].try_into().unwrap()) as usize;
                bidi[offset..offset + 8].copy_from_slice(b"AB\xe2\x80\xaeCD\0");
            }
        }
        assert_eq!(
            parse(std::io::Cursor::new(&bidi), bidi.len() as u64)
                .unwrap()
                .make,
            None
        );
        // Cyclic next IFD does not spin. A malicious entry count is refused before allocation.
        let mut cyclic = bytes.to_vec();
        let next = 10 + n * 12;
        cyclic[next..next + 4].copy_from_slice(&8_u32.to_le_bytes());
        assert_eq!(
            parse(std::io::Cursor::new(&cyclic), cyclic.len() as u64)
                .unwrap()
                .dimensions,
            Some((64, 64))
        );
        let mut many = bytes.to_vec();
        many[8..10].copy_from_slice(&u16::MAX.to_le_bytes());
        assert!(parse(std::io::Cursor::new(&many), many.len() as u64).is_err());
    }
}
