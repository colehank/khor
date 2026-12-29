#include <jni.h>
#include <stdint.h>
#include "khor_mobile_transport.h"

_Static_assert(KHOR_TRANSPORT_VERSION == 1, "Unknown mobile transport ABI");
#define API(name) JNICALL Java_dev_khor_rebuild_terminal_MobileClient_##name
#define ARGS JNIEnv *env, jclass cls

JNIEXPORT jlong API(epoch)(ARGS) { return (jlong)khor_transport_task_epoch(); }
JNIEXPORT void API(invalidate)(ARGS) { khor_transport_task_reset(); }
JNIEXPORT void API(networkChanged)(ARGS) { khor_transport_network_changed(); }
JNIEXPORT jint API(release)(ARGS, jlong handle) { return khor_transport_close(handle); }

// One blocking operation on a serialized executor. All lengths, page numbers,
// handles and UTF-8 input are copied. No host memory is borrowed by Java.
JNIEXPORT jint API(exchange)(ARGS, jint lane, jlong handle, jlong route, jbyteArray packet,
                              jbyteArray output, jlongArray meta) {
    KhorTransportRequest request = {0};
    if (!output || !meta || !packet || (*env)->GetArrayLength(env, meta) != 3)
        return KHOR_TRANSPORT_MALFORMED;
    uint32_t cap = (*env)->GetArrayLength(env, output);
    request.length = (*env)->GetArrayLength(env, packet);
    if (!request.length || request.length > sizeof request.bytes || cap != 128 * 1024)
        return KHOR_TRANSPORT_MALFORMED;
    (*env)->GetByteArrayRegion(env, packet, 0, request.length, (jbyte *)request.bytes);
    if ((*env)->ExceptionCheck(env)) return KHOR_TRANSPORT_MALFORMED;
    if (lane == 0 || lane == 1) {
        KhorTransportPage page = lane == 0 ? khor_transport_directory(request)
                                            : khor_transport_task(request);
        if (page.code) return page.code;
        if (!page.length || page.length > sizeof page.bytes) return KHOR_TRANSPORT_MALFORMED;
        (*env)->SetByteArrayRegion(env, output, 0, page.length, (const jbyte *)page.bytes);
        return (jint)page.length;
    }
    if (lane != 2 && lane != 3) return KHOR_TRANSPORT_MALFORMED;
    KhorTransportReply r = lane == 2 ? khor_transport_open(request)
                                     : khor_transport_call(handle, route, request);
    jlong values[] = {(jlong)r.handle, (jlong)r.route, (jlong)r.pending};
    (*env)->SetLongArrayRegion(env, meta, 0, 3, values);
    if ((*env)->ExceptionCheck(env)) {
        if (lane == 2 && !r.code && r.handle) khor_transport_close(r.handle);
        return KHOR_TRANSPORT_MALFORMED;
    }
    if (r.code) return r.code;
    if (lane == 2) return 0;
    if (r.handle != (uint64_t)handle || !r.route || !r.length || r.length > cap)
        return KHOR_TRANSPORT_MALFORMED;
    for (uint32_t index = 0, offset = 0; offset < r.length; index++) {
        KhorTransportPage page = khor_transport_page(handle, r.route, r.sequence, index);
        if (page.code) return page.code;
        uint32_t remaining = r.length - offset;
        if (page.length != (remaining < sizeof page.bytes ? remaining : sizeof page.bytes))
            return KHOR_TRANSPORT_MALFORMED;
        (*env)->SetByteArrayRegion(env, output, offset, page.length, (const jbyte *)page.bytes);
        if ((*env)->ExceptionCheck(env)) return KHOR_TRANSPORT_MALFORMED;
        offset += page.length;
    }
    return (jint)r.length;
}
