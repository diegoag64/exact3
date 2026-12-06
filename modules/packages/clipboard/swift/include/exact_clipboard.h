// C ABI of the shared Rust clipboard sanitizer; `src/ffi.rs` states the contract.
// A sanitize call writes a Rust-owned buffer to `out` on status 0, which the caller
// returns with `exact_clipboard_buffer_free`; on any other status `out` is empty.
#ifndef EXACT_CLIPBOARD_H
#define EXACT_CLIPBOARD_H

#include <stddef.h>
#include <stdint.h>

typedef struct ExactClipboardBuffer {
  uint8_t *ptr;
  size_t len;
} ExactClipboardBuffer;

int32_t exact_clipboard_sanitize_html(const uint8_t *input, size_t len, ExactClipboardBuffer *out);
int32_t exact_clipboard_sanitize_png(const uint8_t *input, size_t len, ExactClipboardBuffer *out);
void exact_clipboard_buffer_free(ExactClipboardBuffer *buffer);
const char *exact_clipboard_status_code(int32_t status);

#endif
