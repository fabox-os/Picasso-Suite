//! Geometric propagation of a reference raster matte. It is not semantic segmentation,
//! object recognition or per-frame re-inference. Matrices map the current picture's
//! normalized top-left-origin UV coordinates *back* to the saved reference matte.

use serde::{Deserialize, Serialize};
pub const MAX_RASTER_MOTION_FRAMES: usize = 3600;
pub type RasterMatrix = [[f32; 3]; 3];
pub const RASTER_IDENTITY: RasterMatrix = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RasterTrackingMode {
    #[default]
    Point,
    Planar,
}
impl RasterTrackingMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Point => "Point translation",
            Self::Planar => "Planar perspective",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RasterMotion {
    pub mode: RasterTrackingMode,
    #[serde(deserialize_with = "bounded_matrices")]
    pub matrices: Vec<RasterMatrix>,
}
fn bounded_matrices<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<RasterMatrix>, D::Error> {
    struct Visitor;
    impl<'de> serde::de::Visitor<'de> for Visitor {
        type Value = Vec<RasterMatrix>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            write!(f, "at most {MAX_RASTER_MOTION_FRAMES} tracking matrices")
        }
        fn visit_seq<A: serde::de::SeqAccess<'de>>(
            self,
            mut seq: A,
        ) -> Result<Self::Value, A::Error> {
            let mut out =
                Vec::with_capacity(seq.size_hint().unwrap_or(0).min(MAX_RASTER_MOTION_FRAMES));
            while let Some(m) = seq.next_element()? {
                if out.len() == MAX_RASTER_MOTION_FRAMES {
                    return Err(serde::de::Error::custom(
                        "raster tracking exceeds the frame limit",
                    ));
                }
                out.push(normalized(m).ok_or_else(|| {
                    serde::de::Error::custom("invalid raster tracking transform")
                })?);
            }
            Ok(out)
        }
    }
    d.deserialize_seq(Visitor)
}

/// Reject nonfinite/singular/projectively unbounded maps as a group rather than silently
/// inserting identity for a failed track. The horizon must stay outside the whole frame.
fn normalized(m: RasterMatrix) -> Option<RasterMatrix> {
    let s = m[2][2];
    if !s.is_finite() || s.abs() < 1e-8 {
        return None;
    }
    let m = m.map(|r| r.map(|v| v / s));
    if m.iter().flatten().any(|v| !v.is_finite() || v.abs() > 100.) {
        return None;
    }
    let [[a, b, c], [d, e, f], [g, h, i]] = m;
    let det = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g);
    if !det.is_finite() || det.abs() < 1e-7 {
        return None;
    }
    if [1., 1. + g, 1. + h, 1. + g + h]
        .into_iter()
        .any(|v| v < 0.015)
    {
        return None;
    }
    Some(m)
}
impl RasterMotion {
    pub fn new(mode: RasterTrackingMode, matrices: Vec<RasterMatrix>) -> Option<Self> {
        if matrices.is_empty() || matrices.len() > MAX_RASTER_MOTION_FRAMES {
            return None;
        }
        let matrices = matrices
            .into_iter()
            .map(normalized)
            .collect::<Option<Vec<_>>>()?;
        Some(Self { mode, matrices })
    }
    pub fn sanitized(self) -> Option<Self> {
        Self::new(self.mode, self.matrices)
    }
}

/// Evaluated on a temporary grade at a specific timeline frame, never serialized.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum RasterFrame {
    #[default]
    Static,
    Matrix(RasterMatrix),
    /// Clip was extended beyond the measured range; do not apply a stale reference mask.
    Outside,
}
impl RasterFrame {
    pub fn uv(self, u: f32, v: f32) -> Option<(f32, f32)> {
        let (u, v) = match self {
            Self::Static => (u, v),
            Self::Outside => return None,
            Self::Matrix(m) => {
                let d = m[2][0] * u + m[2][1] * v + m[2][2];
                if !d.is_finite() || d.abs() < 1e-6 {
                    return None;
                }
                (
                    (m[0][0] * u + m[0][1] * v + m[0][2]) / d,
                    (m[1][0] * u + m[1][1] * v + m[1][2]) / d,
                )
            }
        };
        // Pixels outside the reference image are transparent matte, not clamped edge pixels.
        ((0. ..=1.).contains(&u) && (0. ..=1.).contains(&v)).then_some((u, v))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inverse_geometry_and_outside_samples_are_safe() {
        let m = [[1., 0., -0.25], [0., 1., 0.], [0., 0., 1.]];
        let motion =
            RasterMotion::new(RasterTrackingMode::Point, vec![RASTER_IDENTITY, m]).unwrap();
        let json = serde_json::to_string(&motion).unwrap();
        assert_eq!(serde_json::from_str::<RasterMotion>(&json).unwrap(), motion);
        assert!(RasterFrame::Matrix(m).uv(0.1, 0.5).is_none());
        assert_eq!(RasterFrame::Matrix(m).uv(0.5, 0.5), Some((0.25, 0.5)));
        assert!(RasterFrame::Outside.uv(0.5, 0.5).is_none());
        assert!(RasterMotion::new(RasterTrackingMode::Planar, vec![[[0.; 3]; 3]]).is_none());
        assert!(RasterMotion::new(
            RasterTrackingMode::Planar,
            vec![[[1., 0., 0.], [0., 1., 0.], [-2., 0., 1.]]]
        )
        .is_none());
        let oversized = serde_json::to_string(&RasterMotion {
            mode: RasterTrackingMode::Point,
            matrices: vec![RASTER_IDENTITY; MAX_RASTER_MOTION_FRAMES + 1],
        })
        .unwrap();
        assert!(serde_json::from_str::<RasterMotion>(&oversized).is_err());
    }
}
