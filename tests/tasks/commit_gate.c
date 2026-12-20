// Linux-only private Host fixture. No injection is included in production code.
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
static char database[PATH_MAX],gate[PATH_MAX],mode[16];
__attribute__((constructor)) static void initialize(void) {
    owner=getpid();
    const char *p=getenv("KHOR_TASK_TEST_DATABASE");if(p)snprintf(database,sizeof database,"%s",p);
    p=getenv("KHOR_TASK_TEST_GATE");if(p)snprintf(gate,sizeof gate,"%s",p);
    p=getenv("KHOR_TASK_TEST_MODE");if(p)snprintf(mode,sizeof mode,"%s",p);
    unsetenv("LD_PRELOAD");unsetenv("KHOR_TASK_TEST_DATABASE");unsetenv("KHOR_TASK_TEST_GATE");unsetenv("KHOR_TASK_TEST_MODE");
}
static int matches(int fd) {
    if(getpid()!=owner||!database[0]||!gate[0])return 0;
    char path[PATH_MAX+32],link[64],actual[PATH_MAX];
    snprintf(path,sizeof path,"%s.armed",gate);if(access(path,F_OK))return 0;
    snprintf(link,sizeof link,"/proc/self/fd/%d",fd);ssize_t n=readlink(link,actual,sizeof actual-1);if(n<0)return 0;actual[n]=0;
    return strcmp(actual,database)==0&&!atomic_exchange(&used,1);
}
static void pause_here(void) {
    char path[PATH_MAX+32];snprintf(path,sizeof path,"%s.entered",gate);int fd=open(path,O_WRONLY|O_CREAT,0600);if(fd>=0)close(fd);
    snprintf(path,sizeof path,"%s.release",gate);for(int i=0;i<20000&&access(path,F_OK);++i)usleep(1000);
}
int fdatasync(int fd) {
    int (*original)(int)=dlsym(RTLD_NEXT,"fdatasync");int selected=matches(fd);
    if(selected&&strcmp(mode,"before")==0)pause_here();
    int result=original(fd);
    if(selected&&strcmp(mode,"after")==0)pause_here();
    return result;
}
int fsync(int fd) {
    int (*original)(int)=dlsym(RTLD_NEXT,"fsync");int selected=matches(fd);
    if(selected&&strcmp(mode,"before")==0)pause_here();
    int result=original(fd);
    if(selected&&strcmp(mode,"after")==0)pause_here();
    return result;
}
