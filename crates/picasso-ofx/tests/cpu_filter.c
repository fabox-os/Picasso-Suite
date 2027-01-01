/* Original OFX reference filter. No commercial plugin or media assets. */
#include "ofxImageEffect.h"
#include "ofxMultiThread.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <math.h>
#include <stdint.h>

static OfxHost *host;
static const OfxPropertySuiteV1 *prop;
static const OfxImageEffectSuiteV1 *image;
static const OfxParameterSuiteV1 *params;
static const OfxMultiThreadSuiteV1 *threads;
static int global_host_set;
static const char *mode(void) { const char *m = getenv("PICASSO_OFX_CPU_MODE"); return m ? m : "normal"; }
#define MODE(s) (!strcmp(mode(), s))
static int general_only(void) {
#if defined(REFERENCE_GENERAL_ONLY) || defined(REFERENCE_AUXILIARY_REQUIRED) || defined(REFERENCE_AUXILIARY_OPTIONAL)
    return 1;
#else
    return MODE("general") || MODE("extra-clip");
#endif
}
static int auxiliary_fixture(void) {
#if defined(REFERENCE_AUXILIARY_REQUIRED) || defined(REFERENCE_AUXILIARY_OPTIONAL)
    return 1;
#else
    return 0;
#endif
}
static int auxiliary_optional(void) {
#ifdef REFERENCE_AUXILIARY_OPTIONAL
    return 1;
#else
    return 0;
#endif
}
static int temporal_fixture(void) {
#ifdef REFERENCE_TEMPORAL_ONLY
    return 1;
#else
    return MODE("temporal") || MODE("temporal-far");
#endif
}
static const char *reference_depth(void) {
#if defined(REFERENCE_FLOAT_ONLY)
    return kOfxBitDepthFloat;
#elif defined(REFERENCE_SHORT_ONLY)
    return kOfxBitDepthShort;
#else
    if (MODE("float") || MODE("nonfinite")) return kOfxBitDepthFloat;
    if (MODE("short")) return kOfxBitDepthShort;
    if (MODE("unsupported-depth")) return kOfxBitDepthHalf;
    return kOfxBitDepthByte;
#endif
}
#define CHECK(call) do { OfxStatus status = (call); if (status != kOfxStatOK) return status; } while (0)
static void record(const char *action) {
    const char *path = getenv("PICASSO_OFX_CPU_LIFECYCLE");
    if (path) { FILE *file = fopen(path, "a"); if (file) { fprintf(file, "%s\n", action); fclose(file); } }
}
OfxStatus OfxSetHost(const OfxHost *h) {
    global_host_set = h && h->fetchSuite && h->fetchSuite(h->host, kOfxPropertySuite, 1);
    return global_host_set ? kOfxStatOK : kOfxStatErrMissingHostFeature;
}
static void set_host(OfxHost *h) { host = h; }
static OfxStatus parameter(OfxParamSetHandle set, const char *type, const char *name, double value, double min, double max) {
    OfxPropertySetHandle p;
    CHECK(params->paramDefine(set, type, name, &p));
    if (!strcmp(type, kOfxParamTypeDouble)) {
        CHECK(prop->propSetDouble(p, kOfxParamPropDefault, 0, value));
        CHECK(prop->propSetDouble(p, kOfxParamPropMin, 0, min));
        CHECK(prop->propSetDouble(p, kOfxParamPropMax, 0, max));
    } else {
        CHECK(prop->propSetInt(p, kOfxParamPropDefault, 0, (int)value));
        CHECK(prop->propSetInt(p, kOfxParamPropMin, 0, (int)min));
        CHECK(prop->propSetInt(p, kOfxParamPropMax, 0, (int)max));
    }
    return kOfxStatOK;
}
static OfxStatus describe(OfxImageEffectHandle effect) {
    OfxPropertySetHandle p;
    CHECK(image->getPropertySet(effect, &p));
    CHECK(prop->propSetString(p, kOfxPropLabel, 0, "Invert \"mix\"\nReference"));
    CHECK(prop->propSetString(p, kOfxImageEffectPropSupportedContexts, 0,
        MODE("context") ? kOfxImageEffectContextGenerator :
        general_only() ? kOfxImageEffectContextGeneral : kOfxImageEffectContextFilter));
    if (MODE("both")) CHECK(prop->propSetString(p, kOfxImageEffectPropSupportedContexts, 1, kOfxImageEffectContextGeneral));
    CHECK(prop->propSetString(p, kOfxImageEffectPropSupportedPixelDepths, 0, reference_depth()));
    if (MODE("multi-depth")) {
        CHECK(prop->propSetString(p, kOfxImageEffectPropSupportedPixelDepths, 1, kOfxBitDepthShort));
        CHECK(prop->propSetString(p, kOfxImageEffectPropSupportedPixelDepths, 2, kOfxBitDepthFloat));
    }
    if (temporal_fixture()) CHECK(prop->propSetInt(p, kOfxImageEffectPropTemporalClipAccess, 0, 1));
    return kOfxStatOK;
}
static OfxStatus describe_context(OfxImageEffectHandle effect, OfxPropertySetHandle args) {
    char *context = NULL; CHECK(prop->propGetString(args, kOfxImageEffectPropContext, 0, &context));
    if (strcmp(context, general_only() ? kOfxImageEffectContextGeneral : kOfxImageEffectContextFilter)) return kOfxStatErrUnsupported;
    if (MODE("extra-clip")) { OfxPropertySetHandle unsupported; CHECK(image->clipDefine(effect,"Mask",&unsupported));return prop->propSetString(unsupported,kOfxImageEffectPropSupportedComponents,0,kOfxImageComponentRGBA); }
    const char *names[] = {"Source", "Output"};
    for (int i = 0; i < 2; ++i) {
        OfxPropertySetHandle p; CHECK(image->clipDefine(effect, names[i], &p));
        CHECK(prop->propSetString(p, kOfxImageEffectPropSupportedComponents, 0, kOfxImageComponentRGBA));
    }
    if(auxiliary_fixture()) {
        OfxPropertySetHandle p;CHECK(image->clipDefine(effect,"Overlay",&p));
        CHECK(prop->propSetString(p,kOfxImageEffectPropSupportedComponents,0,kOfxImageComponentRGBA));
        CHECK(prop->propSetInt(p,kOfxImageClipPropOptional,0,auxiliary_optional()));
    }
    OfxParamSetHandle set; CHECK(image->getParamSet(effect, &set));
    if (MODE("string")) { OfxPropertySetHandle p; return params->paramDefine(set, kOfxParamTypeString, "unsupported", &p); }
    CHECK(parameter(set, kOfxParamTypeDouble, "mix", 1, 0, 1));
    CHECK(parameter(set, kOfxParamTypeInteger, "offset", 0, -10, 10));
    CHECK(parameter(set, kOfxParamTypeBoolean, "enabled", 1, 0, 1));
    CHECK(parameter(set, kOfxParamTypeChoice, "channels", 0, 0, 1));
    OfxParamHandle choice; OfxPropertySetHandle p;
    CHECK(params->paramGetHandle(set, "channels", &choice, &p));
    const char *choices[] = {"RGB", "Red only", "Removed"};
    CHECK(prop->propSetStringN(p, kOfxParamPropChoiceOption, 3, choices));
    CHECK(prop->propSetStringN(p, kOfxParamPropChoiceOption, 2, choices));
    int dimensions; CHECK(prop->propGetDimension(p, kOfxParamPropChoiceOption, &dimensions));
    if (dimensions != 2) return kOfxStatErrValue;
    OfxPropertySetHandle set_properties; CHECK(params->paramSetGetPropertySet(set, &set_properties));
    CHECK(prop->propSetStringN(set_properties, "ReferenceEmpty", 0, NULL));
    OfxPropertySetHandle page; CHECK(params->paramDefine(set, kOfxParamTypePage, "controls", &page));
    CHECK(prop->propSetString(page, kOfxParamPropPageChild, 0, "mix"));
    return kOfxStatOK;
}
static OfxStatus create(OfxImageEffectHandle effect) {
    OfxPropertySetHandle p; CHECK(image->getPropertySet(effect, &p));
    char *type; CHECK(prop->propGetString(p, kOfxPropType, 0, &type));
    if (strcmp(type, kOfxTypeImageEffectInstance)) return kOfxStatErrValue;
    char *context = NULL; CHECK(prop->propGetString(p, kOfxImageEffectPropContext, 0, &context));
    if (strcmp(context, general_only() ? kOfxImageEffectContextGeneral : kOfxImageEffectContextFilter)) return kOfxStatErrValue;
    OfxParamSetHandle set; OfxPropertySetHandle set_properties, parameter_properties; OfxParamHandle mix;
    CHECK(image->getParamSet(effect, &set)); CHECK(params->paramSetGetPropertySet(set, &set_properties));
    int dimensions; CHECK(prop->propGetDimension(set_properties, "ReferenceEmpty", &dimensions));
    if (dimensions != 0) return kOfxStatErrValue;
    CHECK(params->paramGetHandle(set, "mix", &mix, &parameter_properties));
    CHECK(prop->propGetString(parameter_properties, kOfxPropType, 0, &type));
    if (strcmp(type, kOfxTypeParameterInstance)) return kOfxStatErrValue;
    int *instance = malloc(sizeof *instance); if (!instance) return kOfxStatErrMemory;
    *instance = 1234; CHECK(prop->propSetPointer(p, kOfxPropInstanceData, 0, instance));
    return kOfxStatOK;
}
static OfxStatus destroy(OfxImageEffectHandle effect) {
    OfxPropertySetHandle p; void *instance = NULL;
    CHECK(image->getPropertySet(effect, &p)); CHECK(prop->propGetPointer(p, kOfxPropInstanceData, 0, &instance));
    if (!instance || *(int *)instance != 1234) return kOfxStatErrValue;
    free(instance); CHECK(prop->propSetPointer(p, kOfxPropInstanceData, 0, NULL)); return kOfxStatOK;
}
typedef struct PixelWork {
    unsigned char *in, *out;
    int stride, channel_bytes, width, height, enabled, channels, offset;
    double mix;
    int status;
} PixelWork;
static void pixels(unsigned int index, unsigned int count, void *data) {
    PixelWork *w = data;
    unsigned int current = 99;
    if (threads->multiThreadIndex(&current) != kOfxStatOK || current != index || !threads->multiThreadIsSpawnedThread() || count != 1 || index != 0 ||
        threads->multiThread(pixels, 1, data) != kOfxStatErrExists) { w->status = kOfxStatErrValue; return; }
    OfxMutexHandle mutex;
    if (threads->mutexCreate(&mutex, -1) != kOfxStatOK) { w->status = kOfxStatErrValue; return; }
    if (threads->mutexLock(mutex) != kOfxStatOK || threads->mutexTryLock(mutex) != kOfxStatOK || threads->mutexUnLock(mutex) != kOfxStatOK || threads->mutexDestroy(mutex) != kOfxStatOK) { w->status = kOfxStatErrValue; return; }
    for (int y=0;y<w->height;++y) for (int x=0;x<w->width;++x) {
        const unsigned char *pixel=w->in+y*w->stride+x*4*w->channel_bytes;
        unsigned char *target=w->out+y*w->stride+x*4*w->channel_bytes;
        for (int c=0;c<4;++c) {
            double v=w->channel_bytes==4?((const float *)pixel)[c]:w->channel_bytes==2?((const uint16_t *)pixel)[c]/65535.0:pixel[c]/255.0;
            if(w->enabled && c<3 && (w->channels==0 || c==0)) v=v*(1-w->mix)+(1-v)*w->mix+w->offset/255.0;
            if(w->channel_bytes==4) ((float *)target)[c]=MODE("nonfinite")?NAN:(float)v;
            else if(w->channel_bytes==2) ((uint16_t *)target)[c]=(uint16_t)(v<=0?0:v>=1?65535:(unsigned int)(v*65535.0+.5));
            else target[c]=(unsigned char)(v<=0?0:v>=1?255:(unsigned int)(v*255.0+.5));
        }
    }
}
static OfxStatus temporal_request(OfxImageEffectHandle effect,OfxPropertySetHandle args,OfxPropertySetHandle out) {
    double time,range[2];OfxImageClipHandle source;OfxPropertySetHandle props;
    CHECK(prop->propGetDouble(args,kOfxPropTime,0,&time));
    CHECK(image->clipGetHandle(effect,"Source",&source,&props));
    CHECK(prop->propGetDoubleN(props,kOfxImageEffectPropFrameRange,2,range));
    double need[2]={time>range[0]?time-1:time,time<range[1]?time+1:time};
    if(MODE("temporal-far")) need[0]=time-2;
    CHECK(prop->propSetDoubleN(out,"OfxImageClipPropFrameRange_Source",2,need));
    if(auxiliary_fixture()){
        double still[2]={time,time};
#ifdef REFERENCE_AUXILIARY_FAR
        still[0]=time-1;
#else
        if(MODE("auxiliary-far"))still[0]=time-1;
#endif
        CHECK(prop->propSetDoubleN(out,"OfxImageClipPropFrameRange_Overlay",2,still));
    }
    return kOfxStatOK;
}
static double channel(const unsigned char *p,int bytes);
static void write_channel(unsigned char *p,int bytes,double v);
static OfxStatus temporal_render(OfxImageEffectHandle effect,OfxPropertySetHandle args) {
    double time,range[2]; int window[4]; OfxImageClipHandle source,output;
    OfxPropertySetHandle props,previous,next,target;
    CHECK(prop->propGetDouble(args,kOfxPropTime,0,&time)); CHECK(prop->propGetIntN(args,kOfxImageEffectPropRenderWindow,4,window));
    CHECK(image->clipGetHandle(effect,"Source",&source,&props)); CHECK(image->clipGetHandle(effect,"Output",&output,NULL));
    CHECK(prop->propGetDoubleN(props,kOfxImageEffectPropFrameRange,2,range));
    CHECK(image->clipGetImage(source,time>range[0]?time-1:time,NULL,&previous));
    CHECK(image->clipGetImage(source,time<range[1]?time+1:time,NULL,&next));
    CHECK(image->clipGetImage(output,time,NULL,&target));
    unsigned char *a,*b,*dest;int stride;char *depth;
    CHECK(prop->propGetPointer(previous,kOfxImagePropData,0,(void **)&a)); CHECK(prop->propGetPointer(next,kOfxImagePropData,0,(void **)&b)); CHECK(prop->propGetPointer(target,kOfxImagePropData,0,(void **)&dest));
    CHECK(prop->propGetInt(target,kOfxImagePropRowBytes,0,&stride)); CHECK(prop->propGetString(target,kOfxImageEffectPropPixelDepth,0,&depth));
    int bytes=!strcmp(depth,kOfxBitDepthFloat)?4:!strcmp(depth,kOfxBitDepthShort)?2:1;
    for(int y=0;y<window[3];++y)for(int x=0;x<window[2]*4;++x){
        size_t offset=(size_t)y*(size_t)stride+(size_t)x*(size_t)bytes;
        if(bytes==4) *(float *)(dest+offset)=(*(const float *)(a+offset)+*(const float *)(b+offset))*0.5f;
        else if(bytes==2) *(uint16_t *)(dest+offset)=(uint16_t)(((unsigned)*(const uint16_t *)(a+offset)+*(const uint16_t *)(b+offset)+1u)/2u);
        else dest[offset]=(unsigned char)(((unsigned)a[offset]+b[offset]+1u)/2u);
    }
    if(auxiliary_fixture()){
        OfxImageClipHandle overlay;OfxPropertySetHandle op,cp;
        CHECK(image->clipGetHandle(effect,"Overlay",&overlay,&cp));
        int connected=0;double still_range[2];
        CHECK(prop->propGetInt(cp,kOfxImageClipPropConnected,0,&connected));
        CHECK(prop->propGetDoubleN(cp,kOfxImageEffectPropFrameRange,2,still_range));
        if(still_range[0]!=time||still_range[1]!=time)return kOfxStatErrValue;
        if(connected){
            CHECK(image->clipGetImage(overlay,time,NULL,&op));unsigned char *over;
            CHECK(prop->propGetPointer(op,kOfxImagePropData,0,(void **)&over));
            if(!over||over==a||over==b||over==dest)return kOfxStatErrValue;
            for(int y=0;y<window[3];++y)for(int x=0;x<window[2];++x){size_t i=(size_t)y*(size_t)stride+(size_t)x*4u*(size_t)bytes;
                double alpha=channel(over+i+3*bytes,bytes),base=channel(dest+i+3*bytes,bytes),oa=alpha+base*(1-alpha);
                for(int c=0;c<3;++c){double v=oa>0?(channel(over+i+c*bytes,bytes)*alpha+channel(dest+i+c*bytes,bytes)*base*(1-alpha))/oa:0;write_channel(dest+i+c*bytes,bytes,v);}
                write_channel(dest+i+3*bytes,bytes,oa);
            }
            CHECK(image->clipReleaseImage(op));
        }else if(!auxiliary_optional()||image->clipGetImage(overlay,time,NULL,&op)!=kOfxStatFailed)return kOfxStatErrValue;
    }
    CHECK(image->clipReleaseImage(previous)); CHECK(image->clipReleaseImage(next)); CHECK(image->clipReleaseImage(target));return kOfxStatOK;
}
static double channel(const unsigned char *p,int bytes) {
    if(bytes==4)return *(const float *)p;
    if(bytes==2)return *(const uint16_t *)p/65535.0;
    return *p/255.0;
}
static void write_channel(unsigned char *p,int bytes,double v){
    v=v<0?0:v>1?1:v;
    if(bytes==4)*(float *)p=(float)v;
    else if(bytes==2)*(uint16_t *)p=(uint16_t)(v*65535.0+.5);
    else *p=(unsigned char)(v*255.0+.5);
}
static OfxStatus auxiliary_render(OfxImageEffectHandle effect,OfxPropertySetHandle args) {
    double time;int bounds[4];OfxImageClipHandle source,overlay,output;OfxPropertySetHandle sp,op,dp,props;
    CHECK(prop->propGetDouble(args,kOfxPropTime,0,&time));CHECK(prop->propGetIntN(args,kOfxImageEffectPropRenderWindow,4,bounds));
    CHECK(image->clipGetHandle(effect,"Source",&source,NULL));CHECK(image->clipGetHandle(effect,"Overlay",&overlay,&props));CHECK(image->clipGetHandle(effect,"Output",&output,NULL));
    CHECK(image->clipGetImage(source,time,NULL,&sp));CHECK(image->clipGetImage(output,time,NULL,&dp));int connected=0;
    CHECK(prop->propGetInt(props,kOfxImageClipPropConnected,0,&connected));
    unsigned char *src,*dst,*over=NULL;int stride;char *depth;
    CHECK(prop->propGetPointer(sp,kOfxImagePropData,0,(void **)&src));CHECK(prop->propGetPointer(dp,kOfxImagePropData,0,(void **)&dst));CHECK(prop->propGetInt(dp,kOfxImagePropRowBytes,0,&stride));CHECK(prop->propGetString(dp,kOfxImageEffectPropPixelDepth,0,&depth));
    if(connected){CHECK(image->clipGetImage(overlay,time,NULL,&op));CHECK(prop->propGetPointer(op,kOfxImagePropData,0,(void **)&over));if(!over||over==src||over==dst)return kOfxStatErrValue;}
    else {if(!auxiliary_optional()||image->clipGetImage(overlay,time,NULL,&op)!=kOfxStatFailed)return kOfxStatErrValue;memcpy(dst,src,(size_t)stride*(size_t)bounds[3]);}
    if(over){
        int bytes=!strcmp(depth,kOfxBitDepthFloat)?4:!strcmp(depth,kOfxBitDepthShort)?2:1;
        for(int y=0;y<bounds[3];++y)for(int x=0;x<bounds[2];++x){size_t i=(size_t)y*(size_t)stride+(size_t)x*4u*(size_t)bytes;
            double a=channel(over+i+3*bytes,bytes),b=channel(src+i+3*bytes,bytes),oa=a+b*(1-a);
            for(int c=0;c<3;++c){double v=oa>0?(channel(over+i+c*bytes,bytes)*a+channel(src+i+c*bytes,bytes)*b*(1-a))/oa:0;write_channel(dst+i+c*bytes,bytes,v);}
            write_channel(dst+i+3*bytes,bytes,oa);
        }
        CHECK(image->clipReleaseImage(op));
    }
    CHECK(image->clipReleaseImage(sp));CHECK(image->clipReleaseImage(dp));return kOfxStatOK;
}
static int alpha_fixture(void) {
#ifdef REFERENCE_PREMULT_OUTPUT
    return 1;
#elif defined(REFERENCE_OPAQUE_OUTPUT)
    return 2;
#else
    return 0;
#endif
}
static OfxStatus alpha_render(OfxImageEffectHandle effect,OfxPropertySetHandle args) {
    double time;int bounds[4];OfxImageClipHandle source,output;OfxPropertySetHandle sp,dp,cp;
    CHECK(prop->propGetDouble(args,kOfxPropTime,0,&time));CHECK(prop->propGetIntN(args,kOfxImageEffectPropRenderWindow,4,bounds));
    CHECK(image->clipGetHandle(effect,"Source",&source,NULL));CHECK(image->clipGetHandle(effect,"Output",&output,&cp));
    CHECK(image->clipGetImage(source,time,NULL,&sp));CHECK(image->clipGetImage(output,time,NULL,&dp));
    char *source_alpha,*clip_alpha,*output_alpha,*depth;unsigned char *src,*dst;int stride;
    CHECK(prop->propGetString(sp,kOfxImageEffectPropPreMultiplication,0,&source_alpha));
    CHECK(prop->propGetString(dp,kOfxImageEffectPropPreMultiplication,0,&output_alpha));
    CHECK(prop->propGetString(cp,kOfxImageEffectPropPreMultiplication,0,&clip_alpha));
    const char *expected=alpha_fixture()==1?kOfxImagePreMultiplied:kOfxImageOpaque;
    if(strcmp(source_alpha,kOfxImageUnPreMultiplied)||strcmp(output_alpha,expected)||strcmp(clip_alpha,expected))return kOfxStatErrValue;
    CHECK(prop->propGetPointer(sp,kOfxImagePropData,0,(void **)&src));CHECK(prop->propGetPointer(dp,kOfxImagePropData,0,(void **)&dst));CHECK(prop->propGetInt(dp,kOfxImagePropRowBytes,0,&stride));CHECK(prop->propGetString(dp,kOfxImageEffectPropPixelDepth,0,&depth));
    int bytes=!strcmp(depth,kOfxBitDepthFloat)?4:!strcmp(depth,kOfxBitDepthShort)?2:1;
    for(int y=0;y<bounds[3];y++)for(int x=0;x<bounds[2];x++){
        size_t i=(size_t)y*(size_t)stride+(size_t)x*4u*(size_t)bytes;
        double alpha=x%3==0?128.0/255.0:x%3==1?0.0:1.0;
        for(int c=0;c<3;c++){double v=channel(src+i+c*bytes,bytes);write_channel(dst+i+c*bytes,bytes,alpha_fixture()==1?v*alpha:v);}
        write_channel(dst+i+3*bytes,bytes,alpha_fixture()==1?alpha:0.0); /* opaque alpha channel is undefined */
    }
    CHECK(image->clipReleaseImage(sp));CHECK(image->clipReleaseImage(dp));return kOfxStatOK;
}
static int region_fixture(void){
#ifdef REFERENCE_REGION_OUTPUT
    return 1;
#else
    return 0;
#endif
}
static OfxStatus region_rod(OfxImageEffectHandle effect,OfxPropertySetHandle args,OfxPropertySetHandle out){
    OfxImageClipHandle source;double time;OfxRectD full;
    CHECK(prop->propGetDouble(args,kOfxPropTime,0,&time));CHECK(image->clipGetHandle(effect,"Source",&source,NULL));CHECK(image->clipGetRegionOfDefinition(source,time,&full));
    double r[4]={1,1,full.x2-1,full.y2};
#ifdef REFERENCE_FRACTIONAL_REGION
    r[0]=0.5;
#endif
    return prop->propSetDoubleN(out,kOfxImageEffectPropRegionOfDefinition,4,r);
}
static OfxStatus region_render(OfxImageEffectHandle effect,OfxPropertySetHandle args){
    double time;int bounds[4],source_bounds[4],image_bounds[4],image_rod[4],src_stride,dst_stride;OfxRectD rod;
    OfxImageClipHandle source,output;OfxPropertySetHandle sp,dp;unsigned char *src,*dst;char *depth;
    CHECK(prop->propGetDouble(args,kOfxPropTime,0,&time));CHECK(prop->propGetIntN(args,kOfxImageEffectPropRenderWindow,4,bounds));
    CHECK(image->clipGetHandle(effect,"Source",&source,NULL));CHECK(image->clipGetHandle(effect,"Output",&output,NULL));
    CHECK(image->clipGetRegionOfDefinition(output,time,&rod));
    if(rod.x1!=bounds[0]||rod.y1!=bounds[1]||rod.x2!=bounds[2]||rod.y2!=bounds[3]||bounds[0]!=1||bounds[1]!=1)return kOfxStatErrValue;
    OfxRectD overlapping={-1,0,2,2},outside={-2,-2,-1,-1},invalid={2,0,1,2};
    if(image->clipGetImage(source,time,&outside,&sp)!=kOfxStatFailed||image->clipGetImage(source,time,&invalid,&sp)!=kOfxStatErrValue||image->clipGetImage(output,time,&outside,&dp)!=kOfxStatFailed)return kOfxStatErrValue;
    CHECK(image->clipGetImage(source,time,&overlapping,&sp));CHECK(image->clipGetImage(output,time,NULL,&dp));
    CHECK(prop->propGetIntN(sp,kOfxImagePropBounds,4,source_bounds));CHECK(prop->propGetIntN(dp,kOfxImagePropBounds,4,image_bounds));CHECK(prop->propGetIntN(dp,kOfxImagePropRegionOfDefinition,4,image_rod));
    for(int i=0;i<4;i++)if(image_bounds[i]!=bounds[i]||image_rod[i]!=bounds[i])return kOfxStatErrValue;
    if(source_bounds[0]||source_bounds[1]||source_bounds[2]!=bounds[2]+1||source_bounds[3]!=bounds[3])return kOfxStatErrValue;
    CHECK(prop->propGetPointer(sp,kOfxImagePropData,0,(void **)&src));CHECK(prop->propGetPointer(dp,kOfxImagePropData,0,(void **)&dst));CHECK(prop->propGetInt(sp,kOfxImagePropRowBytes,0,&src_stride));CHECK(prop->propGetInt(dp,kOfxImagePropRowBytes,0,&dst_stride));CHECK(prop->propGetString(dp,kOfxImageEffectPropPixelDepth,0,&depth));
    int bytes=!strcmp(depth,kOfxBitDepthFloat)?4:!strcmp(depth,kOfxBitDepthShort)?2:1;
    if(src_stride!=source_bounds[2]*4*bytes||dst_stride!=src_stride)return kOfxStatErrValue;
    for(int y=bounds[1];y<bounds[3];y++)for(int x=bounds[0];x<bounds[2];x++){
        size_t si=(size_t)y*(size_t)src_stride+(size_t)x*4u*(size_t)bytes;
        size_t di=(size_t)(y-bounds[1])*(size_t)dst_stride+(size_t)(x-bounds[0])*4u*(size_t)bytes;
        double alpha=channel(src+si+3*bytes,bytes);
        for(int c=0;c<3;c++){double v=1-channel(src+si+c*bytes,bytes);write_channel(dst+di+c*bytes,bytes,alpha_fixture()==1?v*alpha:v);}
        write_channel(dst+di+3*bytes,bytes,alpha_fixture()==2?0.:alpha);
    }
    CHECK(image->clipReleaseImage(sp));CHECK(image->clipReleaseImage(dp));return kOfxStatOK;
}
static OfxStatus render(OfxImageEffectHandle effect, OfxPropertySetHandle args) {
    if(region_fixture())return region_render(effect,args);
    if(alpha_fixture())return alpha_render(effect,args);
    if(temporal_fixture())return temporal_render(effect,args);
    if(auxiliary_fixture())return auxiliary_render(effect,args);
    if (MODE("crash")) { fputs("reference filter crashed\n", stderr); fflush(stderr); abort(); }
    if (MODE("hang")) for (;;) {}
    if (MODE("render-fail")) return kOfxStatFailed;
    if (MODE("render-default")) return kOfxStatReplyDefault;
    OfxPropertySetHandle properties; CHECK(image->getPropertySet(effect, &properties));
    void *state = NULL; CHECK(prop->propGetPointer(properties, kOfxPropInstanceData, 0, &state));
    if (!state || *(int *)state != 1234) return kOfxStatErrValue;
    double time; CHECK(prop->propGetDouble(args, kOfxPropTime, 0, &time));
    int window[4]; CHECK(prop->propGetIntN(args, kOfxImageEffectPropRenderWindow, 4, window));
    double scale[2]; CHECK(prop->propGetDoubleN(args, kOfxImageEffectPropRenderScale, 2, scale));
    if (scale[0] != 1 || scale[1] != 1) return kOfxStatErrValue;
    OfxParamSetHandle set; CHECK(image->getParamSet(effect, &set));
    OfxParamHandle mix_param, offset_param, enabled_param, channel_param;
    CHECK(params->paramGetHandle(set, "mix", &mix_param, NULL)); CHECK(params->paramGetHandle(set, "offset", &offset_param, NULL));
    CHECK(params->paramGetHandle(set, "enabled", &enabled_param, NULL)); CHECK(params->paramGetHandle(set, "channels", &channel_param, NULL));
    double mix, at_time, derivative, integral; int offset, enabled, channels; unsigned int keys = 99;
    CHECK(params->paramGetValue(mix_param, &mix)); CHECK(params->paramGetValueAtTime(mix_param, time, &at_time));
    CHECK(params->paramGetDerivative(mix_param, time, &derivative)); CHECK(params->paramGetIntegral(mix_param, 0.0, 2.0, &integral));
    CHECK(params->paramGetNumKeys(mix_param, &keys));
    if (at_time != mix || derivative != 0 || integral != mix * 2 || keys != 0) return kOfxStatErrValue;
    if (params->paramSetValueAtTime(mix_param, time, 0.5) != kOfxStatErrUnsupported) return kOfxStatErrValue;
    CHECK(params->paramGetValue(offset_param, &offset)); CHECK(params->paramGetValue(enabled_param, &enabled)); CHECK(params->paramGetValue(channel_param, &channels));
    OfxImageClipHandle source, output; CHECK(image->clipGetHandle(effect, "Source", &source, NULL)); CHECK(image->clipGetHandle(effect, "Output", &output, NULL));
    OfxPropertySetHandle src, dst;
    if (image->clipGetImage(source, time + 1, NULL, &src) != kOfxStatFailed) return kOfxStatErrValue;
    CHECK(image->clipGetImage(source, time, NULL, &src)); CHECK(image->clipGetImage(output, time, NULL, &dst));
    unsigned char *in, *out; int src_stride, dst_stride, bounds[4], dimension;
    CHECK(prop->propGetPointer(src, kOfxImagePropData, 0, (void **)&in)); CHECK(prop->propGetPointer(dst, kOfxImagePropData, 0, (void **)&out));
    CHECK(prop->propGetInt(src, kOfxImagePropRowBytes, 0, &src_stride)); CHECK(prop->propGetInt(dst, kOfxImagePropRowBytes, 0, &dst_stride));
    char *source_depth=NULL, *target_depth=NULL;
    CHECK(prop->propGetString(src, kOfxImageEffectPropPixelDepth, 0, &source_depth));
    CHECK(prop->propGetString(dst, kOfxImageEffectPropPixelDepth, 0, &target_depth));
    int channel_bytes=!strcmp(source_depth,kOfxBitDepthFloat)?4:!strcmp(source_depth,kOfxBitDepthShort)?2:1;
    if (strcmp(source_depth,target_depth) || (!MODE("multi-depth") && strcmp(source_depth,reference_depth())) ||
        src_stride!=window[2]*4*channel_bytes || dst_stride!=src_stride) return kOfxStatErrValue;
    if (channel_bytes>1 && ((size_t)in%16 || (size_t)out%16)) return kOfxStatErrValue;
    CHECK(prop->propGetIntN(src, kOfxImagePropBounds, 4, bounds)); CHECK(prop->propGetDimension(src, kOfxImagePropBounds, &dimension));
    if (dimension != 4 || prop->propGetInt(src, kOfxImagePropBounds, 4, &dimension) != kOfxStatErrBadIndex || in == out) return kOfxStatErrValue;
    if (bounds[2] != window[2] || bounds[3] != window[3]) return kOfxStatErrValue;
    OfxImageMemoryHandle memory; void *temporary; CHECK(image->imageMemoryAlloc(effect, 37, &memory)); CHECK(image->imageMemoryLock(memory, &temporary));
    if ((size_t)temporary % 16) return kOfxStatErrValue;
    CHECK(image->imageMemoryUnlock(memory)); CHECK(image->imageMemoryFree(memory));
    unsigned int cpus=0, index=99; CHECK(threads->multiThreadNumCPUs(&cpus)); CHECK(threads->multiThreadIndex(&index));
    if(cpus!=1 || index!=0 || threads->multiThreadIsSpawnedThread()) return kOfxStatErrValue;
    PixelWork work={in,out,src_stride,channel_bytes,window[2],window[3],enabled,channels,offset,mix,kOfxStatOK};
    CHECK(threads->multiThread(pixels, 32, &work)); CHECK(work.status);
    if(threads->multiThreadIsSpawnedThread()) return kOfxStatErrValue;
    CHECK(image->clipReleaseImage(src)); CHECK(image->clipReleaseImage(dst)); return kOfxStatOK;
}
static OfxStatus entry(const char *action, const void *handle, OfxPropertySetHandle in, OfxPropertySetHandle out) {
    record(action); OfxImageEffectHandle effect = (OfxImageEffectHandle)handle;
    if (!strcmp(action, kOfxActionLoad)) {
        if (!global_host_set || !host) return kOfxStatErrMissingHostFeature;
        prop = host->fetchSuite(host->host, kOfxPropertySuite, 1); image = host->fetchSuite(host->host, kOfxImageEffectSuite, 1);
        params = host->fetchSuite(host->host, kOfxParameterSuite, 1);
        threads = host->fetchSuite(host->host, kOfxMultiThreadSuite, 1);
        if (!prop || !image || !params || !threads) return kOfxStatErrMissingHostFeature;
        int contexts = 0; CHECK(prop->propGetDimension(host->host, kOfxImageEffectPropSupportedContexts, &contexts));
        int filter = 0, general = 0;
        for (int i = 0; i < contexts; ++i) {
            char *context = NULL; CHECK(prop->propGetString(host->host, kOfxImageEffectPropSupportedContexts, i, &context));
            if (!strcmp(context, kOfxImageEffectContextFilter)) filter = 1;
            if (!strcmp(context, kOfxImageEffectContextGeneral)) general = 1;
        }
        if (!filter || !general) return kOfxStatErrMissingHostFeature;
        int depths = 0; CHECK(prop->propGetDimension(host->host, kOfxImageEffectPropSupportedPixelDepths, &depths));
        int byte=0, short_depth=0, float_depth=0;
        for (int i=0;i<depths;++i) {
            char *depth=NULL; CHECK(prop->propGetString(host->host,kOfxImageEffectPropSupportedPixelDepths,i,&depth));
            if (!strcmp(depth,kOfxBitDepthByte)) byte=1;
            if (!strcmp(depth,kOfxBitDepthShort)) short_depth=1;
            if (!strcmp(depth,kOfxBitDepthFloat)) float_depth=1;
        }
        if (!byte || !short_depth || !float_depth) return kOfxStatErrMissingHostFeature;
        return kOfxStatOK;
    }
    if (!strcmp(action, kOfxActionDescribe)) return describe(effect);
    if (!strcmp(action, kOfxImageEffectActionDescribeInContext)) return describe_context(effect, in);
    if (!strcmp(action, kOfxActionCreateInstance)) return create(effect);
    if (!strcmp(action, kOfxActionDestroyInstance)) return destroy(effect);
    if (!strcmp(action,kOfxImageEffectActionGetClipPreferences)&&alpha_fixture())return prop->propSetString(out,kOfxImageEffectPropPreMultiplication,0,alpha_fixture()==1?kOfxImagePreMultiplied:kOfxImageOpaque);
    if (!strcmp(action, kOfxImageEffectActionGetClipPreferences) && MODE("preferences"))
        return prop->propSetString(out, "OfxImageClipPropDepth_Output", 0, kOfxBitDepthFloat);
    if (!strcmp(action,kOfxImageEffectActionGetRegionOfDefinition)&&region_fixture())return region_rod(effect,in,out);
    if (!strcmp(action, kOfxImageEffectActionGetRegionOfDefinition) && MODE("rod"))
        return prop->propSetDouble(out, kOfxImageEffectPropRegionOfDefinition, 0, -1);
#ifdef REFERENCE_REGION_IDENTITY
    if(!strcmp(action,kOfxImageEffectActionIsIdentity)){double time;CHECK(prop->propGetDouble(in,kOfxPropTime,0,&time));CHECK(prop->propSetString(out,kOfxPropName,0,"Source"));return prop->propSetDouble(out,kOfxPropTime,0,time);}
#endif
    if (!strcmp(action, kOfxImageEffectActionIsIdentity) && (MODE("identity") || MODE("identity-time") || MODE("identity-output"))) {
        double time; CHECK(prop->propGetDouble(in,kOfxPropTime,0,&time));
        CHECK(prop->propSetString(out,kOfxPropName,0,MODE("identity-output")?"Output":"Source"));
        CHECK(prop->propSetDouble(out,kOfxPropTime,0,time+(MODE("identity-time")?1:0)));
        return kOfxStatOK;
    }
    if (!strcmp(action,kOfxImageEffectActionGetFramesNeeded) && temporal_fixture())return temporal_request(effect,in,out);
    if (!strcmp(action, kOfxImageEffectActionRender)) return render(effect, in);
    return kOfxStatReplyDefault;
}
#if defined(REFERENCE_REGION_OUTPUT)
#define REFERENCE_ID "org.picasso.reference.region-output"
#elif defined(REFERENCE_PREMULT_OUTPUT)
#define REFERENCE_ID "org.picasso.reference.premult-output"
#elif defined(REFERENCE_OPAQUE_OUTPUT)
#define REFERENCE_ID "org.picasso.reference.opaque-output"
#elif defined(REFERENCE_AUXILIARY_REQUIRED)
#define REFERENCE_ID "org.picasso.reference.auxiliary-required"
#elif defined(REFERENCE_AUXILIARY_OPTIONAL)
#define REFERENCE_ID "org.picasso.reference.auxiliary-optional"
#elif defined(REFERENCE_TEMPORAL_ONLY)
#define REFERENCE_ID "org.picasso.reference.temporal-average"
#elif defined(REFERENCE_GENERAL_ONLY)
#define REFERENCE_ID "org.picasso.reference.general-invert"
#elif defined(REFERENCE_FLOAT_ONLY)
#define REFERENCE_ID "org.picasso.reference.float-invert"
#elif defined(REFERENCE_SHORT_ONLY)
#define REFERENCE_ID "org.picasso.reference.short-invert"
#else
#define REFERENCE_ID "org.picasso.reference.invert"
#endif
static OfxPlugin plugin = {kOfxImageEffectPluginApi, 1, REFERENCE_ID, 1, 0, set_host, entry};
int OfxGetNumberOfPlugins(void) { return global_host_set ? 1 : -1; }
OfxPlugin *OfxGetPlugin(int index) { return index == 0 ? &plugin : NULL; }
