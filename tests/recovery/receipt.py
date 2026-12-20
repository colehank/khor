"""Confirm one already-submitted input; this helper can only query its receipt."""
import time

if not __debug__:
    raise RuntimeError('run without Python -O; assertions are acceptance checks')


def confirm_delivery(initial, request, generation, digest, deadline, query):
    reply = initial
    while True:
        if time.monotonic() >= deadline:
            raise TimeoutError('initial input confirmation deadline')
        assert isinstance(reply, dict) and reply.get('ok') is True, 'input or receipt rejected'
        receipt = reply.get('value')
        assert isinstance(receipt, dict), 'input receipt missing'
        assert receipt.get('generation') == generation, 'input receipt generation mismatch'
        assert receipt.get('digest') == digest, 'input receipt digest mismatch'
        state = receipt.get('state')
        if state == 'delivered':
            return receipt
        assert state == 'unknown', 'unexpected input receipt state'
        # Read only, bounded frequency, and one deadline shared with Input.
        time.sleep(min(.05, max(0, deadline - time.monotonic())))
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            raise TimeoutError('initial input confirmation deadline')
        reply = query(request, remaining)
