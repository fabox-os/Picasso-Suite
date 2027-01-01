//! Single source of truth for opt-in native effect controls: (label, minimum, maximum, default).
//! The last serialized slot is an opt-in marker; legacy projects retain the original rendering.
use crate::fx::EffectKind;

impl EffectKind {
    pub fn parameter_specs(self) -> &'static [(&'static str, f32, f32, f32)] {
        use EffectKind::*;
        match self {
            GreenScreen | BlueScreen => &[
                ("Edge softness", 0.001, 1., 0.2),
                ("Spill removal", 0., 1., 0.5),
            ],
            RedScreen | MagentaScreen | CyanScreen | YellowScreen => {
                &[("Edge softness", 0.001, 1., 0.2)]
            }
            HslKeyRed | HslKeyYellow | HslKeyGreen | HslKeyCyan | HslKeyBlue | HslKeyMagenta => &[
                ("Hue softness (°)", 0.01, 90., 20.),
                ("Minimum saturation", 0., 1., 0.2),
                ("Saturation softness", 0.001, 1., 0.1),
            ],
            Keyer3dGreen | Keyer3dBlue | Keyer3dGreenAndBlue | Keyer3dRed => &[
                ("Edge softness multiplier", 0., 4., 1.),
                ("Brightness weight", 0., 1., 0.3),
            ],
            LumaKey => &[
                ("Threshold softness", 0.001, 1., 0.1),
                ("Invert key", 0., 1., 0.),
            ],
            Glow => &[
                ("Highlight threshold", 0., 0.999, 0.6),
                ("Halo radius", 0.1, 100., 20.),
            ],
            Sharpen | UnsharpMask => &[("Detail radius", 0.1, 20., 2.)],
            Vignette => &[
                ("Clear center", 0., 1., 0.45),
                ("Falloff", 0.001, 1., 0.55),
                ("Center X", 0., 1., 0.5),
                ("Center Y", 0., 1., 0.5),
            ],
            GaussianBlur | BoxBlur => &[("Radius at full amount", 0.1, 160., 40.)],
            RadialBlur => &[
                ("Center X", 0., 1., 0.5),
                ("Center Y", 0., 1., 0.5),
                ("Spin angle (°)", 1., 180., 20.),
            ],
            ZoomBlur => &[
                ("Center X", 0., 1., 0.5),
                ("Center Y", 0., 1., 0.5),
                ("Zoom extent", 0.01, 0.9, 0.4),
            ],
            TiltShift => &[
                ("Blur radius", 1., 100., 24.),
                ("Band center X", 0., 1., 0.5),
                ("Band center Y", 0., 1., 0.5),
                ("Sharp band width", 0., 1080., 120.),
                ("Transition width", 1., 1080., 200.),
                ("Band angle (°)", -180., 180., 0.),
            ],
            LensBlur => &[
                ("Disc radius", 1., 100., 20.),
                ("Highlight threshold", 0., 0.999, 0.75),
                ("Highlight boost", 0., 12., 3.2),
            ],
            NoiseReduction => &[
                ("Spatial radius", 0.1, 8., 2.),
                ("Color tolerance", 0.001, 0.5, 0.14),
            ],
            Mosaic => &[("Block size at full amount", 2., 250., 80.)],
            Posterize => &[
                ("Maximum levels", 2., 64., 16.),
                ("Minimum levels", 2., 16., 2.),
            ],
            Duotone => &[
                ("Shadow red", 0., 1., 0.07),
                ("Shadow green", 0., 1., 0.05),
                ("Shadow blue", 0., 1., 0.30),
                ("Highlight red", 0., 1., 1.),
                ("Highlight green", 0., 1., 0.82),
                ("Highlight blue", 0., 1., 0.5),
            ],
            Flicker => &[
                ("Frequency (Hz)", 0.1, 30., 8.),
                ("Randomness", 0., 1., 0.7),
            ],
            Twirl | Bulge | Pinch => &[
                ("Center X", 0., 1., 0.5),
                ("Center Y", 0., 1., 0.5),
                ("Radius (frame height)", 0.01, 1.5, 0.28),
            ],
            Kaleidoscope => &[
                ("Center X", 0., 1., 0.5),
                ("Center Y", 0., 1., 0.5),
                ("Additional segments", 1., 30., 10.),
                ("Angle (°)", -180., 180., 0.),
            ],
            Scanlines => &[
                ("Line spacing", 1., 60., 4.),
                ("Line thickness", 0.05, 0.95, 0.5),
            ],
            Halftone => &[
                ("Cell size", 1., 120., 8.),
                ("Angle (°)", -180., 180., 45.),
                ("Dot radius multiplier", 0.1, 1.5, 1.),
                ("Ink red", 0., 1., 0.),
                ("Ink green", 0., 1., 0.),
                ("Ink blue", 0., 1., 0.),
            ],
            HexagonPixelate => &[("Cell size at full amount", 2., 250., 60.)],
            DotPixelate => &[
                ("Cell size at full amount", 2., 250., 60.),
                ("Dot radius", 0.1, 0.7, 0.47),
            ],
            PencilSketch => &[("Line radius", 1., 40., 8.), ("Line darkness", 0.5, 8., 3.)],
            FilmGrain => &[("Grain size", 1., 30., 1.), ("Color variation", 0., 1., 0.)],
            FastNoise => &[
                ("Noise scale", 2., 1000., 200.),
                ("Octaves", 1., 6., 4.),
                ("Contrast", 0., 4., 2.),
            ],
            TexturePop => &[("Detail radius", 0.5, 50., 2.)],
            DetailRecovery => &[
                ("Local radius", 1., 120., 30.),
                ("Shadow recovery", 0., 2., 0.8),
                ("Highlight recovery", 0., 2., 0.8),
                ("Detail enhancement", 0., 2., 0.8),
            ],
            AnalogDamage => &[
                ("Line jitter", 0., 40., 6.),
                ("Color bleed", 0., 40., 8.),
                ("Noise", 0., 1., 0.2),
                ("Tracking band", 0., 1., 0.25),
                ("Scanlines", 0., 1., 0.2),
                ("Line height", 1., 20., 2.),
            ],
            FilmDamage => &[
                ("Dirt", 0., 1., 0.3),
                ("Scratches", 0., 1., 0.25),
                ("Vignette", 0., 1., 0.25),
                ("Gate weave", 0., 10., 1.5),
                ("Flicker", 0., 0.5, 0.05),
                ("Softness", 0., 6., 0.8),
            ],
            JpegDamage => &[
                ("Block size", 2., 80., 8.),
                ("Chroma quantization", 0.1, 4., 1.5),
            ],
            LightRays => &[
                ("Center X", 0., 1., 0.5),
                ("Center Y", 0., 1., 0.5),
                ("Ray length", 0.01, 0.9, 0.4),
                ("Threshold", 0., 0.95, 0.5),
                ("Threshold end", 0.05, 1., 0.7),
                ("Tint red", 0., 1., 1.),
                ("Tint green", 0., 1., 244. / 255.),
                ("Tint blue", 0., 1., 214. / 255.),
            ],
            Bloom => &[
                ("Bloom radius", 1., 120., 30.),
                ("Highlight threshold", 0., 1., 0.6),
                ("Soft knee", 0.001, 0.5, 0.2),
                ("Light intensity", 0., 2., 0.8),
            ],
            Halation => &[
                ("Halo radius", 1., 80., 8.),
                ("Highlight threshold", 0., 1., 0.65),
                ("Soft knee", 0.001, 0.5, 0.1),
                ("Tint red", 0., 1., 1.),
                ("Tint green", 0., 1., 0.28),
                ("Tint blue", 0., 1., 0.1),
            ],
            LensFlare => &[
                ("Light offset X", -1500., 1500., -400.),
                ("Light offset Y", -1000., 1000., -220.),
                ("Flare size", 1., 500., 160.),
                ("Streak count", 2., 16., 6.),
                ("Ghost intensity", 0., 3., 1.),
                ("Tint red", 0., 1., 1.),
                ("Tint green", 0., 1., 220. / 255.),
                ("Tint blue", 0., 1., 170. / 255.),
            ],
            ApertureDiffraction => &[
                ("Spike count", 2., 16., 6.),
                ("Spike length", 1., 300., 120.),
                ("Highlight threshold", 0., 0.999, 0.8),
                ("Spike angle (°)", -180., 180., 0.),
            ],
            LensReflections => &[
                ("Reflection count", 1., 8., 4.),
                ("Highlight threshold", 0., 0.999, 0.7),
                ("Spread", 0.1, 2., 1.),
                ("Blur radius", 1., 60., 24.),
                ("Tint red", 0., 1., 1.),
                ("Tint green", 0., 1., 216. / 255.),
                ("Tint blue", 0., 1., 176. / 255.),
            ],
            LensBarrel | LensPincushion => &[("Center X", 0., 1., 0.5), ("Center Y", 0., 1., 0.5)],
            Ripple => &[
                ("Center X", 0., 1., 0.5),
                ("Center Y", 0., 1., 0.5),
                ("Amplitude", 1., 60., 10.),
                ("Wavelength", 4., 500., 60.),
                ("Frequency (Hz)", 0., 10., 1.),
            ],
            Wave | VerticalWave => &[
                ("Amplitude", 1., 60., 10.),
                ("Wavelength", 4., 500., 120.),
                ("Frequency (Hz)", 0., 10., 1.),
            ],
            HorizontalBow | VerticalBow | SquareBulge | SquarePinch => &[
                ("Center X", 0., 1., 0.5),
                ("Center Y", 0., 1., 0.5),
                ("Radius", 10., 1200., 400.),
            ],
            Deband => &[
                ("Comparison threshold", 0.001, 0.2, 8. / 255.),
                ("Sampling radius", 1., 64., 16.),
                ("Dither amount", 0., 1., 0.4),
            ],
            DeadPixelFixer => &[
                ("Detection threshold", 0.01, 1., 0.25),
                ("Sample distance", 1., 8., 1.),
            ],
            ColoredBorder => &[
                ("Border width", 1., 150., 24.),
                ("Corner radius", 0., 250., 0.),
                ("Border red", 0., 1., 242. / 255.),
                ("Border green", 0., 1., 177. / 255.),
                ("Border blue", 0., 1., 52. / 255.),
            ],
            ColoredBorderRounded => &[
                ("Border width", 1., 150., 24.),
                ("Corner radius", 0., 250., 80.),
                ("Border red", 0., 1., 242. / 255.),
                ("Border green", 0., 1., 177. / 255.),
                ("Border blue", 0., 1., 52. / 255.),
            ],
            ChromaticAberration => &[
                ("Fringe distance", 0.1, 50., 5.),
                ("Center X", 0., 1., 0.5),
                ("Center Y", 0., 1., 0.5),
            ],
            EdgeDetect | EdgeDetectInverted => &[
                ("Sample distance", 1., 8., 1.),
                ("Edge sensitivity", 0.1, 4., 1.),
            ],
            Emboss => &[
                ("Light angle (°)", -180., 180., 135.),
                ("Relief distance", 0.5, 30., 2.),
                ("Contrast", 0.1, 6., 2.),
            ],
            Stroke | StrokeInside => &[
                ("Stroke width", 0.1, 100., 4.),
                ("Stroke red", 0., 1., 1.),
                ("Stroke green", 0., 1., 1.),
                ("Stroke blue", 0., 1., 1.),
            ],
            Watercolor => &[
                ("Brush radius", 1., 32., 5.),
                ("Pooled edge", 0., 1., 0.35),
                ("Paper texture", 0., 1., 0.3),
                ("Saturation boost", 0., 1., 0.15),
            ],
            StylizeRelief => &[
                ("Relief radius", 1., 30., 2.),
                ("Light angle (°)", -180., 180., 135.),
                ("Relief contrast", 0., 8., 4.),
            ],
            StylizeInk => &[
                ("Ink radius", 1., 30., 2.),
                ("Color levels", 2., 24., 5.),
                ("Edge threshold", 0.001, 0.5, 0.04),
                ("Edge threshold end", 0.005, 1., 0.14),
            ],
            StylizeCutout => &[
                ("Detail radius", 1., 30., 2.),
                ("Color levels", 2., 24., 5.),
            ],
            FeatheredCrop | FeatheredCropLeft | FeatheredCropRight | FeatheredCropTop
            | FeatheredCropBottom => &[
                ("Cut at full amount", 0., 0.48, 0.34),
                ("Edge feather", 1., 250., 20.),
            ],
            SharpenEdges => &[
                ("Detail radius", 0.1, 30., 1.5),
                ("Edge threshold", 0.001, 0.8, 0.1),
                ("Halo limit", 0.001, 1., 0.25),
            ],
            SoftenAndSharpen => &[
                ("Detail radius", 0.1, 30., 4.),
                ("Texture threshold", 0.001, 0.5, 0.06),
                ("Softening", 0., 1., 0.5),
                ("Sharpening", 0., 2., 0.6),
            ],
            Beauty | BeautySkin => &[
                ("Smoothing radius", 1., 40., 6.),
                ("Color tolerance", 0.001, 0.3, 0.05),
                ("Detail recovery", 0., 1., 0.2),
            ],
            _ => &[],
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::fx::{Effect, EffectKind as K};

    const KINDS: &[K] = &[
        K::Vignette,
        K::GaussianBlur,
        K::BoxBlur,
        K::RadialBlur,
        K::ZoomBlur,
        K::TiltShift,
        K::LensBlur,
        K::NoiseReduction,
        K::UnsharpMask,
        K::Mosaic,
        K::Posterize,
        K::Duotone,
        K::Flicker,
        K::Twirl,
        K::Bulge,
        K::Pinch,
        K::Kaleidoscope,
        K::Scanlines,
        K::Halftone,
        K::HexagonPixelate,
        K::DotPixelate,
        K::PencilSketch,
        K::FilmGrain,
        K::FastNoise,
        K::TexturePop,
        K::DetailRecovery,
        K::AnalogDamage,
        K::FilmDamage,
        K::JpegDamage,
        K::LightRays,
        K::Bloom,
        K::Halation,
        K::LensFlare,
        K::ApertureDiffraction,
        K::LensReflections,
        K::LensBarrel,
        K::LensPincushion,
        K::Ripple,
        K::Wave,
        K::VerticalWave,
        K::HorizontalBow,
        K::VerticalBow,
        K::SquareBulge,
        K::SquarePinch,
        K::Deband,
        K::DeadPixelFixer,
        K::ColoredBorder,
        K::ColoredBorderRounded,
        K::ChromaticAberration,
        K::EdgeDetect,
        K::EdgeDetectInverted,
        K::Emboss,
        K::Stroke,
        K::StrokeInside,
        K::Watercolor,
        K::StylizeRelief,
        K::StylizeInk,
        K::StylizeCutout,
        K::FeatheredCrop,
        K::FeatheredCropLeft,
        K::FeatheredCropRight,
        K::FeatheredCropTop,
        K::FeatheredCropBottom,
        K::SharpenEdges,
        K::SoftenAndSharpen,
        K::Beauty,
        K::BeautySkin,
    ];
    const W: usize = 256;
    const H: usize = 192;
    fn fixture() -> Vec<u8> {
        (0..W * H)
            .flat_map(|i| {
                let (x, y) = (i % W, i / W);
                if x < 12 && y < 32 {
                    return [0, 0, 0, 0];
                }
                if x > W / 2 && x < W / 2 + 30 && y > H / 3 && y < H / 3 + 30 {
                    let noise = ((x * 7 + y * 13) % 20) as u8;
                    return [180 + noise, 110 + noise, 80 + noise, 255];
                }
                if x > W / 3 && x < W / 3 + 18 && y > H / 4 && y < H / 4 + 18 {
                    return [255, 254, 248, 255];
                }
                if y > H * 3 / 4 {
                    if (x == 31 || x == 119) && y == 165 {
                        return [255, 255, 255, 255];
                    }
                    let g = (x / 16 * 12) as u8;
                    return [g, g, g, 255];
                }
                let noise =
                    (((x as u32 * 1973) ^ (y as u32 * 9277)).wrapping_mul(0x9e3779b9) >> 25) as u8;
                let grid = if (x / 12 + y / 12) % 2 == 0 { 68 } else { 0 };
                [
                    (x as u8).saturating_add(grid),
                    (y as u8).saturating_add(noise / 2),
                    noise.saturating_add(grid),
                    255,
                ]
            })
            .collect()
    }
    fn render(e: &Effect, fixture: &[u8]) -> Vec<u8> {
        let mut out = fixture.to_vec();
        e.apply_at(&mut out, W, H, 17, 24.);
        out
    }

    #[test]
    fn all_expanded_settings_change_pixels_and_legacy_defaults_are_equivalent() {
        let fixture = fixture();
        let mut failures = Vec::new();
        let mut count = 0;
        for &kind in KINDS {
            let legacy = Effect {
                amount: 65.,
                ..Effect::new(kind)
            };
            let defaults = legacy.expanded_params().expect("metadata");
            let mut effect = legacy;
            effect.params = defaults;
            effect.params[8] = 1.;
            let reference = render(&legacy, &fixture);
            let default_edited = render(&effect, &fixture);
            if reference != default_edited {
                failures.push(format!("{kind:?}: defaults diverged"));
            }
            let stored: Effect =
                serde_json::from_str(&serde_json::to_string(&effect).unwrap()).unwrap();
            assert_eq!(
                stored.sanitized(),
                effect.sanitized(),
                "{kind:?} persistence"
            );
            for (i, &(name, lo, hi, default)) in kind.parameter_specs().iter().enumerate() {
                count += 1;
                let mut changed = false;
                let mut context = effect;
                // Horizontal band center X is a legitimate perpendicular-position control
                // only when the band is rotated. Exercise that real coupled geometry.
                if kind == K::TiltShift && i == 1 {
                    context.params[5] = 45.;
                }
                let comparison = render(&context, &fixture);
                for value in [
                    lo,
                    hi,
                    lo + (hi - lo) * 0.25,
                    lo + (hi - lo) * 0.75,
                    (lo + hi) * 0.5,
                ] {
                    if (value - default).abs() < 0.00001 {
                        continue;
                    }
                    let mut e = context;
                    e.params[i] = value;
                    if render(&e.sanitized(), &fixture) != comparison {
                        changed = true;
                        break;
                    }
                }
                if !changed {
                    failures.push(format!("{kind:?}: {name} has no pixel change"));
                }
            }
        }
        println!("{count} individual controls across {} effects", KINDS.len());
        assert!(
            failures.is_empty(),
            "{} parameters tested; failures: {failures:#?}",
            count
        );
    }
}
