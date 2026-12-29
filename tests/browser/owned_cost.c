/* QA only. Same public proc_pid_rusage API as tests/desktop/owned-memory.c.
 * Exactly one supplied PID, no task port, inventory, entitlement or privilege. */
#include <libproc.h>
#include <mach/mach_time.h>
#include <sys/resource.h>
#include <time.h>
#include <errno.h>
#include <limits.h>
#include <stdlib.h>
#include <stdio.h>
int main(int argc, char **argv) {
    if (argc != 2) return 2;
    char *end = NULL; errno = 0;
    long pid = strtol(argv[1], &end, 10);
    if (errno || !end || *end || pid <= 1 || pid > INT_MAX) return 2;
    struct rusage_info_v4 usage = {0};
    if (proc_pid_rusage((int)pid, RUSAGE_INFO_V4, (rusage_info_t *)&usage) != 0) {
        puts("{\"status\":\"unavailable\"}"); return 1;
    }
    mach_timebase_info_data_t timebase;
    if (mach_timebase_info(&timebase) != KERN_SUCCESS || !timebase.denom) return 1;
    struct timespec now;
    if (clock_gettime(CLOCK_MONOTONIC, &now) != 0) return 1;
    printf("{\"status\":\"sampled\",\"physical_bytes\":%llu,\"resident_bytes\":%llu,\"user_ticks\":%llu,\"system_ticks\":%llu,\"timebase_numer\":%u,\"timebase_denom\":%u,\"start_abstime\":%llu,\"monotonic_ns\":%llu}\n",
        (unsigned long long)usage.ri_phys_footprint, (unsigned long long)usage.ri_resident_size,
        (unsigned long long)usage.ri_user_time, (unsigned long long)usage.ri_system_time,
        timebase.numer, timebase.denom, (unsigned long long)usage.ri_proc_start_abstime,
        (unsigned long long)now.tv_sec * 1000000000ULL + (unsigned long long)now.tv_nsec);
    return 0;
}
