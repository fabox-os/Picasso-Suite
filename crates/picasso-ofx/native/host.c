/* SPDX-License-Identifier: GPL-3.0-or-later */
/* CPU Filter host. All callbacks execute only in a disposable worker process. */
#include "ofxImageEffect.h"
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <math.h>
#include <float.h>
#include <stdint.h>
#ifdef _WIN32
#include <malloc.h>
#endif
static void *aligned_memory(size_t bytes) {
#ifdef _WIN32
    return _aligned_malloc(bytes ? bytes : 16, 16);
#else
    return aligned_alloc(16, ((bytes ? bytes : 1) + 15) & ~(size_t)15);
#endif
}
static void release_memory(void *data) {
#ifdef _WIN32
    _aligned_free(data);
#else
    free(data);
#endif
}

#define SLOTS 16
#define PROPS 64
#define PARAMS 32
#define TEXT 2048
#define PS_MAGIC 0x50535053
#define FX_MAGIC 0x46584658
#define CL_MAGIC 0x434c434c
#define PA_MAGIC 0x50415041

typedef struct Property {
    char *name;
    int type, count;
    union { void *p[SLOTS]; char *s[SLOTS]; double d[SLOTS]; int i[SLOTS]; } value;
} Property;
typedef struct Properties { int magic, count; Property items[PROPS]; } Properties;
typedef struct Parameter { int magic, kind; char name[256]; double value; Properties props; } Parameter;
struct Host;
typedef struct Clip { int magic; char name[16]; Properties props, image; struct Host *host; } Clip;
typedef struct Effect {
    int magic, instance, parameter_count, clip_count;
    Properties props, param_props;
    Parameter parameters[PARAMS];
    Clip clips[2];
} Effect;
typedef struct Allocation { void *data; struct Allocation *next; } Allocation;
typedef struct Host {
    OfxHost api;
    Properties props;
    Effect descriptor, instance;
    Properties args, prefs, rod;
    Allocation *allocations;
    int width, height;
    double time, fps;
    const unsigned char *input;
    unsigned char *output;
    char error[1024], missing[256];
} Host;
typedef struct Override { const char *name; double value; } Override;
#ifdef _MSC_VER
__declspec(thread) static Host *active;
#else
static _Thread_local Host *active;
#endif
static void fail(const char *text) {
    if (active && !active->error[0]) snprintf(active->error, sizeof active->error, "%s", text);
}
static char *copy_text(const char *text) {
    if (!text) return NULL;
    size_t n = 0;
    while (n <= TEXT && text[n]) ++n;
    if (n > TEXT) { fail("Property text exceeds host limit"); return NULL; }
    char *copy = malloc(n + 1);
    if (copy) memcpy(copy, text, n + 1);
    else fail("Host allocation failed");
    return copy;
}
static Properties *ps(OfxPropertySetHandle h) {
    if (!active) return NULL;
    Properties *p = (Properties *)h;
    return p && p->magic == PS_MAGIC ? p : NULL;
}
static void init(Properties *p) { memset(p, 0, sizeof *p); p->magic = PS_MAGIC; }
static Property *find(Properties *p, const char *name) {
    if (!p || !name) return NULL;
    for (int i = 0; i < p->count; ++i) if (!strcmp(p->items[i].name, name)) return &p->items[i];
    return NULL;
}
static Property *make(Properties *p, const char *name, int type) {
    Property *q = find(p, name);
    if (q) return q->type == type ? q : NULL;
    if (!p || !name || p->count == PROPS) { fail("Property count exceeds host limit"); return NULL; }
    char *copy = copy_text(name);
    if (!copy) return NULL;
    q = &p->items[p->count++]; q->name = copy; q->type = type;
    return q;
}
#define HANDLE(p) ((OfxPropertySetHandle)(p))
#define SETTER(Name, Type, Field, Code) \
static OfxStatus set##Name(OfxPropertySetHandle h, const char *name, int index, Type value) { \
    Properties *p = ps(h); if (!p) return kOfxStatErrBadHandle; \
    if (index < 0 || index >= SLOTS) { fail("Property dimension exceeds host limit"); return kOfxStatErrBadIndex; } \
    Property *q = make(p, name, Code); if (!q) return kOfxStatErrValue; \
    q->value.Field[index] = value; if (q->count <= index) q->count = index + 1; return kOfxStatOK; }
SETTER(Pointer, void *, p, 1)
SETTER(Double, double, d, 3)
SETTER(Int, int, i, 4)
static OfxStatus setString(OfxPropertySetHandle h, const char *name, int index, const char *value) {
    Properties *p = ps(h); if (!p) return kOfxStatErrBadHandle;
    if (index < 0 || index >= SLOTS) { fail("Property dimension exceeds host limit"); return kOfxStatErrBadIndex; }
    Property *q = make(p, name, 2); if (!q) return kOfxStatErrValue;
    char *copy = copy_text(value); if (!copy) return kOfxStatErrValue;
    for (int j = q->count; j < index; ++j) q->value.s[j] = copy_text("");
    free(q->value.s[index]); q->value.s[index] = copy;
    if (q->count <= index) q->count = index + 1;
    return kOfxStatOK;
}
#define GETTER(Name, Type, Field, Code) \
static OfxStatus get##Name(OfxPropertySetHandle h, const char *name, int index, Type *value) { \
    Properties *p = ps(h); if (!p || !value) return kOfxStatErrBadHandle; \
    Property *q = find(p, name); if (!q) return kOfxStatErrUnknown; \
    if (index < 0 || index >= q->count) return kOfxStatErrBadIndex; \
    if (q->type != Code) return kOfxStatErrValue; \
    *value = q->value.Field[index]; return kOfxStatOK; }
GETTER(Pointer, void *, p, 1)
GETTER(String, char *, s, 2)
GETTER(Double, double, d, 3)
GETTER(Int, int, i, 4)
#define MULTI(Name, Type, SetType, Field, Code) \
static OfxStatus set##Name##N(OfxPropertySetHandle h, const char *name, int count, SetType value) { \
    Properties *p = ps(h); if (!p) return kOfxStatErrBadHandle; \
    if (count < 0 || count > SLOTS || (count && !value)) { fail("Property dimension exceeds host limit"); return kOfxStatErrValue; } \
    Property *q = make(p, name, Code); if (!q) return kOfxStatErrValue; \
    for (int i = 0; i < count; ++i) { OfxStatus status = set##Name(h, name, i, value[i]); if (status) return status; } \
    for (int i = count; i < q->count; ++i) { if (Code == 2) free(q->value.s[i]); q->value.Field[i] = 0; } \
    q->count = count; return kOfxStatOK; } \
static OfxStatus get##Name##N(OfxPropertySetHandle h, const char *name, int count, Type *value) { \
    Properties *p = ps(h); if (!p) return kOfxStatErrBadHandle; \
    Property *q = find(p, name); if (!q) return kOfxStatErrUnknown; \
    if (count < 0 || count > q->count || (count && !value)) return kOfxStatErrBadIndex; \
    for (int i = 0; i < count; ++i) { OfxStatus status = get##Name(h, name, i, value + i); if (status) return status; } return kOfxStatOK; }
MULTI(Pointer, void *, void *const *, p, 1)
MULTI(String, char *, const char *const *, s, 2)
MULTI(Double, double, const double *, d, 3)
MULTI(Int, int, const int *, i, 4)
static OfxStatus reset(OfxPropertySetHandle h, const char *name) { (void)h; (void)name; return kOfxStatErrUnsupported; }
static OfxStatus dimension(OfxPropertySetHandle h, const char *name, int *count) {
    Properties *p = ps(h); if (!p || !count) return kOfxStatErrBadHandle;
    Property *q = find(p, name); if (!q) return kOfxStatErrUnknown;
    *count = q->count; return kOfxStatOK;
}
static OfxPropertySuiteV1 property_suite = {
    setPointer, setString, setDouble, setInt, setPointerN, setStringN, setDoubleN, setIntN,
    getPointer, getString, getDouble, getInt, getPointerN, getStringN, getDoubleN, getIntN, reset, dimension
};
static void clear(Properties *p) {
    for (int i = 0; i < p->count; ++i) {
        Property *q = &p->items[i];
        if (q->type == 2) for (int j = 0; j < q->count; ++j) free(q->value.s[j]);
        free(q->name);
    }
    init(p);
}
static int clone(Properties *to, Properties *from) {
    for (int i = 0; i < from->count; ++i) {
        Property *q = &from->items[i];
        int status = q->type == 1 ? setPointerN(HANDLE(to), q->name, q->count, q->value.p) :
            q->type == 2 ? setStringN(HANDLE(to), q->name, q->count, (const char *const *)q->value.s) :
            q->type == 3 ? setDoubleN(HANDLE(to), q->name, q->count, q->value.d) : setIntN(HANDLE(to), q->name, q->count, q->value.i);
        if (status) return 0;
    }
    return 1;
}
static const char *string(Properties *p, const char *name, int index) {
    char *value = NULL; getString(HANDLE(p), name, index, &value); return value ? value : "";
}
static int integer(Properties *p, const char *name, int fallback) {
    int v = fallback; getInt(HANDLE(p), name, 0, &v); return v;
}
static double number(Properties *p, const char *name, double fallback) {
    double v = fallback; getDouble(HANDLE(p), name, 0, &v); return v;
}
static int contains(Properties *p, const char *name, const char *value) {
    Property *q = find(p, name); if (!q || q->type != 2) return 0;
    for (int i = 0; i < q->count; ++i) if (q->value.s[i] && !strcmp(q->value.s[i], value)) return 1;
    return 0;
}
#define STR(p, key, value) setString(HANDLE(p), key, 0, value)
#define INT(p, key, value) setInt(HANDLE(p), key, 0, value)
#define DBL(p, key, value) setDouble(HANDLE(p), key, 0, value)
#define PTR(p, key, value) setPointer(HANDLE(p), key, 0, value)
static Effect *fx(const void *h) { Effect *e = (Effect *)h; return active && e && e->magic == FX_MAGIC ? e : NULL; }
static Parameter *param(OfxParamHandle h) { Parameter *p = (Parameter *)h; return active && p && p->magic == PA_MAGIC ? p : NULL; }
static Clip *clip(OfxImageClipHandle h) { Clip *c = (Clip *)h; return active && c && c->magic == CL_MAGIC ? c : NULL; }
static OfxStatus effect_props(OfxImageEffectHandle h, OfxPropertySetHandle *out) {
    Effect *e = fx(h); if (!e || !out) return kOfxStatErrBadHandle; *out = HANDLE(&e->props); return 0;
}
static OfxStatus effect_params(OfxImageEffectHandle h, OfxParamSetHandle *out) {
    Effect *e = fx(h); if (!e || !out) return kOfxStatErrBadHandle; *out = (OfxParamSetHandle)e; return 0;
}
static OfxStatus clip_define(OfxImageEffectHandle h, const char *name, OfxPropertySetHandle *out) {
    Effect *e = fx(h); if (!e || !name || !out || e->instance) return kOfxStatErrBadHandle;
    for (int i = 0; i < e->clip_count; ++i) if (!strcmp(e->clips[i].name, name)) return kOfxStatErrExists;
    if ((strcmp(name, "Source") && strcmp(name, "Output")) || e->clip_count == 2) {
        fail("Only Source and Output clips are supported"); return kOfxStatErrUnsupported;
    }
    Clip *c = &e->clips[e->clip_count++]; c->magic = CL_MAGIC; c->host = active;
    snprintf(c->name, sizeof c->name, "%s", name); init(&c->props); init(&c->image);
    STR(&c->props, kOfxPropType, kOfxTypeClip); STR(&c->props, kOfxPropName, name);
    STR(&c->props, kOfxPropLabel, name); INT(&c->props, kOfxImageClipPropOptional, 0);
    INT(&c->props, kOfxImageClipPropIsMask, 0); INT(&c->props, kOfxImageEffectPropTemporalClipAccess, 0);
    *out = HANDLE(&c->props); return 0;
}
static OfxStatus clip_handle(OfxImageEffectHandle h, const char *name, OfxImageClipHandle *out, OfxPropertySetHandle *props) {
    Effect *e = fx(h); if (!e || !name || !out) return kOfxStatErrBadHandle;
    for (int i = 0; i < e->clip_count; ++i) if (!strcmp(e->clips[i].name, name)) {
        *out = (OfxImageClipHandle)&e->clips[i]; if (props) *props = HANDLE(&e->clips[i].props); return 0;
    }
    return kOfxStatErrUnknown;
}
static OfxStatus clip_props(OfxImageClipHandle h, OfxPropertySetHandle *out) {
    Clip *c = clip(h); if (!c || !out) return kOfxStatErrBadHandle; *out = HANDLE(&c->props); return 0;
}
static OfxStatus clip_image(OfxImageClipHandle h, OfxTime time, const OfxRectD *region, OfxPropertySetHandle *out) {
    (void)region; Clip *c = clip(h); if (!c || !out) return kOfxStatErrBadHandle;
    if (!isfinite(time) || fabs(time - c->host->time) > 1e-8 || !c->host->input) return kOfxStatFailed;
    *out = HANDLE(&c->image); return 0;
}
static OfxStatus image_release(OfxPropertySetHandle h) { return ps(h) ? 0 : kOfxStatErrBadHandle; }
static OfxStatus clip_rod(OfxImageClipHandle h, OfxTime time, OfxRectD *out) {
    Clip *c = clip(h); if (!c || !out) return kOfxStatErrBadHandle;
    if (!isfinite(time) || fabs(time - c->host->time) > 1e-8) return kOfxStatFailed;
    *out = (OfxRectD){0, 0, c->host->width, c->host->height}; return 0;
}
static int abort_render(OfxImageEffectHandle h) { (void)h; return 0; }
static OfxStatus memory_alloc(void *h, size_t bytes, void **out) {
    (void)h; if (!out || !active) return kOfxStatErrBadHandle;
    if (bytes > 64 * 1024 * 1024) return kOfxStatErrMemory;
    Allocation *a = malloc(sizeof *a); if (!a) return kOfxStatErrMemory;
    a->data = aligned_memory(bytes); if (!a->data) { free(a); return kOfxStatErrMemory; }
    a->next = active->allocations; active->allocations = a; *out = a->data; return 0;
}
static OfxStatus memory_free(void *data) {
    if (!active) return kOfxStatErrBadHandle;
    Allocation **at = &active->allocations;
    while (*at) {
        Allocation *a = *at;
        if (a->data == data) { *at = a->next; release_memory(a->data); free(a); return 0; }
        at = &a->next;
    }
    return kOfxStatErrBadHandle;
}
/* Image memory handles are opaque tracked buffers, aligned to 16 bytes. */
static OfxStatus image_alloc(OfxImageEffectHandle h, size_t bytes, OfxImageMemoryHandle *out) {
    void *data = NULL; OfxStatus s = memory_alloc((void *)h, bytes, &data);
    if (!s && out) *out = (OfxImageMemoryHandle)data;
    else if (!out) { if (!s) memory_free(data); return kOfxStatErrBadHandle; }
    return s;
}
static OfxStatus image_free(OfxImageMemoryHandle h) { return memory_free((void *)h); }
static OfxStatus image_lock(OfxImageMemoryHandle h, void **out) {
    if (!active || !out) return kOfxStatErrBadHandle;
    for (Allocation *a = active->allocations; a; a = a->next) if (a->data == (void *)h) { *out = a->data; return 0; }
    return kOfxStatErrBadHandle;
}
static OfxStatus image_unlock(OfxImageMemoryHandle h) { void *p; return image_lock(h, &p); }
static OfxMemorySuiteV1 memory_suite = { memory_alloc, memory_free };
static OfxImageEffectSuiteV1 image_suite = {
    effect_props, effect_params, clip_define, clip_handle, clip_props, clip_image,
    image_release, clip_rod, abort_render, image_alloc, image_free, image_lock, image_unlock
};
static OfxStatus param_define(OfxParamSetHandle h, const char *type, const char *name, OfxPropertySetHandle *out) {
    Effect *e = fx(h); if (!e || !type || !name || !out || e->instance) return kOfxStatErrBadHandle;
    int kind = !strcmp(type, kOfxParamTypeDouble) ? 1 : !strcmp(type, kOfxParamTypeInteger) ? 2 :
        !strcmp(type, kOfxParamTypeBoolean) ? 3 : !strcmp(type, kOfxParamTypeChoice) ? 4 :
        (!strcmp(type, kOfxParamTypePage) || !strcmp(type, kOfxParamTypeGroup)) ? 5 : 0;
    if (!kind) { fail("Unsupported parameter type (only scalar numeric values and layout groups are supported)"); return kOfxStatErrUnsupported; }
    size_t name_length = 0; while (name_length < 256 && name[name_length]) ++name_length;
    if (e->parameter_count == PARAMS || name_length == 256) { fail("Parameter count or name exceeds host limit"); return kOfxStatErrValue; }
    for (int i = 0; i < e->parameter_count; ++i) if (!strcmp(e->parameters[i].name, name)) return kOfxStatErrExists;
    Parameter *p = &e->parameters[e->parameter_count++]; p->magic = PA_MAGIC; p->kind = kind;
    snprintf(p->name, sizeof p->name, "%s", name); init(&p->props);
    STR(&p->props, kOfxPropType, kOfxTypeParameter); STR(&p->props, kOfxPropName, name);
    STR(&p->props, kOfxPropLabel, name); STR(&p->props, kOfxParamPropType, type);
    INT(&p->props, kOfxParamPropAnimates, 0); INT(&p->props, kOfxParamPropEnabled, 1);
    INT(&p->props, kOfxParamPropSecret, 0); INT(&p->props, kOfxParamPropIsAnimating, 0);
    INT(&p->props, kOfxParamPropIsAutoKeying, 0); PTR(&p->props, kOfxParamPropDataPtr, NULL);
    if (kind == 1) {
        DBL(&p->props, kOfxParamPropDefault, 0); DBL(&p->props, kOfxParamPropMin, -DBL_MAX);
        DBL(&p->props, kOfxParamPropMax, DBL_MAX); DBL(&p->props, kOfxParamPropDisplayMin, 0);
        DBL(&p->props, kOfxParamPropDisplayMax, 1); DBL(&p->props, kOfxParamPropIncrement, .01);
        INT(&p->props, kOfxParamPropDigits, 2); STR(&p->props, kOfxParamPropDoubleType, kOfxParamDoubleTypePlain);
    } else if (kind < 5) {
        INT(&p->props, kOfxParamPropDefault, 0);
        INT(&p->props, kOfxParamPropMin, kind == 2 ? INT_MIN : 0);
        INT(&p->props, kOfxParamPropMax, kind == 3 ? 1 : INT_MAX);
    }
    *out = HANDLE(&p->props); return 0;
}
static OfxStatus param_handle(OfxParamSetHandle h, const char *name, OfxParamHandle *out, OfxPropertySetHandle *props) {
    Effect *e = fx(h); if (!e || !name || !out) return kOfxStatErrBadHandle;
    for (int i = 0; i < e->parameter_count; ++i) if (!strcmp(e->parameters[i].name, name)) {
        *out = (OfxParamHandle)&e->parameters[i]; if (props) *props = HANDLE(&e->parameters[i].props); return 0;
    }
    return kOfxStatErrUnknown;
}
static OfxStatus param_set_props(OfxParamSetHandle h, OfxPropertySetHandle *out) {
    Effect *e = fx(h); if (!e || !out) return kOfxStatErrBadHandle; *out = HANDLE(&e->param_props); return 0;
}
static OfxStatus param_props(OfxParamHandle h, OfxPropertySetHandle *out) {
    Parameter *p = param(h); if (!p || !out) return kOfxStatErrBadHandle; *out = HANDLE(&p->props); return 0;
}
static int valid_value(Parameter *p, double v) {
    if (!isfinite(v) || p->kind == 5) return 0;
    if (p->kind == 1) return v >= number(&p->props, kOfxParamPropMin, -DBL_MAX) && v <= number(&p->props, kOfxParamPropMax, DBL_MAX);
    if (v < INT_MIN || v > INT_MAX || v != floor(v)) return 0;
    if (p->kind == 3) return v == 0 || v == 1;
    if (p->kind == 4) { int n = 0; dimension(HANDLE(&p->props), kOfxParamPropChoiceOption, &n); return v >= 0 && v < n; }
    return v >= integer(&p->props, kOfxParamPropMin, INT_MIN) && v <= integer(&p->props, kOfxParamPropMax, INT_MAX);
}
static OfxStatus value_get(Parameter *p, va_list args) {
    if (!p) return kOfxStatErrBadHandle;
    if (p->kind == 1) { double *v = va_arg(args, double *); if (!v) return kOfxStatErrValue; *v = p->value; }
    else if (p->kind < 5) { int *v = va_arg(args, int *); if (!v) return kOfxStatErrValue; *v = (int)p->value; }
    else return kOfxStatErrUnsupported;
    return 0;
}
static OfxStatus param_value(OfxParamHandle h, ...) { va_list a; va_start(a, h); int s = value_get(param(h), a); va_end(a); return s; }
static OfxStatus param_time(OfxParamHandle h, OfxTime t, ...) { (void)t; va_list a; va_start(a, t); int s = value_get(param(h), a); va_end(a); return s; }
static OfxStatus derivative(OfxParamHandle h, OfxTime t, ...) {
    (void)t; Parameter *p = param(h); if (!p || p->kind != 1) return kOfxStatErrUnsupported;
    va_list a; va_start(a, t); double *out = va_arg(a, double *); va_end(a); if (!out) return kOfxStatErrValue; *out = 0; return 0;
}
static OfxStatus integral(OfxParamHandle h, OfxTime t1, OfxTime t2, ...) {
    Parameter *p = param(h); if (!p || p->kind != 1) return kOfxStatErrUnsupported;
    va_list a; va_start(a, t2); double *out = va_arg(a, double *); va_end(a); if (!out) return kOfxStatErrValue;
    *out = p->value * (t2 - t1); return 0;
}
static OfxStatus param_set(OfxParamHandle h, ...) {
    Parameter *p = param(h); if (!p) return kOfxStatErrBadHandle;
    if (p->kind == 5) return kOfxStatErrUnsupported;
    va_list a; va_start(a, h); double v = p->kind == 1 ? va_arg(a, double) : va_arg(a, int); va_end(a);
    if (!valid_value(p, v)) return kOfxStatErrValue;
    p->value = v; return 0;
}
static OfxStatus set_time(OfxParamHandle h, OfxTime t, ...) { (void)h; (void)t; return kOfxStatErrUnsupported; }
static OfxStatus num_keys(OfxParamHandle h, unsigned int *n) { if (!param(h) || !n) return kOfxStatErrBadHandle; *n = 0; return 0; }
static OfxStatus key_time(OfxParamHandle h, unsigned int n, OfxTime *t) { (void)h; (void)n; (void)t; return kOfxStatErrBadIndex; }
static OfxStatus key_index(OfxParamHandle h, OfxTime t, int d, int *i) { (void)h; (void)t; (void)d; (void)i; return kOfxStatFailed; }
static OfxStatus delete_key(OfxParamHandle h, OfxTime t) { (void)h; (void)t; return kOfxStatErrBadIndex; }
static OfxStatus delete_keys(OfxParamHandle h) { return param(h) ? 0 : kOfxStatErrBadHandle; }
static OfxStatus copy_param(OfxParamHandle to, OfxParamHandle from, OfxTime offset, const OfxRangeD *range) {
    (void)offset; (void)range; Parameter *a = param(to), *b = param(from);
    if (!a || !b || a->kind != b->kind || !valid_value(a, b->value)) return kOfxStatErrValue;
    a->value = b->value; return 0;
}
static OfxStatus edit_begin(OfxParamSetHandle h, const char *n) { (void)n; return fx(h) ? 0 : kOfxStatErrBadHandle; }
static OfxStatus edit_end(OfxParamSetHandle h) { return fx(h) ? 0 : kOfxStatErrBadHandle; }
static OfxParameterSuiteV1 parameter_suite = {
    param_define, param_handle, param_set_props, param_props, param_value, param_time,
    derivative, integral, param_set, set_time, num_keys, key_time, key_index, delete_key, delete_keys,
    copy_param, edit_begin, edit_end
};
static const void *fetch_suite(OfxPropertySetHandle h, const char *name, int version) {
    (void)h; if (!name) return NULL;
    if (version == 1) {
        if (!strcmp(name, kOfxPropertySuite)) return &property_suite;
        if (!strcmp(name, kOfxParameterSuite)) return &parameter_suite;
        if (!strcmp(name, kOfxImageEffectSuite)) return &image_suite;
        if (!strcmp(name, kOfxMemorySuite)) return &memory_suite;
    }
    if (active) snprintf(active->missing, sizeof active->missing, "Unavailable suite: %.160s v%d", name, version);
    return NULL;
}
static void init_effect(Effect *e, int instance) {
    e->magic = FX_MAGIC; e->instance = instance; init(&e->props); init(&e->param_props);
    STR(&e->props, kOfxPropType, instance ? kOfxTypeImageEffectInstance : kOfxTypeImageEffect);
    PTR(&e->props, kOfxPropInstanceData, NULL); PTR(&e->props, kOfxImageEffectPropPluginHandle, NULL);
    INT(&e->props, kOfxImageEffectPropSupportsTiles, 0); INT(&e->props, kOfxImageEffectPropSupportsMultiResolution, 0);
    INT(&e->props, kOfxImageEffectPropTemporalClipAccess, 0);
    INT(&e->props, kOfxImageEffectInstancePropSequentialRender, 0);
    INT(&e->props, kOfxPropIsInteractive, 0);
    STR(&e->props, kOfxImageEffectPropBehaviourWhenUnlicensed, kOfxUnlicensedFail);
}
void *picasso_ofx_host_create(int w, int h, double time, double fps, const unsigned char *input, unsigned char *output) {
    Host *host = calloc(1, sizeof *host); if (!host) return NULL; active = host;
    host->width = w; host->height = h; host->time = time; host->fps = fps; host->input = input; host->output = output;
    init(&host->props); init(&host->args); init(&host->prefs); init(&host->rod);
    init_effect(&host->descriptor, 0); init_effect(&host->instance, 1);
    host->api.host = HANDLE(&host->props); host->api.fetchSuite = fetch_suite;
    STR(&host->props, kOfxPropType, kOfxTypeImageEffectHost); STR(&host->props, kOfxPropName, "org.picasso.cpu");
    STR(&host->props, kOfxPropLabel, "Picasso CPU Filter worker"); STR(&host->props, kOfxPropVersionLabel, "0.9");
    int version[3] = {0, 9, 0}; setIntN(HANDLE(&host->props), kOfxPropVersion, 3, version);
    INT(&host->props, kOfxPropAPIVersion, 1); setInt(HANDLE(&host->props), kOfxPropAPIVersion, 1, 4);
    INT(&host->props, kOfxImageEffectHostPropIsBackground, 1);
    STR(&host->props, kOfxImageEffectPropSupportedContexts, kOfxImageEffectContextFilter);
    STR(&host->props, kOfxImageEffectPropSupportedPixelDepths, kOfxBitDepthByte);
    STR(&host->props, kOfxImageEffectPropSupportedComponents, kOfxImageComponentRGBA);
    STR(&host->props, kOfxImageEffectHostPropNativeOrigin, kOfxHostNativeOriginBottomLeft);
    const char *disabled[] = {kOfxImageEffectPropSupportsOverlays, kOfxImageEffectPropSupportsMultiResolution,
        kOfxImageEffectPropSupportsTiles, kOfxImageEffectPropTemporalClipAccess, kOfxImageEffectPropSupportsMultipleClipDepths,
        kOfxImageEffectPropSupportsMultipleClipPARs, kOfxImageEffectPropSetableFrameRate, kOfxImageEffectPropSetableFielding,
        kOfxParamHostPropSupportsCustomInteract, kOfxParamHostPropSupportsStringAnimation,
        kOfxParamHostPropSupportsChoiceAnimation, kOfxParamHostPropSupportsBooleanAnimation,
        kOfxParamHostPropSupportsCustomAnimation, kOfxParamHostPropSupportsStrChoice, kOfxParamHostPropSupportsStrChoiceAnimation};
    for (size_t i = 0; i < sizeof disabled / sizeof *disabled; ++i) INT(&host->props, disabled[i], 0);
    INT(&host->props, kOfxParamHostPropMaxParameters, PARAMS); INT(&host->props, kOfxParamHostPropMaxPages, PARAMS);
    INT(&host->props, kOfxParamHostPropPageRowColumnCount, 0); setInt(HANDLE(&host->props), kOfxParamHostPropPageRowColumnCount, 1, 0);
    return host;
}
const void *picasso_ofx_host_api(void *host) { return &((Host *)host)->api; }
static void clear_effect(Effect *e) {
    clear(&e->props); clear(&e->param_props);
    for (int i = 0; i < e->parameter_count; ++i) clear(&e->parameters[i].props);
    for (int i = 0; i < e->clip_count; ++i) { clear(&e->clips[i].props); clear(&e->clips[i].image); }
}
void picasso_ofx_host_destroy(void *handle) {
    Host *h = handle; if (!h) return;
    clear_effect(&h->descriptor); clear_effect(&h->instance);
    clear(&h->props); clear(&h->args); clear(&h->prefs); clear(&h->rod);
    while (h->allocations) memory_free(h->allocations->data);
    active = NULL; free(h);
}
static int action(OfxPlugin *plugin, const char *name, Effect *effect, Properties *in, Properties *out, int optional) {
    int status = plugin->mainEntry(name, effect, in ? HANDLE(in) : NULL, out ? HANDLE(out) : NULL);
    if (status == kOfxStatOK || (optional && status == kOfxStatReplyDefault)) return 1;
    if (!active->error[0]) snprintf(active->error, sizeof active->error, "%s failed with OFX status %d. %s", name, status, active->missing);
    return 0;
}
static int capabilities(Effect *e) {
    if (!contains(&e->props, kOfxImageEffectPropSupportedPixelDepths, kOfxBitDepthByte)) { fail("Effect does not support byte pixels"); return 0; }
    if (integer(&e->props, kOfxImageEffectPropTemporalClipAccess, 0) || integer(&e->props, kOfxImageEffectInstancePropSequentialRender, 0)) {
        fail("Temporal or sequential effects are unsupported"); return 0;
    }
    if (e->clip_count != 2) { fail("Filter must define Source and Output clips"); return 0; }
    for (int i = 0; i < e->clip_count; ++i) {
        Clip *c = &e->clips[i];
        if (!contains(&c->props, kOfxImageEffectPropSupportedComponents, kOfxImageComponentRGBA)) { fail("Clip does not support RGBA"); return 0; }
        if (integer(&c->props, kOfxImageEffectPropTemporalClipAccess, 0)) { fail("Temporal clip access is unsupported"); return 0; }
    }
    return 1;
}
static void runtime(Properties *p, Host *h) {
    STR(p, kOfxImageEffectPropContext, kOfxImageEffectContextFilter);
    double size[2] = {h->width, h->height}, zero[2] = {0, 0};
    setDoubleN(HANDLE(p), kOfxImageEffectPropProjectSize, 2, size); setDoubleN(HANDLE(p), kOfxImageEffectPropProjectExtent, 2, size);
    setDoubleN(HANDLE(p), kOfxImageEffectPropProjectOffset, 2, zero); DBL(p, kOfxImageEffectPropProjectPixelAspectRatio, 1);
    DBL(p, kOfxImageEffectPropFrameRate, h->fps); DBL(p, kOfxImageEffectInstancePropEffectDuration, 1);
}
static void clip_runtime(Clip *c, Host *h) {
    Properties *p = &c->props, *im = &c->image;
    STR(p, kOfxImageEffectPropPixelDepth, kOfxBitDepthByte); STR(p, kOfxImageEffectPropComponents, kOfxImageComponentRGBA);
    STR(p, kOfxImageClipPropUnmappedPixelDepth, kOfxBitDepthByte); STR(p, kOfxImageClipPropUnmappedComponents, kOfxImageComponentRGBA);
    STR(p, kOfxImageEffectPropPreMultiplication, kOfxImageUnPreMultiplied); STR(p, kOfxImageClipPropFieldOrder, kOfxImageFieldNone);
    STR(p, kOfxImageClipPropFieldExtraction, kOfxImageFieldBoth); INT(p, kOfxImageClipPropConnected, 1);
    DBL(p, kOfxImagePropPixelAspectRatio, 1); DBL(p, kOfxImageEffectPropFrameRate, h->fps); DBL(p, kOfxImageEffectPropUnmappedFrameRate, h->fps);
    double range[2] = {h->time, h->time}; setDoubleN(HANDLE(p), kOfxImageEffectPropFrameRange, 2, range); setDoubleN(HANDLE(p), kOfxImageEffectPropUnmappedFrameRange, 2, range);
    STR(im, kOfxPropType, kOfxTypeImage); STR(im, kOfxImageEffectPropPixelDepth, kOfxBitDepthByte);
    STR(im, kOfxImageEffectPropComponents, kOfxImageComponentRGBA); STR(im, kOfxImageEffectPropPreMultiplication, kOfxImageUnPreMultiplied);
    STR(im, kOfxImagePropField, kOfxImageFieldNone); STR(im, kOfxImagePropUniqueIdentifier, c->name);
    DBL(im, kOfxImagePropPixelAspectRatio, 1); int bounds[4] = {0, 0, h->width, h->height};
    setIntN(HANDLE(im), kOfxImagePropBounds, 4, bounds); setIntN(HANDLE(im), kOfxImagePropRegionOfDefinition, 4, bounds);
    double scale[2] = {1, 1}; setDoubleN(HANDLE(im), kOfxImageEffectPropRenderScale, 2, scale);
    INT(im, kOfxImagePropRowBytes, h->width * 4); PTR(im, kOfxImagePropData, !strcmp(c->name, "Source") ? (void *)h->input : h->output);
}
static int instantiate(Host *h, const Override *values, int count) {
    Effect *d = &h->descriptor, *e = &h->instance;
    if (!clone(&e->props, &d->props) || !clone(&e->param_props, &d->param_props)) return 0;
    STR(&e->props, kOfxPropType, kOfxTypeImageEffectInstance); PTR(&e->props, kOfxPropInstanceData, NULL); runtime(&e->props, h);
    e->parameter_count = d->parameter_count; e->clip_count = d->clip_count;
    for (int i = 0; i < e->parameter_count; ++i) {
        Parameter *p = &e->parameters[i], *q = &d->parameters[i]; p->magic = PA_MAGIC; p->kind = q->kind; p->value = q->value;
        memcpy(p->name, q->name, sizeof p->name); init(&p->props); if (!clone(&p->props, &q->props)) return 0;
        STR(&p->props, kOfxPropType, kOfxTypeParameterInstance);
    }
    for (int i = 0; i < e->clip_count; ++i) {
        Clip *c = &e->clips[i]; c->magic = CL_MAGIC; c->host = h; memcpy(c->name, d->clips[i].name, sizeof c->name);
        init(&c->props); init(&c->image); if (!clone(&c->props, &d->clips[i].props)) return 0; clip_runtime(c, h);
    }
    for (int i = 0; i < count; ++i) {
        Parameter *p = NULL;
        for (int j = 0; j < e->parameter_count; ++j) if (!strcmp(e->parameters[j].name, values[i].name)) p = &e->parameters[j];
        if (!p || !valid_value(p, values[i].value)) { fail("Unknown parameter or invalid parameter value"); return 0; }
        p->value = values[i].value;
    }
    return 1;
}
typedef struct Json { char *data; size_t length, capacity; int failed; } Json;
static void emit(Json *j, const char *format, ...) {
    if (j->failed) return;
    va_list a; va_start(a, format); int n = vsnprintf(j->data + j->length, j->capacity - j->length, format, a); va_end(a);
    if (n < 0 || (size_t)n >= j->capacity - j->length) { j->failed = 1; return; } j->length += (size_t)n;
}
static void quote(Json *j, const char *text) {
    emit(j, "\"");
    for (size_t i = 0; text[i]; ++i) {
        unsigned char c = (unsigned char)text[i];
        if (c == '\\' || c == '"') emit(j, "\\%c", c);
        else if (c < 32) emit(j, "\\u%04x", c);
        else emit(j, "%c", c);
    }
    emit(j, "\"");
}
static int describe_json(Host *h, char *out, size_t capacity) {
    Json j = {out, 0, capacity, 0}; Effect *e = &h->descriptor;
    emit(&j, "{\"label\":"); quote(&j, string(&e->props, kOfxPropLabel, 0)); emit(&j, ",\"parameters\":["); int first = 1;
    for (int i = 0; i < e->parameter_count; ++i) {
        Parameter *p = &e->parameters[i]; if (p->kind == 5) continue;
        if (!first) emit(&j, ",");
        first = 0;
        emit(&j, "{\"name\":"); quote(&j, p->name); emit(&j, ",\"label\":"); quote(&j, string(&p->props, kOfxPropLabel, 0));
        emit(&j, ",\"kind\":"); quote(&j, p->kind == 1 ? "double" : p->kind == 2 ? "integer" : p->kind == 3 ? "boolean" : "choice");
        int n = 0; if (p->kind == 4) dimension(HANDLE(&p->props), kOfxParamPropChoiceOption, &n);
        double minimum = p->kind == 1 ? number(&p->props, kOfxParamPropMin, -DBL_MAX) :
            p->kind == 3 || p->kind == 4 ? 0 : (double)integer(&p->props, kOfxParamPropMin, INT_MIN);
        double maximum = p->kind == 1 ? number(&p->props, kOfxParamPropMax, DBL_MAX) :
            p->kind == 3 ? 1 : p->kind == 4 ? n - 1 : (double)integer(&p->props, kOfxParamPropMax, INT_MAX);
        if (!isfinite(minimum) || !isfinite(maximum) || minimum > maximum) { fail("Invalid parameter range"); return 0; }
        emit(&j, ",\"default\":%.17g,\"minimum\":%.17g,\"maximum\":%.17g,\"choices\":[", p->value, minimum, maximum);
        for (int k = 0; k < n; ++k) { if (k) emit(&j, ","); quote(&j, string(&p->props, kOfxParamPropChoiceOption, k)); }
        emit(&j, "]}");
    }
    emit(&j, "]}"); if (j.failed) { fail("Effect metadata exceeds host limit"); return 0; } return 1;
}
static void render_args(Host *h) {
    Properties *p = &h->args; clear(p);
    DBL(p, kOfxPropTime, h->time); double scale[2] = {1, 1}, range[2] = {h->time, h->time};
    setDoubleN(HANDLE(p), kOfxImageEffectPropRenderScale, 2, scale); setDoubleN(HANDLE(p), kOfxImageEffectPropFrameRange, 2, range);
    DBL(p, kOfxImageEffectPropFrameStep, 1); STR(p, kOfxImageEffectPropFieldToRender, kOfxImageFieldNone);
    INT(p, kOfxImageEffectPropSequentialRenderStatus, 0); INT(p, kOfxImageEffectPropInteractiveRenderStatus, 0);
    INT(p, kOfxPropIsInteractive, 0); INT(p, kOfxImageEffectPropRenderQualityDraft, 0);
    int bounds[4] = {0, 0, h->width, h->height}; setIntN(HANDLE(p), kOfxImageEffectPropRenderWindow, 4, bounds);
}
static int preferences(Host *h, OfxPlugin *p) {
    const char *names[] = {"Source", "Output"}; char key[128];
    for (int i = 0; i < 2; ++i) {
        snprintf(key, sizeof key, "OfxImageClipPropComponents_%s", names[i]); STR(&h->prefs, key, kOfxImageComponentRGBA);
        snprintf(key, sizeof key, "OfxImageClipPropDepth_%s", names[i]); STR(&h->prefs, key, kOfxBitDepthByte);
        snprintf(key, sizeof key, "OfxImageClipPropPAR_%s", names[i]); DBL(&h->prefs, key, 1);
    }
    DBL(&h->prefs, kOfxImageEffectPropFrameRate, h->fps); STR(&h->prefs, kOfxImageEffectPropPreMultiplication, kOfxImageUnPreMultiplied);
    STR(&h->prefs, kOfxImageClipPropFieldOrder, kOfxImageFieldNone);
    if (!action(p, kOfxImageEffectActionGetClipPreferences, &h->instance, NULL, &h->prefs, 1)) return 0;
    for (int i = 0; i < 2; ++i) {
        snprintf(key, sizeof key, "OfxImageClipPropComponents_%s", names[i]);
        if (strcmp(string(&h->prefs, key, 0), kOfxImageComponentRGBA)) goto unsupported;
        snprintf(key, sizeof key, "OfxImageClipPropDepth_%s", names[i]);
        if (strcmp(string(&h->prefs, key, 0), kOfxBitDepthByte)) goto unsupported;
        snprintf(key, sizeof key, "OfxImageClipPropPAR_%s", names[i]); if (number(&h->prefs, key, 1) != 1) goto unsupported;
    }
    if (strcmp(string(&h->prefs, kOfxImageEffectPropPreMultiplication, 0), kOfxImageUnPreMultiplied) ||
        strcmp(string(&h->prefs, kOfxImageClipPropFieldOrder, 0), kOfxImageFieldNone) || number(&h->prefs, kOfxImageEffectPropFrameRate, h->fps) != h->fps) goto unsupported;
    return 1;
unsupported:
    fail("Unsupported clip preferences (requires byte RGBA, straight alpha, square pixels, unchanged frame rate, no fields)"); return 0;
}
int picasso_ofx_host_run(void *handle, OfxPlugin *plugin, const char *bundle, const Override *values, int count,
                        char *metadata, size_t capacity, char *error, size_t error_capacity) {
    Host *h = handle; int loaded = 0, instance = 0, sequence = 0, ok = 0;
    plugin->setHost(&h->api);
    if (!action(plugin, kOfxActionLoad, NULL, NULL, NULL, 1)) goto done;
    loaded = 1;
    STR(&h->descriptor.props, kOfxPluginPropFilePath, bundle); PTR(&h->descriptor.props, kOfxImageEffectPropPluginHandle, plugin);
    if (!action(plugin, kOfxActionDescribe, &h->descriptor, NULL, NULL, 0)) goto done;
    if (!contains(&h->descriptor.props, kOfxImageEffectPropSupportedContexts, kOfxImageEffectContextFilter)) { fail("Effect does not support the Filter context"); goto done; }
    STR(&h->args, kOfxImageEffectPropContext, kOfxImageEffectContextFilter);
    STR(&h->descriptor.props, kOfxImageEffectPropContext, kOfxImageEffectContextFilter);
    if (!action(plugin, kOfxImageEffectActionDescribeInContext, &h->descriptor, &h->args, NULL, 0) || h->error[0] || !capabilities(&h->descriptor)) goto done;
    for (int i = 0; i < h->descriptor.parameter_count; ++i) {
        Parameter *p = &h->descriptor.parameters[i]; if (p->kind == 5) continue;
        p->value = p->kind == 1 ? number(&p->props, kOfxParamPropDefault, 0) : integer(&p->props, kOfxParamPropDefault, 0);
        if (!valid_value(p, p->value)) { fail("Invalid parameter default or range"); goto done; }
    }
    if (!describe_json(h, metadata, capacity) || h->error[0]) goto done;
    if (!h->input) { ok = 1; goto done; }
    if (!instantiate(h, values, count) || h->error[0]) goto done;
    if (!action(plugin, kOfxActionCreateInstance, &h->instance, NULL, NULL, 1)) goto done;
    instance = 1;
    if (!preferences(h, plugin) || h->error[0]) goto done;
    render_args(h);
    double bounds[4] = {0, 0, h->width, h->height}; setDoubleN(HANDLE(&h->rod), kOfxImageEffectPropRegionOfDefinition, 4, bounds);
    if (!action(plugin, kOfxImageEffectActionGetRegionOfDefinition, &h->instance, &h->args, &h->rod, 1)) goto done;
    double actual[4];
    if (getDoubleN(HANDLE(&h->rod), kOfxImageEffectPropRegionOfDefinition, 4, actual)) { fail("Invalid region of definition"); goto done; }
    for (int i = 0; i < 4; ++i) if (!isfinite(actual[i]) || actual[i] != bounds[i]) { fail("Only full-frame regions of definition are supported"); goto done; }
    if (!action(plugin, kOfxImageEffectActionBeginSequenceRender, &h->instance, &h->args, NULL, 1)) goto done;
    sequence = 1;
    if (!action(plugin, kOfxImageEffectActionRender, &h->instance, &h->args, NULL, 0) || h->error[0]) goto done;
    ok = 1;
done:
    if (sequence && !action(plugin, kOfxImageEffectActionEndSequenceRender, &h->instance, &h->args, NULL, 1)) ok = 0;
    if (instance && !action(plugin, kOfxActionDestroyInstance, &h->instance, NULL, NULL, 1)) ok = 0;
    if (loaded && !action(plugin, kOfxActionUnload, NULL, NULL, NULL, 1)) ok = 0;
    if (h->error[0]) ok = 0;
    if (!ok) snprintf(error, error_capacity, "%s", h->error[0] ? h->error : "OpenFX host failed");
    return ok;
}
