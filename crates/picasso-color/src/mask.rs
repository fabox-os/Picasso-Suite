//! Secondary correction: which part of the picture a node grades. A [`Qualifier`] keys the
//! pixels whose hue, saturation and luminance fall in its ranges; [`PowerWindow`]s are shapes
//! (an ellipse, a rectangle or a gradient). A node with either grades only inside its key: the
//! qualifier's key times the union of its windows, softened by the matte blur.

use serde::{Deserialize, Serialize};

use crate::LUMA;

/// The most windows one node has.
pub const MAX_WINDOWS: usize = 8;
/// Bounded editable control points per polygon or periodic cubic B-spline.
pub const MAX_WINDOW_POINTS: usize = 32;
pub const MAX_BRUSH_POINTS: usize = 512;
/// A separator between distinct paint strokes in the persisted point list.
pub const BRUSH_BREAK: [f32; 2] = [-2.0, -2.0];

/// The HSL qualifier of a node. Hue is in degrees (0 red, 120 green, 240 blue); the other
/// ranges are 0..1. Each range has a soft edge outside it, where the key falls to nothing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Qualifier {
    pub enabled: bool,
    /// The middle of the hue range, 0..360.
    pub hue_center: f32,
    /// How wide the hue range is, 0..360 (360 takes every hue).
    pub hue_width: f32,
    /// The hue's soft edge either side, in degrees.
    pub hue_soft: f32,
    pub sat_low: f32,
    pub sat_high: f32,
    pub sat_soft: f32,
    pub lum_low: f32,
    pub lum_high: f32,
    pub lum_soft: f32,
    /// Grades what is outside the key instead.
    pub invert: bool,
    /// Matte finesse: the blur radius of the key, 0..100 (hundredths of the picture's height).
    pub blur: f32,
    /// Matte finesse: key values under this become 0, 0..1.
    pub clean_black: f32,
    /// Matte finesse: key values over 1 minus this become 1, 0..1.
    pub clean_white: f32,
}

impl Default for Qualifier {
    fn default() -> Self {
        Self {
            enabled: true,
            hue_center: 0.0,
            hue_width: 360.0,
            hue_soft: 10.0,
            sat_low: 0.0,
            sat_high: 1.0,
            sat_soft: 0.05,
            lum_low: 0.0,
            lum_high: 1.0,
            lum_soft: 0.05,
            invert: false,
            blur: 0.0,
            clean_black: 0.0,
            clean_white: 0.0,
        }
    }
}

fn finite(v: f32, fallback: f32) -> f32 {
    if v.is_finite() {
        v
    } else {
        fallback
    }
}

/// 1 inside `low..=high`, falling smoothly to 0 over `soft` outside.
fn range_key(v: f32, low: f32, high: f32, soft: f32) -> f32 {
    let below = if v >= low {
        1.0
    } else if soft <= 0.0 {
        0.0
    } else {
        smooth(1.0 - (low - v) / soft)
    };
    let above = if v <= high {
        1.0
    } else if soft <= 0.0 {
        0.0
    } else {
        smooth(1.0 - (v - high) / soft)
    };
    below.min(above)
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Hue (degrees), saturation and luminance of `rgb`.
pub fn hsl(rgb: [f32; 3]) -> (f32, f32, f32) {
    let max = rgb[0].max(rgb[1]).max(rgb[2]);
    let min = rgb[0].min(rgb[1]).min(rgb[2]);
    let d = max - min;
    let lum = rgb[0] * LUMA[0] + rgb[1] * LUMA[1] + rgb[2] * LUMA[2];
    if d <= 1e-6 {
        return (0.0, 0.0, lum);
    }
    let l = (max + min) / 2.0;
    let sat = d / (1.0 - (2.0 * l - 1.0).abs()).max(1e-6);
    let hue = if max == rgb[0] {
        60.0 * ((rgb[1] - rgb[2]) / d).rem_euclid(6.0)
    } else if max == rgb[1] {
        60.0 * ((rgb[2] - rgb[0]) / d + 2.0)
    } else {
        60.0 * ((rgb[0] - rgb[1]) / d + 4.0)
    };
    (hue, sat.clamp(0.0, 1.0), lum)
}

impl Qualifier {
    pub fn sanitized(mut self) -> Self {
        let d = Self::default();
        self.hue_center = finite(self.hue_center, d.hue_center).rem_euclid(360.0);
        self.hue_width = finite(self.hue_width, d.hue_width).clamp(0.0, 360.0);
        self.hue_soft = finite(self.hue_soft, d.hue_soft).clamp(0.0, 180.0);
        for (v, fallback) in [
            (&mut self.sat_low, d.sat_low),
            (&mut self.sat_high, d.sat_high),
            (&mut self.lum_low, d.lum_low),
            (&mut self.lum_high, d.lum_high),
        ] {
            *v = finite(*v, fallback).clamp(0.0, 1.0);
        }
        for v in [&mut self.sat_soft, &mut self.lum_soft] {
            *v = finite(*v, 0.0).clamp(0.0, 1.0);
        }
        self.blur = finite(self.blur, 0.0).clamp(0.0, 100.0);
        self.clean_black = finite(self.clean_black, 0.0).clamp(0.0, 0.99);
        self.clean_white = finite(self.clean_white, 0.0).clamp(0.0, 0.99);
        self
    }

    /// True when the qualifier keys every pixel fully (and so changes nothing).
    pub fn takes_all(&self) -> bool {
        !self.enabled
            || (!self.invert
                && self.hue_width >= 360.0
                && self.sat_low <= 0.0
                && self.sat_high >= 1.0
                && self.lum_low <= 0.0
                && self.lum_high >= 1.0)
    }

    /// How much of `rgb` (0..1) the qualifier keys, 0..1, before the matte finesse.
    pub fn key(&self, rgb: [f32; 3]) -> f32 {
        if !self.enabled {
            return 1.0;
        }
        let (h, s, l) = hsl(rgb);
        let hue = if self.hue_width >= 360.0 {
            1.0
        } else {
            let distance = (h - self.hue_center).rem_euclid(360.0);
            let distance = distance.min(360.0 - distance);
            range_key(distance, 0.0, self.hue_width / 2.0, self.hue_soft)
        };
        let k = hue
            * range_key(s, self.sat_low, self.sat_high, self.sat_soft)
            * range_key(l, self.lum_low, self.lum_high, self.lum_soft);
        if self.invert {
            1.0 - k
        } else {
            k
        }
    }

    /// Picks the colour `rgb`: a narrow range around its hue, saturation and luminance.
    pub fn pick(rgb: [f32; 3]) -> Self {
        let (h, s, l) = hsl(rgb);
        Self {
            hue_center: h,
            hue_width: 30.0,
            hue_soft: 12.0,
            sat_low: (s - 0.25).max(0.0),
            sat_high: (s + 0.25).min(1.0),
            sat_soft: 0.1,
            lum_low: (l - 0.3).max(0.0),
            lum_high: (l + 0.3).min(1.0),
            lum_soft: 0.1,
            ..Self::default()
        }
    }
}

/// The shape of a window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum WindowShape {
    /// An ellipse.
    #[default]
    Circle,
    /// A rectangle.
    Linear,
    /// Everything on one side of a line, with a soft ramp across it.
    Gradient,
    /// A closed, editable polygon.
    Polygon,
    /// A closed, periodic cubic B-spline with editable control points.
    BSpline,
    /// Hand-painted strokes in picture fractions, separated by BRUSH_BREAK.
    Brush,
    /// A fixed, full-picture matte obtained from an explicitly generated subject mask.
    Raster,
}

impl WindowShape {
    pub fn label(self) -> &'static str {
        match self {
            WindowShape::Circle => "Circle",
            WindowShape::Linear => "Linear",
            WindowShape::Gradient => "Gradient",
            WindowShape::Polygon => "Polygon",
            WindowShape::BSpline => "B-Spline",
            WindowShape::Brush => "Paint",
            WindowShape::Raster => "Subject matte",
        }
    }

    pub fn is_path(self) -> bool {
        matches!(self, Self::Polygon | Self::BSpline)
    }

    pub fn min_points(self) -> usize {
        if self == Self::BSpline {
            4
        } else {
            3
        }
    }
}

/// A power window. Places and sizes are fractions of the picture (0.5 is the middle), so
/// they fit every resolution; the rotation is in degrees.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PowerWindow {
    /// The clip-local frame on which the saved raster was made. None means a legacy or
    /// invalidated anchor which must be explicitly chosen again before tracking.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub raster_reference_frame: Option<u64>,
    /// Measured geometric path from the reference matte, in normalized picture UV.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub raster_motion: Option<crate::RasterMotion>,
    /// Independently inferred foreground probabilities for a bounded explicit frame range.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub raster_sequence: Option<crate::RasterSequence>,

    /// Evaluated only on the renderer's temporary node copy.
    #[serde(skip)]
    pub raster_frame: crate::RasterFrame,
    pub enabled: bool,
    pub shape: WindowShape,
    pub center: [f32; 2],
    /// Width and height, as fractions of the picture's width and height.
    pub size: [f32; 2],
    pub rotation: f32,
    /// How wide the soft edge is, 0..1 of the window's size (half inside, half outside).
    pub softness: f32,
    /// Grades what is outside the window instead.
    pub invert: bool,
    /// The path's local normalized control points (-1 to 1 is the original window extent).
    /// Older ellipse/rectangle/gradient windows have no points and load unchanged.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<[f32; 2]>,
    /// A bounded 320×320 soft mask in picture coordinates; no file reference or executable model.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "bounded_raster"
    )]
    pub raster: Vec<u8>,
}

impl Default for PowerWindow {
    fn default() -> Self {
        Self {
            raster_reference_frame: None,
            raster_motion: None,
            raster_sequence: None,
            raster_frame: Default::default(),
            enabled: true,
            shape: WindowShape::Circle,
            center: [0.5, 0.5],
            size: [0.4, 0.5],
            rotation: 0.0,
            softness: 0.2,
            invert: false,
            points: Vec::new(),
            raster: Vec::new(),
        }
    }
}

const RASTER_SIDE: usize = 320;
const RASTER_LEN: usize = RASTER_SIDE * RASTER_SIDE;
fn bounded_raster<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
    struct Bounded;
    impl<'de> serde::de::Visitor<'de> for Bounded {
        type Value = Vec<u8>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("at most 102400 grayscale matte samples")
        }
        fn visit_seq<A: serde::de::SeqAccess<'de>>(
            self,
            mut seq: A,
        ) -> Result<Self::Value, A::Error> {
            let mut data = Vec::with_capacity(seq.size_hint().unwrap_or(0).min(RASTER_LEN));
            while let Some(v) = seq.next_element::<u8>()? {
                if data.len() == RASTER_LEN {
                    return Err(serde::de::Error::custom(
                        "subject matte exceeds fixed resolution",
                    ));
                }
                data.push(v);
            }
            Ok(data)
        }
    }
    d.deserialize_seq(Bounded)
}
fn raster_sample<T: Copy + Into<f32>>(data: &[T], x: f32, y: f32) -> f32 {
    if data.len() != RASTER_LEN || !x.is_finite() || !y.is_finite() {
        return 0.;
    }
    let last = (RASTER_SIDE - 1) as f32;
    let x = (x * RASTER_SIDE as f32 - 0.5).clamp(0., last);
    let y = (y * RASTER_SIDE as f32 - 0.5).clamp(0., last);
    let x0 = x.floor() as usize;
    let y0 = y.floor() as usize;
    let x1 = (x0 + 1).min(RASTER_SIDE - 1);
    let y1 = (y0 + 1).min(RASTER_SIDE - 1);
    let fx = x - x0 as f32;
    let fy = y - y0 as f32;
    let at = |x: usize, y: usize| data[y * RASTER_SIDE + x].into();
    let a = at(x0, y0) * (1. - fx) + at(x1, y0) * fx;
    let b = at(x0, y1) * (1. - fx) + at(x1, y1) * fx;
    a * (1. - fy) + b * fy
}

fn default_points(shape: WindowShape) -> Vec<[f32; 2]> {
    match shape {
        WindowShape::Polygon => vec![
            [-0.8, -0.75],
            [0.2, -1.0],
            [1.0, -0.15],
            [0.65, 0.95],
            [-0.9, 0.7],
        ],
        WindowShape::BSpline => vec![[-1.2, -1.2], [1.2, -1.2], [1.2, 1.2], [-1.2, 1.2]],
        _ => Vec::new(),
    }
}

/// Minimum distance to an edge plus an even-odd inclusion test. Used for individual sample
/// queries and the image borders of the path rasterizer.
fn path_sample(path: &[[f32; 2]], x: f32, y: f32) -> (bool, f32) {
    let mut inside = false;
    let mut dist = f32::INFINITY;
    for i in 0..path.len() {
        let [ax, ay] = path[i];
        let [bx, by] = path[(i + 1) % path.len()];
        if (ay > y) != (by > y) && x < (bx - ax) * (y - ay) / (by - ay) + ax {
            inside = !inside;
        }
        let (dx, dy) = (bx - ax, by - ay);
        let t =
            (((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy).max(0.00001)).clamp(0.0, 1.0);
        dist = dist.min((x - ax - t * dx).hypot(y - ay - t * dy));
    }
    (inside, dist)
}

impl PowerWindow {
    pub fn new(shape: WindowShape) -> Self {
        Self {
            shape,
            points: default_points(shape),
            size: if shape == WindowShape::Brush {
                [0.08, 0.08]
            } else {
                Self::default().size
            },
            ..Self::default()
        }
    }

    /// Create a static user-generated matte; the model output is copied into the project.
    pub fn from_subject_matte(raster: Vec<u8>) -> Option<Self> {
        if raster.len() != RASTER_LEN {
            return None;
        }
        Some(Self {
            shape: WindowShape::Raster,
            raster,
            size: [1., 1.],
            softness: 0.,
            ..Self::default()
        })
    }

    pub fn sanitized(mut self) -> Self {
        let d = Self::default();
        for c in 0..2 {
            self.center[c] = finite(self.center[c], d.center[c]).clamp(-1.0, 2.0);
            self.size[c] = finite(self.size[c], d.size[c]).clamp(0.005, 4.0);
        }
        self.rotation = finite(self.rotation, 0.0).clamp(-360.0, 360.0);
        self.softness = finite(self.softness, d.softness).clamp(0.0, 1.0);
        self.points.retain(|p| p[0].is_finite() && p[1].is_finite());
        self.raster_frame = Default::default();
        if self.shape == WindowShape::Raster {
            self.raster_motion = self
                .raster_motion
                .take()
                .and_then(crate::RasterMotion::sanitized);
            self.raster_sequence = self
                .raster_sequence
                .take()
                .and_then(crate::RasterSequence::sanitized);
            if self.raster_sequence.is_some() {
                self.raster_motion = None;
            }
            self.points.clear();
            self.center = [0.5, 0.5];
            self.size = [1., 1.];
            self.rotation = 0.;
            if self.raster.len() != RASTER_LEN {
                self.raster.clear();
                self.raster_motion = None;
                self.raster_sequence = None;
                self.raster_reference_frame = None;
                self.invert = false;
            }
            return self;
        }
        self.raster.clear();
        self.raster_motion = None;
        self.raster_sequence = None;
        self.raster_reference_frame = None;
        if self.shape == WindowShape::Brush {
            self.size[0] = self.size[0].clamp(0.005, 0.25);
            self.points.truncate(MAX_BRUSH_POINTS);
            for p in &mut self.points {
                if *p != BRUSH_BREAK {
                    p[0] = p[0].clamp(0.0, 1.0);
                    p[1] = p[1].clamp(0.0, 1.0);
                }
            }
            return self;
        }
        self.points.truncate(MAX_WINDOW_POINTS);
        for p in &mut self.points {
            for v in p {
                *v = v.clamp(-2.0, 2.0);
            }
        }
        if self.shape.is_path() && self.points.len() < self.shape.min_points() {
            self.points = default_points(self.shape);
        }
        self
    }

    /// Evaluates a closed periodic uniform cubic B-spline in normalized local coordinates.
    /// Polygon contours are their original vertices. This same contour drives the overlay and
    /// the filled raster, so moving a visible control point changes the actual rendered mask.
    pub fn path_outline(&self) -> Vec<[f32; 2]> {
        let points = if self.points.len() < self.shape.min_points() {
            default_points(self.shape)
        } else {
            self.points
                .iter()
                .take(MAX_WINDOW_POINTS)
                .copied()
                .collect()
        };
        if self.shape != WindowShape::BSpline || points.is_empty() {
            return points;
        }
        let mut out = Vec::with_capacity(points.len() * 12);
        let n = points.len();
        for i in 0..n {
            let p = [
                points[(i + n - 1) % n],
                points[i],
                points[(i + 1) % n],
                points[(i + 2) % n],
            ];
            for k in 0..12 {
                let t = k as f32 / 12.0;
                let (t2, t3) = (t * t, t * t * t);
                let weights = [
                    (1.0 - t).powi(3),
                    3.0 * t3 - 6.0 * t2 + 4.0,
                    -3.0 * t3 + 3.0 * t2 + 3.0 * t + 1.0,
                    t3,
                ];
                out.push(
                    [0, 1].map(|c| p.iter().zip(weights).map(|(p, k)| p[c] * k).sum::<f32>() / 6.0),
                );
            }
        }
        out
    }

    fn pixel_path(&self, width: f32, height: f32) -> Vec<[f32; 2]> {
        let (s, c) = self.rotation.to_radians().sin_cos();
        let (rx, ry) = (
            (self.size[0] * width * 0.5).max(0.5),
            (self.size[1] * height * 0.5).max(0.5),
        );
        self.path_outline()
            .into_iter()
            .map(|[x, y]| {
                [
                    self.center[0] * width + x * rx * c - y * ry * s,
                    self.center[1] * height + x * rx * s + y * ry * c,
                ]
            })
            .collect()
    }

    fn feather_pixels(&self, width: f32, height: f32) -> f32 {
        self.softness
            * (self.size[0] * width * 0.5)
                .min(self.size[1] * height * 0.5)
                .max(0.5)
    }

    /// Scanline fill followed by a two-pass chamfer distance transform around the real path.
    /// Runtime is linear in frame pixels plus edges*height, rather than evaluating every spline
    /// segment for every 4K pixel. Soft edge is in pixels relative to the window's smaller radius.
    fn path_mask(&self, width: usize, height: usize) -> Vec<f32> {
        let mut path = self.pixel_path(width as f32, height as f32);
        let soft = self.feather_pixels(width as f32, height as f32);
        // A mask often occupies only a face or a small part of a 4K frame. Do expensive
        // distance work inside its feathered bounds instead of across the entire picture.
        let frame_width = width;
        let frame_height = height;
        let margin = soft * 0.5 + 2.0;
        let mut min = [f32::INFINITY; 2];
        let mut max = [f32::NEG_INFINITY; 2];
        for p in &path {
            for i in 0..2 {
                min[i] = min[i].min(p[i]);
                max[i] = max[i].max(p[i]);
            }
        }
        let dims = [width, height];
        let offset = [0, 1].map(|i| (min[i] - margin).floor().clamp(0.0, dims[i] as f32) as usize);
        let end = [0, 1].map(|i| (max[i] + margin).ceil().clamp(0.0, dims[i] as f32) as usize);
        let outside = if self.invert { 1.0 } else { 0.0 };
        let width = end[0].saturating_sub(offset[0]);
        let height = end[1].saturating_sub(offset[1]);
        if width == 0 || height == 0 {
            return vec![outside; frame_width * frame_height];
        }
        for p in &mut path {
            p[0] -= offset[0] as f32;
            p[1] -= offset[1] as f32;
        }
        let len = width * height;
        let mut mask = vec![0.0; len];
        let mut crosses = Vec::with_capacity(path.len());
        for y in 0..height {
            let py = y as f32 + 0.5;
            crosses.clear();
            for i in 0..path.len() {
                let [ax, ay] = path[i];
                let [bx, by] = path[(i + 1) % path.len()];
                if (ay > py) != (by > py) {
                    crosses.push(ax + (py - ay) * (bx - ax) / (by - ay));
                }
            }
            crosses.sort_by(f32::total_cmp);
            for pair in crosses.chunks_exact(2) {
                let x0 = (pair[0] - 0.5).ceil().max(0.0).min(width as f32) as usize;
                let x1 = (pair[1] - 0.5).ceil().max(0.0).min(width as f32) as usize;
                if x0 < x1 {
                    mask[y * width + x0..y * width + x1].fill(1.0);
                }
            }
        }
        if soft > 0.0 {
            let mut dist = vec![f32::INFINITY; len];
            // Seeds on both sides of every scanline edge; the image border is seeded from the
            // actual polygon, even if the nearest edge lies just outside the picture.
            for y in 0..height {
                for x in 0..width {
                    let i = y * width + x;
                    if x == 0 || y == 0 || x + 1 == width || y + 1 == height {
                        dist[i] = path_sample(&path, x as f32 + 0.5, y as f32 + 0.5).1;
                    }
                    if x > 0 && mask[i] != mask[i - 1] {
                        dist[i] = dist[i].min(0.5);
                        dist[i - 1] = dist[i - 1].min(0.5);
                    }
                    if y > 0 && mask[i] != mask[i - width] {
                        dist[i] = dist[i].min(0.5);
                        dist[i - width] = dist[i - width].min(0.5);
                    }
                }
            }
            let diag = std::f32::consts::SQRT_2;
            for y in 0..height {
                for x in 0..width {
                    let i = y * width + x;
                    if x > 0 {
                        dist[i] = dist[i].min(dist[i - 1] + 1.0);
                    }
                    if y > 0 {
                        dist[i] = dist[i].min(dist[i - width] + 1.0);
                        if x > 0 {
                            dist[i] = dist[i].min(dist[i - width - 1] + diag);
                        }
                        if x + 1 < width {
                            dist[i] = dist[i].min(dist[i - width + 1] + diag);
                        }
                    }
                }
            }
            for y in (0..height).rev() {
                for x in (0..width).rev() {
                    let i = y * width + x;
                    if x + 1 < width {
                        dist[i] = dist[i].min(dist[i + 1] + 1.0);
                    }
                    if y + 1 < height {
                        dist[i] = dist[i].min(dist[i + width] + 1.0);
                        if x > 0 {
                            dist[i] = dist[i].min(dist[i + width - 1] + diag);
                        }
                        if x + 1 < width {
                            dist[i] = dist[i].min(dist[i + width + 1] + diag);
                        }
                    }
                }
            }
            for (m, d) in mask.iter_mut().zip(dist) {
                let signed = if *m > 0.5 { -d } else { d };
                *m = smooth(0.5 - signed / soft);
            }
        }
        if self.invert {
            for m in &mut mask {
                *m = 1.0 - *m;
            }
        }
        if width == frame_width && height == frame_height {
            return mask;
        }
        let mut full = vec![outside; frame_width * frame_height];
        for (y, row) in mask.chunks_exact(width).enumerate() {
            let start = (offset[1] + y) * frame_width + offset[0];
            full[start..start + width].copy_from_slice(row);
        }
        full
    }

    /// One new freehand stroke, with normalized coordinates. Repeated nearby points are
    /// skipped, preserving the bounded record for meaningful movement. Each gesture is undoable.
    pub fn brush_point(&mut self, p: [f32; 2], begin: bool) {
        if self.shape != WindowShape::Brush || !p.iter().all(|v| v.is_finite()) {
            return;
        }
        let p = p.map(|v| v.clamp(0.0, 1.0));
        if begin && !self.points.is_empty() {
            if self.points.len() + 2 > MAX_BRUSH_POINTS {
                return;
            }
            self.points.push(BRUSH_BREAK);
        }
        if self.points.len() >= MAX_BRUSH_POINTS {
            return;
        }
        if !begin
            && self
                .points
                .last()
                .is_some_and(|q| *q != BRUSH_BREAK && (p[0] - q[0]).hypot(p[1] - q[1]) < 0.001)
        {
            return;
        }
        self.points.push(p);
    }

    pub fn remove_brush_stroke(&mut self) {
        if self.shape != WindowShape::Brush {
            return;
        }
        if let Some(i) = self.points.iter().rposition(|p| *p == BRUSH_BREAK) {
            self.points.truncate(i);
        } else {
            self.points.clear();
        }
    }

    fn brush_segments(&self, width: f32, height: f32) -> Vec<([f32; 2], [f32; 2])> {
        let map = |p: [f32; 2]| [p[0].clamp(0.0, 1.0) * width, p[1].clamp(0.0, 1.0) * height];
        let mut segments = Vec::new();
        for stroke in
            self.points[..self.points.len().min(MAX_BRUSH_POINTS)].split(|p| *p == BRUSH_BREAK)
        {
            if let Some(p) = stroke.first().filter(|p| p.iter().all(|v| v.is_finite())) {
                segments.push((map(*p), map(*p)));
            }
            for pair in stroke.windows(2) {
                if pair.iter().flatten().all(|v| v.is_finite()) {
                    segments.push((map(pair[0]), map(pair[1])));
                }
            }
        }
        segments
    }

    fn brush_radius(&self, w: f32, h: f32) -> f32 {
        (finite(self.size[0], 0.08).clamp(0.005, 0.25) * w.min(h) * 0.5).max(0.5)
    }

    fn brush_coverage(&self, d: f32, radius: f32) -> f32 {
        let feather = (finite(self.softness, 0.2).clamp(0.0, 1.0) * radius).max(0.75);
        smooth((radius + feather * 0.5 - d) / feather)
    }

    fn segment_distance(a: [f32; 2], b: [f32; 2], x: f32, y: f32) -> f32 {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let t = (((x - a[0]) * dx + (y - a[1]) * dy) / (dx * dx + dy * dy).max(0.00001))
            .clamp(0.0, 1.0);
        (x - a[0] - t * dx).hypot(y - a[1] - t * dy)
    }

    /// Rasterize only the bounds of each swept brush segment, not every segment at every
    /// output pixel. The stroke exterior is untouched and independent strokes never connect.
    fn brush_mask(&self, w: usize, h: usize) -> Vec<f32> {
        let mut mask = vec![0.0f32; w * h];
        let radius = self.brush_radius(w as f32, h as f32);
        let margin = radius * 1.5 + 1.0;
        for (a, b) in self.brush_segments(w as f32, h as f32) {
            let x0 = (a[0].min(b[0]) - margin).floor().clamp(0.0, w as f32) as usize;
            let x1 = (a[0].max(b[0]) + margin).ceil().clamp(0.0, w as f32) as usize;
            let y0 = (a[1].min(b[1]) - margin).floor().clamp(0.0, h as f32) as usize;
            let y1 = (a[1].max(b[1]) + margin).ceil().clamp(0.0, h as f32) as usize;
            for y in y0..y1 {
                for x in x0..x1 {
                    let d = Self::segment_distance(a, b, x as f32 + 0.5, y as f32 + 0.5);
                    mask[y * w + x] = mask[y * w + x].max(self.brush_coverage(d, radius));
                }
            }
        }
        if self.invert {
            for v in &mut mask {
                *v = 1.0 - *v;
            }
        }
        mask
    }

    /// Bounding rectangle of the solid-enough region in saved reference picture UV.
    pub fn raster_bounds(&self) -> Option<([f32; 2], [f32; 2])> {
        if self.shape != WindowShape::Raster || self.raster.len() != RASTER_LEN {
            return None;
        }
        let mut lo = [RASTER_SIDE; 2];
        let mut hi = [0; 2];
        for (i, &v) in self.raster.iter().enumerate() {
            if v >= 128 {
                let p = [i % RASTER_SIDE, i / RASTER_SIDE];
                for c in 0..2 {
                    lo[c] = lo[c].min(p[c]);
                    hi[c] = hi[c].max(p[c] + 1);
                }
            }
        }
        if lo[0] >= hi[0] || lo[1] >= hi[1] {
            return None;
        }
        Some((
            lo.map(|v| v as f32 / RASTER_SIDE as f32),
            hi.map(|v| v as f32 / RASTER_SIDE as f32),
        ))
    }

    pub fn sample_raster_at(&mut self, frame: u64) {
        if let Some(sequence) = &self.raster_sequence {
            if let Some(mask) = sequence.frame(frame) {
                self.raster = mask.to_vec();
                self.raster_frame = crate::RasterFrame::Static;
            } else {
                self.raster_frame = crate::RasterFrame::Outside;
            }
            return;
        }
        self.raster_frame = match &self.raster_motion {
            Some(m) => m
                .matrices
                .get(usize::try_from(frame).unwrap_or(usize::MAX))
                .map_or(crate::RasterFrame::Outside, |m| {
                    crate::RasterFrame::Matrix(*m)
                }),
            None => crate::RasterFrame::Static,
        };
    }

    pub fn invalidate_raster_motion(&mut self) {
        self.raster_motion = None;
        self.raster_sequence = None;
        self.raster_reference_frame = None;
        self.raster_frame = Default::default();
    }

    /// Keep a tracked matte identical on surviving frames of a split/head trim.
    /// Extending the head adds unmeasured footage: discard its path, but retain the shifted
    /// reference anchor so the user can remeasure it. A reference removed by a cut cannot
    /// be used to retrack without the user's explicit new anchor.
    pub fn shift_raster_motion(&mut self, delta: i64) {
        if self.shape != WindowShape::Raster || delta == 0 {
            return;
        }
        self.raster_reference_frame = self
            .raster_reference_frame
            .and_then(|frame| frame.checked_add_signed(delta));
        if let Some(seq) = self.raster_sequence.as_mut() {
            seq.shift(delta);
        }
        self.raster_frame = Default::default();
        if delta > 0 {
            self.raster_motion = None;
            return;
        }
        if let Some(m) = self.raster_motion.as_mut() {
            let cut = delta.unsigned_abs().min(m.matrices.len() as u64) as usize;
            m.matrices.drain(..cut);
            if m.matrices.is_empty() {
                self.raster_motion = None;
            }
        }
    }

    /// The window's value at pixel (`x`, `y`) of a `width` x `height` picture, 0..1.
    fn raster_mask(&self, w: usize, h: usize) -> Vec<f32> {
        let len = w.saturating_mul(h);
        if self.raster.len() != RASTER_LEN
            || w == 0
            || h == 0
            || self.raster_frame == crate::RasterFrame::Outside
        {
            return vec![0.; len];
        }
        let raw: Vec<f32> = self.raster.iter().map(|&v| f32::from(v) / 255.).collect();
        let radius = (self.softness.clamp(0., 1.) * 24.).round() as usize;
        let blurred = if radius > 0 {
            let rows = crate::grade::blur_rows(&raw, RASTER_SIDE, radius);
            crate::grade::blur_columns(&rows, RASTER_SIDE, RASTER_SIDE, radius)
        } else {
            raw
        };
        (0..len)
            .map(|i| {
                let v = self
                    .raster_frame
                    .uv(
                        (i % w) as f32 / w as f32 + 0.5 / w as f32,
                        (i / w) as f32 / h as f32 + 0.5 / h as f32,
                    )
                    .map_or(0., |(u, v)| raster_sample(&blurred, u, v));
                if self.invert {
                    1. - v
                } else {
                    v
                }
            })
            .collect()
    }
    pub fn value(&self, x: f32, y: f32, width: f32, height: f32) -> f32 {
        if !self.enabled {
            return 0.0;
        }
        let (s, c) = (-self.rotation.to_radians()).sin_cos();
        let dx = x - self.center[0] * width;
        let dy = y - self.center[1] * height;
        // In the window's own (unrotated) frame, in pixels.
        let (u, v) = (dx * c - dy * s, dx * s + dy * c);
        let rx = (self.size[0] * width / 2.0).max(0.5);
        let ry = (self.size[1] * height / 2.0).max(0.5);
        let soft = self.softness;
        let inside = |d: f32| {
            // d is 1 on the edge.
            if soft <= 0.0 {
                if d <= 1.0 {
                    1.0
                } else {
                    0.0
                }
            } else {
                smooth((1.0 + soft / 2.0 - d) / soft)
            }
        };
        let k = match self.shape {
            WindowShape::Raster => {
                if self.raster.len() != RASTER_LEN
                    || width <= 0.
                    || height <= 0.
                    || self.raster_frame == crate::RasterFrame::Outside
                {
                    return 0.;
                }
                self.raster_frame
                    .uv(x / width, y / height)
                    .map_or(0., |(u, v)| raster_sample(&self.raster, u, v) / 255.)
            }
            WindowShape::Brush => {
                let radius = self.brush_radius(width, height);
                self.brush_segments(width, height)
                    .iter()
                    .map(|(a, b)| self.brush_coverage(Self::segment_distance(*a, *b, x, y), radius))
                    .fold(0.0, f32::max)
            }
            WindowShape::Circle => inside(((u / rx).powi(2) + (v / ry).powi(2)).sqrt()),
            WindowShape::Linear => inside((u / rx).abs().max((v / ry).abs())),
            // Above the line through the centre: 1; the ramp is the window's height.
            WindowShape::Gradient => smooth(0.5 - v / (2.0 * ry).max(1.0)),
            WindowShape::Polygon | WindowShape::BSpline => {
                let (inside, distance) = path_sample(&self.pixel_path(width, height), x, y);
                let soft = self.feather_pixels(width, height);
                if soft > 0.0 {
                    smooth(0.5 - (if inside { -distance } else { distance }) / soft)
                } else if inside || distance < 1e-5 {
                    1.0
                } else {
                    0.0
                }
            }
        };
        if self.invert {
            1.0 - k
        } else {
            k
        }
    }
}

/// The key of a node over a whole picture (`rgba` before the node), one value per pixel, or
/// None when the node grades everything.
pub fn node_key(
    qualifier: Option<&Qualifier>,
    windows: &[PowerWindow],
    rgba: &[u8],
    width: usize,
    height: usize,
) -> Option<Vec<f32>> {
    let qualifier = qualifier.filter(|q| !q.takes_all());
    let windows: Vec<&PowerWindow> = windows.iter().filter(|w| w.enabled).collect();
    if qualifier.is_none() && windows.is_empty() {
        return None;
    }
    let len = width.checked_mul(height)?;
    if len == 0 || rgba.len() < len.checked_mul(4)? {
        return None;
    }
    let mut key: Vec<f32> = match qualifier {
        Some(q) => rgba
            .chunks_exact(4)
            .take(len)
            .map(|px| q.key([0, 1, 2].map(|c| f32::from(px[c]) / 255.0)))
            .collect(),
        None => vec![1.0; len],
    };
    if let Some(q) = qualifier {
        if q.clean_black > 0.0 || q.clean_white > 0.0 {
            let (lo, hi) = (
                q.clean_black,
                (1.0 - q.clean_white).max(q.clean_black + 0.01),
            );
            for k in &mut key {
                *k = ((*k - lo) / (hi - lo)).clamp(0.0, 1.0);
            }
        }
        if q.blur > 0.0 {
            let radius = ((q.blur / 100.0) * height as f32 * 0.1).round() as usize;
            if radius > 0 {
                let rows = crate::grade::blur_rows(&key, width, radius);
                key = crate::grade::blur_columns(&rows, width, height, radius);
            }
        }
    }
    if windows.iter().any(|win| {
        win.shape.is_path() || matches!(win.shape, WindowShape::Brush | WindowShape::Raster)
    }) {
        let mut union = vec![0.0f32; len];
        for win in &windows {
            if win.shape == WindowShape::Raster {
                for (u, m) in union.iter_mut().zip(win.raster_mask(width, height)) {
                    *u = (*u).max(m);
                }
            } else if win.shape == WindowShape::Brush {
                for (u, m) in union.iter_mut().zip(win.brush_mask(width, height)) {
                    *u = (*u).max(m);
                }
            } else if win.shape.is_path() {
                for (u, m) in union.iter_mut().zip(win.path_mask(width, height)) {
                    *u = (*u).max(m);
                }
            } else {
                for (i, u) in union.iter_mut().enumerate() {
                    let (x, y) = ((i % width) as f32 + 0.5, (i / width) as f32 + 0.5);
                    *u = (*u).max(win.value(x, y, width as f32, height as f32));
                }
            }
        }
        for (k, u) in key.iter_mut().zip(union) {
            *k *= u;
        }
    } else if !windows.is_empty() {
        let (w, h) = (width as f32, height as f32);
        for (i, k) in key.iter_mut().enumerate() {
            let (x, y) = ((i % width) as f32 + 0.5, (i / width) as f32 + 0.5);
            let shape = windows
                .iter()
                .map(|win| win.value(x, y, w, h))
                .fold(0.0f32, f32::max);
            *k *= shape;
        }
    }
    Some(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_subject_matte_scales_and_roundtrips_with_no_model_dependency() {
        let mut pixels = vec![0; RASTER_LEN];
        for row in pixels.chunks_exact_mut(RASTER_SIDE) {
            row[..RASTER_SIDE / 2].fill(255);
        }
        let mut win = PowerWindow::from_subject_matte(pixels).unwrap();
        let picture = vec![255u8; 32 * 16 * 4];
        let mask = node_key(None, &[win.clone()], &picture, 32, 16).unwrap();
        assert_eq!(mask[0], 1.);
        assert_eq!(mask[31], 0.);
        let restored: PowerWindow =
            serde_json::from_str(&serde_json::to_string(&win).unwrap()).unwrap();
        assert_eq!(restored, win);
        win.invert = true;
        assert_eq!(
            node_key(None, &[win.clone()], &picture, 32, 16).unwrap()[0],
            0.
        );
        win.raster.clear();
        assert!(node_key(None, &[win], &picture, 32, 16)
            .unwrap()
            .iter()
            .all(|&v| v == 0.));
        assert!(PowerWindow::from_subject_matte(vec![1; 10]).is_none());
    }

    #[test]
    fn hsl_reads_the_primaries() {
        assert_eq!(hsl([1.0, 0.0, 0.0]).0, 0.0);
        assert!((hsl([0.0, 1.0, 0.0]).0 - 120.0).abs() < 1e-3);
        assert!((hsl([0.0, 0.0, 1.0]).0 - 240.0).abs() < 1e-3);
        assert_eq!(hsl([0.5, 0.5, 0.5]).1, 0.0);
    }

    #[test]
    fn a_picked_colour_keys_itself_and_not_its_opposite() {
        let q = Qualifier::pick([0.8, 0.2, 0.2]);
        assert!(q.key([0.8, 0.2, 0.2]) > 0.99);
        assert_eq!(q.key([0.2, 0.2, 0.8]), 0.0);
        assert_eq!(q.key([0.2, 0.8, 0.2]), 0.0);
        let inverted = Qualifier { invert: true, ..q };
        assert_eq!(inverted.key([0.2, 0.2, 0.8]), 1.0);
        // The hue range wraps around red.
        let reds = Qualifier {
            hue_center: 355.0,
            hue_width: 20.0,
            ..Qualifier::default()
        };
        assert!(reds.key([1.0, 0.0, 0.05]) > 0.99);
    }

    #[test]
    fn a_circle_is_full_inside_and_empty_outside() {
        let w = PowerWindow {
            softness: 0.0,
            ..PowerWindow::default()
        };
        assert_eq!(w.value(50.0, 50.0, 100.0, 100.0), 1.0);
        assert_eq!(w.value(2.0, 2.0, 100.0, 100.0), 0.0);
        let soft = PowerWindow::default();
        let edge = soft.value(70.0, 50.0, 100.0, 100.0);
        assert!(edge > 0.0 && edge < 1.0, "{edge}");
        let rect = PowerWindow {
            shape: WindowShape::Linear,
            softness: 0.0,
            ..PowerWindow::default()
        };
        // The rectangle has corners the circle does not.
        assert_eq!(rect.value(69.0, 73.0, 100.0, 100.0), 1.0);
        assert_eq!(w.value(69.0, 73.0, 100.0, 100.0), 0.0);
        let grad = PowerWindow::new(WindowShape::Gradient);
        assert!(grad.value(50.0, 0.0, 100.0, 100.0) > 0.99);
        assert!(grad.value(50.0, 99.0, 100.0, 100.0) < 0.01);
    }

    #[test]
    fn editable_polygon_and_bspline_raster_are_real_closed_paths() {
        for shape in [WindowShape::Polygon, WindowShape::BSpline] {
            let mut w = PowerWindow::new(shape);
            w.softness = 0.0;
            let rgba = [120, 120, 120, 255].repeat(64 * 64);
            let key = node_key(None, &[w.clone()], &rgba, 64, 64).unwrap();
            assert_eq!(key[32 * 64 + 32], 1.0);
            assert_eq!(key[0], 0.0);
            let contour = w.path_outline();
            assert_eq!(
                contour.len(),
                if shape == WindowShape::BSpline {
                    w.points.len() * 12
                } else {
                    w.points.len()
                }
            );
            for p in &mut w.points {
                p[0] -= 0.9;
            }
            let moved = node_key(None, &[w.clone()], &rgba, 64, 64).unwrap();
            assert_ne!(moved, key);
            w.invert = true;
            let inverted = node_key(None, &[w.clone()], &rgba, 64, 64).unwrap();
            assert!(moved
                .iter()
                .zip(inverted)
                .all(|(a, b)| (*a + b - 1.0).abs() < 1e-6));
            w.points.extend([[f32::NAN, 1.0]; 100]);
            assert!(w.sanitized().points.len() <= MAX_WINDOW_POINTS);
        }
    }

    #[test]
    fn paint_strokes_grade_only_the_painted_pixels_and_round_trip() {
        let mut brush = PowerWindow::new(WindowShape::Brush);
        brush.size[0] = 0.1;
        brush.brush_point([0.15, 0.25], true);
        brush.brush_point([0.35, 0.25], false);
        brush.brush_point([0.65, 0.75], true);
        brush.brush_point([0.85, 0.75], false);
        let saved = serde_json::to_string(&brush).unwrap();
        let mut brush: PowerWindow = serde_json::from_str(&saved).unwrap();
        let mut picture = [100u8, 100, 100, 255].repeat(100 * 100);
        let grade = crate::ColorGrade {
            gain: [2.0; 3],
            windows: vec![brush.clone()],
            ..Default::default()
        };
        grade.apply_frame(&mut picture, 100, 100);
        let red = |x: usize, y: usize| picture[(y * 100 + x) * 4];
        assert_eq!(red(25, 25), 200);
        assert_eq!(red(75, 75), 200);
        assert_eq!(red(50, 50), 100, "separate strokes must not be joined");
        assert_eq!(red(5, 5), 100);
        brush.remove_brush_stroke();
        assert_eq!(brush.points.len(), 2);
        let key = node_key(None, &[brush.clone()], &picture, 100, 100).unwrap();
        assert_eq!(key[25 * 100 + 25], 1.0);
        assert_eq!(key[75 * 100 + 75], 0.0);
        brush.invert = true;
        let inv = node_key(None, &[brush], &picture, 100, 100).unwrap();
        assert!(key
            .iter()
            .zip(inv)
            .all(|(a, b)| (*a + b - 1.0).abs() < 1e-6));
    }

    #[test]
    fn path_bounds_are_safe_for_outside_and_inverted_regions() {
        let mut w = PowerWindow::new(WindowShape::BSpline);
        w.center = [-0.8, -0.8];
        w.size = [0.1, 0.1];
        let rgba = [120, 120, 120, 255].repeat(100 * 100);
        let key = node_key(None, &[w.clone()], &rgba, 100, 100).unwrap();
        assert!(key.iter().all(|v| *v == 0.0));
        w.invert = true;
        let inv = node_key(None, &[w], &rgba, 100, 100).unwrap();
        assert!(inv.iter().all(|v| *v == 1.0));
    }

    #[test]
    fn path_feather_grades_softly_at_boundary() {
        let w = PowerWindow {
            shape: WindowShape::Polygon,
            points: vec![[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]],
            softness: 0.4,
            ..Default::default()
        };
        let rgba = [120, 120, 120, 255].repeat(100 * 100);
        let key = node_key(None, &[w], &rgba, 100, 100).unwrap();
        assert_eq!(key[50 * 100 + 50], 1.0);
        assert_eq!(key[0], 0.0);
        let edge = key[50 * 100 + 70];
        assert!(edge > 0.0 && edge < 1.0, "{edge}");
    }

    #[test]
    fn the_key_combines_the_qualifier_and_the_windows() {
        // Two pixels: red on the left, blue on the right.
        let rgba = [200, 20, 20, 255, 20, 20, 200, 255];
        let q = Qualifier::pick([200.0 / 255.0, 20.0 / 255.0, 20.0 / 255.0]);
        let key = node_key(Some(&q), &[], &rgba, 2, 1).unwrap();
        assert!(key[0] > 0.99 && key[1] == 0.0);
        let right = PowerWindow {
            shape: WindowShape::Linear,
            center: [0.75, 0.5],
            size: [0.5, 1.0],
            softness: 0.0,
            ..PowerWindow::default()
        };
        let key = node_key(None, &[right], &rgba, 2, 1).unwrap();
        assert_eq!(key, vec![0.0, 1.0]);
        assert!(node_key(Some(&Qualifier::default()), &[], &rgba, 2, 1).is_none());
    }

    #[test]
    fn nonsense_is_put_in_range() {
        let q = Qualifier {
            hue_center: f32::NAN,
            sat_low: -4.0,
            blur: 1e9,
            ..Qualifier::default()
        }
        .sanitized();
        assert_eq!((q.hue_center, q.sat_low, q.blur), (0.0, 0.0, 100.0));
        let w = PowerWindow {
            size: [f32::INFINITY, 0.0],
            ..PowerWindow::default()
        }
        .sanitized();
        assert!(w.size[0] <= 4.0 && w.size[1] > 0.0);
    }
}
