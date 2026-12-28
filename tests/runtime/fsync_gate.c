// Linux-only test interposer. Loaded only by an isolated Host wrapper, never by Node.
#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

static atomic_int used;
static pid_t host_pid;
static char session_root[PATH_MAX], gate_root[PATH_MAX], test_mode[32];
__attribute__((constructor)) static void init_gate(void) {
    host_pid = getpid();
    const char *value = getenv("KHOR_TEST_GATE_SESSION");
    if (value) snprintf(session_root, sizeof session_root, "%s", value);
    value = getenv("KHOR_TEST_GATE");
    if (value) snprintf(gate_root, sizeof gate_root, "%s", value);
    value = getenv("KHOR_TEST_GATE_MODE");
    if (value) snprintf(test_mode, sizeof test_mode, "%s", value);
    // Keep the interposer in this Host only. Spawned PTY programs inherit no injection.
    unsetenv("LD_PRELOAD");
    unsetenv("KHOR_TEST_GATE_SESSION");
    unsetenv("KHOR_TEST_GATE");
    unsetenv("KHOR_TEST_GATE_MODE");
}
static int matches(int fd, const char *suffix) {
    const char *root = session_root;
    char link[64], path[PATH_MAX], expected[PATH_MAX + 64];
    if (!root[0]) return 0;
    snprintf(link, sizeof link, "/proc/self/fd/%d", fd);
    ssize_t n = readlink(link, path, sizeof path - 1);
    if (n < 0) return 0;
    path[n] = 0;
    snprintf(expected, sizeof expected, "%s/%s", root, suffix);
    return strcmp(path, *suffix ? expected : root) == 0;
}
static int delivered(void) {
    char path[PATH_MAX + 64], data[1024];
    snprintf(path, sizeof path, "%s/receipts/1", session_root);
    int fd = open(path, O_RDONLY);
    if (fd < 0) return 0;
    ssize_t n = read(fd, data, sizeof data - 1);
    close(fd);
    if (n < 0) return 0;
    data[n] = 0;
    return strstr(data, "\"state\":\"delivered\"") != NULL;
}
static void gate(void) {
    char entered[PATH_MAX + 64], release[PATH_MAX + 64];
    const char *root = gate_root;
    snprintf(entered, sizeof entered, "%s.entered", root);
    snprintf(release, sizeof release, "%s.release", root);
    int fd = open(entered, O_CREAT | O_WRONLY, 0600);
    if (fd >= 0) close(fd);
    // Bound test failures without adding any production delay or environment handling.
    for (int i = 0; i < 15000 && access(release, F_OK) != 0; ++i) usleep(1000);
}
int fsync(int fd) {
    int (*real_fsync)(int) = dlsym(RTLD_NEXT, "fsync");
    const char *mode = test_mode;
    if (getpid() != host_pid || !mode[0] || atomic_load(&used)) return real_fsync(fd);
    int highwater = !strncmp(mode, "highwater-", 10) && matches(fd, "");
    int reserve = !strncmp(mode, "reserve-", 8) && matches(fd, "receipts");
    int publish = !strncmp(mode, "publish-", 8) && matches(fd, "receipts") && delivered();
    char path[PATH_MAX + 64];
    snprintf(path, sizeof path, "%s/%s", session_root, highwater ? "input-highwater.json" : "receipts/1");
    if ((publish || ((highwater || reserve) && access(path, F_OK) == 0)) && !atomic_exchange(&used, 1)) {
        gate();
        if (!strcmp(mode, "reserve-crash")) _exit(77);
        if (strstr(mode, "-error")) {
            char failed[PATH_MAX + 64];
            snprintf(failed, sizeof failed, "%s.failed", gate_root);
            int marker = open(failed, O_CREAT | O_WRONLY, 0600);
            if (marker >= 0) close(marker);
            errno = EIO; return -1;
        }
    }
    return real_fsync(fd);
}
int close(int fd) {
    int (*real_close)(int) = dlsym(RTLD_NEXT, "close");
    const char *mode = test_mode;
    if (getpid() == host_pid && mode[0] && strcmp(mode, "owner-close") == 0 && matches(fd, "host.lock")
            && !atomic_exchange(&used, 1)) gate();
    return real_close(fd);
}
