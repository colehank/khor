// Test processes only: drop UDP sends while preserving the real bound sockets.
#define _GNU_SOURCE
#include <dlfcn.h>
#include <arpa/inet.h>
#include <fcntl.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdlib.h>
#include <sys/mman.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <unistd.h>

struct gate { _Atomic uint64_t blocked, packets, bytes; };
static struct gate *gate;
static ssize_t (*real_sendmsg)(int,const struct msghdr *,int);
static int (*real_sendmmsg)(int,struct mmsghdr *,unsigned int,int);
__attribute__((constructor)) static void initialize(void) {
    real_sendmsg=dlsym(RTLD_NEXT,"sendmsg");
    real_sendmmsg=dlsym(RTLD_NEXT,"sendmmsg");
    const char *path=getenv("KHOR_TEST_UDP_GATE");
    if(!path) return;
    int fd=open(path,O_RDWR|O_CLOEXEC|O_NOFOLLOW|O_NONBLOCK);
    struct stat st;
    if(fd<0 || fstat(fd,&st) || !S_ISREG(st.st_mode) || st.st_uid!=geteuid() || (st.st_mode&077) || st.st_nlink!=1 || st.st_size!=sizeof(struct gate)) _exit(91);
    void *mapping=mmap(NULL,sizeof(struct gate),PROT_READ|PROT_WRITE,MAP_SHARED,fd,0);
    close(fd); if(mapping==MAP_FAILED) _exit(92); gate=mapping;
}
static size_t length(const struct msghdr *msg) {
    size_t n=0;for(size_t i=0;i<msg->msg_iovlen;i++)n+=msg->msg_iov[i].iov_len;return n;
}
static int should_drop(int fd) {
    if(!gate)return 0;
    uint64_t mode=atomic_load_explicit(&gate->blocked,memory_order_acquire);
    if(!mode)return 0;
    if((mode&65535)==3)return 0; // Read-only observer mode; never changes a send.
    int type=0;socklen_t size=sizeof(type);
    if(getsockopt(fd,SOL_SOCKET,SO_TYPE,&type,&size) || type!=SOCK_DGRAM)return 0;
    if(mode==1)return 1;
    // Optional native single-process experiment: restrict loss to one owned
    // bound UDP port. Values 0/1 and the 24-byte ABI remain unchanged.
    if((mode&65535)!=2 || !(mode>>16) || (mode>>16)>65535)_exit(93);
    struct sockaddr_storage address;socklen_t len=sizeof(address);
    if(getsockname(fd,(struct sockaddr *)&address,&len))return 0;
    uint16_t port=address.ss_family==AF_INET ? ntohs(((struct sockaddr_in *)&address)->sin_port)
        : address.ss_family==AF_INET6 ? ntohs(((struct sockaddr_in6 *)&address)->sin6_port) : 0;
    return port==(mode>>16);
}
static void observe(int fd,const struct msghdr *msg) {
    if(!gate)return;
    uint64_t mode=atomic_load_explicit(&gate->blocked,memory_order_acquire);
    if((mode&65535)!=3 || (mode>>16)>65535)return;
    int type=0;socklen_t size=sizeof(type);
    if(getsockopt(fd,SOL_SOCKET,SO_TYPE,&type,&size) || type!=SOCK_DGRAM)return;
    uint16_t port=0;
    if(msg->msg_name && msg->msg_namelen>=sizeof(struct sockaddr)) {
        const struct sockaddr *address=msg->msg_name;
        if(address->sa_family==AF_INET && msg->msg_namelen>=sizeof(struct sockaddr_in))port=ntohs(((const struct sockaddr_in *)address)->sin_port);
        else if(address->sa_family==AF_INET6 && msg->msg_namelen>=sizeof(struct sockaddr_in6))port=ntohs(((const struct sockaddr_in6 *)address)->sin6_port);
    }
    if((mode>>16) && port!=(mode>>16))return;
    // Counts actual syscall attempts (including kernel failures), not delivery.
    atomic_fetch_add_explicit(&gate->packets,1,memory_order_relaxed);
    atomic_fetch_add_explicit(&gate->bytes,length(msg),memory_order_relaxed);
}
static int dropped(int fd,const struct msghdr *msg) {
    if(!should_drop(fd))return 0;
    atomic_fetch_add_explicit(&gate->packets,1,memory_order_relaxed);
    atomic_fetch_add_explicit(&gate->bytes,length(msg),memory_order_relaxed);return 1;
}
ssize_t sendmsg(int fd,const struct msghdr *msg,int flags) {
    if(dropped(fd,msg))return (ssize_t)length(msg);
    observe(fd,msg);
    return real_sendmsg(fd,msg,flags);
}
int sendmmsg(int fd,struct mmsghdr *msgs,unsigned int count,int flags) {
    if(count && should_drop(fd)) {
        for(unsigned int i=0;i<count;i++){dropped(fd,&msgs[i].msg_hdr);msgs[i].msg_len=(unsigned int)length(&msgs[i].msg_hdr);}return (int)count;
    }
    for(unsigned int i=0;i<count;i++)observe(fd,&msgs[i].msg_hdr);
    return real_sendmmsg(fd,msgs,count,flags);
}
