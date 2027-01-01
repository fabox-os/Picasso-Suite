/* Original test fixture; no third-party plugin assets. */
#include "ofxCore.h"
#include <stdlib.h>
#include <stdio.h>
#include <string.h>
#if defined(__linux__)
#include <unistd.h>
#endif
static int host_set = 0;
OfxStatus OfxSetHost(const OfxHost *host) {
    host_set = host && host->fetchSuite &&
        !host->fetchSuite(host->host, "UnknownSuite", 1);
    return host_set ? kOfxStatOK : kOfxStatFailed;
}
static void set_host(OfxHost *host) { (void)host; }
static OfxStatus entry(const char *action, const void *handle,
                      OfxPropertySetHandle in, OfxPropertySetHandle out) {
    (void)action; (void)handle; (void)in; (void)out;
    return kOfxStatReplyDefault;
}
static OfxPlugin plugin = { "OfxImageEffectPluginAPI", 1, "org.picasso.test", 2, 3, set_host, entry };
int OfxGetNumberOfPlugins(void) {
    const char *mode = getenv("PICASSO_OFX_FIXTURE");
    if (!host_set) return -1;
    if (mode && !strcmp(mode, "crash")) {
        fputs("fixture: deliberate crash\n", stderr);
        fflush(stderr);
        abort();
    }
    if (mode && !strcmp(mode, "noisy")) {
        for (int i = 0; i < 100000; ++i) {
            fputs("fixture stdout diagnostic\n", stdout);
            fputs("fixture stderr diagnostic\n", stderr);
        }
        fflush(stdout); fflush(stderr);
        return 1025;
    }
#if defined(__linux__)
    if(mode&&!strcmp(mode,"descendant")){
        pid_t child=fork();if(child<0)return -1;
        if(child==0){sleep(2);const char *marker=getenv("PICASSO_OFX_DESCENDANT_MARKER");if(marker){FILE *f=fopen(marker,"w");if(f){fputs("late descendant",f);fclose(f);}}_exit(0);}
    }
#endif
    if (mode && !strcmp(mode, "hang")) for (;;) {}
    if (mode && !strcmp(mode, "count")) return 1025;
    return 1;
}
OfxPlugin *OfxGetPlugin(int index) {
    const char *mode = getenv("PICASSO_OFX_FIXTURE");
    if (mode && !strcmp(mode, "null")) return NULL;
    return index == 0 ? &plugin : NULL;
}
