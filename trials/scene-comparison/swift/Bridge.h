#include "Records.h"
void *sc_create(const char *, float, float);
void *sc_initial(void *);
void *sc_event(void *, uint32_t, uint32_t, const char *, uint32_t);
void sc_free(void *);
void sc_release(void *);
size_t sc_count(const void *);
size_t sc_removed_count(const void *);
uint32_t sc_removed(const void *, size_t);
size_t sc_retained(const void *);
size_t sc_shared_bytes(const void *);
