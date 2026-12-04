#pragma once

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct ExactHermesRt ExactHermesRt;

// Status codes returned by the Thin Hermes C++17 bridge.
enum ExactHermesStatus {
  EXACT_HERMES_OK = 0,
  EXACT_HERMES_OOM = 1,
  EXACT_HERMES_TIMEOUT = 2,
  EXACT_HERMES_JS_ERROR = 3,
  EXACT_HERMES_UNSETTLED_PROMISE = 4,
  EXACT_HERMES_UNKNOWN_EXPORT = 5,
  EXACT_HERMES_INTERNAL_ERROR = 6,
  EXACT_HERMES_UNKNOWN_POST_EXPORT = 7,
  EXACT_HERMES_BAD_REPLY = 8,
};

// Direct binary value wire tags shared between Rust and C++ (no JSON double-serialization).
enum ExactWireTag {
  EXACT_WIRE_UNIT = 0,
  EXACT_WIRE_BOOL = 1,
  EXACT_WIRE_F64 = 2,
  EXACT_WIRE_STR = 3,
  EXACT_WIRE_ARRAY = 4,
  EXACT_WIRE_OBJECT = 5,
  EXACT_WIRE_RECORD = 6,
  EXACT_WIRE_OPTION = 7,
};

typedef struct ExactBytesOut {
  uint8_t* ptr;
  size_t len;
  size_t cap;
} ExactBytesOut;

typedef void (*ExactConsoleFn)(
    void* ctx,
    const uint8_t* level,
    size_t level_len,
    const uint8_t* msg,
    size_t msg_len);

// Fill caller buffer with session-owned randomness; returns 0 on success.
typedef int32_t (*ExactRandomBytesFn)(
    void* ctx,
    uint8_t* out_buf,
    size_t len,
    char* err_buf,
    size_t err_cap);

// Write a 36-byte RFC 4122 v4 UUID into out_uuid; returns length or <0 on error.
typedef int32_t (*ExactRandomUuidFn)(
    void* ctx,
    uint8_t* out_uuid,
    size_t out_cap,
    char* err_buf,
    size_t err_cap);

// Compute SHA-256/384/512 digest into out_buf (up to 64 bytes); returns length or <0 on error.
typedef int32_t (*ExactShaDigestFn)(
    void* ctx,
    const uint8_t* alg,
    size_t alg_len,
    const uint8_t* data,
    size_t data_len,
    uint8_t* out_buf,
    size_t out_cap,
    char* err_buf,
    size_t err_cap);

// Parse WHATWG URL into 9 length-prefixed UTF-8 strings written via ExactBytesOut.
typedef int32_t (*ExactUrlParseFn)(
    void* ctx,
    const uint8_t* input,
    size_t input_len,
    const uint8_t* base,
    size_t base_len,
    bool has_base,
    ExactBytesOut* out_parts,
    char* err_buf,
    size_t err_cap);

typedef struct ExactHostCallbacks {
  void* ctx;
  ExactConsoleFn console_fn;
  ExactConsoleFn diagnostic_fn;
  ExactRandomBytesFn random_bytes_fn;
  ExactRandomUuidFn random_uuid_fn;
  ExactShaDigestFn sha_digest_fn;
  ExactUrlParseFn url_parse_fn;
} ExactHostCallbacks;

// Allocate a fresh isolated Thin Hermes runtime with installed host hooks.
// A nonempty shapes buffer declares the argument and reply shapes for its calls.
ExactHermesRt* exact_hermes_create(
    size_t max_heap_bytes,
    bool disable_eval,
    bool enable_detach,
    ExactHostCallbacks callbacks,
    const uint8_t* shapes,
    size_t shapes_len,
    char* err_buf,
    size_t err_cap);

#ifdef EXACT_HERMES_WIRE_TEST
typedef struct ExactWireWork {
  size_t names;
  size_t identifiers;
  size_t reads;
  size_t writes;
  size_t schema_rows;
  size_t intrinsics;
  size_t diagnostic_records;
  size_t diagnostic_scans;
  size_t diagnostic_keys;
  uint8_t seed;
} ExactWireWork;
void exact_hermes_test_wire(ExactHermesRt* rt, ExactWireWork* work);
#endif

bool exact_hermes_destroy(ExactHermesRt* rt);

bool exact_hermes_bytecode_sanity_check(const uint8_t* hbc, size_t len);

// Thread-safe runaway watchdog interrupt.
void exact_hermes_trigger_timeout(ExactHermesRt* rt);

// Evaluate precompiled .hbc bytecode in the runtime.
int32_t exact_hermes_eval_hbc(
    ExactHermesRt* rt,
    const uint8_t* hbc,
    size_t hbc_len,
    const char* source_url,
    char* err_buf,
    size_t err_cap);

// Invoke the prelude initializer function returned by V1_PRELUDE_JS.
int32_t exact_hermes_run_prelude(
    ExactHermesRt* rt,
    const uint8_t* prelude_hbc,
    size_t prelude_len,
    bool freeze_intrinsics,
    char* err_buf,
    size_t err_cap);

// Invoke an export on globalThis.__exact_exports with binary-encoded arguments,
// drain microtasks, and binary-encode the settled return value into out_value.
// reply_tags, when present, supplies one tag per depth (0 through 64) for a
// declared reply without a registered shape. BAD_REPLY places UTF-8 in out_value.
int32_t exact_hermes_call_export(
    ExactHermesRt* rt,
    const uint8_t* export_name,
    size_t export_name_len,
    const uint8_t* args_wire,
    size_t args_wire_len,
    const uint8_t* reply_tags,
    ExactBytesOut* out_value,
    char* err_buf,
    size_t err_cap);

// Invoke export with a borrowed external ArrayBuffer that is deterministically detached
// before return, optionally invoking post_export afterward.
int32_t exact_hermes_call_with_detached_buffer(
    ExactHermesRt* rt,
    const uint8_t* export_name,
    size_t export_name_len,
    const uint8_t* post_export,
    size_t post_export_len,
    const uint8_t* payload,
    size_t payload_len,
    ExactBytesOut* out_value,
    char* err_buf,
    size_t err_cap);

// Exercise carrier-supplied external ArrayBuffer allocation (for cumulative OOM containment tests).
int32_t exact_hermes_push_carrier_buffers(
    ExactHermesRt* rt,
    size_t count,
    size_t chunk_bytes,
    char* err_buf,
    size_t err_cap);

void exact_hermes_bytes_free(ExactBytesOut* out);
uint8_t* exact_hermes_bytes_alloc(ExactBytesOut* out, size_t len);

#ifdef __cplusplus
}
#endif
