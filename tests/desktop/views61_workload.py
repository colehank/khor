"""Bounded synthetic PTY program; existing read-only CLI adapter consumes its journal."""
import json
import os
from pathlib import Path
import select
import sys
import time
import uuid


def run(history, sid, cwd, status):
    parent = None
    def record(role, text):
        nonlocal parent
        identifier = str(uuid.uuid4())
        message = {'role': role, 'content': text if role == 'user' else [{'type': 'text', 'text': text}]}
        if role == 'assistant':
            message.update(id='msg_' + identifier, type='message', model='explicit-interop-fixture',
                           stop_reason='end_turn', stop_sequence=None, usage={'input_tokens': 1, 'output_tokens': 1})
        value = {'type': role, 'uuid': identifier, 'parentUuid': parent, 'sessionId': sid, 'cwd': cwd,
                 'version': '2.1.327', 'userType': 'external', 'isSidechain': False,
                 'timestamp': '2026-12-20T12:00:00.000Z', 'message': message}
        with history.open('a') as output:
            output.write(json.dumps(value) + '\n')
            output.flush()
        parent = identifier
    state = {'pid': os.getpid(), 'starts': 0, 'unexpected': 0, 'ticks': 0, 'running': False}
    def publish():
        pending = status.with_suffix('.pending')
        pending.write_text(json.dumps(state))
        pending.replace(status)
    record('user', 'PROFILE0:initial-user')
    record('assistant', 'PROFILE0:initial-assistant')
    for index in range(100):
        text = 'normal synthetic history line %03d: retained output and scroll' % index
        record('assistant', text)
        print(text, flush=True)
    publish()
    started = None
    expires = time.monotonic() + 90
    while time.monotonic() < expires:
        if select.select([sys.stdin], [], [], .025)[0]:
            line = sys.stdin.readline()
            if not line:
                return
            if line.rstrip('\r\n') == 'run' and state['starts'] == 0:
                state['starts'] = 1
                state['running'] = True
                started = time.monotonic()
                record('user', 'run')
                publish()
            else:
                state['unexpected'] += 1
                publish()
        if state['running'] and time.monotonic() - started >= state['ticks'] * .25:
            state['ticks'] += 1
            text = 'normal running work tick %03d' % state['ticks']
            print(text, flush=True)
            record('assistant', text)
            state['running'] = state['ticks'] < 120
            publish()


if __name__ == '__main__':
    run(Path(sys.argv[1]), sys.argv[2], sys.argv[3], Path(sys.argv[4]))
