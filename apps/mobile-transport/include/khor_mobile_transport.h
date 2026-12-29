#ifndef KHOR_MOBILE_TRANSPORT_H
#define KHOR_MOBILE_TRANSPORT_H
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Serialized background calls only. The renderer itself stays on the UI thread.
 * Header and response schema are versioned together. Every byte is copied. */
#define KHOR_TRANSPORT_VERSION 1
#define KHOR_TRANSPORT_REJECTED (-1)
#define KHOR_TRANSPORT_STALE (-2)
#define KHOR_TRANSPORT_BUSY (-3)
#define KHOR_TRANSPORT_MALFORMED (-4)
#define KHOR_TRANSPORT_REVOKED (-5)
#define KHOR_TRANSPORT_UNCONFIRMED (-6)
#define KHOR_TRANSPORT_UNAVAILABLE (-7)
#define KHOR_TRANSPORT_STALE_TASK (-8)
/* File operation refused by executor. Independent of terminal access. */
#define KHOR_TRANSPORT_FILE_DENIED (-9)
typedef struct KhorTransportRequest {
    uint32_t length;
    uint8_t bytes[8192];
} KhorTransportRequest;

typedef struct KhorTransportReply {
    int32_t code;
    uint32_t length;
    uint64_t handle;
    uint64_t route;
    uint64_t sequence;
    uint64_t pending;
} KhorTransportReply;

typedef struct KhorTransportPage {
    int32_t code;
    uint32_t length;
    uint8_t bytes[4096];
} KhorTransportPage;

/* Code 0 is success. Other values indicate a failed call. A pending number
 * means only that numbered receipt may be queried. Never resubmit input. */
KhorTransportPage khor_transport_directory(KhorTransportRequest request);
/* Optional Launch.epoch enables a single short-lived Task channel. The
 * value is local lifecycle state, never a credential. Invalidate on path,
 * selection, pairing or application state changes. These two calls do no I/O. */
uint64_t khor_transport_task_epoch(void);
void khor_transport_task_reset(void);
/* OS event only, safe on the UI callback thread. No I/O, RPC or route change.
   Existing opted-in transports receive a coalesced native network-change hint. */
void khor_transport_network_changed(void);
/* Task op=creator adds only kind=choices/prepare/lookup. It pins the original
 * Submit origin, completed Run receipt (request/revision/operation/id), artifact
 * and input version. prepare requires confirmed=true and one stable manifest
 * request; an unknown result may only lookup that original request. It cannot
 * grant, approve, dispatch or send generic coordination/admin actions. */
KhorTransportPage khor_transport_task(KhorTransportRequest request);
KhorTransportReply khor_transport_open(KhorTransportRequest request);
KhorTransportReply khor_transport_call(uint64_t handle, uint64_t route, KhorTransportRequest request);
KhorTransportPage khor_transport_page(uint64_t handle, uint64_t route, uint64_t sequence, uint32_t index);
int32_t khor_transport_close(uint64_t handle);

#ifdef __cplusplus
}
#endif
#endif
