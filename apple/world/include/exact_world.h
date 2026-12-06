/* iOS UIKit World Host C ABI (LLP 1187.000 U1-U3). */
#ifndef EXACT_WORLD_H
#define EXACT_WORLD_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct ExactWorldHandle ExactWorldHandle;
typedef void (*ExactWorldWakeFn)(uintptr_t context);

typedef struct ExactWorldAnchor {
    uint32_t id;
    float screen_x;
    float screen_y;
    float depth;
    bool visible;
} ExactWorldAnchor;

typedef struct ExactWorldHaptic {
    uint8_t kind;
    float intensity;
    float sharpness;
} ExactWorldHaptic;

/* Mounts the world the app's world table names for surface_name, or returns
   null for a refusal. save_dir, if not null, is a directory of the app's: the
   world's save is read from it on the world's thread and each new save is
   written there whole, beside one refused save kept aside (A14). A refusal
   after the mount returns is told through exact_world_take_refusal. */
ExactWorldHandle *exact_world_mount(
    const uint8_t *surface_name,
    size_t surface_name_len,
    const uint8_t *save_dir,
    size_t save_dir_len,
    void *metal_layer,
    uint32_t width_px,
    uint32_t height_px,
    float scale,
    uintptr_t wake_context,
    ExactWorldWakeFn wake_signal,
    ExactWorldWakeFn wake_release);

void exact_world_resize(
    ExactWorldHandle *handle,
    uint32_t width_px,
    uint32_t height_px,
    float scale);

void exact_world_pointer(
    ExactWorldHandle *handle,
    uint8_t phase,
    double x,
    double y,
    double timestamp_s);

void exact_world_key(
    ExactWorldHandle *handle,
    const uint8_t *code,
    size_t code_len,
    bool down,
    double timestamp_s);

bool exact_world_post_message(
    ExactWorldHandle *handle,
    const uint8_t *text,
    size_t text_len);

size_t exact_world_take_record(
    ExactWorldHandle *handle,
    uint8_t *out_buf,
    size_t out_cap);

size_t exact_world_take_anchors(
    ExactWorldHandle *handle,
    ExactWorldAnchor *out_buf,
    size_t out_cap);

size_t exact_world_take_haptics(
    ExactWorldHandle *handle,
    ExactWorldHaptic *out_buf,
    size_t out_cap);

/* Copies the oldest refusal not yet taken into out_buf and returns its UTF-8
   length, cut to whole characters that fit; 0 when none waits. */
size_t exact_world_take_refusal(
    ExactWorldHandle *handle,
    uint8_t *out_buf,
    size_t out_cap);

/* Whether the world has ended, its mount refused or retired: the handle then
   only closes. */
bool exact_world_ended(ExactWorldHandle *handle);

uint64_t exact_world_frame_count(ExactWorldHandle *handle);

void exact_world_set_visible(ExactWorldHandle *handle, bool visible);
void exact_world_set_suspended(ExactWorldHandle *handle, bool suspended);
void exact_world_close(ExactWorldHandle *handle);

#ifdef __cplusplus
}
#endif

#endif
