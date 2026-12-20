// Test processes only. Delay actual grant worker reads without changing data.
// arm=1 holds one read; arm=3 holds all reads for fail-closed coverage.
#define _GNU_SOURCE
#include <dlfcn.h>
#include <fcntl.h>
#include <limits.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <unistd.h>

struct control { _Atomic uint64_t arm, entered_tid, release; };
static struct control *control;
static char own_data[PATH_MAX];
static ssize_t (*real_read)(int,void *,size_t);
static pid_t own_pid;
__attribute__((constructor)) static void initialize(void) {
    real_read=dlsym(RTLD_NEXT,"read");own_pid=getpid();
    const char *path=getenv("KHOR_TEST_PEER_READ_GATE");
    const char *data=getenv("KHOR_TEST_PEER_READ_DATA");
    if(!path || !data)return;
    if(strlen(data)>=sizeof own_data)_exit(91);
    strcpy(own_data,data);
    int fd=open(path,O_RDWR|O_CLOEXEC|O_NOFOLLOW|O_NONBLOCK);
    struct stat st;
    if(fd<0 || fstat(fd,&st) || !S_ISREG(st.st_mode) || st.st_uid!=geteuid()
       || (st.st_mode&077) || st.st_nlink!=1 || st.st_size!=sizeof *control)_exit(92);
    void *mapped=mmap(NULL,sizeof *control,PROT_READ|PROT_WRITE,MAP_SHARED,fd,0);
    close(fd);if(mapped==MAP_FAILED)_exit(93);control=mapped;
    unsetenv("LD_PRELOAD");unsetenv("KHOR_TEST_PEER_READ_GATE");unsetenv("KHOR_TEST_PEER_READ_DATA");
}
ssize_t read(int fd,void *buffer,size_t count) {
    if(!real_read)real_read=dlsym(RTLD_NEXT,"read");
    uint64_t arm=control?atomic_load_explicit(&control->arm,memory_order_acquire):0;
    if(control && getpid()==own_pid && (arm==1 || arm==3)) {
        char name[32],link[64],path[PATH_MAX];
        snprintf(link,sizeof link,"/proc/self/fd/%d",fd);
        ssize_t n=readlink(link,path,sizeof path-1);
        if(n>0 && pthread_getname_np(pthread_self(),name,sizeof name)==0 && strcmp(name,"khor-grant-io")==0) {
            path[n]=0;size_t length=strlen(own_data);
            if(strncmp(path,own_data,length)==0 && path[length]=='/') {
                uint64_t expected=1;
                if(arm==3 || atomic_compare_exchange_strong_explicit(&control->arm,&expected,2,memory_order_acq_rel,memory_order_acquire)) {
                    uint64_t empty=0;
                    atomic_compare_exchange_strong_explicit(&control->entered_tid,&empty,(uint64_t)syscall(SYS_gettid),memory_order_acq_rel,memory_order_acquire);
                    for(int i=0;i<5000 && !atomic_load_explicit(&control->release,memory_order_acquire);i++)usleep(1000);
                }
            }
        }
    }
    return real_read(fd,buffer,count);
}
