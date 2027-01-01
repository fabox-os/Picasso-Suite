//! Shared graph evaluation, preserving the existing RGBA8 semantics at explicit boundaries.
//! Compatible pure graphs use float throughout serial, parallel, layer and RGB branches.
//! Incompatible graphs fall back to the original byte-path boundaries, grouping only
//! consecutive compatible serial nodes that do not supply a parallel input.
use picasso_color::{ColorGrade, NodeMode};

pub(crate) fn apply_nodes(
    all: &[&ColorGrade],
    rgba: &mut [u8],
    width: usize,
    height: usize,
    high_precision: bool,
) {
    let frame_len = width
        .checked_mul(height)
        .and_then(|n| n.checked_mul(4))
        .filter(|&n| n > 0 && n <= rgba.len());
    let precision = high_precision && frame_len.is_some();
    if let Some(len) = frame_len.filter(|_| precision) {
        if ColorGrade::apply_f32_graph(all, &mut rgba[..len]) {
            return;
        }
    }
    let eligible = |i: usize| {
        all[i].precision_compatible()
            && all
                .get(i + 1)
                .is_none_or(|next| next.mode != NodeMode::Parallel)
    };
    // The picture the last serial or layer node was given, for the parallel nodes after it.
    let mut branch: Option<Vec<u8>> = None;
    let mut i = 0;
    while i < all.len() {
        if precision && eligible(i) {
            let start = i;
            while i < all.len() && eligible(i) {
                i += 1;
            }
            let group = &all[start..i];
            let len = frame_len.unwrap_or(rgba.len());
            if !ColorGrade::apply_f32_chain(group, &mut rgba[..len]) {
                // One active node is deliberately evaluated exactly as in the old path.
                for node in group {
                    if node.has_effect() {
                        node.apply_frame(rgba, width, height);
                    }
                }
            }
            continue;
        }
        let node = all[i];
        let active = node.has_effect() || (node.highlight && node.enabled);
        match node.mode {
            NodeMode::Parallel if i > 0 => {
                if active {
                    let input = branch.clone().unwrap_or_else(|| rgba.to_vec());
                    let mut out = input.clone();
                    node.apply_frame(&mut out, width, height);
                    let k = node.mix / 100.;
                    for ((px, a), b) in rgba
                        .chunks_exact_mut(4)
                        .zip(input.chunks_exact(4))
                        .zip(out.chunks_exact(4))
                    {
                        for c in 0..3 {
                            let d = (f32::from(b[c]) - f32::from(a[c])) * k;
                            px[c] = (f32::from(px[c]) + d).round().clamp(0., 255.) as u8;
                        }
                    }
                }
            }
            mode => {
                if all.get(i + 1).is_some_and(|n| n.mode == NodeMode::Parallel) {
                    branch = Some(rgba.to_vec());
                }
                if active {
                    if mode == NodeMode::Layer && i > 0 && node.mix < 100. {
                        let before = rgba.to_vec();
                        node.apply_frame(rgba, width, height);
                        let k = node.mix / 100.;
                        for (px, old) in rgba.chunks_exact_mut(4).zip(before.chunks_exact(4)) {
                            for c in 0..3 {
                                let a = f32::from(old[c]);
                                px[c] = (a + (f32::from(px[c]) - a) * k + 0.5) as u8;
                            }
                        }
                    } else {
                        node.apply_frame(rgba, width, height);
                    }
                }
            }
        }
        i += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use picasso_color::{NodeKeyOutput, PowerWindow};
    fn subtle() -> ColorGrade {
        ColorGrade {
            offset: [0.0015; 3],
            ..Default::default()
        }
    }

    #[test]
    fn legacy_defaults_are_unchanged_and_spatial_layer_boundaries_flush() {
        let tiny = subtle();
        let mask = ColorGrade {
            gain: [1.2; 3],
            windows: vec![PowerWindow::default()],
            key_output: NodeKeyOutput {
                gain: 50.,
                ..Default::default()
            },
            ..Default::default()
        };
        let layer = ColorGrade {
            offset: [0.07; 3],
            mode: NodeMode::Layer,
            mix: 50.,
            ..Default::default()
        };
        let nodes = [&tiny, &tiny, &mask, &tiny, &tiny, &layer, &tiny, &tiny];
        let input = [80, 100, 130, 33, 90, 120, 150, 99, 120, 160, 170, 201];
        let mut old = input;
        apply_nodes(&nodes, &mut old, 3, 1, false);
        let mut fallback = input;
        for node in nodes {
            let previous = fallback;
            node.apply_frame(&mut fallback, 3, 1);
            if node.mode == NodeMode::Layer {
                for (px, old) in fallback.chunks_exact_mut(4).zip(previous.chunks_exact(4)) {
                    for ch in 0..3 {
                        px[ch] = (f32::from(old[ch])
                            + (f32::from(px[ch]) - f32::from(old[ch])) * 0.5
                            + 0.5) as u8;
                    }
                }
            }
        }
        assert_eq!(old, fallback);
        let mut expected = input;
        assert!(ColorGrade::apply_f32_chain(&[&tiny, &tiny], &mut expected));
        mask.apply_frame(&mut expected, 3, 1);
        assert!(ColorGrade::apply_f32_chain(&[&tiny, &tiny], &mut expected));
        let before = expected;
        layer.apply_frame(&mut expected, 3, 1);
        for (px, old) in expected.chunks_exact_mut(4).zip(before.chunks_exact(4)) {
            for ch in 0..3 {
                px[ch] = (f32::from(old[ch]) + (f32::from(px[ch]) - f32::from(old[ch])) * 0.5 + 0.5)
                    as u8;
            }
        }
        assert!(ColorGrade::apply_f32_chain(&[&tiny, &tiny], &mut expected));
        let mut precise = input;
        apply_nodes(&nodes, &mut precise, 3, 1, true);
        assert_eq!(precise, expected);
        assert_ne!(precise, old);
        assert!(precise
            .chunks_exact(4)
            .zip(input.chunks_exact(4))
            .all(|(a, b)| a[3] == b[3]));
    }

    #[test]
    fn compatible_float_graph_uses_same_parallel_source_and_independent_rgb() {
        let n = |mode, gain, mix| ColorGrade {
            mode,
            gain,
            mix,
            ..Default::default()
        };
        let serial = n(NodeMode::Serial, [1.1; 3], 100.);
        let parallel = n(NodeMode::Parallel, [1.3; 3], 50.);
        let parallel2 = n(NodeMode::Parallel, [0.8; 3], 50.);
        let layer = n(NodeMode::Layer, [1.2; 3], 25.);
        let red = n(NodeMode::RedChannel, [1.2, 0.1, 0.1], 100.);
        let green = n(NodeMode::GreenChannel, [0.1, 0.7, 0.1], 100.);
        let blue = n(NodeMode::BlueChannel, [0.1, 0.1, 1.1], 50.);
        let nodes = [&serial, &parallel, &parallel2, &layer, &red, &green, &blue];
        let mut pixels = [60, 90, 120, 77];
        apply_nodes(&nodes, &mut pixels, 1, 1, true);
        let expected = [
            (60_f32 * 1.15 * 1.05 * 1.2).round() as u8,
            (90_f32 * 1.15 * 1.05 * 0.7).round() as u8,
            (120_f32 * 1.15 * 1.05 * 1.05).round() as u8,
            77,
        ];
        assert_eq!(pixels, expected);
    }

    #[test]
    fn float_qualifier_finesse_and_key_output_are_scalar_before_graph_mix() {
        let first = subtle();
        let second = ColorGrade {
            offset: [0.2; 3],
            qualifier: Some(picasso_color::Qualifier {
                lum_low: 0.5,
                lum_soft: 0.2,
                clean_black: 0.2,
                clean_white: 0.1,
                ..Default::default()
            }),
            key_output: NodeKeyOutput {
                gain: 60.,
                offset: 10.,
                invert: true,
            },
            mode: NodeMode::Layer,
            mix: 50.,
            ..Default::default()
        };
        let mut pixels = [100, 100, 100, 77, 160, 160, 160, 144];
        apply_nodes(&[&first, &second], &mut pixels, 2, 1, true);
        let expected = |v: f32| {
            let input = v / 255. + 0.0015;
            let x = (1. - (0.5 - input).max(0.) / 0.2).clamp(0., 1.);
            let soft = x * x * (3. - 2. * x);
            let cleaned = ((soft - 0.2) / 0.7).clamp(0., 1.);
            let key = ((1. - cleaned) * 0.6 + 0.1).clamp(0., 1.);
            ((input + 0.2 * key * 0.5) * 255.).round() as u8
        };
        assert_eq!(
            pixels,
            [expected(100.); 3]
                .into_iter()
                .chain([77])
                .chain([expected(160.); 3])
                .chain([144])
                .collect::<Vec<_>>()
                .as_slice()
        );
    }

    #[test]
    fn parallel_branch_input_is_saved_after_flush_before_its_serial_parent() {
        let tiny = subtle();
        let serial = ColorGrade {
            gain: [1.15; 3],
            ..Default::default()
        };
        let parallel = ColorGrade {
            offset: [0.08, -0.05, 0.03],
            mode: NodeMode::Parallel,
            mix: 50.,
            ..Default::default()
        };
        let input = [100, 130, 170, 255];
        let mut expected = input;
        assert!(ColorGrade::apply_f32_chain(&[&tiny, &tiny], &mut expected));
        let branch_source = expected;
        serial.apply_frame(&mut expected, 1, 1);
        let mut branch_output = branch_source;
        parallel.apply_frame(&mut branch_output, 1, 1);
        for ch in 0..3 {
            expected[ch] = (f32::from(expected[ch])
                + (f32::from(branch_output[ch]) - f32::from(branch_source[ch])) * 0.5)
                .round()
                .clamp(0., 255.) as u8;
        }
        let mut actual = input;
        let spatial_boundary = ColorGrade {
            windows: vec![PowerWindow::default()],
            ..Default::default()
        };
        apply_nodes(
            &[&tiny, &tiny, &serial, &parallel, &spatial_boundary],
            &mut actual,
            1,
            1,
            true,
        );
        assert_eq!(actual, expected);
    }
}
