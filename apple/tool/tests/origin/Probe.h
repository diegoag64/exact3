
typedef struct {
    uint64_t writer, main, notifications, settled, certifications, opened_ns, blocked;
    uint64_t epoch, strict, head, waiting;
    uint64_t blocked_edit, held_reads;
} ExactOriginProbe;
void exact_origin_probe_attempt(const ExactOriginAttempt *, ExactOriginProbe *);
void exact_origin_probe_live(void *, ExactOriginProbe *);
void exact_origin_probe_open_main(const ExactOriginAttempt *, const char *);
void exact_origin_probe_hold_open(const ExactOriginAttempt *, bool);
void exact_origin_probe_hold_covering_reads(void *, bool);
void exact_origin_probe_hold_edit(void *, bool);
void exact_origin_probe_store_on_edit(void *, const char *);
typedef struct ExactOriginProbeKept ExactOriginProbeKept;
ExactOriginProbeKept *exact_origin_probe_keep(void *);
void exact_origin_probe_finish(ExactOriginProbeKept *, ExactOriginProbe *);
