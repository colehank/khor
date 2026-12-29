#!/usr/bin/env python3
"""Real local pipes exercise receipt/revocation ordering, including bad timing."""
import os
import select
import threading
import time
from runtime_gate import BarrierTimeout
from startup_barrier import read_ready, read_started, arm_receipt, receipt_captured, release_receipt

if not __debug__:
    raise RuntimeError('run without Python -O')


def check():
    reply=dict(ok=True,value=dict(state='unknown',generation='current',digest='0'*64))
    initial=dict(ok=True,state='unknown')
    notify,output=os.pipe();release,input_=os.pipe()
    try:
        for missing in ('ready','entered','revoked','started','initial'):
            values=dict(ready=True,entered=True,revoked=True,started=True,initial=initial)
            values[missing]=dict(ok=True,state='delivered') if missing=='initial' else False
            try:release_receipt(input_,**values)
            except AssertionError:pass
            else:raise AssertionError('early release passed')
            assert not select.select([release],[],[],0)[0]
        for missing in ('ready','entered','initial'):
            values=dict(ready=True,entered=True,initial=initial)
            values[missing]=dict(ok=True,state='delivered') if missing=='initial' else False
            try:arm_receipt(input_,**values)
            except AssertionError:pass
            else:raise AssertionError('arming without prerequisites passed')
            assert not select.select([release],[],[],0)[0]
        try:receipt_captured(output,release,'current','0'*64)(reply,'2',time.monotonic()+1)
        except AssertionError:pass
        else:raise AssertionError('other receipt identity passed')
        assert not select.select([notify],[],[],0)[0]
        for invalid in (
            dict(ok=False,value=reply['value']),
            dict(ok=True,value=dict(reply['value'],state='delivered')),
            dict(ok=True,value=dict(reply['value'],generation='stale')),
            dict(ok=True,value=dict(reply['value'],digest='1'*64)),
        ):
            unlocked=threading.Event()
            try:receipt_captured(output,release,'current','0'*64)(invalid,'1',time.monotonic()+1)
            except AssertionError:pass
            else:raise AssertionError('wrong receipt passed')
            assert not unlocked.is_set() and not select.select([notify],[],[],0)[0]
        unlocked=threading.Event();errors=[]
        def hold(deadline):
            try:
                receipt_captured(output,release,'current','0'*64)(reply,'1',deadline)
                unlocked.set()
            except Exception as error:errors.append(error)
        worker=threading.Thread(target=hold,args=(time.monotonic()+3,))
        worker.start();assert select.select([notify],[],[],1)[0] and read_ready(notify)
        assert not unlocked.is_set()
        arm_receipt(input_,ready=True,entered=True,initial=initial)
        assert select.select([notify],[],[],1)[0] and read_started(notify)
        release_receipt(input_,ready=True,entered=True,initial=initial,revoked=True,started=True)
        worker.join(1);assert not worker.is_alive() and not errors and unlocked.is_set()
        # No release remains a fixture failure; a late byte cannot heal it.
        unlocked.clear();worker=threading.Thread(target=hold,args=(time.monotonic()+.02,))
        worker.start();assert select.select([notify],[],[],1)[0] and read_ready(notify)
        worker.join(1);assert not worker.is_alive()
        assert len(errors)==1 and isinstance(errors[0],BarrierTimeout) and not unlocked.is_set()
        os.write(input_,b'1');assert not unlocked.is_set()
        assert os.read(release,1)==b'1'
        errors.clear();unlocked.clear()
        worker=threading.Thread(target=hold,args=(time.monotonic()+3,))
        worker.start();assert select.select([notify],[],[],1)[0] and read_ready(notify)
        arm_receipt(input_,ready=True,entered=True,initial=initial)
        assert select.select([notify],[],[],1)[0] and read_started(notify)
        began=time.monotonic();worker.join(2)
        assert not worker.is_alive() and len(errors)==1 and isinstance(errors[0],BarrierTimeout)
        assert time.monotonic()-began>=1.7 and not unlocked.is_set()
        os.write(input_,b'1');assert not unlocked.is_set();assert os.read(release,1)==b'1'
        os.write(output,b'bad')
        try:read_ready(notify)
        except AssertionError:pass
        else:raise AssertionError('invalid readiness passed')
    finally:
        for fd in (notify,output,release,input_):os.close(fd)


if __name__=='__main__':
    check()
    print('startup receipt/revocation barrier ordering and negative controls passed')
