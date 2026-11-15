#include <sys/sysctl.h>
#include <sys/types.h>
#include <unistd.h>
#include "Clock.h"

double exact_process_start(void) {
    struct kinfo_proc info;
    size_t size = sizeof(info);
    int name[] = {CTL_KERN, KERN_PROC, KERN_PROC_PID, getpid()};
    if (sysctl(name, 4, &info, &size, NULL, 0) != 0 || size != sizeof(info)) return -1;
    return info.kp_proc.p_starttime.tv_sec + info.kp_proc.p_starttime.tv_usec / 1000000.0;
}
