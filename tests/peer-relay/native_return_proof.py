"""Pure acceptance checks; output contains scalar evidence, never terminal data."""
import math

if not __debug__:
    raise RuntimeError('run acceptance without -O')


def check_sibling(reply, *, original_entered, candidate_entered, original_hits, candidate_hits):
    assert reply.get('ok') is True and reply.get('value', {}).get('writable') is True, 'business_failure: sibling readiness rejected'
    assert not original_entered and not candidate_entered, 'scenario_not_reached: sibling entered selected barrier'
    assert type(original_hits) is int and type(candidate_hits) is int and original_hits == 0 and candidate_hits == 0, 'scenario_not_reached: sibling satisfied selected barrier'
    return True


def confirm(original, candidate, actual, *, original_hits, candidate_hits, elapsed_ms,
            candidate_held, candidate_ready, barrier_errors, sibling_isolated, carriers_restored):
    assert original.get('ok') is True and original.get('value', {}).get('bytes'), 'business_failure: original Node snapshot missing'
    assert candidate.get('ok') is True, 'business_failure: carrier preflight rejected'
    assert actual.get('ok') is True, 'business_failure: original Read rejected'
    assert math.isfinite(elapsed_ms) and 0 <= elapsed_ms < 5000, 'business_failure: original budget exceeded'
    assert actual.get('_network', {}).get('after', {}).get('mode') == 'auto_direct_relay', 'wrong_executor: original response lost native path'
    assert actual.get('value') == original['value'], 'wrong_response: original snapshot replaced'
    assert type(original_hits) is int and type(candidate_hits) is int and original_hits == 1 and candidate_hits == 1, 'wrong_dispatch: Read or carrier preflight replayed'
    assert candidate_held and not candidate_ready and not barrier_errors, 'scenario_not_reached: candidate was ready, released or aborted'
    assert sibling_isolated and carriers_restored, 'scenario_not_reached: isolation or restoration incomplete'
    return dict(kind='primary_business_confirmed', exact_snapshot=True,
                original_read_dispatches=original_hits, candidate_preflight_dispatches=candidate_hits,
                candidate_preflight_held=True, sibling_isolated=True, all_carriers_restored=True,
                actual_mode='auto_direct_relay', response_ms=round(elapsed_ms, 3))
