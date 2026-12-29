"""Bounded fixture-only facts. No caller-supplied text enters exported records."""
import threading
import time

EVENTS = frozenset(('gate_admitted', 'node_started', 'node_returned', 'client_returned',
    'fault_install_begin', 'fault_install_end', 'barrier_created', 'barrier_armed', 'barrier_expired', 'release_requested',
    'barrier_released', 'gate_error', 'gate_transport_closed', 'first_failure',
    'cleanup_begin', 'end_started', 'end_finished', 'faults_reset', 'relay_close',
    'gate_close', 'trace_error', 'candidate_started', 'candidate_ready', 'candidate_setup_failed', 'candidate_setup_completed', 'ip_retired', 'handoff_decided', 'binding_restored', 'server_terminal_check_returned', 'server_target_ready_returned', 'server_check_returned', 'server_refusal', 'cancel_requested', 'kill_requested', 'child_stopped', 'cleanup_finished'))
OPERATIONS = frozenset(('fixture', 'original_read', 'carrier_probe', 'sibling_read',
    'selected_read', 'write_ready', 'sibling_ready', 'input', 'receipt', 'other', 'middle', 'target', 'original_session', 'sibling_session'))
CATEGORIES = frozenset(('none', 'ok', 'node_refused', 'node_session_missing', 'node_expired',
    'node_capacity', 'invalid_reply', 'barrier_timeout', 'timeout', 'assertion', 'scope_error',
    'io_error', 'stream_closed', 'interrupted', 'other', 'scenario', 'cleanup',
    'already_set', 'completed', 'node_call', 'session_exited', 'protocol_or_policy', 'deadline',
    'connection_unavailable', 'local_contention', 'stream_or_application_closed'))
LEAF_FAILURES = frozenset(('fixture_barrier_timeout', 'scenario_timeout', 'assertion_failed',
    'scope_error', 'io_error', 'stream_closed', 'interrupted', 'other', 'missing_evidence'))


def category(error):
    if type(error).__name__ == 'BarrierTimeout': return 'barrier_timeout'
    if isinstance(error, TimeoutError): return 'timeout'
    if isinstance(error, AssertionError): return 'assertion'
    if isinstance(error, ValueError): return 'scope_error'
    if isinstance(error, EOFError): return 'stream_closed'
    if isinstance(error, OSError): return 'io_error'
    if isinstance(error, (KeyboardInterrupt, SystemExit)): return 'interrupted'
    return 'other'


def reply_category(reply):
    if not isinstance(reply, dict): return 'invalid_reply'
    if reply.get('ok') is True: return 'ok'
    if reply.get('ok') is not False: return 'invalid_reply'
    # Exact known values only. Never copy the body, even on a new failure.
    return {'session not found': 'node_session_missing',
            'request expired before dispatch; not accepted': 'node_expired',
            'request expired before local dispatch; not accepted': 'node_expired',
            'node connection limit; request not accepted': 'node_capacity'}.get(
                reply.get('value') if isinstance(reply.get('value'), str) else '', 'node_refused')


def leaf_failure(value):
    failure = value.get('first_failure') if isinstance(value, dict) else None
    if not isinstance(failure, dict): return 'missing_evidence'
    if not isinstance(failure.get('category'), str): return 'missing_evidence'
    return {'barrier_timeout': 'fixture_barrier_timeout', 'timeout': 'scenario_timeout',
            'assertion': 'assertion_failed', 'scope_error': 'scope_error', 'io_error': 'io_error',
            'stream_closed': 'stream_closed', 'interrupted': 'interrupted', 'other': 'other'}.get(
                failure.get('category'), 'missing_evidence')


class Timeline:
    LIMIT = 512

    def __init__(self, started=None, clock=time.monotonic):
        self.clock = clock
        self.started = clock() if started is None else started
        self.lock = threading.RLock()
        self.events = []
        self.dropped = 0
        self.cleanup = False
        self.first_failure = None

    def emit(self, event, operation='fixture', result='none'):
        assert event in EVENTS and operation in OPERATIONS and result in CATEGORIES, 'unknown timeline vocabulary'
        with self.lock:
            row = dict(event=event, operation=operation, category=result,
                       elapsed_us=min(2**64-1, max(0, int((self.clock()-self.started)*1_000_000))),
                       cleanup=self.cleanup)
            if len(self.events) < self.LIMIT:
                self.events.append(row)
            else:
                self.dropped = min(2**31-1, self.dropped + 1)
            return row

    def fail(self, result):
        assert result in CATEGORIES
        with self.lock:
            if self.first_failure is None:
                row = self.emit('first_failure', result=result)
                self.first_failure = dict(category=result, elapsed_us=row['elapsed_us'],
                    cleanup=self.cleanup, events=[dict(event) for event in self.events], dropped=self.dropped)

    def begin_cleanup(self):
        with self.lock:
            self.cleanup = True
            self.emit('cleanup_begin')

    def snapshot(self):
        with self.lock:
            failure=None if self.first_failure is None else dict(self.first_failure,
                events=[dict(event) for event in self.first_failure['events']])
            return dict(events=[dict(event) for event in self.events], dropped=self.dropped,first_failure=failure)


class Release(threading.Event):
    def __init__(self, timeline, operation):
        super().__init__()
        self.timeline, self.operation = timeline, operation

    def set(self):
        if self.timeline is not None:
            with self.timeline.lock:
                self.timeline.emit('release_requested', self.operation,
                    'already_set' if self.is_set() else ('cleanup' if self.timeline.cleanup else 'scenario'))
        super().set()
