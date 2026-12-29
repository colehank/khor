"""Finite-sample summaries and own-process Linux observations only."""
import math
from pathlib import Path


def summary(values):
    assert values and all(math.isfinite(x) and x >= 0 for x in values)
    ordered = sorted(values)
    def quantile(q, minimum):
        return ordered[math.ceil(q * len(ordered))-1] if len(ordered) >= minimum else None
    return dict(n=len(values), p50_ms=quantile(.50, 2), p95_ms=quantile(.95, 20),
                p99_ms=quantile(.99, 100), max_ms=max(values), method='nearest_rank',
                missing_tail='insufficient_samples' if len(values) < 100 else None)


def proc(pid):
    try:
        root = Path('/proc') / str(pid)
        fields = (root / 'stat').read_text().rsplit(')', 1)[1].split()
        result = dict(state=fields[0], cpu_ticks=int(fields[11])+int(fields[12]),
                      start_ticks=int(fields[19]), fd_count=len(list((root / 'fd').iterdir())),
                      threads=int(next(line.split()[1] for line in (root / 'status').read_text().splitlines()
                                       if line.startswith('Threads:'))), pss_kib=None)
        try:
            result['pss_kib'] = int(next(line.split()[1] for line in (root / 'smaps_rollup').read_text().splitlines()
                                          if line.startswith('Pss:')))
        except (OSError, StopIteration, ValueError):
            pass
        return result
    except (OSError, IndexError, StopIteration, ValueError):
        return None


def resource_summary(rows, ticks_per_second, elapsed):
    valid = [row for row in rows if row is not None]
    if len(valid) != len(rows) or len(valid)<2 or len({row['start_ticks'] for row in valid}) != 1:
        return dict(observed=False, reason='missing_or_replaced_process')
    if (not math.isfinite(elapsed) or elapsed<=0 or ticks_per_second<=0
            or any(b['cpu_ticks']<a['cpu_ticks'] for a,b in zip(valid,valid[1:]))):
        return dict(observed=False, reason='invalid_duration_or_cpu_counter')
    def peak(key):
        values = [row[key] for row in valid if row[key] is not None]
        return max(values) if values else None
    cpu = (valid[-1]['cpu_ticks']-valid[0]['cpu_ticks']) / ticks_per_second
    return dict(observed=True, samples=len(valid), sampled_peak_pss_kib=peak('pss_kib'),
                sampled_peak_fd=peak('fd_count'), sampled_peak_threads=peak('threads'),
                cpu_seconds=cpu, cpu_percent_one_core=100*cpu/elapsed if elapsed else None,
                measurement='sampled_not_exact_peak')


def evaluate(phases, p95_ms, ratio, bulk_bps, p99_ms=None):
    limits = dict(max_p95_ms=p95_ms, max_p95_ratio=ratio, min_bulk_bps=bulk_bps, max_p99_ms=p99_ms)
    if any(value is None for value in (p95_ms,ratio,bulk_bps)):
        return dict(passed=None,status='not_configured',limits=limits)
    before, during = phases
    checks = []
    for metric in ('input_reply_ms','receipt_ms','read_ms'):
        a,b = before['latency'][metric],during['latency'][metric]
        valid = a['p95_ms'] is not None and b['p95_ms'] is not None and a['p95_ms']>0
        checks.append(dict(metric=metric,p95_absolute=valid and b['p95_ms']<=p95_ms,
                           p95_ratio=valid and b['p95_ms']/a['p95_ms']<=ratio,
                           p99=None if p99_ms is None else b['p99_ms'] is not None and b['p99_ms']<=p99_ms))
    throughput = during['effective_payload_bytes_per_second']
    return dict(passed=all(row['p95_absolute'] and row['p95_ratio'] and row['p99'] is not False for row in checks)
                and throughput is not None and throughput>=bulk_bps,
                status='evaluated',limits=limits,checks=checks,bulk=throughput is not None and throughput>=bulk_bps)


def fairness(values):
    return sum(values)**2/(len(values)*sum(value*value for value in values)) if values and any(values) else None


class OverlapFailure(AssertionError):
    def __init__(self, check, initial, last, elapsed_ms, observations):
        super().__init__('bounded bulk overlap not established')
        self.check=check
        self.facts=dict(initial=initial,last=last,overlap_wait_ms=elapsed_ms,observations=observations)


def wait_for_overlap(snapshot, deadline, *, clock=None, pause=None):
    """Observe only a healthy spawn/between handoff, never retry business IO."""
    import time
    clock=clock or time.monotonic;pause=pause or time.sleep
    started=clock();end=min(started+.05,deadline)
    initial=None
    for observations in range(1,65):
        current=snapshot()
        if initial is None:initial=current
        now=clock();elapsed=(now-started)*1000
        def fail(check):raise OverlapFailure(check,initial,current,elapsed,observations)
        children=current.get('worker_child_states',[])
        if current['errors'] or 'exited_error' in children:fail('overlap_worker_failed')
        if now>=end:fail('overlap_deadline')
        if current['active']>0:
            return dict(counters=current,overlap_wait_ms=elapsed,observations=observations,initial=initial)
        if current['unstarted_chunks']<=0:fail('overlap_exhausted')
        states=current['worker_states']
        # A successful exited child is a natural handoff even before its
        # communicate()/JSON validation worker has advanced its state label.
        transitions=[(state in ('spawning','between','exhausted') and child=='unregistered')
                     or (state in ('request','validating') and child=='exited_ok')
                     for state,child in zip(states,children)]
        if not current['live_workers'] or len(children)!=len(states) or not all(transitions) or all(state=='exhausted' for state in states):
            fail('overlap_not_handoff')
        pause(min(.001,end-now))
    fail('overlap_observation_bound')


class CancellationFailure(AssertionError):
    def __init__(self, check, facts):
        super().__init__('one real bulk cancellation not confirmed')
        self.check,self.facts=check,facts


CLOCK_CHECKS=frozenset({
    'bulk_active_at_send','bulk_active_before_input','bulk_cancel_and_close',
    'bulk_cleanup_failure','bulk_counters_after_read','bulk_counters_at_send',
    'bulk_measured_progress','bulk_overlap_prepare','bulk_reply_failure',
    'bulk_sample_progress','bulk_spawn_failure','bulk_startup_progress',
    'bulk_startup_ready','bulk_validation_failure','cleanup_complete',
    'failure','final_effect_and_session_identity','frozen_performance_limits',
    'input_or_receipt_allowed','input_reply','ordered_effect_confirmation',
    'original_input_deadline','original_receipt_reply','phase_deadline',
    'phase_final_counters','phase_setup','receipt_deadline',
    'receipt_identity','receipt_state','setup',
    'terminal_read_marker','terminal_read_reply','withdrawal_checks',
})


def safe_returncode(value):
    return value if type(value) is int and -128<=value<=255 else None


class ClockTrace:
    """Constant-space relative observations at existing checkpoints; no sampler."""
    def __init__(self,read_clock=None):
        import threading
        import time
        self.read_clock=read_clock or (lambda:(time.time_ns(),time.monotonic_ns()))
        self.lock=threading.Lock()
        self.wall,self.mono=self.read_clock()
        self.previous=(self.wall,self.mono)
        self.count=0;self.latest=self.minimum=self.maximum=self.first_jump=None
        self.observe('setup')

    def observe(self,check):
        assert check in CLOCK_CHECKS, 'unknown clock checkpoint'
        with self.lock:
            wall,mono=self.read_clock()
            drift=(wall-self.wall)-(mono-self.mono)
            increment=(wall-self.previous[0])-(mono-self.previous[1])
            event=dict(check=check,monotonic_elapsed_ms=round((mono-self.mono)/1e6,3),
                       wall_minus_monotonic_ms=round(drift/1e6,3),increment_ms=round(increment/1e6,3))
            self.previous=(wall,mono);self.count+=1;self.latest=event
            if self.minimum is None or event['wall_minus_monotonic_ms']<self.minimum['wall_minus_monotonic_ms']:self.minimum=event
            if self.maximum is None or event['wall_minus_monotonic_ms']>self.maximum['wall_minus_monotonic_ms']:self.maximum=event
            if self.first_jump is None and abs(increment)>=250_000_000:self.first_jump=event
            return dict(event)

    def report(self):
        with self.lock:
            return dict(observations=self.count,measurement='relative_checkpoints_only',
                        latest=dict(self.latest),minimum=dict(self.minimum),maximum=dict(self.maximum),
                        first_increment_at_least_250ms=dict(self.first_jump) if self.first_jump else None)
