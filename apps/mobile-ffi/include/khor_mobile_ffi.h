#ifndef KHOR_MOBILE_FFI_H
#define KHOR_MOBILE_FFI_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

enum {
    KHOR_MOBILE_OK = 0,
    KHOR_MOBILE_REJECTED = 1,
    KHOR_MOBILE_INVALID_HANDLE = -1,
    KHOR_MOBILE_INVALID_ARGUMENT = -2,
    KHOR_MOBILE_STALE_AUTHORITY = -3,
    KHOR_MOBILE_INTERNAL_ERROR = -4,
    KHOR_MOBILE_NOT_FOUND = -5,
};

enum {
    KHOR_MOBILE_FOREGROUND = 0,
    KHOR_MOBILE_BACKGROUND = 1,
    KHOR_MOBILE_OBSERVE = 0,
    KHOR_MOBILE_CONTROL = 1,
};

enum {
    KHOR_MOBILE_QUEUE_INPUT = 0,
    KHOR_MOBILE_QUEUE_RESPONSE = 1,
    KHOR_MOBILE_QUEUE_RESIZE = 2,
};

typedef struct KhorMobileStatus {
    int32_t code;
    uint8_t lifecycle;
    uint8_t connection;
    uint8_t access;
    uint8_t reserved;
    uint64_t authority;
    uint32_t columns;
    uint32_t lines;
    uint32_t pending_input;
    uint32_t pending_response;
    uint32_t pending_resize;
} KhorMobileStatus;

uint64_t khor_mobile_create(uint32_t columns, uint32_t lines);
void khor_mobile_destroy(uint64_t handle);
KhorMobileStatus khor_mobile_status(uint64_t handle);
int32_t khor_mobile_attach(uint64_t handle, uint64_t authority);
int32_t khor_mobile_detach(uint64_t handle);
int32_t khor_mobile_set_lifecycle(uint64_t handle, uint8_t lifecycle);
int32_t khor_mobile_set_access(uint64_t handle, uint8_t access);
int32_t khor_mobile_begin_reconnect(uint64_t handle);
int32_t khor_mobile_finish_reconnect(uint64_t handle, uint64_t authority);
int32_t khor_mobile_feed_chunk(uint64_t handle, uint64_t authority, uint64_t packed, uint8_t len);
int32_t khor_mobile_send_input(uint64_t handle, uint64_t authority, uint64_t packed, uint8_t len);
int32_t khor_mobile_resize(uint64_t handle, uint64_t authority, uint32_t columns, uint32_t lines);
int32_t khor_mobile_pending_message_len(uint64_t handle, uint8_t queue, uint32_t index);
int32_t khor_mobile_pending_message_byte(uint64_t handle, uint8_t queue, uint32_t message, uint32_t byte);
int32_t khor_mobile_clear_queue(uint64_t handle, uint8_t queue);

#ifdef __cplusplus
}
#endif

#endif /* KHOR_MOBILE_FFI_H */
