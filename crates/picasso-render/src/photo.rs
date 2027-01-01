//! The shared Photo preview/export pipeline. Original decoded bytes are never mutated.
use crate::{Decoded, Frame, RenderError};
use picasso_core::PhotoEdit;

pub fn render_photo(
    image: &Decoded,
    edit: &PhotoEdit,
    max_side: Option<u32>,
) -> Result<Frame, RenderError> {
    let (w, h) = (image.width, image.height);
    if w == 0
        || h == 0
        || u64::from(w) * u64::from(h) > 100_000_000
        || image.rgba.len() as u64 != u64::from(w) * u64::from(h) * 4
    {
        return Err(RenderError::Size);
    }
    let edit = edit.clone().sanitized();
    let x = w * u32::from(edit.crop[0]) / 1000;
    let y = h * u32::from(edit.crop[1]) / 1000;
    let cw = w
        .saturating_sub(x + w * u32::from(edit.crop[2]) / 1000)
        .max(1);
    let ch = h
        .saturating_sub(y + h * u32::from(edit.crop[3]) / 1000)
        .max(1);
    let (ow, oh) = if edit.turns % 2 == 1 {
        (ch, cw)
    } else {
        (cw, ch)
    };
    let scale = max_side.map_or(1.0, |limit| {
        (limit.max(1) as f64 / f64::from(ow.max(oh))).min(1.0)
    });
    let (dw, dh) = (
        (f64::from(ow) * scale).round().max(1.0) as u32,
        (f64::from(oh) * scale).round().max(1.0) as u32,
    );
    let mut rgba = vec![0; dw as usize * dh as usize * 4];
    // Map output pixel centers to the original image with rotation and flip, then bilinear sample.
    for py in 0..dh {
        for px in 0..dw {
            let tx = (f64::from(px) + 0.5) * f64::from(ow) / f64::from(dw) - 0.5;
            let ty = (f64::from(py) + 0.5) * f64::from(oh) / f64::from(dh) - 0.5;
            let tx = if edit.flip_horizontal {
                f64::from(ow - 1) - tx
            } else {
                tx
            };
            let (sx, sy) = match edit.turns {
                1 => (ty, f64::from(ch - 1) - tx),
                2 => (f64::from(cw - 1) - tx, f64::from(ch - 1) - ty),
                3 => (f64::from(cw - 1) - ty, tx),
                _ => (tx, ty),
            };
            let (sx, sy) = (
                sx.clamp(0.0, f64::from(cw - 1)) + f64::from(x),
                sy.clamp(0.0, f64::from(ch - 1)) + f64::from(y),
            );
            let (ix, iy) = (sx.floor() as u32, sy.floor() as u32);
            let (fx, fy) = (sx.fract(), sy.fract());
            let mut premul = [0.0; 4];
            for (p, q, k) in [
                (ix, iy, (1.0 - fx) * (1.0 - fy)),
                ((ix + 1).min(x + cw - 1), iy, fx * (1.0 - fy)),
                (ix, (iy + 1).min(y + ch - 1), (1.0 - fx) * fy),
                ((ix + 1).min(x + cw - 1), (iy + 1).min(y + ch - 1), fx * fy),
            ] {
                let i = (q as usize * w as usize + p as usize) * 4;
                let a = f64::from(image.rgba[i + 3]) / 255.0;
                for c in 0..3 {
                    premul[c] += f64::from(image.rgba[i + c]) * a * k;
                }
                premul[3] += a * k;
            }
            let dst = (py as usize * dw as usize + px as usize) * 4;
            if premul[3] > 0.0 {
                for c in 0..3 {
                    rgba[dst + c] = (premul[c] / premul[3]).round() as u8;
                }
            }
            rgba[dst + 3] = (premul[3] * 255.0).round() as u8;
        }
    }
    edit.grade.apply_frame(&mut rgba, dw as usize, dh as usize);
    Ok(Frame {
        width: dw,
        height: dh,
        rgba,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn photo_export_is_cropped_rotated_graded_and_preserves_input() {
        let image = Decoded {
            width: 4,
            height: 2,
            rgba: vec![
                255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255, 250, 0, 0, 255,
                0, 250, 0, 255, 0, 0, 250, 255, 250, 250, 250, 255,
            ],
        };
        let original = image.rgba.clone();
        let mut edit = PhotoEdit {
            crop: [250, 0, 0, 0],
            turns: 1,
            ..Default::default()
        };
        let frame = render_photo(&image, &edit, None).unwrap();
        assert_eq!((frame.width, frame.height), (2, 3));
        assert_eq!(&frame.rgba[..4], &[0, 250, 0, 255]);
        edit.grade.saturation = 0.0;
        let edited = render_photo(&image, &edit, None).unwrap();
        assert!(edited
            .rgba
            .chunks_exact(4)
            .all(|p| p[0] == p[1] && p[1] == p[2]));
        let png = crate::encode_png(&edited).unwrap();
        let back = Decoded::from_bytes(&png).unwrap();
        assert_eq!(back.rgba, edited.rgba);
        assert_eq!(image.rgba, original);
        let preview = render_photo(&image, &edit, Some(2)).unwrap();
        assert_eq!(preview.width.max(preview.height), 2);
    }
}
