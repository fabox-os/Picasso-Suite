//! A bounded sequence of independently inferred foreground probabilities, one exact
//! matte per clip-local timeline frame. No interpolation or invented object identity.
//! Hex strings keep JSON compact without another runtime dependency or external files.

use serde::{Deserialize, Serialize};
use std::sync::Arc;
pub const MAX_MATTE_SEQUENCE_FRAMES: usize = 24;
pub const MATTE_SEQUENCE_BYTES: usize = 320 * 320;
const MAX_START: u64 = 1 << 40;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RasterSequence {
    pub start_frame: u64,
    #[serde(with = "hex_frames")]
    frames: Arc<Vec<Vec<u8>>>,
}
impl RasterSequence {
    pub fn new(start_frame: u64, frames: Vec<Vec<u8>>) -> Option<Self> {
        if frames.is_empty()
            || frames.len() > MAX_MATTE_SEQUENCE_FRAMES
            || frames.iter().any(|f| f.len() != MATTE_SEQUENCE_BYTES)
            || start_frame > MAX_START
        {
            return None;
        }
        Some(Self {
            start_frame,
            frames: Arc::new(frames),
        })
    }
    pub fn len(&self) -> usize {
        self.frames.len()
    }
    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }
    pub fn frame(&self, at: u64) -> Option<&[u8]> {
        let i = usize::try_from(at.checked_sub(self.start_frame)?).ok()?;
        self.frames.get(i).map(Vec::as_slice)
    }
    pub fn sanitized(mut self) -> Option<Self> {
        if self.start_frame > MAX_START
            || self.len() > MAX_MATTE_SEQUENCE_FRAMES
            || self.frames.iter().any(|f| f.len() != MATTE_SEQUENCE_BYTES)
        {
            return None;
        }
        if self.frames.is_empty() {
            self.start_frame = 0;
        }
        Some(self)
    }
    /// Preserve corresponding masks when the clip's first displayed frame changes. A
    /// trimmed-away sequence becomes empty (no correction), never a stale static fallback.
    pub fn shift(&mut self, delta: i64) {
        if delta >= 0 {
            self.start_frame = self.start_frame.saturating_add(delta as u64).min(MAX_START);
            return;
        }
        let cut = delta.unsigned_abs();
        if cut <= self.start_frame {
            self.start_frame -= cut;
        } else {
            let removed = (cut - self.start_frame).min(self.frames.len() as u64) as usize;
            Arc::make_mut(&mut self.frames).drain(..removed);
            self.start_frame = 0;
        }
    }
}

mod hex_frames {
    use super::*;
    use serde::ser::SerializeSeq;
    const HEX: &[u8; 16] = b"0123456789abcdef";
    pub fn serialize<S: serde::Serializer>(
        frames: &Arc<Vec<Vec<u8>>>,
        s: S,
    ) -> Result<S::Ok, S::Error> {
        let mut seq = s.serialize_seq(Some(frames.len()))?;
        for bytes in frames.iter() {
            let mut hex = String::with_capacity(bytes.len() * 2);
            for b in bytes {
                hex.push(char::from(HEX[usize::from(b >> 4)]));
                hex.push(char::from(HEX[usize::from(b & 15)]));
            }
            seq.serialize_element(&hex)?;
        }
        seq.end()
    }
    fn digit(b: u8) -> Option<u8> {
        match b {
            b'0'..=b'9' => Some(b - b'0'),
            b'a'..=b'f' => Some(b - b'a' + 10),
            b'A'..=b'F' => Some(b - b'A' + 10),
            _ => None,
        }
    }
    pub fn deserialize<'de, D: serde::Deserializer<'de>>(
        d: D,
    ) -> Result<Arc<Vec<Vec<u8>>>, D::Error> {
        struct Visitor;
        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = Arc<Vec<Vec<u8>>>;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                write!(
                    f,
                    "up to {MAX_MATTE_SEQUENCE_FRAMES} fixed-size hexadecimal matte frames"
                )
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> Result<Self::Value, A::Error> {
                let mut out =
                    Vec::with_capacity(seq.size_hint().unwrap_or(0).min(MAX_MATTE_SEQUENCE_FRAMES));
                while let Some(hex) = seq.next_element::<String>()? {
                    if out.len() == MAX_MATTE_SEQUENCE_FRAMES
                        || hex.len() != MATTE_SEQUENCE_BYTES * 2
                    {
                        return Err(serde::de::Error::custom("invalid matte sequence length"));
                    }
                    let bytes = hex
                        .as_bytes()
                        .chunks_exact(2)
                        .map(|p| Some(digit(p[0])? * 16 + digit(p[1])?))
                        .collect::<Option<Vec<_>>>()
                        .ok_or_else(|| {
                            serde::de::Error::custom("invalid matte sequence encoding")
                        })?;
                    out.push(bytes);
                }
                Ok(Arc::new(out))
            }
        }
        d.deserialize_seq(Visitor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_sequence_is_compact_bounded_and_trim_preserving() {
        let mut s = RasterSequence::new(
            4,
            vec![
                vec![17; MATTE_SEQUENCE_BYTES],
                vec![211; MATTE_SEQUENCE_BYTES],
            ],
        )
        .unwrap();
        assert!(s.frame(3).is_none());
        assert_eq!(s.frame(4).unwrap()[0], 17);
        assert_eq!(s.frame(5).unwrap()[0], 211);
        assert!(s.frame(6).is_none());
        let json = serde_json::to_string(&s).unwrap();
        assert!(json.len() < MATTE_SEQUENCE_BYTES * 4 + 100);
        assert_eq!(serde_json::from_str::<RasterSequence>(&json).unwrap(), s);
        assert!(
            serde_json::from_str::<RasterSequence>(r#"{"start_frame":0,"frames":["abc"]}"#)
                .is_err()
        );
        assert!(RasterSequence::new(
            0,
            vec![vec![0; MATTE_SEQUENCE_BYTES]; MAX_MATTE_SEQUENCE_FRAMES + 1]
        )
        .is_none());
        s.shift(-5);
        assert_eq!(s.frame(0).unwrap()[0], 211);
        assert!(s.frame(1).is_none());
        s.shift(-1);
        assert!(s.is_empty());
        assert!(s.frame(0).is_none());
    }
}
