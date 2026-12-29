#!/usr/bin/env python3
"""Summarize bounded QA-only timing records, without copying arbitrary log text."""
import argparse
import json
from pathlib import Path

OPERATIONS = {'write_ready', 'input', 'receipt'}
PAIRS = ('client_authorize', 'server_lock', 'server_authorize', 'local',
         'response', 'preflight_recheck', 'writer_scope', 'highwater',
         'pending', 'pty', 'delivered')
EVENTS = {value + suffix for value in PAIRS for suffix in ('_begin', '_end')}
EVENTS |= {'client_send', 'client_reply', 'server_received'}


def summarize(lines):
    events = []
    pending = {}
    durations = []
    for index, line in enumerate(lines):
        if index >= 4096 or len(events) == 256:
            break
        if len(line) > 256:
            continue
        try:
            value = json.loads(line)
        except (ValueError, TypeError):
            continue
        if not isinstance(value, dict) or set(value) != {'qa_input'}:
            continue
        event = value['qa_input']
        if not isinstance(event, dict) or set(event) != {'operation', 'event', 'elapsed_us'}:
            continue
        operation, stage, elapsed = (event[key] for key in ('operation', 'event', 'elapsed_us'))
        if (not isinstance(operation, str) or operation not in OPERATIONS
                or not isinstance(stage, str) or stage not in EVENTS
                or type(elapsed) is not int or not 0 <= elapsed <= 2**64 - 1):
            continue
        events.append(event)
        if stage.endswith('_begin'):
            pending[(operation, stage[:-6])] = elapsed
        elif stage.endswith('_end'):
            base = stage[:-4]
            start = pending.pop((operation, base), None)
            if start is not None and elapsed >= start:
                durations.append({'operation': operation, 'stage': base, 'duration_us': elapsed - start})
    return {'events': events, 'durations': durations}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('logs', nargs='+', type=Path)
    args = parser.parse_args()
    streams = []
    for index, path in enumerate(args.logs):
        with path.open(errors='replace') as stream:
            # Each read and the number of reads are bounded independently.
            def lines():
                for _ in range(4096):
                    line = stream.readline(4097)
                    if not line:
                        return
                    yield line
            streams.append({'index': index, **summarize(lines())})
    print(json.dumps({'streams': streams}))


if __name__ == '__main__':
    main()
