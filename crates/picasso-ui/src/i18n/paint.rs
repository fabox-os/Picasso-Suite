//! The text of the pages, panels and windows in the language chosen.
//!
//! The pages draw their text in many places (a painter at a fixed spot, a label, a button, a
//! tooltip), so the text is translated where it ends up, once a frame, rather than at each place:
//! every piece of text the frame painted that has a translation is laid out again in the
//! language chosen. Text with no translation (a name, a number, a timecode, a string made of
//! several parts) stays as it is. Nothing but the pixels change; what the program compares
//! and stores stays English.
//!
//! A translation is put where the English text was, at the same size: the tables are written with
//! short forms so that it is not wider than the English (`scripts/i18n/build.py` measures each
//! one), and a label is never drawn smaller than the others around it. A sentence (18 characters or
//! more, on one row) that is still wider is drawn smaller, down to 70%, so it stays in its panel.

use egui::epaint::text::LayoutJob;
use egui::{Context, LayerId, Shape};

use super::{translate_ui, Language};

/// Translates the text painted this frame. Called at the end of the frame.
pub(crate) fn translate_frame(ctx: &Context) {
    super::sync_fonts(ctx);
    translate_frame_in(ctx, super::current());
}

/// Arabic table entries are pre-shaped and reversed per logical paragraph. A normal left-to-right
/// wrap puts the end of the paragraph at the top. Build lines starting at the visual right end,
/// checking the width with the same font. Explicit paragraphs remain in sequence. Do not split
/// overlong words (or mirror the surrounding workspace) here.
fn arabic_wrapped_text(
    text: &str,
    width: f32,
    mut measure: impl FnMut(&str) -> f32,
) -> Option<String> {
    if !width.is_finite() || width <= 0.0 || !text.chars().any(|c| matches!(c, '\u{0600}'..='\u{06ff}'|'\u{fb50}'..='\u{fdff}'|'\u{fe70}'..='\u{feff}')) { return None; }
    let mut output = Vec::new();
    let mut changed = false;
    for paragraph in text.split('\n') {
        if measure(paragraph) <= width {
            output.push(paragraph.to_owned());
            continue;
        }
        let mut line = String::new();
        for word in paragraph
            .split_whitespace()
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
        {
            if measure(word) > width {
                return None;
            }
            let candidate = if line.is_empty() {
                word.to_owned()
            } else {
                format!("{word} {line}")
            };
            if !line.is_empty() && measure(&candidate) > width {
                output.push(std::mem::replace(&mut line, word.to_owned()));
                changed = true;
            } else {
                line = candidate;
            }
        }
        output.push(line);
    }
    changed.then(|| output.join("\n"))
}

pub(crate) fn translate_frame_in(ctx: &Context, language: Language) {
    if language == Language::English {
        return;
    }
    let mut layers: Vec<LayerId> = ctx.memory(|m| m.layer_ids().collect());
    if !layers.contains(&LayerId::background()) {
        layers.push(LayerId::background());
    }

    // What is to be translated: where it is and the job to lay out.
    let mut wanted: Vec<(LayerId, usize, LayoutJob, f32)> = Vec::new();
    ctx.graphics(|graphics| {
        for layer in &layers {
            let Some(list) = graphics.get(*layer) else {
                continue;
            };
            for (i, clipped) in list.all_entries().enumerate() {
                let Shape::Text(text) = &clipped.shape else {
                    continue;
                };
                let job = &text.galley.job;
                // Only plain text: one piece in one style, as every label and caption is.
                if job.sections.len() != 1 {
                    continue;
                }
                let trimmed = job.text.trim();
                let shown = match translate_ui(language, trimmed) {
                    Some(shown) => shown.to_string(),
                    None => match super::translate_template(language, trimmed) {
                        Some(shown) => shown,
                        None => continue,
                    },
                };
                let mut new = LayoutJob::single_section(shown, job.sections[0].format.clone());
                new.wrap = job.wrap.clone();
                new.halign = job.halign;
                new.justify = job.justify;
                new.break_on_newline = job.break_on_newline;
                new.first_row_min_height = job.first_row_min_height;
                new.sections[0].leading_space = job.sections[0].leading_space;
                wanted.push((*layer, i, new, text.galley.rect.width()));
            }
        }
    });
    if wanted.is_empty() {
        return;
    }

    let laid_out: Vec<_> = ctx.fonts_mut(|fonts| {
        wanted
            .iter()
            .map(|(_, _, job, was)| {
                let galley = fonts.layout_job(job.clone());
                if language == Language::Arabic && galley.rows.len() > 1 && !galley.elided {
                    let format = job.sections[0].format.clone();
                    if let Some(text) = arabic_wrapped_text(&job.text, job.wrap.max_width, |text| {
                        fonts
                            .layout_job(LayoutJob::single_section(text.to_owned(), format.clone()))
                            .rect
                            .width()
                    }) {
                        let mut arranged =
                            LayoutJob::single_section(text, job.sections[0].format.clone());
                        arranged.wrap = job.wrap.clone();
                        // Every row was measured against the original width, so prevent a second
                        // reflow of those explicitly ordered rows.
                        arranged.wrap.max_width = f32::INFINITY;
                        arranged.halign = job.halign;
                        arranged.justify = false;
                        arranged.break_on_newline = true;
                        arranged.first_row_min_height = job.first_row_min_height;
                        return fonts.layout_job(arranged);
                    }
                }
                // A sentence on one row that is wider than the English one is drawn smaller; a short
                // label never is (see `super::paint_text`).
                if job.text.chars().count() < super::LONG || galley.rows.len() > 1 {
                    return galley;
                }
                let Some(scale) = super::smaller(*was, galley.rect.width()) else {
                    return galley;
                };
                let mut smaller = job.clone();
                for section in &mut smaller.sections {
                    section.format.font_id.size *= scale;
                }
                fonts.layout_job(smaller)
            })
            .collect()
    });

    ctx.graphics_mut(|graphics| {
        for ((layer, i, _, _), galley) in wanted.into_iter().zip(laid_out) {
            if let Some(list) = graphics.get_mut(layer) {
                list.mutate_shape(egui::layers::ShapeIdx(i), |clipped| {
                    if let Shape::Text(text) = &mut clipped.shape {
                        text.galley = galley;
                    }
                });
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wrapped_arabic_reverses_soft_rows_not_explicit_paragraphs() {
        let measure = |s: &str| s.chars().count() as f32;
        let ordered = arabic_wrapped_text("ﺙ ﺏ ﺍ\nﺝ ﺡ ﺥ", 1.0, measure).unwrap();
        assert_eq!(
            ordered.lines().collect::<Vec<_>>(),
            ["ﺍ", "ﺏ", "ﺙ", "ﺥ", "ﺡ", "ﺝ"]
        );
        assert_eq!(
            arabic_wrapped_text("ﺙ ﺏ ﺍ", 3.0, measure).unwrap(),
            "ﺏ ﺍ\nﺙ"
        );
        assert!(arabic_wrapped_text("one two three", 3.0, measure).is_none());
        assert!(arabic_wrapped_text("ﺍﺏﺙ", 1.0, measure).is_none());
    }
}
