#pragma once
#include "Session.h"

typedef void (*ExactCanvasWake)(size_t);
void *exact_host_canvas_session(const uint8_t *, size_t, uint64_t, float, float, float,
                               ExactStyledMeasure, void *, double, size_t,
                               ExactCanvasWake, ExactCanvasWake);
typedef struct ExactCanvasRow {
    uint32_t node, generation;
    float x, y, width, height;
    double scale;
    uint32_t reset;
} ExactCanvasRow;

typedef struct ExactCanvasCommand {
    uint32_t op;
    double operands[6];
} ExactCanvasCommand;

void *exact_canvas_take(void *);
const void * _Nonnull exact_canvas_scene(const void *, size_t *, bool *);
const ExactCanvasCommand *exact_canvas_row(const void *, size_t, ExactCanvasRow *, size_t *);
const uint8_t *exact_canvas_row_error(const void *, size_t, size_t *);
void exact_canvas_free(void *);
bool exact_canvas_settle(void *, const ExactSceneAcknowledgement *, bool);
uint32_t exact_canvas_backing_limit(uint64_t, uint64_t, uint64_t, uint64_t);
bool exact_canvas_appearance(void *, bool);
uint32_t exact_canvas_test_node(void *, const uint8_t *, size_t);
void exact_canvas_work(const void *, size_t *);
bool exact_canvas_apply_drawing(void *, void *, const void *, bool);
ExactShownIdentity *exact_canvas_shown_identity(void *);
bool exact_canvas_shown_identity_same(const ExactShownIdentity *, const ExactShownIdentity *);
void exact_canvas_shown_identity_release(ExactShownIdentity *);
bool exact_canvas_post_press(void *, const ExactSceneTarget *, const ExactShownIdentity *, bool *);
bool exact_canvas_post_text(void *, const ExactSceneTarget *, const ExactShownIdentity *,
                            const uint8_t *, size_t, bool *);
bool exact_canvas_post_native(void *, const ExactSceneTarget *, const ExactShownIdentity *,
                              uint32_t, uint64_t, const uint8_t *, size_t, bool *);
bool exact_canvas_run_native(void *, bool *);
