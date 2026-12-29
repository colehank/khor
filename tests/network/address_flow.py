"""QA-only opaque UDP core; AddressFlow remains a literal-loopback-only entry."""
import ipaddress
import select
import socket
import threading


def loopback(address, family):
    assert isinstance(address,tuple) and len(address)>=2
    host,port=address[:2]
    parsed=ipaddress.ip_address(host)
    assert parsed.is_loopback and parsed.version==(4 if family==socket.AF_INET else 6)
    assert type(port) is int and 0<port<65536
    return host,port


def _bind_routes(family,base,hosts,*,same_port=False):
    sockets=[];reservations=[]
    try:
        shared=0
        for index,host in enumerate((base,*hosts)):
            owned=socket.socket(family,socket.SOCK_DGRAM);sockets.append(owned)
            if family==socket.AF_INET6:owned.setsockopt(socket.IPPROTO_IPV6,socket.IPV6_V6ONLY,1)
            port=0
            if index and same_port:
                if not shared:
                    held=socket.socket(family,socket.SOCK_DGRAM);reservations.append(held)
                    if family==socket.AF_INET6:held.setsockopt(socket.IPPROTO_IPV6,socket.IPV6_V6ONLY,1)
                    held.bind((base,0));shared=held.getsockname()[1]
                port=shared
            elif index and host!=base:
                held=socket.socket(family,socket.SOCK_DGRAM);reservations.append(held)
                if family==socket.AF_INET6:held.setsockopt(socket.IPPROTO_IPV6,socket.IPV6_V6ONLY,1)
                held.bind((base,0));port=held.getsockname()[1]
            owned.bind((host,port));owned.setblocking(False)
        return sockets,reservations
    except BaseException:
        for owned in sockets+reservations:owned.close()
        raise


class _Forwarder:
    """Common opaque forwarding after a wrapper has validated/bound its sockets."""
    def _start(self,family,client,target,sockets,reservations):
        self.family=family;self.client=client;self.target=target
        self.lock=threading.Lock();self.closed=threading.Event();self.errors=[]
        self.active=0;self.blocked=False
        self.counts=[dict(sent=0,received=0,retired=0) for _ in range(2)]
        self.foreign=0;self.discarded=0;self.sockets=sockets;self.reservations=reservations
        self.front,*self.routes=self.sockets
        self.thread=threading.Thread(target=self._run,daemon=True);self.thread.start()

    @property
    def hint(self):return self.front.getsockname()[:2]

    def switch(self,*,blackhole=False):
        assert type(blackhole) is bool
        with self.lock:
            assert self.active==0 and not self.closed.is_set()
            # Keep the old egress bound until close: late traffic cannot be
            # forwarded and another process cannot acquire the retired port.
            before=self._snapshot()
            self.active=1;self.blocked=blackhole
            return before

    def _snapshot(self):
        return dict(active=self.active,blackhole=self.blocked,
                    routes=[dict(row) for row in self.counts],
                    foreign=self.foreign,discarded=self.discarded,
                    errors=len(self.errors),closed=self.closed.is_set())

    def snapshot(self):
        with self.lock:return self._snapshot()

    def _run(self):
        try:
            while not self.closed.is_set():
                ready,_,_=select.select(self.sockets,[],[],.05)
                for owned in ready:
                    try:data,source=owned.recvfrom(65536)
                    except BlockingIOError:continue
                    with self.lock:
                        if owned is self.front:
                            if source[:2]!=self.client:self.foreign+=1;continue
                            if self.blocked:self.discarded+=1;continue
                            self.routes[self.active].sendto(data,self.target)
                            self.counts[self.active]['sent']+=1
                        else:
                            index=self.routes.index(owned)
                            if source[:2]!=self.target:self.foreign+=1;continue
                            if index!=self.active or self.blocked:
                                self.counts[index]['retired']+=1;continue
                            self.front.sendto(data,self.client)
                            self.counts[index]['received']+=1
        except (OSError,ValueError) as error:
            if not self.closed.is_set():
                with self.lock:self.errors.append(type(error).__name__)

    def close(self):
        self.closed.set();self.thread.join(timeout=.3)
        assert not self.thread.is_alive(),'owned forwarding thread did not stop'
        for owned in self.sockets+self.reservations:owned.close()
        assert not self.errors,'owned forwarding failed'


class AddressFlow(_Forwarder):
    """Original loopback-only entry. No documentation/private address opt-in."""
    def __init__(self,family,client,target,*,second_host=None):
        assert family in (socket.AF_INET,socket.AF_INET6)
        client=loopback(client,family);target=loopback(target,family)
        host='127.0.0.1' if family==socket.AF_INET else '::1'
        hosts=[host,host if second_host is None else second_host]
        loopback((hosts[1],1),family)
        sockets,reservations=_bind_routes(family,host,hosts)
        self._start(family,client,target,sockets,reservations)


def migration_proof(before,after,*,blackhole=False):
    """Require real post-switch traffic, not a mode/address-label change."""
    assert before['active']==0 and after['active']==1
    assert after['blackhole'] is blackhole and before['errors']==after['errors']==0
    assert before['routes'][0]['sent']>0 and before['routes'][0]['received']>0
    assert after['routes'][0]['sent']==before['routes'][0]['sent']
    assert after['routes'][0]['received']==before['routes'][0]['received']
    if blackhole:
        assert after['discarded']>before['discarded']
        assert after['routes'][1]['sent']==after['routes'][1]['received']==0
    else:
        assert after['routes'][1]['sent']>before['routes'][1]['sent']
        assert after['routes'][1]['received']>before['routes'][1]['received']
    assert after['foreign']==before['foreign']==0
