#include <jni.h>
#include <stdint.h>
#include "khor_mobile_ffi.h"

_Static_assert(KHOR_MOBILE_ABI_VERSION == 2, "Expected scoped mobile ABI");
#define API(name) JNICALL Java_dev_khor_rebuild_terminal_Ghostty_##name
#define ARGS JNIEnv *env, jclass cls

JNIEXPORT jlong API(create)(ARGS, jint cols, jint lines) {
    if (cols <= 0 || lines <= 0) return 0;
    return (jlong)khor_mobile_create((uint32_t)cols, (uint32_t)lines);
}

JNIEXPORT void API(destroy)(ARGS, jlong h) { khor_mobile_destroy(h); }
JNIEXPORT jint API(attach)(ARGS, jlong h, jlong a) { return khor_mobile_attach(h, a); }
JNIEXPORT jint API(detach)(ARGS, jlong h, jlong a) { return khor_mobile_detach_for(h, a); }
JNIEXPORT jint API(resume)(ARGS, jlong h, jlong a) { return khor_mobile_finish_reconnect(h, a); }
JNIEXPORT jint API(lifecycle)(ARGS, jlong h, jboolean active) {
    return khor_mobile_set_lifecycle(h, active ? KHOR_MOBILE_FOREGROUND : KHOR_MOBILE_BACKGROUND);
}
JNIEXPORT jint API(access)(ARGS, jlong h, jlong a, jboolean write) {
    return khor_mobile_set_access_for(h, a, write ? KHOR_MOBILE_CONTROL : KHOR_MOBILE_OBSERVE);
}

JNIEXPORT jint API(scroll)(ARGS, jlong h, jlong a, jint lines) {
    return lines ? khor_mobile_scroll(h, a, lines) : khor_mobile_scroll_to_bottom(h, a);
}
JNIEXPORT jint API(resize)(ARGS, jlong h, jlong a, jint cols, jint lines) {
    if (cols <= 0 || lines <= 0) return KHOR_MOBILE_INVALID_ARGUMENT;
    int code = khor_mobile_resize(h, a, (uint32_t)cols, (uint32_t)lines);
    // The current PTY wire contract does not accept resize events.
    return code ? code : khor_mobile_clear_queue_for(h, a, KHOR_MOBILE_QUEUE_RESIZE);
}

static uint64_t pack(const jbyte *bytes, unsigned len) {
    uint64_t value = 0;
    for (unsigned i = 0; i < len; i++) value |= (uint64_t)(uint8_t)bytes[i] << (8 * i);
    return value;
}

JNIEXPORT jint API(feed)(ARGS, jlong h, jlong a, jbyteArray bytes) {
    jsize size = bytes ? (*env)->GetArrayLength(env, bytes) : 0;
    if (size <= 0 || size > 65536) return KHOR_MOBILE_INVALID_ARGUMENT;
    jbyte buffer[1024];
    for (jsize i = 0; i < size;) {
        jsize count = size - i > 1024 ? 1024 : size - i;
        (*env)->GetByteArrayRegion(env, bytes, i, count, buffer);
        if ((*env)->ExceptionCheck(env)) return KHOR_MOBILE_INTERNAL_ERROR;
        for (jsize pos = 0; pos < count; pos += 8) {
            uint8_t len = count - pos > 8 ? 8 : count - pos;
            int rc = khor_mobile_feed_chunk(h, a, pack(buffer + pos, len), len);
            if (rc) return rc;
        }
        i += count;
    }
    // Replies belong to the execution host. Never submit them as keystrokes.
    return khor_mobile_clear_queue_for(h, a, KHOR_MOBILE_QUEUE_RESPONSE);
}

JNIEXPORT jbyteArray API(input)(ARGS, jlong h, jlong a, jbyteArray bytes) {
    jsize size = bytes ? (*env)->GetArrayLength(env, bytes) : 0;
    if (size <= 0 || size > 1024) return NULL;
    jbyte buffer[1024];
    (*env)->GetByteArrayRegion(env, bytes, 0, size, buffer);
    if ((*env)->ExceptionCheck(env)) return NULL;
    KhorMobileStatus state = khor_mobile_status(h);
    if (state.code || state.authority != (uint64_t)a || state.pending_input != 0) return NULL;
    for (jsize i = 0; i < size; i += 8) {
        uint8_t len = size - i > 8 ? 8 : size - i;
        if (khor_mobile_send_input(h, a, pack(buffer + i, len), len)) goto rejected;
    }
    // Publish at most one complete, immutable transport command. No partial
    // delivery, retry queue or crossing an authority boundary on rejection.
    jsize count = 0;
    state = khor_mobile_status(h);
    if (state.code || state.authority != (uint64_t)a || state.pending_input > 128) goto rejected;
    for (uint32_t i = 0; i < state.pending_input; i++) {
        int len = khor_mobile_pending_message_len_for(h, a, KHOR_MOBILE_QUEUE_INPUT, i);
        if (len <= 0 || len > size - count) goto rejected;
        for (int j = 0; j < len; j++) {
            int b = khor_mobile_pending_message_byte_for(h, a, KHOR_MOBILE_QUEUE_INPUT, i, j);
            if (b < 0 || b > 255) goto rejected;
            buffer[count++] = (jbyte)b;
        }
    }
    if (count != size) goto rejected;
    if (khor_mobile_clear_queue_for(h, a, KHOR_MOBILE_QUEUE_INPUT)) return NULL;
    jbyteArray packet = (*env)->NewByteArray(env, count);
    if (packet) (*env)->SetByteArrayRegion(env, packet, 0, count, buffer);
    return packet;
rejected:
    khor_mobile_clear_queue_for(h, a, KHOR_MOBILE_QUEUE_INPUT);
    return NULL;
}

JNIEXPORT jbyteArray API(frame)(ARGS, jlong h, jlong a, jboolean dark, jlongArray capture) {
    KhorMobileFrame frame = khor_mobile_frame(h, a, dark);
    if (frame.code || frame.byte_count > 4 * 1024 * 1024 || !frame.generation) return NULL;
    if (!capture || (*env)->GetArrayLength(env, capture) != 2) return NULL;
    jlong meta[] = {(jlong)frame.generation, (jlong)(frame.flags >> 8)};
    (*env)->SetLongArrayRegion(env, capture, 0, 2, meta);
    if ((*env)->ExceptionCheck(env)) return NULL;
    jbyteArray result = (*env)->NewByteArray(env, (jsize)frame.byte_count);
    if (!result) return NULL;
    for (uint32_t offset = 0, i = 0; offset < frame.byte_count; i++) {
        KhorMobilePage page = khor_mobile_frame_page(h, a, frame.generation, i);
        if (page.code || !page.count || page.count > sizeof page.bytes ||
                page.count > frame.byte_count - offset) return NULL;
        (*env)->SetByteArrayRegion(env, result, offset, page.count, (const jbyte *)page.bytes);
        if ((*env)->ExceptionCheck(env)) return NULL;
        offset += page.count;
    }
    return result;
}

JNIEXPORT jbyteArray API(click)(ARGS, jlong h, jlong a, jlong g, jint col, jint row) {
    if (col < 0 || row < 0) return NULL;
    KhorMobilePage page = khor_mobile_primary_click(h, a, g, (uint32_t)col, (uint32_t)row);
    if (page.code || !page.count || page.count > sizeof(page.bytes)) return NULL;
    jbyteArray bytes = (*env)->NewByteArray(env, (jsize)page.count);
    if (bytes) (*env)->SetByteArrayRegion(env, bytes, 0, (jsize)page.count, (const jbyte *)page.bytes);
    return bytes;
}

JNIEXPORT jint API(metrics)(ARGS, jlong h, jlong a, jint w, jint height) {
    return khor_mobile_cell_pixels(h, a, (uint32_t)w, (uint32_t)height);
}

JNIEXPORT jlongArray API(image)(ARGS, jlong h, jlong a, jlong g, jint i, jfloatArray dest) {
    KhorMobileImage image = khor_mobile_image(h, a, g, i);
    if (image.code || !dest || (*env)->GetArrayLength(env, dest) != 4) return NULL;
    jfloat rect[] = {image.x, image.y, image.w, image.h};
    (*env)->SetFloatArrayRegion(env, dest, 0, 4, rect);
    if ((*env)->ExceptionCheck(env)) return NULL;
    jlong meta[] = {(jlong)image.pixels_id, image.plane, image.width, image.height,
                    image.sx, image.sy, image.sw, image.sh};
    jlongArray result = (*env)->NewLongArray(env, 8);
    if (result) (*env)->SetLongArrayRegion(env, result, 0, 8, meta);
    return result;
}

JNIEXPORT jintArray API(pixels)(ARGS, jlong h, jlong a, jlong g, jint i) {
    KhorMobileImage image = khor_mobile_image(h, a, g, i);
    if (image.code || !image.width || !image.height || image.width > 4096 ||
        image.height > 4096 || image.width * image.height > 2500000) return NULL;
    uint32_t count = image.width * image.height;
    jintArray result = (*env)->NewIntArray(env, (jsize)count);
    if (!result) return NULL;
    for (uint32_t offset = 0, n = 0; offset < count; n++) {
        KhorMobilePage page = khor_mobile_image_page(h, a, g, i, n);
        if (page.code || !page.count || page.count % 4 || page.count > sizeof page.bytes ||
            page.count / 4 > count - offset) return NULL;
        jint argb[sizeof page.bytes / 4];
        for (uint32_t j = 0; j < page.count / 4; ++j) {
            const uint8_t *p = page.bytes + j * 4;
            argb[j] = (jint)(((uint32_t)p[3] << 24) | (p[0] << 16) | (p[1] << 8) | p[2]);
        }
        (*env)->SetIntArrayRegion(env, result, (jsize)offset, (jsize)(page.count / 4), argb);
        if ((*env)->ExceptionCheck(env)) return NULL;
        offset += page.count / 4;
    }
    return result;
}

JNIEXPORT jintArray API(theme)(ARGS, jboolean dark) {
    KhorMobileTheme theme = khor_mobile_theme(dark, 1);
    jint values[] = {(jint)theme.canvas, (jint)theme.ink, (jint)theme.accent, theme.gap, theme.body,
                     (jint)theme.muted, (jint)theme.fill, theme.caption, theme.pane_head};
    jintArray result = (*env)->NewIntArray(env, 9);
    if (result) (*env)->SetIntArrayRegion(env, result, 0, 9, values);
    return result;
}
