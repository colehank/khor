#ifndef KHOR_MOBILE_FFI_H
#define KHOR_MOBILE_FFI_H

#include <stdint.h>

#define KHOR_MOBILE_ABI_VERSION 2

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

/* One sparse frame, <= 4 MiB. Flags: 1 application cursor, 2 bracketed paste,
 * 4 alternate screen. flags >> 8 is the number of image placements (0..512). Coordinates start at zero. All colors are 0xRRGGBBAA.
 * Concatenate pages in order, then decode records until byte_count is consumed.
 * Little-endian record: row:u16, column:u16, width:u8, style:u8 (1 bold, 2 cursor),
 * foreground:u32, background:u32, UTF-8 length:u16, UTF-8 bytes. Empty canvas
 * cells are omitted. Captures and state changes invalidate older pages. */
typedef struct KhorMobileFrame {
    int32_t code;
    uint32_t columns, lines, flags;
    uint64_t generation;
    uint32_t byte_count, reserved;
} KhorMobileFrame;

typedef struct KhorMobilePage {
    int32_t code;
    uint32_t count;
    uint8_t bytes[1024];
} KhorMobilePage;

/* Same authority and frame generation as sparse text. Source rectangle is
 * in pixels, destination in cells. Plane 0 below backgrounds, 1 below text,
 * 2 above text. Pixels are RGBA8, <= 10,000,000 bytes per capture (unique
 * images). pixels_id is a cache key only, never an access grant. */
typedef struct KhorMobileImage {
    int32_t code;
    uint32_t plane;
    uint64_t pixels_id;
    uint32_t width, height, sx, sy, sw, sh;
    float x, y, w, h;
} KhorMobileImage;

KhorMobileImage khor_mobile_image(uint64_t handle, uint64_t authority, uint64_t generation, uint32_t index);
KhorMobilePage khor_mobile_image_page(uint64_t handle, uint64_t authority, uint64_t generation, uint32_t index, uint32_t page);
/* Encode only. Submit nonempty bytes through the normal input path. */
KhorMobilePage khor_mobile_primary_click(uint64_t handle, uint64_t authority, uint64_t generation, uint32_t column, uint32_t row);
int32_t khor_mobile_cell_pixels(uint64_t handle, uint64_t authority, uint32_t width, uint32_t height);

typedef struct KhorMobileTheme {
    uint32_t canvas, ink, muted, accent, fill;
    uint16_t gap, body, caption, pane_head;
} KhorMobileTheme;

KhorMobileTheme khor_mobile_theme(uint8_t dark, uint8_t compact);
KhorMobileFrame khor_mobile_frame(uint64_t handle, uint64_t authority, uint8_t dark);
KhorMobilePage khor_mobile_frame_page(uint64_t handle, uint64_t authority, uint64_t generation, uint32_t index);
int32_t khor_mobile_scroll(uint64_t handle, uint64_t authority, int32_t lines);
int32_t khor_mobile_scroll_to_bottom(uint64_t handle, uint64_t authority);

/* A newly attached authority is read-only until explicitly granted control. */
uint64_t khor_mobile_create(uint32_t columns, uint32_t lines);
void khor_mobile_destroy(uint64_t handle);
KhorMobileStatus khor_mobile_status(uint64_t handle);
int32_t khor_mobile_attach(uint64_t handle, uint64_t authority);
int32_t khor_mobile_detach_for(uint64_t handle, uint64_t authority);
int32_t khor_mobile_set_lifecycle(uint64_t handle, uint8_t lifecycle);
int32_t khor_mobile_set_access_for(uint64_t handle, uint64_t authority, uint8_t access);
int32_t khor_mobile_begin_reconnect_for(uint64_t handle, uint64_t authority);
int32_t khor_mobile_finish_reconnect(uint64_t handle, uint64_t authority);
int32_t khor_mobile_feed_chunk(uint64_t handle, uint64_t authority, uint64_t packed, uint8_t len);
int32_t khor_mobile_send_input(uint64_t handle, uint64_t authority, uint64_t packed, uint8_t len);
int32_t khor_mobile_resize(uint64_t handle, uint64_t authority, uint32_t columns, uint32_t lines);
int32_t khor_mobile_pending_message_len_for(uint64_t handle, uint64_t authority, uint8_t queue, uint32_t index);
int32_t khor_mobile_pending_message_byte_for(uint64_t handle, uint64_t authority, uint8_t queue, uint32_t message, uint32_t byte);
int32_t khor_mobile_clear_queue_for(uint64_t handle, uint64_t authority, uint8_t queue);

#ifdef __cplusplus
}
#endif

#endif /* KHOR_MOBILE_FFI_H */
