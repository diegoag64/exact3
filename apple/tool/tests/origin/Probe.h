
typedef struct {
    uint64_t writer, main, notifications, settled, certifications, opened_ns, blocked;
} ExactOriginProbe;
void exact_origin_probe_attempt(const ExactOriginAttempt *, ExactOriginProbe *);
void exact_origin_probe_live(void *, ExactOriginProbe *);
void exact_origin_probe_open_main(const ExactOriginAttempt *, const char *);
void exact_origin_probe_hold_open(const ExactOriginAttempt *, bool);
typedef struct ExactOriginProbeKept ExactOriginProbeKept;
ExactOriginProbeKept *exact_origin_probe_keep(void *);
void exact_origin_probe_finish(ExactOriginProbeKept *, ExactOriginProbe *);
