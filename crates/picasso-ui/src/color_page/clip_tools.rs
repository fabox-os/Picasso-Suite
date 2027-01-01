//! Direct access to actual clip placement and the shared native motion/blur effect stack from
//! Color. These are labelled clip-level effects (not falsely represented as separate grade nodes).
use super::*;
use picasso_color::EffectKind;
const BLURS: &[EffectKind] = &[
    EffectKind::GaussianBlur,
    EffectKind::DirectionalBlur,
    EffectKind::BoxBlur,
    EffectKind::RadialBlur,
    EffectKind::ZoomBlur,
    EffectKind::LensBlur,
];
const MOTION: &[EffectKind] = &[
    EffectKind::MotionBlur,
    EffectKind::MotionSmoothing,
    EffectKind::MotionTrails,
    EffectKind::Deflicker,
    EffectKind::ColorStabilizer,
    EffectKind::DirtRemoval,
];
impl StudioApp {
    pub(super) fn color_clip_tools(&mut self, ui: &mut Ui, ctx: &Context, c: &Cv) {
        let c = &c.fresh();
        let palette = self.color.palette;
        let title = match palette {
            Palette::Sizing => "Sizing - Clip Placement",
            Palette::Motion => "Clip Motion Effects",
            Palette::Blur => crate::dialog::tr("Clip Blur Effects"),
            _ => return,
        };
        c.band(0., 693., 719., 717., BAR);
        c.label(11., 705., Align2::LEFT_CENTER, title, 12., TEXT, true);
        c.vline(719.5, 693., 1004.);
        let area = c.rect(15., 727., 704., 997.);
        ui.scope_builder(egui::UiBuilder::new().max_rect(area),|ui| {
            ui.set_clip_rect(area);ui.set_min_width(area.width());egui::ScrollArea::vertical().id_salt("color_clip_tools_scroll").max_height(area.height()).show(ui,|ui|{
                crate::dialog::compact(ui);
                let Some(id)=self.current_clip()else{ui.label("Select a picture clip");return;};
                if palette==Palette::Sizing{
                    ui.weak("Placement after the grade. These are the same transform and keyframes as Edit.");
                    if let Some(mut t)=self.project().clip(id).map(|(_,c)|c.transform_at(self.playhead)){self.transform_controls(ui,ctx,id,&mut t);}return;
                }
                let kinds=if palette==Palette::Motion{MOTION}else{BLURS};
                if !kinds.contains(&self.color.clip_tool_kind){self.color.clip_tool_kind=kinds[0];}
                let existing:Vec<_>=self.project().clip(id).map(|(_,c)|c.effects.iter().enumerate().filter(|(_,e)|kinds.contains(&e.kind)).map(|(i,e)|(i,e.kind)).collect()).unwrap_or_default();
                let selected=self.color.clip_tool.filter(|i|existing.iter().any(|(j,_)|i==j)).or_else(||existing.first().map(|(i,_)|*i));self.color.clip_tool=selected;
                ui.weak(crate::dialog::tr("Clip-level native effects. Order and composition routing are available in Spectra."));
                ui.horizontal(|ui|{egui::ComboBox::from_id_salt("color_add_clip_fx").selected_text(self.color.clip_tool_kind.label()).show_ui(ui,|ui|{for k in kinds{ui.selectable_value(&mut self.color.clip_tool_kind,*k,k.label());}});if ui.button(crate::dialog::tr("Add effect")).clicked(){if self.run(Command::AddEffect{clip:id,kind:self.color.clip_tool_kind}).is_some(){self.color.clip_tool=self.project().clip(id).map(|(_,c)|c.effects.len()-1);}}if ui.button(crate::dialog::tr("Open Spectra")).clicked(){self.go_to_page(crate::app::Page::Effects);}});
                if !existing.is_empty(){ui.horizontal_wrapped(|ui|{for(i,kind)in existing{ui.selectable_value(&mut self.color.clip_tool,Some(i),format!("{} · {}",i+1,kind.label()));}});}
                if let Some(index)=self.color.clip_tool {if let Some(mut effect)=self.project().clip(id).and_then(|(_,c)|c.effect_at(index,self.playhead)){let before=effect;ui.checkbox(&mut effect.enabled,crate::dialog::tr("Enable effect"));self.built_in_effect_parameters(ui,id,index,&mut effect);if effect!=before{self.commit_animated_effect(ctx,id,index,before,effect);}if ui.button(crate::dialog::tr("Remove this effect")).clicked(){self.run(Command::RemoveEffect{clip:id,index});self.color.clip_tool=None;}}}
            });
        });
    }
}

#[cfg(test)]
impl StudioApp {
    pub(crate) fn set_clip_color_tool_for_test(&mut self, blur: bool) {
        self.color.palette = if blur { Palette::Blur } else { Palette::Sizing };
    }
}
