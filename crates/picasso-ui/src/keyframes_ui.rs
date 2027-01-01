//! Keyframes in the Inspector: a diamond beside each property that can be animated (filled when
//! there is a keyframe at the playhead), arrows to the keyframes before and after, and the
//! property's value written as a keyframe once it is animated.

use egui::{Color32, Context, Sense, Stroke, Ui};
use picasso_core::{ClipId, Command, KeyCurve, KeyParam, Transform};

use crate::app::StudioApp;

const KEY_ON: Color32 = Color32::from_rgb(232, 120, 60);
const KEY_OFF: Color32 = Color32::from_rgb(130, 130, 136);

/// A diamond button, filled or not; returns whether it was clicked.
fn diamond(ui: &mut Ui, filled: bool, lit: bool, hint: &str) -> bool {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), Sense::click());
    let c = rect.center();
    let r = 5.5;
    let points = vec![
        c + egui::vec2(0.0, -r),
        c + egui::vec2(r, 0.0),
        c + egui::vec2(0.0, r),
        c + egui::vec2(-r, 0.0),
    ];
    let color = if lit || response.hovered() {
        KEY_ON
    } else {
        KEY_OFF
    };
    let fill = if filled { color } else { Color32::TRANSPARENT };
    ui.painter().add(egui::Shape::convex_polygon(
        points,
        fill,
        Stroke::new(1.3, color),
    ));
    response.on_hover_text(hint).clicked()
}

/// Draw the actual segment shape and two editable cubic handles. Overshooting curves are shown
/// beyond 0/1 instead of clipped to the inner box. Coordinates are normalized and never change
/// with the inspector or popup's size.
fn curve_editor(ui: &mut Ui, current: KeyCurve) -> Option<KeyCurve> {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(254.0, 126.0), Sense::hover());
    let area = rect.shrink(8.0);
    let mut handles = match current {
        KeyCurve::Bezier(h) => Some(h),
        _ => None,
    };
    let mut lo = 0.0f32;
    let mut hi = 1.0f32;
    for i in 0..=96 {
        let v = current.interpolate(0.0, 1.0, i as f32 / 96.0);
        if v.is_finite() {
            lo = lo.min(v);
            hi = hi.max(v);
        }
    }
    if let Some(h) = handles {
        // A fixed overshoot grid keeps a handle under the pointer throughout an ordinary
        // drag; numeric controls may still choose values outside that usual range.
        lo = lo.min(-1.0).min(h[1]).min(h[3]);
        hi = hi.max(2.0).max(h[1]).max(h[3]);
    }
    let lo = lo.min(0.0);
    let hi = hi.max(1.0);
    let pos = |u: f32, v: f32| {
        egui::pos2(
            area.left() + u * area.width(),
            area.bottom() - (v - lo) / (hi - lo) * area.height(),
        )
    };
    ui.painter()
        .rect_filled(rect, 3.0, Color32::from_rgb(22, 22, 25));
    for v in [0.0, 0.5, 1.0] {
        ui.painter().line_segment(
            [pos(0.0, v), pos(1.0, v)],
            Stroke::new(1.0, Color32::from_gray(60)),
        );
    }
    for u in [0.0, 0.5, 1.0] {
        ui.painter().line_segment(
            [pos(u, lo), pos(u, hi)],
            Stroke::new(1.0, Color32::from_gray(52)),
        );
    }
    let points: Vec<_> = (0..=96)
        .map(|i| {
            let u = i as f32 / 96.0;
            pos(u, current.interpolate(0.0, 1.0, u).clamp(lo, hi))
        })
        .collect();
    ui.painter()
        .add(egui::Shape::line(points, Stroke::new(2.0, KEY_ON)));
    let mut changed = false;
    if let Some(h) = &mut handles {
        for (index, anchor) in [(0, pos(0.0, 0.0)), (2, pos(1.0, 1.0))] {
            let handle = pos(h[index], h[index + 1]);
            ui.painter()
                .line_segment([anchor, handle], Stroke::new(1.1, Color32::from_gray(135)));
            let response = ui.interact(
                egui::Rect::from_center_size(handle, egui::vec2(18.0, 18.0)),
                ui.id().with(("curve_handle", index)),
                Sense::drag(),
            );
            ui.painter().circle_filled(
                handle,
                5.0,
                if response.dragged() {
                    KEY_ON
                } else {
                    Color32::from_gray(210)
                },
            );
            if response.dragged() {
                if let Some(pointer) = response.interact_pointer_pos() {
                    h[index] = ((pointer.x - area.left()) / area.width()).clamp(0.0, 1.0);
                    h[index + 1] = (lo + (area.bottom() - pointer.y) / area.height() * (hi - lo))
                        .clamp(-2.0, 3.0);
                    changed = true;
                }
            }
        }
        ui.horizontal(|ui| {
            ui.label("Handle 1");
            changed |= ui
                .add(
                    egui::DragValue::new(&mut h[0])
                        .range(0.0..=1.0)
                        .speed(0.01)
                        .prefix("X "),
                )
                .changed();
            changed |= ui
                .add(
                    egui::DragValue::new(&mut h[1])
                        .range(-2.0..=3.0)
                        .speed(0.01)
                        .prefix("Y "),
                )
                .changed();
        });
        ui.horizontal(|ui| {
            ui.label("Handle 2");
            changed |= ui
                .add(
                    egui::DragValue::new(&mut h[2])
                        .range(0.0..=1.0)
                        .speed(0.01)
                        .prefix("X "),
                )
                .changed();
            changed |= ui
                .add(
                    egui::DragValue::new(&mut h[3])
                        .range(-2.0..=3.0)
                        .speed(0.01)
                        .prefix("Y "),
                )
                .changed();
        });
        if changed {
            return Some(KeyCurve::Bezier(*h));
        }
    } else if ui.button("Custom Bezier handles").clicked() {
        let h = if current == KeyCurve::Smooth {
            [1.0 / 3.0, 0.0, 2.0 / 3.0, 1.0]
        } else {
            [0.25, 0.25, 0.75, 0.75]
        };
        return Some(KeyCurve::Bezier(h));
    }
    None
}

impl StudioApp {
    /// The playhead as a frame of clip `id`, when it is inside the clip.
    pub(crate) fn clip_frame(&self, id: ClipId) -> Option<u64> {
        let (_, c) = self.project().clip(id)?;
        c.contains(self.playhead).then(|| self.playhead - c.start)
    }

    /// The diamond and arrows of `param` on clip `id`.
    pub(crate) fn key_buttons(&mut self, ui: &mut Ui, id: ClipId, param: KeyParam) {
        let Some((_, clip)) = self.project().clip(id) else {
            return;
        };
        let keys: Vec<u64> = clip
            .keys(param)
            .map(|k| k.iter().map(|k| k.at).collect())
            .unwrap_or_default();
        let (start, value) = (clip.start, match param {
            KeyParam::Generator(parameter)=>self.project().media(clip.media).and_then(|m|match &m.source {
                picasso_core::MediaSource::Generator{colors,settings,..}=>{
                    let (colors,settings)=clip.generator_at(self.playhead,*colors,*settings);
                    Some(parameter.get(&colors,settings))
                },_=>None,
            }).unwrap_or(0.0),
            KeyParam::Title(parameter)=>self.project().media(clip.media).and_then(|m|match &m.source {
                picasso_core::MediaSource::Title(title)=>Some(parameter.get(&clip.title_at(self.playhead,title))),_=>None,
            }).unwrap_or(0.0),
            KeyParam::Effect{index,property}=>clip.effect_at(usize::from(index),self.playhead).map_or(0.0,|e|property.get(e)),
            _=>clip.value_at(param,self.playhead),
        });
        let here = self.clip_frame(id);
        // The curve of the keyframe at the playhead, if there is one.
        let curve_here = here.and_then(|f| {
            clip.keys(param)?
                .iter()
                .find(|k| k.at == f)
                .map(|k| k.curve)
        });
        let on_key = here.is_some_and(|f| keys.contains(&f));
        let animated = !keys.is_empty();
        let before = here.and_then(|f| keys.iter().rev().find(|k| **k < f).copied());
        let after = here.and_then(|f| keys.iter().find(|k| **k > f).copied());
        ui.add_enabled_ui(before.is_some(), |ui| {
            if ui
                .small_button("<")
                .on_hover_text("The keyframe before")
                .clicked()
            {
                if let Some(k) = before {
                    self.go_to(start + k);
                }
            }
        });
        let hint = if on_key {
            "Take the keyframe away"
        } else {
            "Add a keyframe at the playhead"
        };
        if diamond(ui, on_key, animated, hint) {
            match here {
                Some(at) => {
                    self.run(Command::SetKeyframe {
                        clip: id,
                        param,
                        at,
                        value: (!on_key).then_some(value),
                        ease: false,
                    });
                }
                None => self.fail("put the playhead inside the clip to add a keyframe"),
            }
        }
        // On a keyframe: the curve the value takes to the next one.
        if let (Some(current), Some(at)) = (curve_here, here) {
            let name = picasso_core::easing::preset_of(current).map_or("Custom", |p| p.label);
            let mut chosen = None;
            let mut gesture = None;
            ui.menu_button("~", |ui| {
                ui.label(egui::RichText::new("Keyframe curve").strong());
                gesture = curve_editor(ui, current);
                ui.separator();
                for family in picasso_core::easing::FAMILIES {
                    ui.menu_button(family, |ui| {
                        for p in picasso_core::easing::PRESETS
                            .iter()
                            .filter(|p| p.family == family)
                        {
                            if ui.selectable_label(current == p.curve, p.label).clicked() {
                                chosen = Some(p.curve);
                                ui.close();
                            }
                        }
                    });
                }
            })
            .response
            .on_hover_text(format!("Curve to the next keyframe: {name}"));
            if let Some(curve) = gesture {
                self.run_gesture(
                    &ui.ctx().clone(),
                    Command::SetKeyCurve {
                        clip: id,
                        param,
                        at,
                        curve,
                    },
                );
            } else if let Some(curve) = chosen {
                self.run(Command::SetKeyCurve {
                    clip: id,
                    param,
                    at,
                    curve,
                });
            }
        }
        ui.add_enabled_ui(after.is_some(), |ui| {
            if ui
                .small_button(">")
                .on_hover_text("The keyframe after")
                .clicked()
            {
                if let Some(k) = after {
                    self.go_to(start + k);
                }
            }
        });
    }

    /// Writes a changed value of `param`: a keyframe at the playhead when the property is
    /// animated (a drag is one undo step), else the clip's own value. Returns whether it was
    /// written as a keyframe.
    pub(crate) fn set_animated(
        &mut self,
        ctx: &Context,
        id: ClipId,
        param: KeyParam,
        value: f32,
    ) -> bool {
        let animated = self
            .project()
            .clip(id)
            .is_some_and(|(_, c)| c.keys(param).is_some());
        if !animated {
            return false;
        }
        match self.clip_frame(id) {
            Some(at) => self.run_gesture(
                ctx,
                Command::SetKeyframe {
                    clip: id,
                    param,
                    at,
                    value: Some(value),
                    ease: false,
                },
            ),
            None => self.fail("put the playhead inside the clip to change an animated value"),
        }
        true
    }

    /// The transform shown in the Inspector: the clip's, with its animation at the playhead.
    pub(crate) fn shown_transform(&self, id: ClipId) -> (f32, Transform) {
        self.project()
            .clip(id)
            .map_or((1.0, Transform::default()), |(_, c)| {
                c.animated(self.playhead.clamp(c.start, c.end().saturating_sub(1)))
            })
    }
}

#[cfg(test)]
mod curve_tests {
    use super::*;

    #[test]
    fn native_effect_diamond_and_parameter_edit_create_keys_not_base_changes(){
        use picasso_core::{EffectKind as K,EffectProperty as P,Effect,Outcome,MediaSource};
        let ctx=Context::default();
        let mut app=StudioApp::new(&ctx);
        let Outcome::Media(media)=app.run(Command::AddMedia{name:"Solid".into(),source:MediaSource::Solid{rgb:[90,80,70]},length:None,default_duration:24}).unwrap()else{panic!()};
        let track=app.project().tracks[0].id;
        let Outcome::Clip(clip)=app.run(Command::AddClip{track,media,start:0,duration:None,with_sound:false}).unwrap()else{panic!()};
        let mut effect=Effect::new(K::ColorTemperature);
        effect.amount=37.0;effect.params[0]=23.0;
        app.run(Command::SetEffects{clip,effects:vec![effect]});
        let param=KeyParam::Effect{index:0,property:P::Param(0)};
        let draw=|app:&mut StudioApp,events|{
            let input=egui::RawInput{screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(640.0,480.0))),events,..Default::default()};
            let mut out=ctx.run_ui(input,|ui|{ui.horizontal(|ui|app.key_buttons(ui,clip,param));});
            fn find(s:&egui::Shape)->Option<egui::Pos2>{match s{
                egui::Shape::Path(p) if p.points.len()==4=>{let top=p.points[0];let bottom=p.points[2];((bottom.y-top.y-11.0).abs()<0.1).then(||top+(bottom-top)/2.0)},
                egui::Shape::Vec(s)=>s.iter().find_map(find),_=>None,
            }}
            let at=out.shapes.iter().find_map(|s|find(&s.shape));out.textures_delta.clear();at
        };
        let at=draw(&mut app,vec![]).expect("effect keyframe diamond");
        let button=|pressed|egui::Event::PointerButton{pos:at,button:egui::PointerButton::Primary,pressed,modifiers:Default::default()};
        draw(&mut app,vec![egui::Event::PointerMoved(at),button(true)]);
        draw(&mut app,vec![button(false)]);
        assert_eq!(app.project().clip(clip).unwrap().1.keys(param).unwrap()[0].value,23.0);
        app.go_to(12);
        let before=app.project().clip(clip).unwrap().1.effect_at(0,12).unwrap();
        let mut after=before;after.params[0]=75.0;
        app.commit_animated_effect(&ctx,clip,0,before,after);
        let c=app.project().clip(clip).unwrap().1;
        assert_eq!(c.effects[0].params[0],23.0);
        assert_eq!(c.keys(param).unwrap()[1].value,75.0);
        assert!(app.session.undo());
        assert_eq!(app.project().clip(clip).unwrap().1.keys(param).unwrap().len(),1);
    }

    #[test]
    fn generator_diamond_keys_the_actual_media_value_and_undo_restores_it() {
        let ctx=Context::default();
        let mut app=StudioApp::new(&ctx);
        let pattern=picasso_core::GeneratorKind::Grid;
        let picasso_core::Outcome::Media(media)=app.run(Command::AddMedia{name:"Grid".into(),source:picasso_core::MediaSource::Generator{pattern,colors:pattern.default_colors(),settings:picasso_core::GeneratorSettings{scale:193,..Default::default()}},length:None,default_duration:24}).unwrap()else{panic!()};
        let track=app.project().tracks[0].id;
        let picasso_core::Outcome::Clip(clip)=app.run(Command::AddClip{track,media,start:0,duration:None,with_sound:false}).unwrap()else{panic!()};
        let param=KeyParam::Generator(picasso_core::GeneratorParam::Scale);
        let draw=|app:&mut StudioApp,events| {
            let input=egui::RawInput{screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(640.0,480.0))),events,..Default::default()};
            let mut out=ctx.run_ui(input,|ui|{ui.horizontal(|ui|app.key_buttons(ui,clip,param));});
            fn find(s:&egui::Shape)->Option<egui::Pos2>{
                match s {
                    egui::Shape::Path(p) if p.points.len()==4 => {
                        let top=p.points[0];let bottom=p.points[2];
                        ((bottom.y-top.y-11.0).abs()<0.1).then(||top+(bottom-top)/2.0)
                    }
                    egui::Shape::Vec(s)=>s.iter().find_map(find),
                    _=>None,
                }
            }
            let at=out.shapes.iter().find_map(|s|find(&s.shape));
            out.textures_delta.clear();
            at
        };
        let at=draw(&mut app,vec![]).expect("keyframe diamond");
        let button=|pressed|egui::Event::PointerButton{pos:at,button:egui::PointerButton::Primary,pressed,modifiers:Default::default()};
        draw(&mut app,vec![egui::Event::PointerMoved(at),button(true)]);
        draw(&mut app,vec![button(false)]);
        assert_eq!(app.project().clip(clip).unwrap().1.keys(param).unwrap()[0].value,193.0);
        app.go_to(12);
        assert!(app.set_animated(&ctx,clip,param,250.0));
        assert_eq!(app.project().clip(clip).unwrap().1.keys(param).unwrap()[1].value,250.0);
        assert!(app.session.undo());
        assert_eq!(app.project().clip(clip).unwrap().1.keys(param).unwrap().len(),1);
    }

    #[test]
    fn title_diamond_keys_the_actual_media_value_and_undo_restores_it() {
        let ctx=Context::default();
        let mut app=StudioApp::new(&ctx);
        let picasso_core::Outcome::Media(media)=app.run(Command::AddMedia{name:"Text".into(),source:picasso_core::MediaSource::Title(picasso_core::TitleText{size:193,..Default::default()}),length:None,default_duration:24}).unwrap()else{panic!()};
        let track=app.project().tracks[0].id;
        let picasso_core::Outcome::Clip(clip)=app.run(Command::AddClip{track,media,start:0,duration:None,with_sound:false}).unwrap()else{panic!()};
        let param=KeyParam::Title(picasso_core::TitleParam::Size);
        let draw=|app:&mut StudioApp,events| {
            let input=egui::RawInput{screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(640.0,480.0))),events,..Default::default()};
            let mut out=ctx.run_ui(input,|ui|{ui.horizontal(|ui|app.key_buttons(ui,clip,param));});
            fn find(s:&egui::Shape)->Option<egui::Pos2>{
                match s {
                    egui::Shape::Path(p) if p.points.len()==4 => {
                        let top=p.points[0];let bottom=p.points[2];
                        ((bottom.y-top.y-11.0).abs()<0.1).then(||top+(bottom-top)/2.0)
                    }
                    egui::Shape::Vec(s)=>s.iter().find_map(find),
                    _=>None,
                }
            }
            let at=out.shapes.iter().find_map(|s|find(&s.shape));
            out.textures_delta.clear();
            at
        };
        let at=draw(&mut app,vec![]).expect("keyframe diamond");
        let button=|pressed|egui::Event::PointerButton{pos:at,button:egui::PointerButton::Primary,pressed,modifiers:Default::default()};
        draw(&mut app,vec![egui::Event::PointerMoved(at),button(true)]);
        draw(&mut app,vec![button(false)]);
        assert_eq!(app.project().clip(clip).unwrap().1.keys(param).unwrap()[0].value,193.0);
        app.go_to(12);
        assert!(app.set_animated(&ctx,clip,param,250.0));
        assert_eq!(app.project().clip(clip).unwrap().1.keys(param).unwrap()[1].value,250.0);
        assert!(app.session.undo());
        assert_eq!(app.project().clip(clip).unwrap().1.keys(param).unwrap().len(),1);
    }

    #[test]
    fn graph_drag_changes_real_bezier_control_point() {
        let ctx = Context::default();
        let mut curve = KeyCurve::Bezier([0.25, 0.2, 0.75, 0.8]);
        let input = |events| egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(640.0, 480.0),
            )),
            events,
            ..Default::default()
        };
        let mut draw = |events| {
            let mut out = ctx.run_ui(input(events), |ui| {
                if let Some(changed) = curve_editor(ui, curve) {
                    curve = changed;
                }
            });
            let mut handles = Vec::new();
            fn collect(shape: &egui::Shape, handles: &mut Vec<egui::Pos2>) {
                match shape {
                    egui::Shape::Circle(c) if c.radius == 5.0 => handles.push(c.center),
                    egui::Shape::Vec(shapes) => {
                        for shape in shapes {
                            collect(shape, handles)
                        }
                    }
                    _ => {}
                }
            }
            for shape in &out.shapes {
                collect(&shape.shape, &mut handles);
            }
            out.textures_delta.clear();
            handles
        };
        let points = draw(Vec::new());
        let first = points
            .into_iter()
            .min_by(|a, b| a.x.total_cmp(&b.x))
            .expect("rendered handle");
        let target = first + egui::vec2(28.0, -11.0);
        draw(vec![egui::Event::PointerMoved(first)]);
        draw(vec![egui::Event::PointerButton {
            pos: first,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Default::default(),
        }]);
        draw(vec![egui::Event::PointerMoved(target)]);
        draw(vec![egui::Event::PointerButton {
            pos: target,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Default::default(),
        }]);
        drop(draw);
        let KeyCurve::Bezier(handles) = curve else {
            panic!("bezier")
        };
        assert!(handles[0] > 0.3, "{handles:?}");
        assert!(handles[1] > 0.3, "{handles:?}");
        assert_eq!([handles[2], handles[3]], [0.75, 0.8]);
    }
}
