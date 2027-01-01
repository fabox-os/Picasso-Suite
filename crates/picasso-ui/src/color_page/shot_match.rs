//! Reference still statistical shot matching. This creates a conventional, editable correction
//! node. It is not a camera chart calibration, does not claim semantic matching and never sends
//! images or project media outside the local process.
use super::*;

fn distribution(rgba: &[u8]) -> Option<([[u64; 256]; 3], u64)> {
    if rgba.is_empty() || rgba.len() % 4 != 0 {
        return None;
    }
    let mut hist = [[0u64; 256]; 3];
    let mut n = 0;
    for px in rgba.chunks_exact(4) {
        if px[3] < 128 {
            continue;
        }
        n += 1;
        for c in 0..3 {
            hist[c][px[c] as usize] += 1;
        }
    }
    (n >= 16).then_some((hist, n))
}
fn percentile(hist: &[u64; 256], n: u64, p: f32) -> f32 {
    let target = ((n - 1) as f64 * f64::from(p)).round() as u64;
    let mut seen = 0;
    for (i, count) in hist.iter().enumerate() {
        seen += count;
        if seen > target {
            return i as f32 / 255.;
        }
    }
    1.
}
/// A conservative per-channel robust affine match in the existing display-referred primaries.
/// The 5/95 percentile anchors reject extreme outliers; uniform channels match by offset only.
fn match_grade(source: &[u8], reference: &[u8], strength: f32) -> Option<ColorGrade> {
    let (s, ns) = distribution(source)?;
    let (t, nt) = distribution(reference)?;
    let k = (strength / 100.).clamp(0., 1.);
    let mut grade = ColorGrade::default();
    grade.label = "Shot Match".into();
    for c in 0..3 {
        let a = percentile(&s[c], ns, 0.05);
        let b = percentile(&s[c], ns, 0.95);
        let x = percentile(&t[c], nt, 0.05);
        let y = percentile(&t[c], nt, 0.95);
        let gain = if b - a < 0.03 {
            1.
        } else {
            ((y - x) / (b - a)).clamp(0.25, 4.)
        };
        let median = percentile(&s[c], ns, 0.5);
        let target = percentile(&t[c], nt, 0.5);
        let offset = (target - gain * median).clamp(-0.5, 0.5);
        grade.gain[c] = 1. + (gain - 1.) * k;
        grade.offset[c] = offset * k;
    }
    Some(grade.sanitized())
}
impl StudioApp {
    fn apply_reference_match(&mut self, reference_id: u64) {
        let Some(id) = self.current_clip() else {
            self.fail("Select a picture clip to match");
            return;
        };
        let Some((track, clip)) = self.project().clip(id) else {
            return;
        };
        // A post-grade creative effect or adjustment layer changes the measured colours after
        // this node. Avoid offering a misleading automated correction for such a clip.
        if track.kind != picasso_core::TrackKind::Video
            || !clip.effects.is_empty()
            || !clip.ofx_effects.is_empty()
            || self
                .project()
                .media(clip.media)
                .is_some_and(|m| matches!(m.source, picasso_core::MediaSource::EffectsClip))
        {
            self.fail("Shot Match needs an ordinary picture clip without post-grade effects");
            return;
        }
        if clip.node_count() >= picasso_core::MAX_NODES {
            self.fail("Too many color nodes");
            return;
        }
        let Some(still) = self.project().stills.iter().find(|s| s.id == reference_id) else {
            self.fail("Select a gallery still");
            return;
        };
        let Some(bytes) = picasso_core::base64::decode(&still.png) else {
            self.fail("Reference still is not readable");
            return;
        };
        let Ok(reference) = picasso_render::Decoded::from_bytes(&bytes) else {
            self.fail("Reference still is not readable");
            return;
        };
        let (w, h) = (self.project().width.max(1), self.project().height.max(1));
        let height = (320 * h / w).clamp(16, 640);
        let Ok((source, true)) = picasso_render::render_clip_thumbnail_exact(
            self.project(),
            clip,
            &self.cache.for_thumbnails(),
            self.playhead,
            320,
            height,
        ) else {
            self.info("Wait for the picture to finish decoding and try again");
            return;
        };
        let Some(grade) = match_grade(&source.rgba, &reference.rgba, self.color.match_strength)
        else {
            self.fail("The reference or source has too few visible pixels");
            return;
        };
        let after = clip.node_count() - 1;
        self.run_all(vec![
            Command::AddSerialNode { clip: id, after },
            Command::SetGrade {
                clip: id,
                node: after + 1,
                grade,
            },
        ]);
        if self
            .project()
            .clip(id)
            .is_some_and(|(_, c)| c.node_count() == after + 2)
        {
            self.color_node = after + 1;
            self.color.palette = Palette::Wheels;
            self.info("Reference match added as an editable color node");
        }
    }
    pub(super) fn color_match_panel(&mut self, ui: &mut Ui, ctx: &Context, c: &Cv) {
        let c = &c.fresh();
        c.band(0., 693., 719., 717., BAR);
        c.label(
            11.,
            705.,
            Align2::LEFT_CENTER,
            "Shot Match - Reference Still",
            12.,
            TEXT,
            true,
        );
        c.vline(719.5, 693., 1004.);
        c.label(
            20.,
            742.,
            Align2::LEFT_CENTER,
            "Match a shot to a gallery reference",
            13.,
            TEXT,
            true,
        );
        c.label(
            20.,
            766.,
            Align2::LEFT_CENTER,
            "Robust dark/light and median channel matching, applied in a new editable node.",
            11.,
            LABEL,
            false,
        );
        c.label(
            20.,
            789.,
            Align2::LEFT_CENTER,
            "Choose a still with comparable lighting and framing; not a colour chart calibration.",
            11.,
            LABEL,
            false,
        );
        let entries: Vec<_> = self
            .project()
            .stills
            .iter()
            .map(|s| (s.id, s.name.clone()))
            .collect();
        let chosen = self
            .color
            .still
            .filter(|id| entries.iter().any(|(i, _)| i == id));
        c.label(
            20.,
            819.,
            Align2::LEFT_CENTER,
            "Reference still",
            11.,
            LABEL,
            false,
        );
        ui.scope_builder(
            egui::UiBuilder::new().max_rect(c.rect(20., 832., 320., 864.)),
            |ui| {
                crate::dialog::compact(ui);
                egui::ComboBox::from_id_salt("match_still")
                    .width(275. * R)
                    .selected_text(
                        entries
                            .iter()
                            .find(|(i, _)| Some(*i) == chosen)
                            .map(|(_, n)| n.as_str())
                            .unwrap_or("Choose a still"),
                    )
                    .show_ui(ui, |ui| {
                        for (id, name) in &entries {
                            ui.selectable_value(&mut self.color.still, Some(*id), name);
                        }
                    });
            },
        );
        // The rest of the panel is drawn with the same compact widgets.
        let before = ui.style().clone();
        crate::dialog::compact(ui);
        if ui
            .put(
                c.rect(20., 872., 320., 899.),
                egui::Button::new(crate::i18n::tr_ui("Grab current frame as reference")),
            )
            .clicked()
        {
            self.grab_still();
        }
        ui.spacing_mut().slider_width = 100.0;
        ui.put(
            c.rect(20., 919., 320., 944.),
            egui::Slider::new(&mut self.color.match_strength, 0.0..=100.0)
                .suffix("%")
                .text("Match strength"),
        );
        let clicked = ui
            .scope_builder(
                egui::UiBuilder::new().max_rect(c.rect(20., 961., 320., 989.)),
                |ui| {
                    ui.add_enabled(
                        chosen.is_some()
                            && self.current_clip().is_some()
                            && self.color.match_strength > 0.,
                        egui::Button::new(crate::i18n::tr_ui("Add match node")),
                    )
                    .clicked()
                },
            )
            .inner;
        ui.set_style(before);
        if clicked {
            if let Some(id) = chosen {
                self.apply_reference_match(id);
            }
        }
        let thumb = c.rect(349., 808., 700., 989.);
        c.p.rect_filled(thumb, 2., Color32::BLACK);
        if let Some(id) = chosen {
            if let Some(tex) = self.still_texture(ctx, id) {
                c.p.image(
                    tex,
                    thumb,
                    Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                    Color32::WHITE,
                );
            }
        } else {
            c.label(
                524.5,
                900.,
                Align2::CENTER_CENTER,
                "No reference selected",
                12.,
                LABEL,
                false,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reference_match_uses_actual_distribution_and_strength() {
        let mut a = Vec::new();
        let mut b = Vec::new();
        for i in 0..200u8 {
            a.extend_from_slice(&[i / 2 + 20, i / 2 + 30, i / 2 + 40, 255]);
            b.extend_from_slice(&[i / 2 + 35, i / 2 + 23, i / 2 + 55, 255]);
        }
        let g = match_grade(&a, &b, 100.).unwrap();
        let mut out = a.clone();
        g.apply_rgba8(&mut out);
        assert_eq!(out, b);
        let g = match_grade(&a, &b, 0.).unwrap();
        let mut out = a.clone();
        g.apply_rgba8(&mut out);
        assert_eq!(out, a);
        assert!(match_grade(&[0, 0, 0, 0], &b, 100.).is_none());
        let same = match_grade(&a, &a, 100.).unwrap();
        assert!(same.is_identity());
    }
}

#[cfg(test)]
impl StudioApp {
    pub(crate) fn open_shot_match_for_test(&mut self) {
        self.color.palette = Palette::Match;
    }
}
