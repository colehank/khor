"""Transparent test-only WebSocket V3 data fault; the native Relay stays intact."""
import os
import queue
import socket
import struct
import threading
import time


def exact(sock, size):
    data = b''
    while len(data) < size:
        chunk = sock.recv(size-len(data))
        if not chunk: raise EOFError('proxy stream ended')
        data += chunk
    return data


def header(sock):
    data = b''
    while not data.endswith(b'\r\n\r\n'):
        data += exact(sock, 1)
        if len(data) > 16384: raise ValueError('oversized fixture upgrade')
    return data


def frame(sock):
    head = exact(sock, 2); size = head[1] & 127
    if size == 126: extra = exact(sock, 2); size = struct.unpack('!H', extra)[0]; head += extra
    elif size == 127: extra = exact(sock, 8); size = struct.unpack('!Q', extra)[0]; head += extra
    if size > 2**20 or not head[0] & 128: raise ValueError('unexpected fragmented/oversized fixture frame')
    mask = exact(sock, 4) if head[1] & 128 else b''
    data = exact(sock, size)
    payload = bytes(b ^ mask[i % 4] for i, b in enumerate(data)) if mask else data
    return head+mask+data, head[0] & 15, payload


def masked_binary(payload):
    if len(payload) >= 126: raise ValueError('fixture Ping oversized')
    mask = os.urandom(4)
    return bytes([130, 128+len(payload)]) + mask + bytes(b ^ mask[i % 4] for i,b in enumerate(payload))


class RelayGate:
    def __init__(self, on_data=None):
        self.listener = socket.socket(); self.listener.bind(('127.0.0.1', 0)); self.listener.listen()
        self.url = 'http://127.0.0.1:%d/' % self.listener.getsockname()[1]
        self.backend = None; self.wedged = False; self.probing = False; self.closed = False
        self.connection_count = 0; self.drop_existing_before = None
        self.on_data=on_data
        self.data_delay=0; self.drop_from=None; self.data_seen=0
        self.data_dropped = self.control_pongs = 0; self.connections = []; self.errors = []
        self.thread = threading.Thread(target=self.accept, daemon=True); self.thread.start()

    def accept(self):
        self.listener.settimeout(.1)
        while not self.closed:
            try: client, _ = self.listener.accept()
            except socket.timeout: continue
            except OSError: return
            threading.Thread(target=self.connect, args=(client,), daemon=True).start()

    def connect(self, client):
        backend = None
        self.connection_count += 1
        connection_id = self.connection_count
        try:
            if not self.backend: raise ValueError('fixture backend not ready')
            backend = socket.create_connection(self.backend, 3)
            backend.settimeout(None)
            self.connections += [client, backend]
            backend.sendall(header(client)); client.sendall(header(backend))
            lock = threading.Lock(); authenticated = threading.Event(); nonce = os.urandom(8)
            def ping():
                while not self.closed:
                    if authenticated.wait(.1) and (self.wedged or self.probing):
                        try:
                            with lock: backend.sendall(masked_binary(b'\x09'+nonce))
                        except OSError: return
                    time.sleep(.1)
            threading.Thread(target=ping, daemon=True).start()
            def forward(source, target, from_server):
                pending=queue.Queue(maxsize=32)
                def transmit(raw):
                    if target is backend:
                        with lock: target.sendall(raw)
                    else: target.sendall(raw)
                def delayed():
                    try:
                        while not self.closed:
                            try: due,raw,payload=pending.get(timeout=.1)
                            except queue.Empty: continue
                            while not self.closed and time.monotonic()<due: time.sleep(max(0,min(.05,due-time.monotonic())))
                            if self.wedged or (self.drop_existing_before is not None and connection_id <= self.drop_existing_before) or (from_server and self.drop_from is not None and payload[1:33]==self.drop_from):
                                self.data_dropped+=1;continue
                            if not self.closed: transmit(raw)
                    except OSError: pass
                threading.Thread(target=delayed,daemon=True).start()
                try:
                    while not self.closed:
                        raw, opcode, payload = frame(source)
                        if from_server and opcode == 2 and payload[:1] == b'\x02': authenticated.set()
                        if from_server and opcode == 2 and payload == b'\x0a'+nonce:
                            self.control_pongs += 1
                            continue
                        data_frame=opcode==2 and payload[:1] in [b'\x04',b'\x05',b'\x06',b'\x07']
                        if data_frame:
                            self.data_seen+=1
                            if self.on_data is not None:self.on_data(from_server,payload)
                        source_blocked=(from_server and self.drop_from is not None and payload[1:33]==self.drop_from)
                        if data_frame and (self.wedged or (self.drop_existing_before is not None and connection_id <= self.drop_existing_before) or source_blocked):
                            self.data_dropped += 1
                            continue
                        if data_frame and self.data_delay>0:
                            if len(raw)>65580: raise ValueError('delayed fixture datagram oversized')
                            pending.put_nowait((time.monotonic()+self.data_delay,raw,payload))
                        else: transmit(raw)
                except (EOFError, OSError): pass
                except Exception as error: self.errors.append(str(error))
                finally:
                    for sock in [source, target]:
                        try: sock.shutdown(socket.SHUT_RDWR)
                        except OSError: pass
            threading.Thread(target=forward, args=(client,backend,False), daemon=True).start()
            forward(backend,client,True)
        except (EOFError, OSError): pass
        except Exception as error: self.errors.append(str(error))
        finally:
            client.close()
            if backend: backend.close()

    def close(self):
        self.closed=True; self.listener.close()
        for sock in self.connections:
            try: sock.close()
            except OSError: pass
        self.thread.join(timeout=2)
