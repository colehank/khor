"""Source-calibrated deterministic schedule control; no runtime resources."""
from pathlib import Path

BASE = (0, 20, 50, 100)
EXTRA = (100, 100)
MAX_INITIAL_RECEIPTS = 6


def model(ready_ms, eligible=True, unconfirmed_at=None):
    now=0; calls=[]
    for delay in BASE:
        now+=delay; calls.append(now)
        if now>=ready_ms: return now,calls
    baseline_end=now
    if eligible:
        for delay in EXTRA:
            if unconfirmed_at is not None and now>=unconfirmed_at: break
            now+=delay; calls.append(now)
            if now>=ready_ms: return now,calls
    now=max(now,baseline_end+500); calls.append(now)
    return now,calls


def calibrate(source):
    helper=(Path(__file__).resolve().parents[2]/'apps/desktop/src/session_view/receipt_query.rs').read_text()
    assert '&[0, 20, 50, 100][..]' in helper
    assert 'receipt_query::run(' in source
    assert '250u64.saturating_mul(1u64 << this.query_round.min(5))' in source
    assert 'let initial = self.query_round == 0;' in source


if __name__=='__main__':
    calibrate((Path(__file__).resolve().parents[2]/'apps/desktop/src/session_view.rs').read_text())
