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
        remaining = deadline-time.monotonic()
        if remaining <= 0 or not select.select([release], [], [], remaining)[0]:
            raise BarrierTimeout('original receipt was not released after revocation')
        assert os.read(release, 1) == b'1', 'invalid receipt release'
        if time.monotonic() >= deadline:
            raise BarrierTimeout('original receipt release exceeded its barrier budget')
    return hold


def read_ready(notify):
    if not select.select([notify], [], [], 0)[0]:
        return False
    assert os.read(notify, 1) == b'R', 'invalid original-receipt observation'
    return True


def release_receipt(release, *, ready, entered, initial, revoked):
    assert ready and entered and revoked, 'revocation prerequisites incomplete'
    assert isinstance(initial, dict) and initial.get('ok') is True and initial.get('state') == 'unknown'
    assert os.write(release, b'1') == 1
