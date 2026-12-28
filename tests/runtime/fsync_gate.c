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

static atomic_int used, capture_used;
static pid_t host_pid;
static char session_root[PATH_MAX], gate_root[PATH_MAX], capture_gate[PATH_MAX], test_mode[32];
__attribute__((constructor)) static void init_gate(void) {
    host_pid = getpid();
    const char *value = getenv("KHOR_TEST_GATE_SESSION");
    if (value) snprintf(session_root, sizeof session_root, "%s", value);
    value = getenv("KHOR_TEST_GATE");
    if (value) snprintf(gate_root, sizeof gate_root, "%s", value);
    value = getenv("KHOR_TEST_CAPTURE_GATE");
    if (value) snprintf(capture_gate, sizeof capture_gate, "%s", value);
    value = getenv("KHOR_TEST_GATE_MODE");
    if (value) snprintf(test_mode, sizeof test_mode, "%s", value);
    // Keep the interposer in this Host only. Spawned PTY programs inherit no injection.
    unsetenv("LD_PRELOAD");
    unsetenv("KHOR_TEST_CAPTURE_GATE");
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
static int delivered_temp(int fd) {
    char link[64], path[PATH_MAX], prefix[PATH_MAX + 64], data[1024];
    snprintf(link, sizeof link, "/proc/self/fd/%d", fd);
    ssize_t n = readlink(link, path, sizeof path - 1);
    if (n < 0) return 0;
    path[n] = 0;
    snprintf(prefix, sizeof prefix, "%s/receipts/1.", session_root);
    size_t length = strlen(path);
    if (strncmp(path, prefix, strlen(prefix)) || length < 4 || strcmp(path + length - 4, ".new")) return 0;
    int copy = open(path, O_RDONLY);
    if (copy < 0) return 0;
    n = read(copy, data, sizeof data - 1);
    close(copy);
    if (n < 0) return 0;
    data[n] = 0;
    return strstr(data, "\"state\":\"delivered\"") != NULL;
}
static void gate_at(const char *root) {
    char entered[PATH_MAX + 64], release[PATH_MAX + 64];
    snprintf(entered, sizeof entered, "%s.entered", root);
    snprintf(release, sizeof release, "%s.release", root);
    int fd = open(entered, O_CREAT | O_WRONLY, 0600);
    if (fd >= 0) close(fd);
    // Bound test failures without adding any production delay or environment handling.
    for (int i = 0; i < 15000 && access(release, F_OK) != 0; ++i) usleep(1000);
    if (access(release, F_OK) != 0) {
        char expired[PATH_MAX + 64];
        snprintf(expired, sizeof expired, "%s.expired", root);
        int marker = open(expired, O_CREAT | O_WRONLY, 0600);
        if (marker >= 0) close(marker);
    }
}
static void gate(void) { gate_at(gate_root); }
ssize_t read(int fd, void *buffer, size_t size) {
    ssize_t (*real_read)(int, void *, size_t) = dlsym(RTLD_NEXT, "read");
    ssize_t n = real_read(fd, buffer, size);
    // Hold actual final PTY output before it reaches the capture buffer. The
    // command source contains literal backslashes, so its echo cannot match.
    const char marker[] = "CAPTURE_TAIL\r\n";
    if (getpid() == host_pid && capture_gate[0] && n > 0
            && memmem(buffer, (size_t)n, marker, sizeof marker - 1)
            && !atomic_exchange(&capture_used, 1)) gate_at(capture_gate);
    return n;
}
int fsync(int fd) {
    int (*real_fsync)(int) = dlsym(RTLD_NEXT, "fsync");
    const char *mode = test_mode;
    if (getpid() != host_pid || !mode[0] || atomic_load(&used)) return real_fsync(fd);
    int highwater = !strncmp(mode, "highwater-", 10) && matches(fd, "");
    int reserve = !strncmp(mode, "reserve-", 8) && matches(fd, "receipts");
    int publish = !strncmp(mode, "publish-", 8) && matches(fd, "receipts") && delivered();
    int publish_file = !strncmp(mode, "publish-file-", 13) && delivered_temp(fd);
    char path[PATH_MAX + 64];
    snprintf(path, sizeof path, "%s/%s", session_root, highwater ? "input-highwater.json" : "receipts/1");
    if ((publish_file || publish || ((highwater || reserve) && access(path, F_OK) == 0)) && !atomic_exchange(&used, 1)) {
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
