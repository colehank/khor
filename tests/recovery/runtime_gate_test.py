#!/usr/bin/env python3
"""Check the typed test IPC boundary over loopback, with no Khor process."""
import json
from pathlib import Path
import select
import socket
import sys
import tempfile

sys.dont_write_bytecode = True
from runtime_gate import RuntimeGate
from startup_barrier_test import check as check_startup_barrier

if not __debug__:
    raise RuntimeError('run without Python -O')


def verify(gate, backend, scope):
    def send(client, op, **change):
        value = dict(version=gate.endpoint['version'], cookie=gate.endpoint['cookie'], op=op)
        value.update(change)
        gate.write(client, value)

    address = ('127.0.0.1', gate.endpoint['port'])
    offer = {'WriteOffer': scope}
    legacy = {'Read': dict(scope, cursor=2**64-1)}
    # Peer Relay carrier Ready and terminal WriteReady are independent.
    # Run both dispatch orders so neither can accidentally satisfy the other.
    def roundtrip(op, entered, unlock, reply, unrelated=None):
        with socket.create_connection(address, 2) as client:
            send(client, op)
            ready, _, _ = select.select([backend, client], [], [], 2)
            assert ready == [backend], ('preflight did not reach Node', gate.errors)
            connection, _ = backend.accept()
            with connection:
                connection.settimeout(2)
                assert gate.read(connection) == dict(version=1, cookie='node', op=op)
                gate.write(connection, reply)
            assert entered.wait(1) and not select.select([client], [], [], 0)[0]
            if unrelated is not None:
                assert not unrelated.is_set()
            unlock.set()
            assert gate.read(client) == reply
            assert entered.hits==1 and entered.reply==reply
    writable = dict(ok=True, value=dict(input_ready=False, offer=None))
    alive = dict(ok=True, value=dict(input_ready=False, exited=False))
    offered, release = gate.pause_write_ready()
    sentinel, resume = gate.pause_operation('Read', cursor=2**64-1)
    roundtrip(offer, offered, release, writable, sentinel)
    roundtrip(legacy, sentinel, resume, alive)
    offered, release = gate.pause_write_ready()
    sentinel, resume = gate.pause_operation('Read', cursor=2**64-1)
    roundtrip(legacy, sentinel, resume, alive, offered)
    roundtrip(offer, offered, release, writable)
    old, allow = gate.pause_write_ready(legacy_read=True)
    roundtrip(legacy, old, allow, alive)
    assert not gate.errors
    # A healthy sibling cannot satisfy the selected session's Ready barrier.
    sibling=dict(id='sibling',generation='sibling-active')
    record=gate.runtime/'sessions'/sibling['id']/'session.json'
    record.parent.mkdir(parents=True);record.write_text(json.dumps(sibling))
    gate.add_session(sibling)
    for invalid_session in ('unbound',''):
        try:gate.pause_operation('WriteOffer',session=invalid_session)
        except AssertionError:pass
        else:raise AssertionError('unbound barrier session accepted')
    selected,_=gate.pause_operation('WriteOffer')
    sibling_offer={'WriteOffer':dict(session=sibling['id'],generation=sibling['generation'])}
    with socket.create_connection(address,2) as client:
        send(client,sibling_offer)
        connection,_=backend.accept()
        with connection:
            assert gate.read(connection)==dict(version=1,cookie='node',op=sibling_offer)
            gate.write(connection,writable)
        assert gate.read(client)==writable
    assert not selected.is_set() and selected.hits==0 and selected.reply is None
    for op, change in [
        ({'WriteOffer': dict(scope, session='unbound')}, {}),
        ({'WriteOffer': dict(scope, generation='stale')}, {}),
        ({'WriteOffer': dict(scope, session='unbound', generation=None)}, {}),
        ({'WriteOffer': {'session': scope['session']}}, {}),
        ({'WriteOffer': dict(scope, request='1')}, {}),
        ({'WriteOffer': dict(scope, cursor=0)}, {}),
        ({'WriteOffer': scope, 'Input': scope}, {}),
        ({'InputOffered': scope}, {}),
        ({'End': scope}, {}),
        (offer, {'cookie': 'node'}),
        (offer, {'version': 2}),
        (offer, {'version': True}),
    ]:
        with socket.create_connection(address, 2) as client:
            send(client, op, **change)
            assert client.recv(1) == b''
        assert gate.errors == ['ValueError'], gate.errors
        gate.errors.clear()
        assert not select.select([backend], [], [], 0)[0]
    assert gate.calls == [(kind, None) for kind in ('WriteOffer', 'Read', 'Read', 'WriteOffer', 'Read', 'WriteOffer')]
    assert not gate.receipts


with tempfile.TemporaryDirectory() as temp, socket.socket() as backend:
    runtime = Path(temp)
    session = dict(id='selected', generation='active')
    record = runtime / 'sessions' / session['id'] / 'session.json'
    record.parent.mkdir(parents=True)
    record.write_text(json.dumps(session))
    backend.bind(('127.0.0.1', 0))
    backend.listen(1)
    (runtime / 'node.json').write_text(json.dumps(dict(
        version=1, port=backend.getsockname()[1], cookie='node')))
    gate = RuntimeGate(runtime / 'gate', runtime, session)
    try:
        verify(gate, backend, dict(session=session['id'], generation=session['generation']))
    finally:
        gate.close()
check_startup_barrier()
print('RuntimeGate WriteOffer scope, legacy Read and negative controls passed')
