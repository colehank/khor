// Linux-only interposer for one private routing Host; never inherited by a PTY.
#define _GNU_SOURCE
#include <dlfcn.h>
#include <fcntl.h>
#include <limits.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

static pid_t owner;
static atomic_int used;
static char root[PATH_MAX], gate_path[PATH_MAX], mode[32];
__attribute__((constructor)) static void initialize(void) {
    owner = getpid();
    const char *value = getenv("KHOR_ROUTE_TEST_ROOT");
    if (value) snprintf(root, sizeof root, "%s", value);
    value = getenv("KHOR_ROUTE_TEST_GATE");
    if (value) snprintf(gate_path, sizeof gate_path, "%s", value);
    value = getenv("KHOR_ROUTE_TEST_MODE");
    if (value) snprintf(mode, sizeof mode, "%s", value);
    unsetenv("LD_PRELOAD");
    unsetenv("KHOR_ROUTE_TEST_ROOT");
    unsetenv("KHOR_ROUTE_TEST_GATE");
    unsetenv("KHOR_ROUTE_TEST_MODE");
}
static int matches(int fd, const char *suffix) {
    char link[64], actual[PATH_MAX], expected[PATH_MAX + 64];
    if (!root[0] || getpid() != owner) return 0;
    snprintf(link, sizeof link, "/proc/self/fd/%d", fd);
    ssize_t length = readlink(link, actual, sizeof actual - 1);
    if (length < 0) return 0;
    actual[length] = 0;
    snprintf(expected, sizeof expected, "%s%s", root, suffix);
    return strcmp(actual, expected) == 0;
}
static int armed(void) {
    char path[PATH_MAX + 64];
    snprintf(path, sizeof path, "%s.armed", gate_path);
    return gate_path[0] && access(path, F_OK) == 0;
}
static void pause_here(void) {
    char entered[PATH_MAX + 64], release[PATH_MAX + 64];
    snprintf(entered, sizeof entered, "%s.entered", gate_path);
    snprintf(release, sizeof release, "%s.release", gate_path);
    int fd = open(entered, O_WRONLY | O_CREAT, 0600);
    if (fd >= 0) close(fd);
    for (int i = 0; i < 10000 && access(release, F_OK) != 0; ++i) usleep(1000);
}
static int complete(void) {
    char path[PATH_MAX + 64], bytes[8192];
    snprintf(path, sizeof path, "%s/routing-journal.json", root);
    int fd = open(path, O_RDONLY);
    if (fd < 0) return 0;
    ssize_t length = read(fd, bytes, sizeof bytes - 1);
    close(fd);
    if (length < 0) return 0;
    bytes[length] = 0;
    return strstr(bytes, "\"state\":\"complete\"") != NULL;
}
int fsync(int fd) {
    int (*original)(int) = dlsym(RTLD_NEXT, "fsync");
    if (strcmp(mode,"complete") == 0 && armed() && matches(fd,"") && complete() && !atomic_exchange(&used,1)) pause_here();
    return original(fd);
}
int close(int fd) {
    int (*original)(int) = dlsym(RTLD_NEXT, "close");
    if (strcmp(mode,"receipt") == 0 && armed() && matches(fd,"/routing-journal.json") && !atomic_exchange(&used,1)) pause_here();
    return original(fd);
}
