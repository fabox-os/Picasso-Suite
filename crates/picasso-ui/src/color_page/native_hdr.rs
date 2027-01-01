//! Explicit clip-local native HDR mastering controls. The normal viewer is SDR; do not
//! imply that its image or scopes are the native HDR export result.
use crate::app::StudioApp;
use egui::{vec2, Align2, Context, RichText, Slider};
use picasso_core::{ClipId, Command, HdrGrade, MediaSource, TrackKind};

#[cfg(not(target_arch="wasm32"))]
use picasso_decode::hdr_native::{HdrSignal,NativeHdrPreview};
#[cfg(not(target_arch="wasm32"))]
#[derive(Clone,Copy,PartialEq,Eq)]
struct ReferenceKey{signal:HdrSignal,grade:HdrGrade,master:i16,time_us:i64}
#[cfg(not(target_arch="wasm32"))]
enum ReferenceState {
    Empty,
    Running(ReferenceKey,std::sync::mpsc::Receiver<Result<NativeHdrPreview,String>>),
    Image(ReferenceKey,egui::TextureHandle,[u32;2],i64),
    Failed(String),
}
#[cfg(not(target_arch="wasm32"))]
impl NativeHdrPanel {
    fn poll_reference(&mut self,ctx:&Context) {
        let completed=if let ReferenceState::Running(key,rx)=&self.reference {
            match rx.try_recv() {
                Ok(result)=>Some((*key,result)),
                Err(std::sync::mpsc::TryRecvError::Disconnected)=>Some((*key,Err("Preview worker stopped".into()))),
                Err(std::sync::mpsc::TryRecvError::Empty)=>{ctx.request_repaint_after(std::time::Duration::from_millis(100));None}
            }
        } else {None};
        if let Some((key,result))=completed {
            self.reference=match result {
                Ok(result)=>{
                    let frame=result.frame;
                    if frame.width==0||frame.height==0||frame.width>1280||frame.height>720||frame.rgba.len()!=frame.width as usize*frame.height as usize*4 {
                        ReferenceState::Failed("Invalid decoded reference frame".into())
                    } else {
                        let image=egui::ColorImage::from_rgba_unmultiplied([frame.width as usize,frame.height as usize],&frame.rgba);
                        ReferenceState::Image(key,ctx.load_texture(format!("native_hdr_ref_{}",self.clip.0),image,egui::TextureOptions::LINEAR),[result.source_size.0,result.source_size.1],frame.pts_us)
                    }
                }
                Err(e)=>ReferenceState::Failed(e)
            };
        }
    }
    fn reference_request(&mut self,ui:&mut egui::Ui,ctx:&Context,path:&str,time_us:i64,master:i16) {
        self.poll_reference(ctx);
        let tr=crate::i18n::tr_ui;
        let running=matches!(self.reference,ReferenceState::Running(..));
        let mut request=false;
        ui.horizontal(|ui|{
            ui.selectable_value(&mut self.signal,HdrSignal::Pq,"PQ");
            ui.selectable_value(&mut self.signal,HdrSignal::Hlg,"HLG");
            request=ui.add_enabled(!running,egui::Button::new(tr("Render SDR reference"))).clicked();
            if running{ui.spinner();}
        });
        ui.weak(format!("Master {:.2} EV",f32::from(master)/100.));
        let key=ReferenceKey{signal:self.signal,grade:self.staged,master,time_us};
        if request {
            let (tx,rx)=std::sync::mpsc::channel();let path=std::path::PathBuf::from(path);let context=ctx.clone();
            std::thread::spawn(move||{
                let result=picasso_decode::hdr_native::preview_native_hdr(&path,key.time_us,key.signal,key.grade,key.master).map_err(|e|e.to_string());
                let _=tx.send(result);context.request_repaint();
            });
            self.reference=ReferenceState::Running(key,rx);
        }
    }
    fn reference_display(&self,ui:&mut egui::Ui,time_us:i64,master:i16){
        let tr=crate::i18n::tr_ui;
        let key=ReferenceKey{signal:self.signal,grade:self.staged,master,time_us};
        ui.separator();
        ui.strong(tr("Tone-mapped SDR reference"));
        ui.weak(tr("Actual high-depth source and staged grade, tone-mapped for this reference only. Not an HDR monitor."));
        match &self.reference {
            ReferenceState::Empty=>{},
            ReferenceState::Running(..)=>{ui.spinner();},
            ReferenceState::Failed(error)=>{ui.colored_label(egui::Color32::LIGHT_RED,error);},
            ReferenceState::Image(rendered,texture,source_size,pts)=>{
                if *rendered!=key {ui.colored_label(crate::theme::ACCENT,tr("Reference is outdated; render again."));}
                let size=texture.size_vec2();let factor=(ui.available_width()/size.x).min(200./size.y).min(1.0);
                ui.image((texture.id(),size*factor));
                ui.weak(format!("BT.2020 {:?} · {} × {} · {:.3} s",rendered.signal,source_size[0],source_size[1],*pts as f64/1_000_000.0));
            }
        }
    }
}

pub(super) struct NativeHdrPanel {
    clip: ClipId,
    media:picasso_core::MediaId,
    epoch: u64,
    baseline: HdrGrade,
    staged: HdrGrade,
    #[cfg(not(target_arch="wasm32"))]
    signal:HdrSignal,
    #[cfg(not(target_arch="wasm32"))]
    reference:ReferenceState,
}

impl StudioApp {
    pub(crate) fn native_hdr_target(&self) -> Option<ClipId> {
        if cfg!(target_arch = "wasm32") { return None; }
        let id=self.target_clip()?;
        let (track,clip)=self.project().clip(id)?;
        if track.kind==TrackKind::Video && self.project().media(clip.media)
            .is_some_and(|media|matches!(media.source,MediaSource::Video{..})) { Some(id) } else { None }
    }

    pub(crate) fn open_native_hdr_grade(&mut self) {
        let Some(id)=self.native_hdr_target() else {
            self.fail("Select original HDR video footage in the timeline (desktop only)");
            return;
        };
        let Some((_,clip))=self.project().clip(id) else {return;};
        let grade=clip.hdr_grade;
        self.color.native_hdr_panel=Some(NativeHdrPanel{clip:id,media:clip.media,epoch:self.epoch,baseline:grade,staged:grade,
            #[cfg(not(target_arch="wasm32"))]
            signal:if self.deliver.options.hdr_output==picasso_export::HdrOutput::Hlg{HdrSignal::Hlg}else{HdrSignal::Pq},
            #[cfg(not(target_arch="wasm32"))]
            reference:ReferenceState::Empty});
    }

    pub(crate) fn native_hdr_grade_window(&mut self,ctx:&Context) {
        let Some(mut state)=self.color.native_hdr_panel.take() else {return;};
        if state.epoch!=self.epoch {return;}
        let Some((track,clip))=self.project().clip(state.clip) else {return;};
        if clip.media!=state.media{return;}
        let name=clip.name.clone(); let current=clip.hdr_grade; let locked=track.locked||clip.locked;
        #[cfg(not(target_arch="wasm32"))]
        let reference_source=self.project().media(clip.media).and_then(|m|if let MediaSource::Video{path}=&m.source{Some(path.clone())}else{None});
        #[cfg(not(target_arch="wasm32"))]
        let reference_time={let at=self.playhead.clamp(clip.start,clip.end().saturating_sub(1));let fps=self.project().fps;
            i64::try_from(u128::from(clip.source_frame_at(at))*1_000_000*u128::from(fps.den)/u128::from(fps.num.max(1))).unwrap_or(i64::MAX)};
        #[cfg(not(target_arch="wasm32"))]
        let reference_master=self.deliver.options.hdr_exposure;
        let stale=current!=state.baseline;
        let mut open=true; let mut apply=false;
        let tr=crate::i18n::tr_ui;
        egui::Window::new(tr("Native HDR clip grade"))
            .id(egui::Id::new("native_hdr_grade_window"))
            .anchor(Align2::CENTER_CENTER,[0.,-16.])
            .open(&mut open).collapsible(false).resizable(true)
            .default_width(430.).max_width((ctx.content_rect().width()-36.).clamp(280.,530.))
            .default_height(510.0_f32.min((ctx.content_rect().height()-56.).max(240.)))
            .max_height((ctx.content_rect().height()-56.).clamp(240.,650.)).vscroll(true)
            .show(ctx,|ui| {
                ui.horizontal(|ui|{ui.strong(tr("Original HDR video"));ui.label(RichText::new("BT.2020 · PQ / HLG").small().weak());});
                ui.add(egui::Label::new(&name).truncate()).on_hover_text(&name);
                ui.separator();
                ui.label(tr("Native 10-bit HDR export only. Source tags are checked at Deliver; the normal viewer and scopes remain SDR."));
                ui.add_space(6.);
                if stale {
                    ui.colored_label(crate::theme::ACCENT,tr("Grade changed outside this panel."));
                    if ui.button(tr("Reload clip values")).clicked(){state.baseline=current;state.staged=current;}
                }
                if locked {ui.weak(tr("The clip or track is locked."));}
                ui.add_enabled_ui(!locked&&!stale,|ui| {
                    ui.horizontal(|ui| {
                        if ui.button(tr("Reset to neutral")).clicked(){state.staged=HdrGrade::default();}
                        apply=ui.add_enabled(state.staged!=current,egui::Button::new(tr("Apply HDR grade")).min_size(vec2(132.,30.))).clicked();
                    });
                });
                #[cfg(not(target_arch="wasm32"))]
                if let Some(path)=reference_source.as_deref(){state.reference_request(ui,ctx,path,reference_time,reference_master);}
                ui.add_enabled_ui(!locked&&!stale,|ui| {
                    ui.separator();
                    ui.strong(tr("Linear-light exposure"));
                    let mut exposure=f32::from(state.staged.exposure)/100.;
                    if ui.add(Slider::new(&mut exposure,-4.0..=4.0).fixed_decimals(2).suffix(" EV")).changed(){state.staged.exposure=(exposure*100.).round() as i16;}
                    ui.separator();
                    ui.strong(tr("RGB balance"));
                    for (i,(label,color)) in [("R",egui::Color32::from_rgb(220,108,108)),("G",egui::Color32::from_rgb(114,191,139)),("B",egui::Color32::from_rgb(110,153,227))].into_iter().enumerate(){
                        ui.horizontal(|ui|{ui.label(RichText::new(label).color(color).strong()); let mut value=f32::from(state.staged.balance[i])/100.;
                            if ui.add(Slider::new(&mut value,-2.0..=2.0).fixed_decimals(2).suffix(" EV")).changed(){state.staged.balance[i]=(value*100.).round() as i16;}
                        });
                    }
                    ui.separator();
                    ui.strong(tr("Saturation"));
                    ui.add(Slider::new(&mut state.staged.saturation,0..=200).suffix(" %"));
                    ui.add_space(7.);
                });
                ui.weak(tr("Apply creates one Undo step. In Deliver choose native PQ or HLG, matching your source."));
                #[cfg(not(target_arch="wasm32"))]
                state.reference_display(ui,reference_time,reference_master);
            });
        if apply && !stale && !locked && self.run(Command::SetHdrGrade{clip:state.clip,grade:state.staged}).is_some() {
            state.baseline=state.staged;
            self.info("Native HDR grade applied; the ordinary viewer remains SDR.");
        }
        if open {self.color.native_hdr_panel=Some(state);}
    }
}

#[cfg(test)]
#[test]
fn native_hdr_panel_real_apply_click_preserves_one_undo() {
    use egui::{Event,Pos2,RawInput,Rect,Shape};
    use picasso_core::{Outcome,TrackKind};
    let ctx=Context::default(); let mut app=StudioApp::new(&ctx);
    // This fixture tests the UI transaction; actual tagged HDR decoding/export is tested
    // separately with independent high-depth video samples, not this placeholder path.
    let Some(Outcome::Media(media))=app.run(Command::AddMedia{name:"HDR UI fixture".into(),source:MediaSource::Video{path:"hdr-ui-fixture.mov".into()},length:Some(12),default_duration:12}) else {panic!("fixture media")};
    let Some(Outcome::Track(track))=app.run(Command::AddTrack{kind:TrackKind::Video}) else {panic!("fixture track")};
    let Some(Outcome::Clip(clip))=app.run(Command::AddClip{track,media,start:0,duration:Some(12),with_sound:false}) else {panic!("fixture clip")};
    app.select_only(clip); app.open_native_hdr_grade();
    app.color.native_hdr_panel.as_mut().unwrap().staged.exposure=125;
    app.color.native_hdr_panel.as_mut().unwrap().staged.saturation=80;
    let before=app.session.revision();
    let screen=Rect::from_min_size(Pos2::ZERO,vec2(1280.,720.));
    fn pos(shape:&Shape,label:&str)->Option<Pos2>{match shape{Shape::Text(t) if t.galley.job.text==label=>Some(t.pos+t.galley.size()/2.0),Shape::Vec(v)=>v.iter().find_map(|s|pos(s,label)),_=>None}}
    let label=crate::i18n::tr_ui("Apply HDR grade");let mut point=None;
    for frame in 0..15{
        let events=if let Some(p)=point{match frame{7=>vec![Event::PointerMoved(p)],8|9=>vec![Event::PointerButton{pos:p,button:egui::PointerButton::Primary,pressed:frame==8,modifiers:egui::Modifiers::NONE}],_=>vec![]}}else{vec![]};
        let mut out=ctx.run_ui(RawInput{screen_rect:Some(screen),time:Some(frame as f64/60.),events,..Default::default()},|ui|app.native_hdr_grade_window(ui.ctx()));
        if frame<7{point=out.shapes.iter().find_map(|s|pos(&s.shape,label).filter(|p|s.clip_rect.contains(*p)));}
        if frame==6 && point.is_none(){eprintln!("HDR apply not visible in test; window {:?}, button drawn {:?}",ctx.memory(|m|m.area_rect(egui::Id::new("native_hdr_grade_window"))),out.shapes.iter().find_map(|s|pos(&s.shape,label)));}
        out.textures_delta.clear();
    }
    assert!(point.is_some()); assert_eq!(app.session.revision(),before+1);
    assert_eq!(app.project().clip(clip).unwrap().1.hdr_grade.exposure,125);
    assert_eq!(app.project().clip(clip).unwrap().1.hdr_grade.saturation,80);
    assert!(app.session.undo());assert_eq!(app.project().clip(clip).unwrap().1.hdr_grade,HdrGrade::default());
}

#[cfg(all(test,not(target_arch="wasm32")))]
#[test]
#[ignore="requires installed FFmpeg to construct a real high-depth PQ source"]
fn native_hdr_reference_button_decodes_real_tagged_source() {
    use egui::{Event,Pos2,RawInput,Rect,Shape};
    use picasso_core::Outcome;
    use std::{io::Write,process::{Command as Process,Stdio}};
    let root=std::env::temp_dir().join(format!("picasso-native-hdr-ui-reference-{}",std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let source=root.join("reference.mkv");
    let mut raw=Vec::new();for frame in 0..2u16 {for y in 0..32 {for x in 0..64 {raw.extend((480+frame*10+x as u16+(y%3) as u16).to_le_bytes());}}for plane in 0..2 {for _y in 0..32 {for x in 0..64 {let c=if x>=32{if plane==0{600u16}else{430u16}}else{512u16};raw.extend(c.to_le_bytes());}}}}
    let mut child=Process::new("ffmpeg").args(["-v","error","-f","rawvideo","-pix_fmt","yuv444p10le","-s","64x32","-r","24","-i","pipe:0","-frames:v","2","-vf","setparams=color_trc=smpte2084:color_primaries=bt2020:colorspace=bt2020nc:range=limited","-c:v","ffv1","-color_trc","smpte2084","-color_primaries","bt2020","-colorspace","bt2020nc","-color_range","tv"]).arg(&source).stdin(Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(&raw).unwrap(); assert!(child.wait().unwrap().success());
    let source_bytes=std::fs::read(&source).unwrap();
    let ctx=Context::default();let mut app=StudioApp::new(&ctx);
    let Some(Outcome::Media(media))=app.run(Command::AddMedia{name:"Native PQ fixture".into(),source:MediaSource::Video{path:source.to_string_lossy().into_owned()},length:Some(2),default_duration:2})else{panic!("fixture")};
    let Some(Outcome::Track(track))=app.run(Command::AddTrack{kind:TrackKind::Video})else{panic!("fixture track")};
    let Some(Outcome::Clip(clip))=app.run(Command::AddClip{track,media,start:0,duration:Some(2),with_sound:false})else{panic!("fixture clip")};
    app.select_only(clip);app.open_native_hdr_grade();app.color.native_hdr_panel.as_mut().unwrap().staged.exposure=125;
    let screen=Rect::from_min_size(Pos2::ZERO,vec2(1280.,720.));
    let label=crate::i18n::tr_ui("Render SDR reference");
    fn pos(shape:&Shape,label:&str)->Option<Pos2>{match shape{Shape::Text(t) if t.galley.job.text==label=>Some(t.pos+t.galley.size()/2.0),Shape::Vec(v)=>v.iter().find_map(|s|pos(s,label)),_=>None}}
    let mut point=None;let mut clock=0.0;
    for _ in 0..25 {
        let events=if point.is_none() && clock>0.06 {let middle=ctx.memory(|m|m.area_rect(egui::Id::new("native_hdr_grade_window"))).map_or(screen.center(),|r|r.center());vec![Event::PointerMoved(middle),Event::MouseWheel{unit:egui::MouseWheelUnit::Point,delta:vec2(0.,-180.),phase:egui::TouchPhase::Move,modifiers:egui::Modifiers::NONE}]}else{vec![]};
        let mut out=ctx.run_ui(RawInput{screen_rect:Some(screen),time:Some(clock),events,..Default::default()},|ui|app.native_hdr_grade_window(ui.ctx()));clock+=1./60.;
        point=out.shapes.iter().find_map(|s|pos(&s.shape,label).filter(|p|s.clip_rect.contains(*p)));out.textures_delta.clear();if point.is_some(){break;}
    }
    let p=point.unwrap();
    for events in [vec![Event::PointerMoved(p)],vec![Event::PointerButton{pos:p,button:egui::PointerButton::Primary,pressed:true,modifiers:egui::Modifiers::NONE}],vec![Event::PointerButton{pos:p,button:egui::PointerButton::Primary,pressed:false,modifiers:egui::Modifiers::NONE}]]{
        let mut out=ctx.run_ui(RawInput{screen_rect:Some(screen),time:Some(clock),events,..Default::default()},|ui|app.native_hdr_grade_window(ui.ctx()));clock+=1./60.;out.textures_delta.clear();
    }
    let started=std::time::Instant::now();let mut verified=false;
    while started.elapsed()<std::time::Duration::from_secs(12){
        let mut out=ctx.run_ui(RawInput{screen_rect:Some(screen),time:Some(clock),..Default::default()},|ui|app.native_hdr_grade_window(ui.ctx()));clock+=1./60.;out.textures_delta.clear();
        match &app.color.native_hdr_panel.as_ref().unwrap().reference {
            ReferenceState::Image(key,texture,source_size,pts)=>{assert_eq!(key.grade.exposure,125);assert_eq!(*source_size,[64,32]);assert_eq!(texture.size(),[64,32]);assert_eq!(*pts,0);verified=true;break;}
            ReferenceState::Failed(e)=>panic!("real HDR preview failed: {e}"),_=>{}
        }
        std::thread::sleep(std::time::Duration::from_millis(12));
    }
    assert!(verified,"reference button must produce the actual decoded texture; final state {}",match &app.color.native_hdr_panel.as_ref().unwrap().reference{ReferenceState::Empty=>"empty",ReferenceState::Running(..)=>"running",ReferenceState::Image(..)=>"image",ReferenceState::Failed(_)=>"failed"});
    assert_eq!(app.project().clip(clip).unwrap().1.hdr_grade,HdrGrade::default(),"preview cannot mutate the native project");
    assert_eq!(std::fs::read(&source).unwrap(),source_bytes);std::fs::remove_dir_all(root).unwrap();
}
