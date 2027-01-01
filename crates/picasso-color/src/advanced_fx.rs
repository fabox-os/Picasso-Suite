//! Region repair, adjustable keyers and a bounded dominant-colour palette.
//!
//! Algorithms work on the same straight-RGBA8 frame as the rest of the CPU effects engine.
//! All geometry is normalized so the controls match preview and full-resolution export.

use crate::fx::{Effect, EffectKind};
use crate::key::{chroma_matte, ChromaKey};
use crate::look::{put, Src};
use crate::LUMA;

fn luma(c: [f32; 3]) -> f32 {
    c.iter().zip(LUMA).map(|(v, k)| v * k).sum()
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a).max(0.0001)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn rgb(px: &[u8]) -> [f32; 3] {
    [0, 1, 2].map(|i| f32::from(px[i]) / 255.0)
}

fn byte(x: f32) -> u8 {
    (x * 255.0).round().clamp(0.0, 255.0) as u8
}

#[derive(Clone, Copy, Default)]
struct Bin {
    sum: [u32; 3],
    n: u32,
}

impl Bin {
    fn add(&mut self, p: &[u8]) {
        let weight = u32::from(p[3]);
        self.n += weight;
        for (sum, &c) in self.sum.iter_mut().zip(p) {
            *sum += u32::from(c) * weight;
        }
    }

    fn color(self) -> [u8; 3] {
        self.sum.map(|s| (s / self.n.max(1)) as u8)
    }
}

/// Pick high-weight RGB bins from an evenly sampled grid. Near-identical adjacent bins are
/// suppressed beside earlier dominant colours (not made into nearly identical swatches). The grid is
/// bounded to 96² samples at any resolution and transparent pixels carry no weight.
fn palette(rgba: &[u8], w: usize, h: usize, max: usize) -> Vec<[u8; 3]> {
    let mut bins = vec![Bin::default(); 4096];
    let (nx, ny) = (w.min(96), h.min(96));
    for sy in 0..ny {
        let y = ((sy * h + h / 2) / ny).min(h - 1);
        for sx in 0..nx {
            let x = ((sx * w + w / 2) / nx).min(w - 1);
            let i = (y * w + x) * 4;
            let p = &rgba[i..i + 4];
            let bin =
                usize::from(p[0] >> 4) * 256 + usize::from(p[1] >> 4) * 16 + usize::from(p[2] >> 4);
            bins[bin].add(p);
        }
    }
    bins.retain(|b| b.n > 0);
    bins.sort_by_key(|b| std::cmp::Reverse(b.n));
    let mut result: Vec<[u8; 3]> = Vec::with_capacity(max);
    for b in bins {
        let c = b.color();
        if result.iter().all(|other| {
            c.iter()
                .zip(other)
                .map(|(a, b)| (i32::from(*a) - i32::from(*b)).pow(2))
                .sum::<i32>()
                >= 24_i32.pow(2)
        }) {
            result.push(c);
            if result.len() >= max {
                break;
            }
        }
    }
    result
}

fn color_palette(e: Effect, rgba: &mut [u8], w: usize, h: usize) {
    let colors = palette(rgba, w, h, e.params[0] as usize);
    if colors.is_empty() {
        return;
    }
    let frac = e.amount / 100.0;
    let rows = ((h as f32 * e.params[1]).round() as usize).clamp(1, h);
    let start = if e.params[2] >= 0.5 { 0 } else { h - rows };
    for y in start..start + rows {
        for x in 0..w {
            let c = colors[(x * colors.len() / w).min(colors.len() - 1)];
            let i = (y * w + x) * 4;
            let px = &mut rgba[i..i + 4];
            let a = f32::from(px[3]) / 255.0;
            let src = [0, 1, 2].map(|j| f32::from(px[j]) / 255.0 * a);
            let out = [0, 1, 2].map(|j| src[j] * (1.0 - frac) + f32::from(c[j]) / 255.0 * frac);
            put(px, [out[0], out[1], out[2], a * (1.0 - frac) + frac]);
        }
    }
}

fn repair(e: Effect, rgba: &mut [u8], w: usize, h: usize) {
    let src = rgba.to_vec();
    let src = Src::new(&src, w, h);
    let cx = e.params[0] * w as f32;
    let cy = e.params[1] * h as f32;
    let rx = (e.params[2] * w as f32).max(0.5);
    let ry = (e.params[3] * h as f32).max(0.5);
    let dx = e.params[5] * w as f32 - cx;
    let dy = e.params[6] * h as f32 - cy;
    let feather = e.params[4].max(0.001);
    let frac = e.amount / 100.0;
    let lerp = |a: [f32; 4], b: [f32; 4], t: f32| [0, 1, 2, 3].map(|i| a[i] + (b[i] - a[i]) * t);
    // Only the ellipse's bounding rectangle is visited; pixels outside it are bit-identical.
    let x0 = (cx - rx).floor().max(0.0) as usize;
    let y0 = (cy - ry).floor().max(0.0) as usize;
    let x1 = ((cx + rx).ceil() as usize).min(w);
    let y1 = ((cy + ry).ceil() as usize).min(h);
    for y in y0..y1 {
        for x in x0..x1 {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let (u, v) = ((px - cx) / rx, (py - cy) / ry);
            let r = u.hypot(v);
            if r >= 1.0 {
                continue;
            }
            let weight = frac * (1.0 - smooth(1.0 - feather, 1.0, r));
            let replacement = if e.kind == EffectKind::PatchReplacer {
                // No fabricated content when the requested source is outside the picture.
                let (sx, sy) = (px + dx, py + dy);
                if sx < 0.5 || sy < 0.5 || sx > w as f32 - 0.5 || sy > h as f32 - 0.5 {
                    continue;
                }
                src.at(sx, sy)
            } else {
                // Interpolate the four clean edges of the ellipse, just outside the selected
                // blemish. This is a local spatial repair, not a temporal or generative one.
                let ex = rx * (1.0 - v * v).max(0.0).sqrt();
                let ey = ry * (1.0 - u * u).max(0.0).sqrt();
                let (left, right) = (cx - ex - 1.0, cx + ex + 1.0);
                let (top, bottom) = (cy - ey - 1.0, cy + ey + 1.0);
                let in_x = |x: f32| x >= 0.5 && x <= w as f32 - 0.5;
                let in_y = |y: f32| y >= 0.5 && y <= h as f32 - 0.5;
                let mut c = [0.0; 4];
                let mut total = 0.0;
                for (sx, sy) in [(left, py), (right, py), (px, top), (px, bottom)] {
                    if in_x(sx) && in_y(sy) {
                        let k = 1.0 / (sx - px).hypot(sy - py).max(0.5);
                        let s = src.at(sx, sy);
                        for i in 0..4 {
                            c[i] += s[i] * k;
                        }
                        total += k;
                    }
                }
                if total <= 0.0 {
                    continue;
                }
                c.map(|v| v / total)
            };
            let i = (y * w + x) * 4;
            put(
                &mut rgba[i..i + 4],
                lerp(src.texel(x, y), replacement, weight),
            );
        }
    }
}

fn chroma(c: [f32; 3]) -> [f32; 3] {
    let y = luma(c);
    [(c[2] - y) / 1.8556, (c[0] - y) / 1.5748, y * 0.55]
}

fn distance3(c: [f32; 3], k: [f32; 3]) -> f32 {
    let c = chroma(c);
    let k = chroma(k);
    c.iter()
        .zip(k)
        .map(|(a, b)| (a - b).powi(2))
        .sum::<f32>()
        .sqrt()
}

fn hsl(c: [f32; 3]) -> [f32; 2] {
    let hi = c[0].max(c[1]).max(c[2]);
    let lo = c[0].min(c[1]).min(c[2]);
    let d = hi - lo;
    if d < 1e-6 {
        return [0.0, 0.0];
    }
    let h = if hi == c[0] {
        ((c[1] - c[2]) / d).rem_euclid(6.0)
    } else if hi == c[1] {
        (c[2] - c[0]) / d + 2.0
    } else {
        (c[0] - c[1]) / d + 4.0
    };
    [h * 60.0, d / (1.0 - (hi + lo - 1.0).abs()).max(1e-6)]
}

fn custom_key(e: Effect, rgba: &mut [u8]) {
    let key = [e.params[0], e.params[1], e.params[2]];
    let [hue, key_sat] = hsl(key);
    let strength = e.amount / 100.0;
    let soft = e.params[3].max(0.001);
    let mut screen = ChromaKey::plain(key, strength);
    screen.softness = soft;
    // Chroma projection supplies spill removal for any chosen hue, including red, yellow,
    // cyan or magenta. A neutral colour has no direction to despill.
    let ky = luma(key);
    let axis = key.map(|v| v - ky);
    let len = axis.iter().map(|v| v * v).sum::<f32>();
    let range = strength * 0.45;
    for px in rgba.chunks_exact_mut(4) {
        let c = rgb(px);
        let matte = match e.kind {
            EffectKind::CustomKeyColor if key_sat > 0.08 && ky > 0.03 => chroma_matte(&screen, c),
            EffectKind::CustomHslKey if key_sat > 0.08 => {
                let [h, s] = hsl(c);
                let d = ((h - hue + 540.0).rem_euclid(360.0) - 180.0).abs();
                let hue_match = 1.0 - smooth(strength * 90.0, strength * 90.0 + soft * 60.0, d);
                let saturated = smooth((e.params[6] - 0.1).max(0.001), e.params[6].max(0.002), s);
                1.0 - hue_match * saturated
            }
            // A neutral screen has no hue. Use colour-space distance instead, so it remains
            // genuinely keyable and doesn't accidentally match unrelated saturated colours.
            _ => smooth(range, range + soft * 0.3, distance3(c, key)),
        };
        let alpha = f32::from(px[3]) / 255.0 * matte;
        if e.params[5] == 1.0 {
            let m = byte(alpha);
            px.copy_from_slice(&[m, m, m, 255]);
        } else if e.params[5] == 2.0 {
            // Status: red is removed, grey is partial, green is kept.
            let status = if alpha <= 0.01 {
                [210, 45, 50]
            } else if alpha >= 0.99 {
                [44, 185, 90]
            } else {
                [170, 170, 170]
            };
            px.copy_from_slice(&[status[0], status[1], status[2], 255]);
        } else {
            if len > 0.001 && e.params[4] > 0.0 {
                let y = luma(c);
                let along = c.iter().zip(axis).map(|(v, a)| (v - y) * a).sum::<f32>() / len;
                let k = along.max(0.0) * e.params[4];
                for i in 0..3 {
                    px[i] = byte(c[i] - k * axis[i]);
                }
            }
            px[3] = byte(alpha);
        }
    }
}

pub(crate) fn apply(e: Effect, rgba: &mut [u8], w: usize, h: usize) {
    match e.kind {
        EffectKind::ColorPalette => color_palette(e, rgba, w, h),
        EffectKind::DustBuster | EffectKind::PatchReplacer => repair(e, rgba, w, h),
        EffectKind::CustomKeyColor | EffectKind::CustomHslKey | EffectKind::Custom3dKey => {
            custom_key(e, rgba)
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_uses_actual_dominant_colors_not_transparent_pixels() {
        let mut picture = Vec::new();
        for _ in 0..20 {
            for x in 0..20 {
                picture.extend_from_slice(if x < 11 {
                    &[220, 22, 38, 255]
                } else if x < 17 {
                    &[20, 40, 220, 255]
                } else {
                    &[0, 255, 0, 0]
                });
            }
        }
        let before = picture.clone();
        let mut e = Effect::new(EffectKind::ColorPalette);
        e.params[0] = 2.0;
        e.params[1] = 0.2;
        e.apply(&mut picture, 20, 20, 0);
        assert_eq!(&picture[..20 * 16 * 4], &before[..20 * 16 * 4]);
        assert_eq!(&picture[19 * 20 * 4..19 * 20 * 4 + 4], &[220, 22, 38, 255]);
        assert_eq!(&picture[picture.len() - 4..], &[20, 40, 220, 255]);
        assert_eq!(palette(&[0, 255, 0, 0], 1, 1, 5), Vec::<[u8; 3]>::new());
    }

    #[test]
    fn dust_repair_recovers_local_color_preserving_outside_and_alpha() {
        let mut picture = [37, 89, 205, 255].repeat(40 * 40);
        let i = (20 * 40 + 20) * 4;
        picture[i..i + 4].copy_from_slice(&[255, 10, 0, 255]);
        let before = picture.clone();
        let mut e = Effect::new(EffectKind::DustBuster);
        e.params[2] = 0.08;
        e.params[3] = 0.08;
        e.apply(&mut picture, 40, 40, 0);
        assert_eq!(&picture[i..i + 4], &[37, 89, 205, 255]);
        assert_eq!(&picture[..8 * 40 * 4], &before[..8 * 40 * 4]);
    }

    #[test]
    fn patch_replaces_from_selected_source_and_feathers_edges() {
        let mut picture = Vec::new();
        for _ in 0..40 {
            for x in 0..40 {
                picture.extend_from_slice(if x < 20 {
                    &[200, 30, 60, 255]
                } else {
                    &[12, 125, 210, 255]
                });
            }
        }
        let mut e = Effect::new(EffectKind::PatchReplacer);
        e.params[..7].copy_from_slice(&[0.75, 0.5, 0.2, 0.2, 0.6, 0.25, 0.5]);
        let original = picture.clone();
        e.apply(&mut picture, 40, 40, 0);
        let at = |x: usize, y: usize| (y * 40 + x) * 4;
        let i = at(30, 20);
        assert_eq!(&picture[i..i + 4], &[200, 30, 60, 255]);
        let i = at(37, 20);
        assert!(picture[i] > 12 && picture[i] < 200);
        let i = at(39, 20);
        assert_eq!(&picture[i..i + 4], &original[i..i + 4]);
    }

    #[test]
    fn keys_pick_arbitrary_hue_and_keep_other_subject_color() {
        for kind in [
            EffectKind::CustomKeyColor,
            EffectKind::CustomHslKey,
            EffectKind::Custom3dKey,
        ] {
            let mut e = Effect::new(kind);
            e.params[..3].copy_from_slice(&[230.0 / 255.0, 20.0 / 255.0, 180.0 / 255.0]);
            let mut picture = [230, 20, 180, 255, 20, 220, 80, 90];
            e.apply(&mut picture, 2, 1, 0);
            assert_eq!(picture[3], 0, "{kind:?}");
            assert_eq!(picture[7], 90, "{kind:?}");
            let mut picture = [230, 20, 180, 255, 20, 220, 80, 255];
            e.params[5] = 1.0;
            e.apply(&mut picture, 2, 1, 0);
            assert_eq!(picture, [0, 0, 0, 255, 255, 255, 255, 255]);
            e.params[5] = 2.0;
            let mut picture = [230, 20, 180, 255, 20, 220, 80, 255];
            e.apply(&mut picture, 2, 1, 0);
            assert_eq!(picture, [210, 45, 50, 255, 44, 185, 90, 255]);
        }
    }

    #[test]
    fn neutral_key_and_non_green_spill_are_functional() {
        let mut e = Effect::new(EffectKind::CustomKeyColor);
        e.params[..3].copy_from_slice(&[0.5, 0.5, 0.5]);
        let mut picture = [128, 128, 128, 255, 220, 0, 10, 255];
        e.apply(&mut picture, 2, 1, 0);
        assert_eq!(picture[3], 0);
        assert_eq!(picture[7], 255);
        e.params[..3].copy_from_slice(&[1.0, 0.0, 0.0]);
        e.params[4] = 1.0;
        let mut picture = [190, 100, 110, 255];
        e.apply(&mut picture, 1, 1, 0);
        assert!(picture[0] < 190 && picture[1] > 100);
    }

    #[test]
    fn softness_and_hsl_saturation_controls_change_matte() {
        let mut e = Effect::new(EffectKind::Custom3dKey);
        e.params[..3].copy_from_slice(&[230.0 / 255.0, 20.0 / 255.0, 180.0 / 255.0]);
        e.amount = 10.0;
        let mut hard = [170, 35, 155, 255];
        let mut soft = hard;
        e.params[3] = 0.02;
        e.apply(&mut hard, 1, 1, 0);
        e.params[3] = 0.9;
        e.apply(&mut soft, 1, 1, 0);
        assert!(hard[3] > soft[3], "hard={hard:?}, soft={soft:?}");
        let mut e = Effect::new(EffectKind::CustomHslKey);
        e.params[..3].copy_from_slice(&[230.0 / 255.0, 20.0 / 255.0, 180.0 / 255.0]);
        let mut low = [140, 100, 130, 255];
        let mut high = low;
        e.params[6] = 0.05;
        e.apply(&mut low, 1, 1, 0);
        e.params[6] = 0.6;
        e.apply(&mut high, 1, 1, 0);
        assert!(low[3] < high[3]);
        assert_eq!(high[3], 255);
    }

    #[test]
    fn palette_opacity_placement_and_tiny_region_boundaries() {
        let mut src = Vec::new();
        for _ in 0..10 {
            for x in 0..10 {
                src.extend_from_slice(if x < 5 {
                    &[240, 40, 20, 255]
                } else {
                    &[20, 40, 240, 255]
                });
            }
        }
        let mut e = Effect::new(EffectKind::ColorPalette);
        e.params[2] = 1.0;
        e.amount = 50.0;
        let original = src.clone();
        e.apply(&mut src, 10, 10, 0);
        assert_eq!(&src[10 * 4..], &original[10 * 4..]);
        // Bins of equal frequency have deterministic order. The first swatch differs from red.
        assert!((src[0] as i32 - 130).abs() <= 1 && (src[2] as i32 - 130).abs() <= 1);
        for kind in [EffectKind::DustBuster, EffectKind::PatchReplacer] {
            let mut e = Effect::new(kind);
            e.params[..7].copy_from_slice(&[0.0, 0.0, 0.4, 0.4, 0.4, 1.0, 1.0]);
            let mut tiny = [20, 70, 180, 90];
            e.apply(&mut tiny, 1, 1, 0);
            assert_eq!(tiny, [20, 70, 180, 90]);
        }
    }

    #[test]
    fn new_effects_are_serializable_resettable_and_sanitized() {
        for kind in [
            EffectKind::ColorPalette,
            EffectKind::DustBuster,
            EffectKind::PatchReplacer,
            EffectKind::CustomKeyColor,
            EffectKind::CustomHslKey,
            EffectKind::Custom3dKey,
        ] {
            let e = Effect::new(kind);
            let json = serde_json::to_string(&e).unwrap_or_default();
            assert_eq!(serde_json::from_str::<Effect>(&json).ok(), Some(e));
            let mut bad = e;
            bad.params = [f32::NAN; 9];
            let mut picture = [0, 255, 0, 255].repeat(4);
            bad.apply(&mut picture, 2, 2, 0);
            let mut disabled = e;
            disabled.enabled = false;
            let before = picture.clone();
            disabled.apply(&mut picture, 2, 2, 0);
            assert_eq!(picture, before);
        }
    }
}
