//! Merge two equally sized straight-alpha RGBA8 native-effect branches. Blend operations
//! take place in the current display-referred working space and use premultiplied coverage,
//! so a keyed transparent foreground does not darken, halo or replace the background.
use picasso_core::SpectraMergeMode;

pub(crate) fn merge(branch_a: &mut [u8], branch_b: &[u8], mode: SpectraMergeMode, mix: f32) {
    let t = (mix / 100.).clamp(0., 1.);
    if t == 0. {
        return;
    }
    if mode == SpectraMergeMode::Crossfade && t == 1. {
        branch_a.copy_from_slice(branch_b);
        return;
    }
    for (a, b) in branch_a.chunks_exact_mut(4).zip(branch_b.chunks_exact(4)) {
        let aa = f32::from(a[3]) / 255.;
        let ba = f32::from(b[3]) / 255.;
        let dst = [0, 1, 2].map(|i| f32::from(a[i]) / 255.);
        let src = [0, 1, 2].map(|i| f32::from(b[i]) / 255.);
        let (alpha, premul) = if mode == SpectraMergeMode::Crossfade {
            (
                aa * (1. - t) + ba * t,
                [0, 1, 2].map(|i| dst[i] * aa * (1. - t) + src[i] * ba * t),
            )
        } else {
            let ab = ba * t;
            if ab == 0. {
                continue;
            }
            let composite = aa + ab * (1. - aa);
            let premul = [0, 1, 2].map(|i| {
                let d = dst[i];
                let s = src[i];
                let blended = match mode {
                    SpectraMergeMode::Over => s,
                    SpectraMergeMode::Add => (d + s).min(1.),
                    SpectraMergeMode::Multiply => d * s,
                    SpectraMergeMode::Screen => 1. - (1. - d) * (1. - s),
                    SpectraMergeMode::Difference => (d - s).abs(),
                    SpectraMergeMode::Crossfade => s,
                };
                // Source-over with the blend function only where both layers have coverage.
                s * ab * (1. - aa) + blended * ab * aa + d * aa * (1. - ab)
            });
            (composite, premul)
        };
        if alpha <= 1e-8 {
            a.copy_from_slice(&[0; 4]);
        } else {
            for i in 0..3 {
                a[i] = (premul[i] / alpha * 255.).round().clamp(0., 255.) as u8;
            }
            a[3] = (alpha * 255.).round().clamp(0., 255.) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn merge_modes_have_exact_endpoints_and_correct_transparency() {
        let a = [200, 40, 20, 255];
        let b = [40, 200, 100, 255];
        let cases = [
            (SpectraMergeMode::Crossfade, [120, 120, 60, 255]),
            (SpectraMergeMode::Over, [120, 120, 60, 255]),
            (SpectraMergeMode::Add, [220, 140, 70, 255]),
            (SpectraMergeMode::Multiply, [116, 36, 14, 255]),
            (SpectraMergeMode::Screen, [204, 124, 66, 255]),
            (SpectraMergeMode::Difference, [180, 100, 50, 255]),
        ];
        for (mode, expected) in cases {
            let mut out = a;
            merge(&mut out, &b, mode, 0.);
            assert_eq!(out, a);
            merge(&mut out, &b, mode, 50.);
            for (p, q) in out.iter().zip(expected) {
                assert!(
                    (i32::from(*p) - q).abs() <= 1,
                    "{mode:?} {out:?} {expected:?}"
                );
            }
            if mode != SpectraMergeMode::Crossfade {
                let mut out = a;
                merge(&mut out, &[255, 0, 255, 0], mode, 100.);
                assert_eq!(out, a);
            }
        }
        let mut out = [255, 0, 0, 255];
        merge(&mut out, &[0, 255, 0, 0], SpectraMergeMode::Crossfade, 50.);
        assert_eq!(out, [255, 0, 0, 128]);
        let mut clear = [0, 0, 0, 0];
        merge(&mut clear, &[0, 255, 0, 128], SpectraMergeMode::Over, 50.);
        assert_eq!(clear, [0, 255, 0, 64]);
    }
}
