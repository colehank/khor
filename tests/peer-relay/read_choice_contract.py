"""Proposed acceptance gates only; not a product selector. Await owner confirmation."""
TRIGGER_READS = 2
SLOW_MS = 200
TRIGGER_WINDOW_MS = 2000
PAIR_COUNT = 3
MIN_CONFIRM_MS = 2000
EPISODE_MS = 8000
CANDIDATES = 1
PREPARE_MS = 750
READ_MS = 500
EXTRA_SENTINEL_READS = 1
EXTRA_MEASURED_READS = 3
COOLDOWN_MS = 60000


def repeated_gain(primary_ms, candidate_ms, span_ms):
    if len(primary_ms)!=PAIR_COUNT or len(candidate_ms)!=PAIR_COUNT or not MIN_CONFIRM_MS<=span_ms<=EPISODE_MS:
        return False
    if any(type(v) not in (int,float) or v<=0 for v in (*primary_ms,*candidate_ms)):
        return False
    if max(candidate_ms)>1.5*min(candidate_ms):return False
    return all(c<=.75*p and p-c>=10 for p,c in zip(primary_ms,candidate_ms))


def fresh_pair(sample, decision_us, context):
    required=('request_started_us','completed_us','observed_at_us','context')
    if any(key not in sample for key in required) or sample['context']!=context:return False
    start,end,observed=(sample[key] for key in required[:3])
    return (all(type(v) is int for v in (start,end,observed,decision_us))
            and 0<=decision_us<=start<=end<=observed
            and observed-end<=2_000_000)
