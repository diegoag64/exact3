#pragma once
#include <stddef.h>
#include <stdbool.h>
#include "Scene.h"

typedef void (*ExactMeasure)(const uint8_t *, size_t, float, float, ExactSceneMetrics *);
void *exact_session_create(const uint8_t *, size_t, uint64_t, float, float, float, ExactMeasure);
bool exact_session_open(void *, const uint8_t *, size_t);
bool exact_session_resize(void *, float, float, float);
const uint8_t *exact_session_error(const void *, size_t *);
void *exact_session_take(void *);
void exact_session_free(void *);
const ExactSceneHeader *exact_revision_header(const void *);
const ExactSceneNode *exact_revision_nodes(const void *);
const uint8_t *exact_revision_utf8(const void *);
void exact_revision_release(void *);
uint32_t exact_session_site(const void *, uint32_t);
