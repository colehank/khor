"""Fixture-only receipt/revocation rendezvous; no product operation is synthesized."""
import os
import select
import time
from runtime_gate import BarrierTimeout


def receipt_captured(notify, release, generation, digest):
    def hold(reply, request, deadline):
        assert request == '1' and reply.get('ok') is True
        value = reply.get('value')
        assert isinstance(value, dict) and value.get('state') == 'unknown'
        assert value.get('generation') == generation and value.get('digest') == digest
        assert time.monotonic() < deadline
        assert os.write(notify, b'R') == 1
        # Waiting for actual PTY publication prerequisites consumes only the
        # original five-second confirmation budget. The existing 1.8-second
        # fixture barrier begins when the parent is ready to revoke.
        def receive(expected, until, stage):
            remaining=until-time.monotonic()
            if remaining<=0 or not select.select([release],[],[],remaining)[0]:
                raise BarrierTimeout(stage)
            assert os.read(release,1)==expected, 'invalid receipt release phase'
            if time.monotonic()>=until:raise BarrierTimeout(stage)
        receive(b'B',deadline,'revocation prerequisites did not become ready')
        revoke_deadline=min(deadline,time.monotonic()+1.8)
        assert os.write(notify,b'B')==1
        receive(b'1',revoke_deadline,'original receipt revocation barrier exceeded its budget')
    return hold


def read_ready(notify):
    if not select.select([notify], [], [], 0)[0]:
        return False
    assert os.read(notify, 1) == b'R', 'invalid original-receipt observation'
    return True


def release_receipt(release, *, ready, entered, initial, revoked, started):
    assert ready and entered and revoked and started, 'revocation prerequisites incomplete'
    assert isinstance(initial, dict) and initial.get('ok') is True and initial.get('state') == 'unknown'
    assert os.write(release, b'1') == 1


def arm_receipt(release, *, ready, entered, initial):
    assert ready and entered, 'receipt prerequisites incomplete'
    assert isinstance(initial,dict) and initial.get('ok') is True and initial.get('state')=='unknown'
    assert os.write(release,b'B')==1


def read_started(notify):
    if not select.select([notify],[],[],0)[0]:return False
    assert os.read(notify,1)==b'B', 'invalid revocation barrier observation'
    return True
