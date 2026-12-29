// Isolated Linux QA processes only. Count/reject TCP outside owned IPv4 ports.
#define _GNU_SOURCE
#include <arpa/inet.h>
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdlib.h>
#include <sys/mman.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <unistd.h>

struct scope {
    uint64_t magic, version, count, ports[8];
    _Atomic uint64_t allowed, denied, port80;
};
_Static_assert(sizeof(struct scope)==112,"preserve scope ABI");
static struct scope *scope;
static int (*next_connect)(int,const struct sockaddr *,socklen_t);
__attribute__((constructor)) static void initialize(void) {
    next_connect=dlsym(RTLD_NEXT,"connect");
    const char *path=getenv("KHOR_TEST_TCP_SCOPE");
    if(!path || !next_connect)_exit(90);
    int fd=open(path,O_RDWR|O_CLOEXEC|O_NOFOLLOW|O_NONBLOCK);
    struct stat st;
    if(fd<0 || fstat(fd,&st) || !S_ISREG(st.st_mode) || st.st_uid!=geteuid()
       || (st.st_mode&077) || st.st_nlink!=1 || st.st_size!=sizeof(struct scope))_exit(91);
    void *mapped=mmap(NULL,sizeof(struct scope),PROT_READ|PROT_WRITE,MAP_SHARED,fd,0);
    close(fd);if(mapped==MAP_FAILED)_exit(92);scope=mapped;
    if(scope->magic!=UINT64_C(0x4b484f5253435031) || scope->version!=1 || scope->count>8)_exit(93);
    for(uint64_t i=0;i<scope->count;i++)if(!scope->ports[i] || scope->ports[i]>65535)_exit(93);
}
int connect(int fd,const struct sockaddr *address,socklen_t length) {
    int type=0;socklen_t size=sizeof(type);
    if(!scope || !address || getsockopt(fd,SOL_SOCKET,SO_TYPE,&type,&size) || type!=SOCK_STREAM)
        return next_connect(fd,address,length);
    if(address->sa_family!=AF_INET && address->sa_family!=AF_INET6)return next_connect(fd,address,length);
    uint16_t port=0;int loopback=0;
    if(address->sa_family==AF_INET && length>=sizeof(struct sockaddr_in)) {
        const struct sockaddr_in *a=(const struct sockaddr_in *)address;
        port=ntohs(a->sin_port);loopback=ntohl(a->sin_addr.s_addr)==UINT32_C(0x7f000001);
    } else if(address->sa_family==AF_INET6 && length>=sizeof(struct sockaddr_in6)) {
        port=ntohs(((const struct sockaddr_in6 *)address)->sin6_port);
    }
    int allowed=0;
    for(uint64_t i=0;i<scope->count;i++)if(loopback && port==scope->ports[i])allowed=1;
    if(allowed) {
        atomic_fetch_add_explicit(&scope->allowed,1,memory_order_relaxed);
        return next_connect(fd,address,length);
    }
    atomic_fetch_add_explicit(&scope->denied,1,memory_order_relaxed);
    if(port==80)atomic_fetch_add_explicit(&scope->port80,1,memory_order_relaxed);
    errno=EACCES;return -1;
}
