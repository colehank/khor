// Linux-only private Host fixture. No injection is included in production code.
#define _GNU_SOURCE
#include <dlfcn.h>
#include <fcntl.h>
#include <limits.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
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
static int armed_database(int fd) {
    if(getpid()!=owner||!database[0]||!gate[0])return 0;
    char path[PATH_MAX+32],link[64],actual[PATH_MAX];
    snprintf(path,sizeof path,"%s.armed",gate);if(access(path,F_OK))return 0;
    snprintf(link,sizeof link,"/proc/self/fd/%d",fd);ssize_t n=readlink(link,actual,sizeof actual-1);if(n<0)return 0;actual[n]=0;
    return strcmp(actual,database)==0;
}

// Optional diagnostics for the pinned Linux redb backend only. Its grow()
// sync follows ftruncate64 and holds the snapshot mutex. A commit writes
// its own header at offset zero before flushing pages and syncing the file.
// Never classify another fd/thread, a failed write, or a pre-arm operation.
static _Thread_local int header_fd = -1, growth_fd = -1;
ssize_t pwrite64(int fd, const void *buf, size_t n, off64_t offset) {
    ssize_t (*original)(int,const void*,size_t,off64_t)=dlsym(RTLD_NEXT,"pwrite64");
    ssize_t result=original(fd,buf,n,offset);
    if(!strncmp(mode,"commit-",7)&&offset==0&&n==320&&result==320&&armed_database(fd))
        header_fd=fd;
    return result;
}
int ftruncate64(int fd, off64_t length) {
    int (*original)(int,off64_t)=dlsym(RTLD_NEXT,"ftruncate64");
    int inspect=!strcmp(mode,"growth")&&armed_database(fd);
    struct stat st;
    int grows=inspect&&!fstat(fd,&st)&&length>st.st_size;
    int result=original(fd,length);
    if(grows&&!result)growth_fd=fd;
    return result;
}
static int matches(int fd) {
    if(!armed_database(fd))return 0;
    if(!strncmp(mode,"commit-",7)&&header_fd!=fd)return 0;
    if(!strcmp(mode,"growth")&&growth_fd!=fd)return 0;
    return !atomic_exchange(&used,1);
}
static void pause_here(void) {
    char path[PATH_MAX+32];snprintf(path,sizeof path,"%s.entered",gate);int fd=open(path,O_WRONLY|O_CREAT,0600);if(fd>=0)close(fd);
    snprintf(path,sizeof path,"%s.release",gate);for(int i=0;i<20000&&access(path,F_OK);++i)usleep(1000);
}
int fdatasync(int fd) {
    int (*original)(int)=dlsym(RTLD_NEXT,"fdatasync");int selected=matches(fd);
    if(selected&&(!strcmp(mode,"before")||!strcmp(mode,"commit-before")||!strcmp(mode,"growth")))pause_here();
    int result=original(fd);
    if(selected&&(!strcmp(mode,"after")||(!result&&!strcmp(mode,"commit-after"))))pause_here();
    return result;
}
int fsync(int fd) {
    int (*original)(int)=dlsym(RTLD_NEXT,"fsync");int selected=matches(fd);
    if(selected&&(!strcmp(mode,"before")||!strcmp(mode,"commit-before")||!strcmp(mode,"growth")))pause_here();
    int result=original(fd);
    if(selected&&(!strcmp(mode,"after")||(!result&&!strcmp(mode,"commit-after"))))pause_here();
    return result;
}
