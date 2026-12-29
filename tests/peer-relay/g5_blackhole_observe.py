"""Keep the original fault after a red verdict; observe, never reinterpret it."""
import time


def close_interval(trace,admitted):
    # Source elapsed clock and observer clock have different origins. Receipt of
    # action_started brackets its true start; never pretend receipt is emission.
    with trace.changed:
        rows=list(trace.lifecycle_observations);incomplete=trace.lifecycle_incomplete or getattr(trace,'error',None) is not None
    if incomplete:return None
    closed=next((row for row in reversed(rows) if row['stage']=='carrier_close_started' and row['operation']=='read'),None)
    if closed is None:return None
    begin=next((row for row in reversed(rows) if row['stage']=='action_started' and row['operation']=='read' and row['elapsed_us']<=closed['elapsed_us']),None)
    if begin is None or begin['observed_at']<admitted:return None
    delta=(closed['elapsed_us']-begin['elapsed_us'])/1_000_000
    return admitted+delta,begin['observed_at']+delta


def observe(pending,trace,probe,alive,original_fault,*,clock=time.monotonic,pause=time.sleep):
    admitted=pending.started;limit=admitted+5+35
    rows=[];gate=None;origin=None;released=None;errors=[]
    while clock()<limit:
        if not original_fault():errors.append('original_blackhole_changed');break
        if not alive():errors.append('owned_service_exited_before_cleanup');break
        origin=close_interval(trace,admitted)
        sampling=clock()
        try:counts=probe()
        except OSError as error:errors.append(type(error).__name__);break
        now=clock()
        if not isinstance(counts,list) or len(counts)!=3 or any(type(v) is not int or not 0<=v<=8 for v in counts):errors.append('slot_evidence_incomplete');break
        # Record transitions plus the fixed gate observation; bounded memory,
        # no new evidence-file IO while the fault is active.
        late=origin is not None and now>=origin[1]+8
        if not rows or rows[-1]['counts']!=counts or (late and gate is None):
            if len(rows)>=32:errors.append('slot_observation_incomplete');break
            rows.append(dict(since_admission_ms=(now-admitted)*1000,sample_ms=(now-sampling)*1000,counts=counts))
        if counts==[0,0,0]:
            released=(now-admitted)*1000
            if origin is not None and gate is None:
                gate=True if now<=origin[0]+8 else False if late else None
            break
        if late:gate=False
        pause(min(.1,max(0,limit-clock())))
    # Missing start or a release in the cross-clock uncertainty interval is
    # incomplete, not zero/green and not an invented exact close timestamp.
    return dict(business_budget_ms=5000,resource_budget_ms=8000,
        source_close_start_since_admission_ms=None if origin is None else [(value-admitted)*1000 for value in origin],
        resource_gate_passed=gate,resource_gate_incomplete=gate is None,
        natural_slot_release_since_admission_ms=released,
        final_counts=rows[-1]['counts'] if rows else None,
        observed_until_since_admission_ms=(clock()-admitted)*1000,
        observation_limit_since_business_deadline_ms=35000,slots=rows,errors=errors,
        no_harness_signal_or_restore_before_observation=True)
