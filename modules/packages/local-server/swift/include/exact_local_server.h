// C ABI of `@exact/local-server`'s shared Rust loopback core (`src/ffi.rs`).
// One session is one opaque handle: create it, use it, and free it once through its slot.
#ifndef EXACT_LOCAL_SERVER_H
#define EXACT_LOCAL_SERVER_H

#include <stdint.h>

typedef struct ExactLocalServerHandle ExactLocalServerHandle;

/// One bound listener: its session-scoped id, its port, and its address family (4 or 6).
typedef struct ExactListenerRecord {
  uint64_t listener_id;
  uint16_t port;
  uint8_t family;
} ExactListenerRecord;

/// The loopback literal a listener binds: `127.0.0.1`, `::1`, or `localhost` (`127.0.0.1`).
#define EXACT_LOOPBACK_IPV4 0
#define EXACT_LOOPBACK_IPV6 1
#define EXACT_LOOPBACK_LOCALHOST 2

typedef int32_t ExactLocalServerStatus;
#define EXACT_LOCAL_SERVER_OK 0
#define EXACT_LOCAL_SERVER_NULL_HANDLE 1
#define EXACT_LOCAL_SERVER_NON_LOOPBACK_HOST 2
#define EXACT_LOCAL_SERVER_BIND_FAILED 3
#define EXACT_LOCAL_SERVER_UNKNOWN_LISTENER 4
#define EXACT_LOCAL_SERVER_NULL_RECORD 5

ExactLocalServerHandle *exact_local_server_session_create(void);

ExactLocalServerStatus exact_local_server_bind_loopback(
    const ExactLocalServerHandle *handle, uint8_t host, uint16_t port, ExactListenerRecord *out);

ExactLocalServerStatus exact_local_server_close_listener(
    const ExactLocalServerHandle *handle, uint64_t listener_id);

/// Frees `*slot` and nulls it; a null slot or a null handle is a no-op.
void exact_local_server_session_destroy(ExactLocalServerHandle **slot);

#endif
