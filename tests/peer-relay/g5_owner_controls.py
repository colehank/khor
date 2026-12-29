"""Actual in-flight permission/owner red controls; no synthetic terminal replies."""
import time
import signal
from g5_business_support import slots, wait


def require_original_barrier(entered,now):
    assert entered.armed_at is not None and entered.deadline is not None,'fixture_barrier_timing_missing'
    assert entered.armed_at<=now<entered.deadline,'fixture_revocation_missed_original_barrier'
    return (now-entered.armed_at)*1000


def controlled(case,c):
    old=c.client
    c.result['phase']='inflight-original-read'
    offer=c.owned.act(old,dict(op='write_ready'))
    assert offer['ok'] and offer['value']['writable'] is True,'original_writer_missing'
    next_request=offer['value']['next_request']
    entered,release=c.runtime_gate.pause_operation('Read',cursor=0);c.releases.append(release)
    sent_before=sum(row.get('event')=='client_reply_sent' and row.get('kind')=='Read' for row in c.runtime_gate.events)
    before=sum(kind=='Read' for kind,_ in c.runtime_gate.calls)
    started=time.monotonic();c.started=started;c.result['controlled_read_started']=True
    pending=c.owned.observe(old,started) if case in ('inflight-terminal-revoke','inflight-forward-revoke') else None
    c.owned.send(old,dict(op='read',cursor=0))
    assert entered.wait(.5),'original_read_not_inflight'
    def remaining():
        value=started+5-time.monotonic()
        assert value>0,'business_deadline'
        return value
    if case in ('inflight-terminal-revoke','inflight-forward-revoke'):
        c.result['phase']='inflight-revoke-before-original-release'
        command=['revoke-terminal',c.b,c.aid,c.session['id']] if case=='inflight-terminal-revoke' else ['forward-revoke',c.m,c.mg]
        admin_started=time.monotonic()
        c.owned.run(c.peer,*command,within=remaining())
        c.result['revocation_admin_ms']=(time.monotonic()-admin_started)*1000
        now=time.monotonic()
        c.result['held_reply_release_ms']=(now-started)*1000
        c.result['phase']='fixture-revocation-before-original-barrier-expiry'
        c.result['barrier_before_release_ms']=None if entered.armed_at is None else (now-entered.armed_at)*1000
        require_original_barrier(entered,now)
        release.set();c.result['phase']='inflight-revoked-original-result'
        try:
            reply=pending.before(started+5)
            assert not reply['ok'],'revoked_original_reply_escaped'
        except EOFError:pass
        remaining()
        assert sum(kind=='Read' for kind,_ in c.runtime_gate.calls)==before+1,'revoked_original_read_replayed'
        c.result.update(inflight_permission_rejected=True,controlled_read_ms=(time.monotonic()-started)*1000)
        return old
    assert case=='owner-late-close'
    c.result['phase']='owner-old-source-stopped'
    c.owned.freeze(old);release.set()
    # Observe only Node's actual response delivery. It is not a claim that the
    # later terminal response was sent after replacement; the old source is
    # stopped so its completion/close cannot execute before the new owner.
    wait(lambda:sum(row.get('event')=='client_reply_sent' and row.get('kind')=='Read' for row in c.runtime_gate.events)>sent_before,within=min(.5,remaining()))
    c.result['phase']='owner-explicit-same-scope-resume'
    replacement=c.owned.launch(c.peer,'--observe-network','terminal-via',c.a,'127.0.0.1:0',c.mid,c.maddr,c.mg,c.bid,
        c.session['id'],c.session['generation'],'g5-view','resume')
    reply=c.owned.receive(replacement,remaining())
    assert reply['ok'],'new_owner_resume_refused'
    assert all(reply['value']['session'][key]==c.session[key] for key in ('id','generation','host_pid','shell_pid')),'new_owner_pty_changed'
    assert slots(c.a)==2,'two_actual_source_owners_not_observed'
    ready=c.owned.act(replacement,dict(op='write_ready'),within=remaining())
    assert ready['ok'] and ready['value']['writable'] is True and ready['value']['next_request']==next_request,'new_writer_binding_changed'
    remaining();c.result['controlled_read_ms']=(time.monotonic()-started)*1000
    c.result['phase']='owner-late-source-close-and-eight-second-gate'
    closed=time.monotonic();old.stdin.close()
    old.send_signal(signal.SIGCONT);c.owned.stopped.remove(old)
    old.wait(timeout=max(.001,closed+8-time.monotonic()))
    c.result['old_owner_exit']='success' if old.returncode==0 else 'replaced_or_closed'
    observations=[];c.result['old_owner_slot_observations']=observations
    while time.monotonic()<closed+8:
        counts=[slots(data) for data in (c.a,c.m,c.b)]
        if not observations or observations[-1]['counts']!=counts:
            assert len(observations)<32,'owner_slot_observation_incomplete'
            observations.append(dict(elapsed_ms=(time.monotonic()-closed)*1000,counts=counts))
        if counts==[1,1,1]:break
        time.sleep(.02)
    assert time.monotonic()<closed+8 and [slots(data) for data in (c.a,c.m,c.b)]==[1,1,1],'old_owner_resource_gate_failed'
    c.result['old_owner_reclaimed_ms']=(time.monotonic()-closed)*1000
    c.result['phase']='new-owner-survives-old-close'
    ready=c.owned.act(replacement,dict(op='write_ready'))
    assert ready['ok'] and ready['value']['writable'] is True and ready['value']['next_request']==next_request,'old_close_destroyed_new_writer'
    receipt=c.owned.act(replacement,dict(op='receipt',request='1'))
    assert receipt['ok'] and receipt['value'].get('state')=='delivered','original_receipt_binding_changed'
    # This fresh Read is authorized by the replacement view. The historical
    # old success, if already sent while authorized, is never called a leak.
    value=c.owned.act(replacement,dict(op='read',cursor=0))
    assert value['ok'] and not value['value']['gap'] and value['value']['start']==0 and value['value']['next']==len(value['value']['bytes']),'old_close_destroyed_new_reader'
    c.result.update(new_owner_survives_old_close=True,original_receipt_preserved=True,old_completion_not_used_for_new_owner=True)
    return replacement
