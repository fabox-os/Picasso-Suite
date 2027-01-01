//! Transform effects: Feathered Crop (all four edges, or one side) and Video Collage (the
//! picture again and again in a grid of tiles with a soft shadow).
//!
//! Each works on one picture (RGBA8, straight alpha) and has one strength, 0 to 100. For the
//! crops it is how much is cut away, from nothing (0) to a third of the picture (100); for the
//! collages it is the space between the tiles, from none (0) through 8 lines at 1080 (50). A
//! strength of 0 switches the effect off, so a collage at 0 shows the whole picture. Sizes are in
//! thousandths of the picture's height.

use crate::fx::EffectKind;
use crate::look::{par_pixels, put, Src};

fn unit(h: usize) -> f32 {
    h as f32 / 1080.0
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[derive(Clone, Copy)]
struct Sides {
    left: bool,
    right: bool,
    top: bool,
    bottom: bool,
}

/// Crops the chosen edges with a soft feather running inwards from the crop line.
fn feathered_crop(rgba: &mut [u8], w: usize, h: usize, a: f32, sides: Sides, p: [f32; 9]) {
    let cut = a * p[0];
    let (wf, hf) = (w as f32, h as f32);
    let feather = (p[1] * unit(h)).max(1.);
    let x0 = if sides.left { cut * wf } else { 0.0 };
    let x1 = wf - if sides.right { cut * wf } else { 0.0 };
    let y0 = if sides.top { cut * hf } else { 0.0 };
    let y1 = hf - if sides.bottom { cut * hf } else { 0.0 };
    let ramp = |d: f32, on: bool| {
        if on {
            smoothstep(0.0, 1.0, (d / feather).clamp(0.0, 1.0))
        } else {
            1.0
        }
    };
    par_pixels(rgba, w, h, &|x, y, px| {
        let (xf, yf) = (x as f32 + 0.5, y as f32 + 0.5);
        let m = ramp(xf - x0, sides.left)
            * ramp(x1 - xf, sides.right)
            * ramp(yf - y0, sides.top)
            * ramp(y1 - yf, sides.bottom);
        px[3] = (f32::from(px[3]) * m + 0.5) as u8;
    });
}

/// The picture again and again in `n` columns and rows of tiles, each with a soft shadow down and
/// to the right, over a clear background.
pub(crate) fn collage_params(rgba: &mut [u8], w: usize, h: usize, p: [f32; 9]) {
    let (wf, hf) = (w as f32, h as f32);
    let (cols, rows) = (p[0], p[1]);
    let (cell_w, cell_h) = (wf / cols, hf / rows);
    let spacing = (p[2] * unit(h)).min(cell_w.min(cell_h) * 0.9);
    let tile = [(cell_w - spacing).max(1.0), (cell_h - spacing).max(1.0)];
    let half = [tile[0] / 2.0, tile[1] / 2.0];
    let radius = (p[3] * unit(h)).min(half[0].min(half[1]));
    let soft = spacing * 0.4 + 1.0;
    let shadow_strength = 0.3;
    let original = rgba.to_vec();
    let src = Src::new(&original, w, h);
    // Contain/cover use one scale on both axes. Legacy stretch keeps the original look.
    let fit_scale = if p[4] == 1.0 {
        (tile[0] / wf).min(tile[1] / hf)
    } else {
        (tile[0] / wf).max(tile[1] / hf)
    };
    let picture = if p[4] == 0.0 {
        tile
    } else {
        [wf * fit_scale, hf * fit_scale]
    };
    let box_distance = |q: [f32; 2]| {
        let d = [q[0].abs() - half[0] + radius, q[1].abs() - half[1] + radius];
        d[0].max(0.0).hypot(d[1].max(0.0)) + d[0].max(d[1]).min(0.0) - radius
    };
    par_pixels(rgba, w, h, &|x, y, px| {
        let (xf, yf) = (x as f32 + 0.5, y as f32 + 0.5);
        let cx = (xf / cell_w).floor().min(cols - 1.0);
        let cy = (yf / cell_h).floor().min(rows - 1.0);
        let q = [xf - (cx + 0.5) * cell_w, yf - (cy + 0.5) * cell_h];
        let cover = (0.5 - box_distance(q)).clamp(0.0, 1.0);
        let t = [q[0] / picture[0] + 0.5, q[1] / picture[1] + 0.5];
        let tex = if (0.0..=1.0).contains(&t[0]) && (0.0..=1.0).contains(&t[1]) {
            src.at(t[0] * wf, t[1] * hf)
        } else {
            [0.0; 4]
        };
        let sd = box_distance([q[0] - spacing * 0.2, q[1] - spacing * 0.2]);
        let shadow = shadow_strength * (1.0 - smoothstep(-soft, soft, sd));
        let under = 1.0 - tex[3] * cover;
        put(
            px,
            [
                tex[0] * cover,
                tex[1] * cover,
                tex[2] * cover,
                tex[3] * cover + shadow * under,
            ],
        );
    });
}

/// Applies `kind` at strength `a` (0 to 1) to a `w` x `h` RGBA8 picture.
pub(crate) fn apply(kind: EffectKind, a: f32, rgba: &mut [u8], w: usize, h: usize, p: [f32; 9]) {
    if w == 0 || h == 0 || rgba.len() < w * h * 4 || a <= 0.0 {
        return;
    }
    let all = Sides {
        left: true,
        right: true,
        top: true,
        bottom: true,
    };
    let none = Sides {
        left: false,
        right: false,
        top: false,
        bottom: false,
    };
    match kind {
        EffectKind::FeatheredCrop => feathered_crop(rgba, w, h, a, all, p),
        EffectKind::FeatheredCropLeft => {
            feathered_crop(rgba, w, h, a, Sides { left: true, ..none }, p)
        }
        EffectKind::FeatheredCropRight => feathered_crop(
            rgba,
            w,
            h,
            a,
            Sides {
                right: true,
                ..none
            },
            p,
        ),
        EffectKind::FeatheredCropTop => {
            feathered_crop(rgba, w, h, a, Sides { top: true, ..none }, p)
        }
        EffectKind::FeatheredCropBottom => feathered_crop(
            rgba,
            w,
            h,
            a,
            Sides {
                bottom: true,
                ..none
            },
            p,
        ),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fx::Effect;

    const W: usize = 160;
    const H: usize = 90;

    const CROPS: [EffectKind; 5] = [
        EffectKind::FeatheredCrop,
        EffectKind::FeatheredCropLeft,
        EffectKind::FeatheredCropRight,
        EffectKind::FeatheredCropTop,
        EffectKind::FeatheredCropBottom,
    ];
    const COLLAGES: [EffectKind; 3] = [
        EffectKind::Collage2x2,
        EffectKind::Collage3x3,
        EffectKind::Collage4x4,
    ];

    fn picture() -> Vec<u8> {
        let mut v = Vec::with_capacity(W * H * 4);
        for y in 0..H {
            for x in 0..W {
                v.extend_from_slice(&[(x * 255 / W) as u8, (y * 255 / H) as u8, 90, 255]);
            }
        }
        v
    }

    fn run(kind: EffectKind, amount: f32, pic: &[u8]) -> Vec<u8> {
        let mut out = pic.to_vec();
        Effect {
            amount,
            ..Effect::new(kind)
        }
        .apply(&mut out, W, H, 0);
        out
    }

    fn alpha(p: &[u8], x: usize, y: usize) -> u8 {
        p[(y * W + x) * 4 + 3]
    }

    #[test]
    fn nothing_changes_at_zero_and_all_change_the_picture_at_the_usual_strength() {
        let pic = picture();
        for kind in CROPS.into_iter().chain(COLLAGES) {
            assert_eq!(run(kind, 0.0, &pic), pic, "{kind:?} at zero");
            assert_ne!(run(kind, kind.default_amount(), &pic), pic, "{kind:?}");
        }
    }

    #[test]
    fn a_crop_clears_its_edge_softly_and_keeps_the_middle() {
        let pic = picture();
        let all = run(EffectKind::FeatheredCrop, 100.0, &pic);
        for (x, y) in [(0, 45), (W - 1, 45), (80, 0), (80, H - 1)] {
            assert_eq!(alpha(&all, x, y), 0, "edge ({x}, {y})");
        }
        assert_eq!(alpha(&all, 80, 45), 255);
        let left = run(EffectKind::FeatheredCropLeft, 100.0, &pic);
        assert_eq!(alpha(&left, 0, 45), 0);
        assert_eq!(alpha(&left, W - 1, 45), 255);
        assert_eq!(alpha(&left, 80, 0), 255);
        // Soft: between the cut and the full picture the alpha rises in steps.
        let row: Vec<u8> = (0..W).map(|x| alpha(&left, x, 45)).collect();
        assert!(row.iter().any(|a| *a > 0 && *a < 255), "{row:?}");
        assert!(row.windows(2).all(|p| p[0] <= p[1]), "rises one way");
    }

    #[test]
    fn a_collage_shows_the_whole_picture_in_each_tile() {
        // Big enough for the space between tiles to be more than a pixel.
        let (w, h) = (960usize, 540usize);
        let mut pic = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            for x in 0..w {
                pic.extend_from_slice(&[(x * 255 / w) as u8, (y * 255 / h) as u8, 90, 255]);
            }
        }
        let mut out = pic.clone();
        Effect {
            amount: 50.0,
            ..Effect::new(EffectKind::Collage2x2)
        }
        .apply(&mut out, w, h, 0);
        // The middle of each tile shows the middle of the picture.
        let at = |p: &[u8], x: usize, y: usize| {
            let i = (y * w + x) * 4;
            [p[i], p[i + 1], p[i + 2], p[i + 3]]
        };
        let middle = at(&pic, w / 2, h / 2);
        for (x, y) in [(240, 135), (720, 135), (240, 405), (720, 405)] {
            let t = at(&out, x, y);
            assert!(
                t[0].abs_diff(middle[0]) <= 8 && t[1].abs_diff(middle[1]) <= 8,
                "tile at ({x}, {y})"
            );
            assert_eq!(t[3], 255);
        }
        // Between the tiles the picture is gone (a shadow at most).
        assert!(at(&out, w / 2, h / 2)[3] < 100);
    }

    #[test]
    fn collage_custom_grid_spacing_radius_fit_and_saved_params_change_pixels() {
        let w = 480;
        let h = 270;
        let mut original = Vec::new();
        for y in 0..h {
            for x in 0..w {
                original.extend_from_slice(&[(x * 255 / w) as u8, (y * 255 / h) as u8, 90, 255]);
            }
        }
        let mut effect = Effect::new(EffectKind::Collage2x2);
        // Existing presets continue using their exact columns/rows and amount-based spacing.
        assert_eq!(
            &effect.collage_params().unwrap()[..5],
            &[2., 2., 8., 0., 0.]
        );
        effect.params = [3., 1., 40., 0., 0., 0., 0., 0., 1.];
        let saved = serde_json::to_string(&effect).unwrap();
        let mut effect: Effect = serde_json::from_str(&saved).unwrap();
        let render = |e: Effect| {
            let mut p = original.clone();
            e.apply(&mut p, w, h, 0);
            p
        };
        let at = |p: &[u8], x: usize, y: usize| p[(y * w + x) * 4 + 3];
        let stretch = render(effect);
        // Three columns and a single row; tile centres opaque, spacing transparent.
        for x in [80, 240, 400] {
            assert_eq!(at(&stretch, x, 135), 255);
        }
        assert!(at(&stretch, 160, 135) < 100);
        assert_eq!(at(&stretch, 80, 10), 255);
        effect.params[4] = 1.;
        let contain = render(effect);
        assert!(at(&contain, 80, 10) < 100);
        assert_eq!(at(&contain, 80, 135), 255);
        effect.params[4] = 2.;
        let cover = render(effect);
        assert_eq!(at(&cover, 80, 10), 255);
        assert_ne!(cover, stretch);
        effect.params[4] = 0.;
        effect.params[3] = 100.;
        let rounded = render(effect);
        assert!(at(&rounded, 8, 8) < at(&stretch, 8, 8));
        effect.params[0] = 1000.;
        effect.params[1] = -5.;
        assert_eq!(&effect.sanitized().params[..2], &[8., 1.]);
    }

    #[test]
    fn they_work_on_tiny_pictures() {
        for kind in CROPS.into_iter().chain(COLLAGES) {
            for (w, h) in [(1usize, 1usize), (2, 3), (5, 1)] {
                let mut p = vec![120u8; w * h * 4];
                Effect {
                    amount: 100.0,
                    ..Effect::new(kind)
                }
                .apply(&mut p, w, h, 2);
                assert_eq!(p.len(), w * h * 4);
            }
        }
    }
}
