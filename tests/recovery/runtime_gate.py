"""One-session typed test IPC barrier. Never loaded by a product process."""
import json
import os
from pathlib import Path
import secrets
import socket
import struct
import threading
import time
from relay_gate import exact


class BarrierTimeout(RuntimeError):
    """A fixture prerequisite failed, not an ordinary cancelled IPC client."""


class RuntimeGate:
    def __init__(self, root, runtime, session):
        self.root=Path(root);self.root.mkdir(mode=0o700)
        self.session=session;self.runtime=Path(runtime);self.sessions={session['id']:session['generation']};self.original=json.loads((runtime/'node.json').read_text())
        self.listener=socket.socket();self.listener.bind(('127.0.0.1',0));self.listener.listen(4)
        self.endpoint=dict(self.original,port=self.listener.getsockname()[1],cookie=secrets.token_hex(32))
        (self.root/'node.json').write_text(json.dumps(self.endpoint))
        target=self.root/'sessions'/session['id'];target.mkdir(mode=0o700,parents=True)
        (target/'session.json').write_bytes((runtime/'sessions'/session['id']/'session.json').read_bytes())
        self.barriers={};self.pause=None;self.pause_cursor=None;self.entered=threading.Event();self.release=threading.Event();self.closed=False
        self.slots=threading.BoundedSemaphore(4);self.calls=[];self.receipts=[];self.events=[];self.errors=[];self.on_read=None
        self.thread=threading.Thread(target=self.accept,daemon=True);self.thread.start()

    def pause_operation(self, kind, request=None, cursor=None, *, session=None):
        session=self.session['id'] if session is None else session
        assert session in self.sessions
        entered,release=threading.Event(),threading.Event()
        entered.reply=None;entered.hits=0
        self.barriers[(session,kind,request,cursor)]=(entered,release)
        return entered,release

    def pause_write_ready(self, *, legacy_read=False):
        # Terminal WriteReady negotiates WriteOffer. The independent Peer
        # Relay carrier Ready always uses a sentinel Read, even on new Hosts.
        if legacy_read:
            return self.pause_operation('Read', cursor=2**64-1)
        return self.pause_operation('WriteOffer')

    def add_session(self, session):
        target=self.root/'sessions'/session['id'];target.mkdir(mode=0o700,parents=True)
        (target/'session.json').write_bytes((self.runtime/'sessions'/session['id']/'session.json').read_bytes())
        self.sessions[session['id']]=session['generation']

    def accept(self):
        self.listener.settimeout(.1)
        while not self.closed:
            try: client,_=self.listener.accept()
            except socket.timeout: continue
            except OSError: return
            if not self.slots.acquire(blocking=False): client.close();continue
            threading.Thread(target=self.call,args=(client,),daemon=True).start()

    @staticmethod
    def read(stream):
        size=struct.unpack('!I',exact(stream,4))[0]
        if size>262144: raise ValueError('fixture IPC frame oversized')
        return json.loads(exact(stream,size))

    @staticmethod
    def write(stream,value):
        data=json.dumps(value,separators=(',',':')).encode()
        if len(data)>262144: raise ValueError('fixture IPC frame oversized')
        stream.sendall(struct.pack('!I',len(data))+data)

    def call(self,client):
        try:
            client.settimeout(3);value=self.read(client)
            if (not isinstance(value,dict) or type(value.get('version')) is not int
                    or value['version']!=self.endpoint['version'] or value.get('cookie')!=self.endpoint['cookie']):
                raise ValueError('fixture IPC authorization failed')
            op=value.get('op')
            if not isinstance(op,dict) or len(op)!=1:
                raise ValueError('fixture IPC requires one operation')
            (kind,scope),=op.items()
            if (kind not in ('Read','Input','Receipt','WriteOffer') or not isinstance(scope,dict)
                    or not isinstance(scope.get('session'),str) or scope['session'] not in self.sessions
                    or self.sessions[scope['session']]!=scope.get('generation')):
                raise ValueError('fixture IPC scope rejected')
            if kind=='WriteOffer' and set(scope)!={'session','generation'}:
                raise ValueError('fixture IPC writer preflight requires only the session scope')
            self.calls.append((kind,scope.get('request')))
            def observe(event, reply=None):
                item=dict(event=event,kind=kind,request=scope.get('request'),at=time.monotonic())
                if reply is not None:
                    item['ok']=reply.get('ok')
                    body=reply.get('value')
                    state=body.get('state') if isinstance(body,dict) else None
                    item['state']=state if state in ('unknown','delivered') else 'other'
                self.events.append(item)
            observe('admitted')
            if kind=='Read' and self.on_read is not None:self.on_read(scope)
            with socket.create_connection(('127.0.0.1',self.original['port']),2) as backend:
                backend.settimeout(2);backend.setsockopt(socket.IPPROTO_TCP,socket.TCP_NODELAY,1)
                value['cookie']=self.original['cookie'];self.write(backend,value)
                observe('node_request_sent')
                reply=self.read(backend)
                observe('node_reply_received',reply)
            if kind=='Receipt':
                self.receipts.append(dict(request=scope['request'],ok=reply.get('ok'),**{key:reply.get('value',{}).get(key) for key in ['state','digest','generation']}))
            barrier=self.barriers.get((scope['session'],kind,scope.get('request'),scope.get('cursor')))
            if barrier is not None:
                if barrier[0].hits==0:barrier[0].reply=reply
                barrier[0].hits+=1
                deadline=time.monotonic()+1.8
                barrier[0].set()
                if not barrier[1].wait(max(0,deadline-time.monotonic())):raise BarrierTimeout('fixture typed operation barrier not released')
            if self.pause==(kind,scope.get('request')) and (self.pause_cursor is None or scope.get('cursor')==self.pause_cursor):
                self.entered.set()
                if not self.release.wait(1.8): raise BarrierTimeout('fixture IPC barrier not released')
            self.write(client,reply)
            observe('client_reply_sent',reply)
        except (OSError,EOFError): pass
        except Exception as error: self.errors.append(type(error).__name__)
        finally: client.close();self.slots.release()

    def close(self):
        self.closed=True;self.release.set()
        for _,release in self.barriers.values():release.set()
        self.listener.close();self.thread.join(timeout=2)
