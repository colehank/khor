#!/usr/bin/env python3
"""Fixture-only reconciliation of one possibly accepted Shell creation."""
import json
import subprocess
import sys
import time

if not __debug__:
    raise RuntimeError('run acceptance without -O')


def resolve_create(invoke, spec, remember, timeout=8, clock=time.monotonic, pause=time.sleep):
    started = clock(); deadline = started + timeout
    token = spec['request']; query = {'CreateReceipt': {'request': token}}
    def call(action):
        left = deadline - clock()
        if left <= 0: raise TimeoutError('original Create receipt deadline')
        return invoke(action, left)
    def confirmed(session):
        assert isinstance(session, dict) and all(session.get(k) for k in ('id','generation','host_pid','shell_pid')), session
        # Retain known identity for finally cleanup even when the reply is late.
        remember(session)
        if clock() >= deadline: raise TimeoutError('late confirmed Create receipt')
        return session
    code, reply = call({'Create': spec})
    if code == 0 and reply.get('ok') is True:
        return confirmed(reply['value'])
    value = reply.get('value')
    assert code != 0 and reply.get('ok') is False and isinstance(value, dict), reply
    assert value.get('state') == 'unknown' and value.get('operation') == 'create', reply
    assert value.get('request') == token and value.get('reconcile') == query, reply
    while True:
        code, reply = call(query)
        assert code == 0 and reply.get('ok') is True, reply
        value = reply.get('value'); assert isinstance(value, dict) and value.get('request') == token, reply
        state = value.get('state')
        if state == 'confirmed':
            return confirmed(value['session'])
        assert state in ('unknown', 'not_found'), reply
        if clock() >= deadline: raise TimeoutError('original Create remained unknown')
        pause(min(.02, deadline-clock()))


def create_session(node, runtime, spec, remember):
    def invoke(action, remaining):
        result = subprocess.run([str(node), 'request', str(runtime), json.dumps(action)], capture_output=True, timeout=min(7, remaining))
        assert result.stdout, 'missing structured Create outcome; no input is replayed'
        return result.returncode, json.loads(result.stdout)
    return resolve_create(invoke, spec, remember)


def controls():
    session = dict(id='session', generation='generation', host_pid=1, shell_pid=2)
    token = 'original'; spec = dict(request=token)
    query = {'CreateReceipt': {'request':token}}
    unknown = (1, dict(ok=False, value=dict(state='unknown', operation='create', request=token, reconcile=query)))
    done = (0, dict(ok=True, value=dict(state='confirmed', request=token, session=session)))
    def case(replies, expected=None, delay=0):
        now, calls, remembered = [0.0], [], []
        def invoke(action, remaining):
            assert 0 < remaining <= .1
            calls.append(action); now[0] += delay
            reply = replies[min(len(calls)-1, len(replies)-1)]
            if isinstance(reply, Exception): raise reply
            return reply
        def pause(duration): now[0] += duration
        try:
            result = resolve_create(invoke, spec, remembered.append, .1, lambda:now[0], pause)
        except (AssertionError, TimeoutError, OSError) as error:
            assert expected is not None and isinstance(error, expected), error
        else:
            assert expected is None and result == session and remembered == [session]
        assert calls[0] == {'Create':spec} and all(action == query for action in calls[1:])
        return calls, remembered
    assert len(case([(0, dict(ok=True, value=session))])[0]) == 1
    assert len(case([unknown, (0, dict(ok=True, value=dict(state='unknown', request=token))), done])[0]) == 3
    assert len(case([unknown, (0, dict(ok=True, value=dict(state='not_found', request=token))), done])[0]) == 3
    case([unknown], AssertionError)  # An unsuccessful receipt is never confirmation.
    case([unknown, (0, dict(ok=True, value=dict(state='not_found', request=token)))], TimeoutError)
    case([unknown, (0, dict(ok=True, value=dict(state='unknown', request=token)))], TimeoutError)
    case([(1, dict(ok=False, value=dict(state='denied')))], AssertionError)
    case([(1, dict(ok=False, value=dict(state='unknown', operation='create', request='other', reconcile=query)))], AssertionError)
    case([(1, dict(ok=False, value=dict(state='unknown', operation='input', request=token, reconcile=query)))], AssertionError)
    case([(1, dict(ok=False, value=dict(state='unknown', operation='create', request=token, reconcile={'Create':spec})))], AssertionError)
    case([unknown, (0, dict(ok=True, value=dict(state='confirmed', request='other', session=session)))], AssertionError)
    case([unknown, (0, dict(ok=True, value=dict(state='unavailable', request=token)))], AssertionError)
    case([OSError('fixture failure')], OSError)
    case([unknown, OSError('receipt failure')], OSError)
    assert case([unknown, done], TimeoutError, delay=.06)[1] == [session]
    assert case([(0, dict(ok=True, value=session))], TimeoutError, delay=.11)[1] == [session]


controls()
if __name__ == '__main__':
    print('Create receipt controls passed; one Create only, bounded matching read-only reconciliation')
