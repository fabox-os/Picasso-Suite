/* Original OFX reference filter. No commercial plugin or media assets. */
#include "ofxImageEffect.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <math.h>

static OfxHost *host;
static const OfxPropertySuiteV1 *prop;
static const OfxImageEffectSuiteV1 *image;
static const OfxParameterSuiteV1 *params;
static int global_host_set;
static const char *mode(void) { const char *m = getenv("PICASSO_OFX_CPU_MODE"); return m ? m : "normal"; }
#define MODE(s) (!strcmp(mode(), s))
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
        MODE("context") ? kOfxImageEffectContextGeneral : kOfxImageEffectContextFilter));
    CHECK(prop->propSetString(p, kOfxImageEffectPropSupportedPixelDepths, 0,
        MODE("float") ? kOfxBitDepthFloat : kOfxBitDepthByte));
    if (MODE("temporal")) CHECK(prop->propSetInt(p, kOfxImageEffectPropTemporalClipAccess, 0, 1));
    return kOfxStatOK;
}
static OfxStatus describe_context(OfxImageEffectHandle effect, OfxPropertySetHandle args) {
    char *context = NULL; CHECK(prop->propGetString(args, kOfxImageEffectPropContext, 0, &context));
    if (strcmp(context, kOfxImageEffectContextFilter)) return kOfxStatErrUnsupported;
    const char *names[] = {"Source", "Output"};
    for (int i = 0; i < 2; ++i) {
        OfxPropertySetHandle p; CHECK(image->clipDefine(effect, names[i], &p));
        CHECK(prop->propSetString(p, kOfxImageEffectPropSupportedComponents, 0, kOfxImageComponentRGBA));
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
static OfxStatus render(OfxImageEffectHandle effect, OfxPropertySetHandle args) {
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
    CHECK(prop->propGetIntN(src, kOfxImagePropBounds, 4, bounds)); CHECK(prop->propGetDimension(src, kOfxImagePropBounds, &dimension));
    if (dimension != 4 || prop->propGetInt(src, kOfxImagePropBounds, 4, &dimension) != kOfxStatErrBadIndex || in == out) return kOfxStatErrValue;
    if (bounds[2] != window[2] || bounds[3] != window[3]) return kOfxStatErrValue;
    OfxImageMemoryHandle memory; void *temporary; CHECK(image->imageMemoryAlloc(effect, 37, &memory)); CHECK(image->imageMemoryLock(memory, &temporary));
    if ((size_t)temporary % 16) return kOfxStatErrValue;
    CHECK(image->imageMemoryUnlock(memory)); CHECK(image->imageMemoryFree(memory));
    for (int y = window[1]; y < window[3]; ++y) for (int x = window[0]; x < window[2]; ++x) {
        const unsigned char *pixel = in + y * src_stride + x * 4;
        unsigned char *target = out + y * dst_stride + x * 4;
        for (int c = 0; c < 4; ++c) {
            double v = pixel[c];
            if (enabled && c < 3 && (channels == 0 || c == 0)) v = pixel[c] * (1 - mix) + (255 - pixel[c]) * mix + offset;
            #ifdef PICASSO_EDITOR_REFERENCE
            if (c == 0) v = y * 80 + fmod(time, 16); /* Spatial/time markers expose row-flip and split-phase errors. */
            #endif
            target[c] = (unsigned char)(v < 0 ? 0 : v > 255 ? 255 : (int)(v + .5));
        }
    }
    CHECK(image->clipReleaseImage(src)); CHECK(image->clipReleaseImage(dst)); return kOfxStatOK;
}
static OfxStatus entry(const char *action, const void *handle, OfxPropertySetHandle in, OfxPropertySetHandle out) {
    record(action); OfxImageEffectHandle effect = (OfxImageEffectHandle)handle;
    if (!strcmp(action, kOfxActionLoad)) {
        if (!global_host_set || !host) return kOfxStatErrMissingHostFeature;
        prop = host->fetchSuite(host->host, kOfxPropertySuite, 1); image = host->fetchSuite(host->host, kOfxImageEffectSuite, 1);
        params = host->fetchSuite(host->host, kOfxParameterSuite, 1);
        if (!prop || !image || !params) return kOfxStatErrMissingHostFeature;
        return kOfxStatOK;
    }
    if (!strcmp(action, kOfxActionDescribe)) return describe(effect);
    if (!strcmp(action, kOfxImageEffectActionDescribeInContext)) return describe_context(effect, in);
    if (!strcmp(action, kOfxActionCreateInstance)) return create(effect);
    if (!strcmp(action, kOfxActionDestroyInstance)) return destroy(effect);
    if (!strcmp(action, kOfxImageEffectActionGetClipPreferences) && MODE("preferences"))
        return prop->propSetString(out, "OfxImageClipPropDepth_Output", 0, kOfxBitDepthFloat);
    if (!strcmp(action, kOfxImageEffectActionGetRegionOfDefinition) && MODE("rod"))
        return prop->propSetDouble(out, kOfxImageEffectPropRegionOfDefinition, 0, -1);
    if (!strcmp(action, kOfxImageEffectActionRender)) return render(effect, in);
    return kOfxStatReplyDefault;
}
static OfxPlugin plugin = {kOfxImageEffectPluginApi, 1, "org.picasso.reference.invert", 1, 0, set_host, entry};
int OfxGetNumberOfPlugins(void) { return global_host_set ? 1 : -1; }
OfxPlugin *OfxGetPlugin(int index) { return index == 0 ? &plugin : NULL; }
