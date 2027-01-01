//! Actual spectrum/waveform overlays from a bounded stereo sample window. No synthetic data.
use crate::AUDIO_VISUALIZER_SAMPLES;
use picasso_color::EffectKind;
const RATE:f32=48_000.0;
const BARS:usize=32;
const INK:[f32;3]=[0.3,0.83,0.94];

fn pixel(data:&mut[u8],w:usize,h:usize,x:usize,y:usize,alpha:f32){
    if x>=w || y>=h {return;}
    let i=(y*w+x)*4;
    let under=data[i+3] as f32/255.0;
    let a=alpha.clamp(0.0,1.0);
    let out=a+under*(1.0-a);
    if out<=0.0{return;}
    for c in 0..3 {
        data[i+c]=((INK[c]*255.0*a+data[i+c] as f32*under*(1.0-a))/out).round() as u8;
    }
    data[i+3]=(out*255.0).round() as u8;
}

/// Bounded radix-2 FFT, separately for both channels; averaging spectral power preserves
/// stereo anti-phase signals rather than accidentally cancelling them in a mono sum.
fn magnitude(samples:&[f32],channel:usize)->Vec<f32>{
    let n=AUDIO_VISUALIZER_SAMPLES;
    let mut a=vec![[0.0f32;2];n];
    let bits=n.trailing_zeros();
    for i in 0..n {
        let j=i.reverse_bits()>>(usize::BITS-bits);
        let win=0.5-0.5*(std::f32::consts::TAU*i as f32/(n-1)as f32).cos();
        a[j][0]=samples[i*2+channel].clamp(-4.0,4.0)*win;
    }
    let mut size=2;
    while size<=n {
        let half=size/2;
        for j in 0..half {
            let (sin,cos)=(-std::f32::consts::TAU*j as f32/size as f32).sin_cos();
            for i in (j..n).step_by(size) {
                let b=a[i+half];
                let r=b[0]*cos-b[1]*sin;let im=b[0]*sin+b[1]*cos;
                let x=a[i];a[i]=[x[0]+r,x[1]+im];a[i+half]=[x[0]-r,x[1]-im];
            }
        }
        size*=2;
    }
    a.into_iter().take(n/2).map(|p|p[0].hypot(p[1])*4.0/n as f32).collect()
}

fn spectrum(samples:&[f32])->[f32;BARS]{
    let l=magnitude(samples,0);let r=magnitude(samples,1);
    let frequency=|i:usize|45.0*(16_000.0f32/45.0).powf(i as f32/BARS as f32);
    std::array::from_fn(|i|{
        let lo=(frequency(i)*AUDIO_VISUALIZER_SAMPLES as f32/RATE).floor().max(1.0)as usize;
        let hi=((frequency(i+1)*AUDIO_VISUALIZER_SAMPLES as f32/RATE).ceil()as usize).max(lo+1).min(l.len());
        let peak=(lo..hi).map(|k|((l[k]*l[k]+r[k]*r[k])*0.5).sqrt()).fold(0.0f32,f32::max);
        if peak<=1e-6{0.0}else{((20.0*peak.log10()+60.0)/60.0).clamp(0.0,1.0)}
    })
}

pub(crate) fn draw(kind:EffectKind,amount:f32,samples:&[f32],data:&mut[u8],w:usize,h:usize)->bool{
    if samples.len()!=AUDIO_VISUALIZER_SAMPLES*2 || samples.iter().any(|v|!v.is_finite())
        || data.len()!=w.saturating_mul(h).saturating_mul(4) || w==0 || h==0 {return false;}
    let left=w/16;let right=w.saturating_sub(left);let bottom=h.saturating_sub(h/12+1);
    let size=(h*3/10).max(1);let top=bottom.saturating_sub(size);
    match kind {
        EffectKind::AudioSpectrumBars=>{
            for (i,level) in spectrum(samples).into_iter().enumerate(){
                if level<=0.0 {continue;}
                let start=left+(right-left)*i/BARS;
                let end=left+(right-left)*(i+1)/BARS;
                let y=bottom.saturating_sub((level*size as f32).round()as usize).max(top);
                for py in y..=bottom{for px in start..end.saturating_sub(usize::from(end-start>2)){pixel(data,w,h,px,py,amount);}}
            }
        }
        EffectKind::AudioWaveformLine=>{
            // Draw the two real channels as separate traces, not a phase-cancelling mono sum.
            let lane=(size/2).max(1);
            for channel in 0..2 {
                let center=top+lane/2+channel*lane;
                let mut last=center;
                let cols=(right-left).max(1);
                for x in left..right {
                    let i=(x-left)*(AUDIO_VISUALIZER_SAMPLES-1)/cols;
                    let v=samples[i*2+channel].clamp(-1.0,1.0);
                    let y=(center as f32-v*(lane as f32*0.43)).round().clamp(top as f32,bottom as f32)as usize;
                    for py in y.min(last)..=y.max(last){pixel(data,w,h,x,py,amount*(if channel==0{1.0}else{0.65}));}
                    last=y;
                }
            }
        }
        _=>return false,
    }
    true
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn spectrum_tracks_frequency_and_keeps_stereo_antiphase(){
        let tone=|freq:f32|(0..AUDIO_VISUALIZER_SAMPLES).flat_map(|i|{let v=(std::f32::consts::TAU*freq*i as f32/RATE).sin();[v,-v]}).collect::<Vec<_>>();
        let peak=|p:[f32;BARS]|p.iter().enumerate().max_by(|a,b|a.1.total_cmp(b.1)).unwrap().0;
        assert!(peak(spectrum(&tone(400.0)))<peak(spectrum(&tone(5000.0))));
        assert_eq!(spectrum(&vec![0.0;AUDIO_VISUALIZER_SAMPLES*2]),[0.0;BARS]);
        let mut pixels=vec![0;128*72*4];
        assert!(draw(EffectKind::AudioSpectrumBars,1.0,&tone(400.0),&mut pixels,128,72));
        assert!(pixels.iter().any(|&v|v>0));
        let before=pixels.clone();
        assert!(draw(EffectKind::AudioWaveformLine,1.0,&tone(400.0),&mut pixels,128,72));
        assert_ne!(pixels,before);
    }
}
