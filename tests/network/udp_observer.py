#!/usr/bin/env python3
"""Check optional UDP receive counters without touching system network settings."""
import json
import os
from pathlib import Path
import struct
import subprocess
import sys

if not __debug__:
    raise RuntimeError('run without Python -O')
library = str(Path(sys.argv[1]).resolve())
root = Path(sys.argv[2]).resolve()
os.umask(0o077)
root.mkdir(mode=0o700)
worker = r'''
import json,mmap,os,socket,struct,time
file=open(os.environ['KHOR_TEST_UDP_GATE'],'r+b');state=mmap.mmap(file.fileno(),0)
receiver=socket.socket(socket.AF_INET,socket.SOCK_DGRAM);receiver.bind(('127.0.0.1',0));receiver.settimeout(1)
wanted=socket.socket(socket.AF_INET,socket.SOCK_DGRAM);wanted.bind(('127.0.0.1',0));address=wanted.getsockname()
other=socket.socket(socket.AF_INET,socket.SOCK_DGRAM);other.bind(('127.0.0.1',0))
state[:8]=struct.pack('Q',3|(address[1]<<16))
wanted.sendto(b'abc',receiver.getsockname());assert receiver.recvmsg(64)[0]==b'abc'
other.sendto(b'wrong',receiver.getsockname());assert receiver.recvmsg(64)[0]==b'wrong'
wanted.sendto(b'',receiver.getsockname());assert receiver.recvmsg(64)[0]==b''
receiver.setblocking(False)
try:receiver.recvmsg(64);raise AssertionError('empty nonblocking receive succeeded')
except BlockingIOError:pass
wanted.close()
receiver.setsockopt(socket.IPPROTO_IP,11,1) # Linux IP_RECVERR, this owned socket only.
receiver.sendto(b'error',address)
error_seen=False
for _ in range(100):
 try:
  _,_,flags,_=receiver.recvmsg(64,256,socket.MSG_ERRQUEUE|socket.MSG_DONTWAIT)
  assert flags&socket.MSG_ERRQUEUE;error_seen=True;break
 except BlockingIOError:time.sleep(.005)
assert error_seen,'ICMP error-queue negative control was not exercised'
values=struct.unpack('Q'*(len(state)//8),state[:])
if len(values)==5:assert values[3:]==(2,3),values
assert values[1:3]==(0,0),values
# Replay the original 24-byte dropping ABI, including successful send return.
state[:24]=struct.pack('QQQ',1,0,0)
receiver.setsockopt(socket.IPPROTO_IP,11,0)
sender=socket.socket(socket.AF_INET,socket.SOCK_DGRAM)
assert sender.sendmsg([b'dropped'],[],0,receiver.getsockname())==7
receiver.settimeout(.1)
try:receiver.recvmsg(64);raise AssertionError('original drop mode forwarded a packet')
except (TimeoutError,socket.timeout):pass
assert struct.unpack('QQQ',state[:24])[1:]==(1,7)
print(json.dumps({'passed':True,'record_bytes':len(state),'matching_udp_received':2,
 'matching_payload_bytes':3,'receive_counter_available':len(state)==40,'wrong_port_ignored':True,'failed_receive_ignored':True,
 'error_queue_ignored':True,'zero_length_udp_counted':True,'original_drop_abi_preserved':True}))
receiver.close();other.close();sender.close();state.close();file.close()
'''
results = []
for size in [24, 40]:
    path = root / ('record-%s' % size)
    path.write_bytes(bytes(size))
    environment = dict(os.environ, LD_PRELOAD=library, KHOR_TEST_UDP_GATE=str(path))
    result = subprocess.run([sys.executable, '-S', '-c', worker], env=environment,
                            capture_output=True, timeout=8)
    if result.returncode:
        raise RuntimeError('UDP observer control failed: ' + result.stderr.decode())
    results.append(json.loads(result.stdout))
(root / 'results.json').write_text(json.dumps(results, indent=2) + '\n')
print(json.dumps(results))
