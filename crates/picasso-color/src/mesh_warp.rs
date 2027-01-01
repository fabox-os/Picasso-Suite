//! Free perspective pin and a piecewise-affine 3×3 image mesh.
//! Control points are normalized offsets, independent of resolution. Each mesh cell is
//! triangulated with a consistent diagonal; failed topology (folds/crossings) is rejected.
use crate::fx::{Effect, EffectKind};
use crate::look::{par_pixels, put, Src};

type Point = [f32; 2];
const PIN: [Point; 4] = [[0., 0.], [1., 0.], [1., 1.], [0., 1.]];
const GRID: [Point; 9] = [
    [0., 0.],
    [0.5, 0.],
    [1., 0.],
    [0., 0.5],
    [0.5, 0.5],
    [1., 0.5],
    [0., 1.],
    [0.5, 1.],
    [1., 1.],
];
const TRIANGLES: [[usize; 3]; 8] = [
    [0, 1, 4],
    [0, 4, 3],
    [1, 2, 5],
    [1, 5, 4],
    [3, 4, 7],
    [3, 7, 6],
    [4, 5, 8],
    [4, 8, 7],
];

fn base(kind: EffectKind) -> &'static [Point] {
    match kind {
        EffectKind::FreeCornerPin => &PIN,
        EffectKind::MeshWarper => &GRID,
        _ => &[],
    }
}

fn cross(a: Point, b: Point, c: Point) -> f32 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

fn vertices(kind: EffectKind, offsets: [f32; 18], scale: f32) -> Vec<Point> {
    base(kind)
        .iter()
        .enumerate()
        .map(|(i, p)| {
            [
                p[0] + offsets[i * 2] * scale,
                p[1] + offsets[i * 2 + 1] * scale,
            ]
        })
        .collect()
}

fn valid(kind: EffectKind, points: &[Point]) -> bool {
    if kind == EffectKind::FreeCornerPin {
        return (0..4).all(|i| cross(points[i], points[(i + 1) % 4], points[(i + 2) % 4]) > 0.0001);
    }
    if kind != EffectKind::MeshWarper {
        return false;
    }
    if !TRIANGLES
        .iter()
        .all(|&[a, b, c]| cross(points[a], points[b], points[c]) > 0.0001)
    {
        return false;
    }
    // A positive oriented mesh plus a non-self-crossing outer boundary has no overlapping faces.
    let boundary = [0, 1, 2, 5, 8, 7, 6, 3];
    for i in 0..8 {
        for j in i + 1..8 {
            if j == i + 1 || (i == 0 && j == 7) {
                continue;
            }
            let (a, b) = (points[boundary[i]], points[boundary[(i + 1) % 8]]);
            let (c, d) = (points[boundary[j]], points[boundary[(j + 1) % 8]]);
            let separated = |p: Point, q: Point, r: Point, s: Point| {
                let (a, b) = (cross(p, q, r), cross(p, q, s));
                (a > 0.000001 && b > 0.000001) || (a < -0.000001 && b < -0.000001)
            };
            let box_separated = (0..2).any(|k| {
                a[k].max(b[k]) < c[k].min(d[k]) - 1e-6 || c[k].max(d[k]) < a[k].min(b[k]) - 1e-6
            });
            if !box_separated && !separated(a, b, c, d) && !separated(c, d, a, b) {
                return false;
            }
        }
    }
    true
}

/// The determinant of every interpolated triangle is quadratic in Amount. Check the
/// exact minimum plus boundary intersections at representative strengths. This rejects
/// a pin that is valid at 100% but flips through a degenerate shape at partial amount.
fn valid_path(kind: EffectKind, offsets: [f32; 18]) -> bool {
    if offsets.iter().all(|v| *v == 0.0) {
        return true;
    }
    let start = base(kind);
    let mid = vertices(kind, offsets, 0.5);
    let end = vertices(kind, offsets, 1.0);
    if !valid(kind, &end) {
        return false;
    }
    let pin_triangles = [[0, 1, 2], [1, 2, 3], [2, 3, 0], [3, 0, 1]];
    let triangles: &[[usize; 3]] = if kind == EffectKind::MeshWarper {
        &TRIANGLES
    } else {
        &pin_triangles
    };
    for &[a, b, c] in triangles {
        let c0 = cross(start[a], start[b], start[c]);
        let m = cross(mid[a], mid[b], mid[c]);
        let e = cross(end[a], end[b], end[c]);
        let qa = 2.0 * (e + c0 - 2.0 * m);
        let qb = e - c0 - qa;
        if qa > 0.0 {
            let at = (-qb / (2.0 * qa)).clamp(0.0, 1.0);
            if qa * at * at + qb * at + c0 <= 0.0001 {
                return false;
            }
        }
    }
    (1..8).all(|i| valid(kind, &vertices(kind, offsets, i as f32 / 8.0)))
}

pub(crate) fn sanitize(kind: EffectKind, mut offsets: [f32; 18]) -> [f32; 18] {
    let n = base(kind).len();
    if n == 0 {
        return [0.; 18];
    }
    for (i, p) in base(kind).iter().enumerate() {
        for axis in 0..2 {
            let o = &mut offsets[i * 2 + axis];
            *o = if o.is_finite() {
                o.clamp(-0.5 - p[axis], 1.5 - p[axis])
            } else {
                0.
            };
        }
    }
    offsets[2 * n..].fill(0.);
    if valid_path(kind, offsets) {
        offsets
    } else {
        [0.; 18]
    }
}

impl Effect {
    pub fn warp_vertex_count(&self) -> usize {
        base(self.kind).len()
    }
    /// Control polygon at full strength. Viewer handles may use the effective interpolated mesh.
    pub fn warp_vertices(&self) -> Vec<Point> {
        vertices(self.kind, sanitize(self.kind, self.warp_points), 1.)
    }
    pub fn effective_warp_vertices(&self) -> Vec<Point> {
        let scale = self.amount.clamp(0., 100.) / 100.;
        let points = vertices(self.kind, sanitize(self.kind, self.warp_points), scale);
        if valid(self.kind, &points) {
            points
        } else {
            base(self.kind).to_vec()
        }
    }
    /// Applies a control value in full-strength normalized coordinates. Invalid folds/crossings
    /// are rejected without changing the prior good mesh so the next valid drag can recover.
    pub fn set_warp_vertex(&mut self, index: usize, point: Point) -> bool {
        let Some(p) = base(self.kind).get(index) else {
            return false;
        };
        if !point.iter().all(|v| v.is_finite()) {
            return false;
        }
        let mut offsets = sanitize(self.kind, self.warp_points);
        for axis in 0..2 {
            offsets[index * 2 + axis] = point[axis].clamp(-0.5, 1.5) - p[axis];
        }
        if !valid_path(self.kind, offsets) {
            return false;
        }
        self.warp_points = offsets;
        true
    }
}

#[derive(Clone, Copy)]
struct Face {
    a: Point,
    b: Point,
    c: Point,
    source: [Point; 3],
    inv_area: f32,
    min: Point,
    max: Point,
}
impl Face {
    fn new([a, b, c]: [Point; 3], source: [Point; 3]) -> Self {
        Self {
            a,
            b,
            c,
            source,
            inv_area: 1. / cross(a, b, c),
            min: [a[0].min(b[0]).min(c[0]), a[1].min(b[1]).min(c[1])],
            max: [a[0].max(b[0]).max(c[0]), a[1].max(b[1]).max(c[1])],
        }
    }
    fn map(&self, p: Point) -> Option<Point> {
        if p[0] < self.min[0] || p[0] > self.max[0] || p[1] < self.min[1] || p[1] > self.max[1] {
            return None;
        }
        let u = cross(self.a, p, self.c) * self.inv_area;
        let v = cross(self.a, self.b, p) * self.inv_area;
        let t = 1. - u - v;
        if u < -1e-5 || v < -1e-5 || t < -1e-5 {
            return None;
        }
        Some([
            self.source[0][0] * t + self.source[1][0] * u + self.source[2][0] * v,
            self.source[0][1] * t + self.source[1][1] * u + self.source[2][1] * v,
        ])
    }
}

/// Distance squared to a segment, in pixel coordinates.
fn distance2(p: Point, a: Point, b: Point) -> f32 {
    if (0..2)
        .any(|axis| p[axis] < a[axis].min(b[axis]) - 1.0 || p[axis] > a[axis].max(b[axis]) + 1.0)
    {
        return f32::INFINITY;
    }
    let d = [b[0] - a[0], b[1] - a[1]];
    let len = d[0] * d[0] + d[1] * d[1];
    let t = if len > 1e-9 {
        ((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / len
    } else {
        0.
    }
    .clamp(0., 1.);
    (p[0] - a[0] - t * d[0]).powi(2) + (p[1] - a[1] - t * d[1]).powi(2)
}

pub(crate) fn apply(effect: &Effect, rgba: &mut [u8], w: usize, h: usize) {
    let points = effect.effective_warp_vertices();
    if points.is_empty() || points == base(effect.kind) {
        return;
    }
    let (wf, hf) = (w as f32, h as f32);
    let pixels = |[x, y]: Point| [x * wf, y * hf];
    if effect.kind == EffectKind::FreeCornerPin {
        crate::warp::warp_quad(
            rgba,
            w,
            h,
            [
                pixels(points[0]),
                pixels(points[1]),
                pixels(points[2]),
                pixels(points[3]),
            ],
        );
        return;
    }
    let faces = TRIANGLES.map(|indices| {
        Face::new(
            indices.map(|i| pixels(points[i])),
            indices.map(|i| pixels(GRID[i])),
        )
    });
    let boundary = [0, 1, 2, 5, 8, 7, 6, 3].map(|i| pixels(points[i]));
    let original = rgba.to_vec();
    let src = Src::new(&original, w, h);
    let sample = |p: Point| {
        faces
            .iter()
            .find_map(|f| f.map(p))
            .map(|[x, y]| src.at(x, y))
            .unwrap_or([0.; 4])
    };
    par_pixels(rgba, w, h, &|x, y, dst| {
        let p = [x as f32 + 0.5, y as f32 + 0.5];
        // Supersample only the outside edge, never the internal triangle seams.
        let edge = (0..8).any(|i| distance2(p, boundary[i], boundary[(i + 1) % 8]) < 1.0);
        let c = if edge {
            let mut sum = [0.; 4];
            for dy in [-0.25, 0.25] {
                for dx in [-0.25, 0.25] {
                    for (s, c) in sum.iter_mut().zip(sample([p[0] + dx, p[1] + dy])) {
                        *s += c * 0.25;
                    }
                }
            }
            sum
        } else {
            sample(p)
        };
        put(dst, c);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn identity_and_dragged_mesh_pin_change_real_pixels_and_reject_folds() {
        let (w, h) = (64, 48);
        let image: Vec<u8> = (0..w * h)
            .flat_map(|i| [(i % w * 4) as u8, (i / w * 5) as u8, 100, 255])
            .collect();
        for kind in [EffectKind::MeshWarper, EffectKind::FreeCornerPin] {
            let mut effect = Effect::new(kind);
            let mut actual = image.clone();
            effect.apply(&mut actual, w, h, 0);
            assert_eq!(actual, image);
            let change = if kind == EffectKind::MeshWarper { 4 } else { 0 };
            let target = if kind == EffectKind::MeshWarper {
                [0.65, 0.4]
            } else {
                [0.22, 0.2]
            };
            assert!(effect.set_warp_vertex(change, target));
            let before = effect;
            assert!(!effect.set_warp_vertex(change, [1.5, 1.5]));
            assert_eq!(effect, before);
            effect.apply(&mut actual, w, h, 0);
            assert_ne!(actual, image);
            if kind == EffectKind::FreeCornerPin {
                assert_eq!(actual[3], 0);
            }
            let loaded: Effect =
                serde_json::from_str(&serde_json::to_string(&effect).unwrap()).unwrap();
            assert_eq!(loaded, effect);
            let mut second = image.clone();
            loaded.apply(&mut second, w, h, 0);
            assert_eq!(actual, second);
        }
    }
}
