#include <libproc.h>
#include <sys/resource.h>
#include <stdlib.h>
#include <stdio.h>
int main(int argc, char **argv) {
    if (argc != 2) return 2;
    int pid = atoi(argv[1]);
    if (pid <= 1) return 2;
    struct rusage_info_v4 usage;
    if (proc_pid_rusage(pid, RUSAGE_INFO_V4, (rusage_info_t *)&usage) != 0) return 1;
    printf("{\"physical_bytes\":%llu,\"resident_bytes\":%llu}\n", (unsigned long long)usage.ri_phys_footprint, (unsigned long long)usage.ri_resident_size);
    return 0;
}
