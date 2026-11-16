#include <stdint.h>
#include <stddef.h>
#include <stdbool.h>
void *exact_host_create(void);
void exact_host_free(void *);
const uint8_t *exact_host_begin(void *, void *, const uint8_t *, size_t, size_t *);
const uint8_t *exact_host_end(void *, void *, const uint8_t *, size_t, bool, uint64_t, uint64_t, size_t *);
