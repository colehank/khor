"""Bounded local stderr observation; filesystem writes happen after the process exits."""
import json
import os
import threading
import time

if not __debug__:
    raise RuntimeError('run acceptance without -O')


REFUSAL_CHECKS=('request_shape', 'scope_shape', 'service_disabled', 'identity_read', 'identity_changed', 'record_read', 'record_missing', 'record_invalid', 'clock_check', 'grant_missing', 'actor_mismatch', 'scope_mismatch', 'grant_not_yet_valid', 'grant_expired', 'admission_changed', 'terminal_grant_changed', 'terminal_service_disabled', 'session_read', 'session_generation', 'node_record_read', 'node_call', 'node_refused', 'node_output_invalid', 'session_exited', 'clock_evidence_read', 'clock_evidence_missing', 'clock_epoch_mismatch', 'clock_digest_mismatch', 'clock_sampling', 'clock_boot_read', 'clock_boot_mismatch', 'clock_elapsed_regressed', 'clock_overflow', 'clock_drift', 'clock_fenced', 'clock_replacement_race', 'clock_owner_absent', 'clock_owner_probe_error', 'clock_retire', 'clock_mutex')
def refusal_rows(data, origin):
    assert origin in ('middle','target','client_or_admin')
    result=[]
    for line in data.splitlines():
        if b'peer_refusal' not in line:continue
        check=json.loads(line)['peer_refusal']['check']
        assert check in REFUSAL_CHECKS, 'unknown refusal observation'
        result.append(dict(origin=origin,check=check))
    return result


class LocalTrace:
    def __init__(self, stream, limit=128*1024, observer=None, *, timeline=None, origin=None):
        self.timeline=timeline;self.origin=origin
        self.stream=stream;self.limit=limit;self.observer=observer;self.data=bytearray();self.closed=False;self.error=None
        self.events=[];self.lifecycle_observations=[];self.lifecycle_incomplete=False;self.pending=b'';self.offset=0
        self.changed=threading.Condition()
        self.reader=threading.Thread(target=self._read,daemon=True);self.reader.start()

    def _read(self):
        try:
            while True:
                chunk=os.read(self.stream.fileno(),8192)
                if not chunk:break
                with self.changed:
                    if len(self.data)+len(chunk)>self.limit:
                        raise RuntimeError('scenario_not_reached: stderr observation exceeded its bound')
                    self.data.extend(chunk);self.pending+=chunk
                    while b'\n' in self.pending:
                        line,self.pending=self.pending.split(b'\n',1)
                        try:value=json.loads(line)
                        except (ValueError,UnicodeDecodeError):
                            if b'terminal_via_lifecycle' in line:self.lifecycle_incomplete=True
                            if any(key in line for key in (b'peer_fallback',b'business_handoff',b'business_recovery',b'peer_candidate')):
                                raise ValueError('malformed local diagnostic event')
                            value={}
                        if self.timeline is not None and self.origin in ('middle','target') and isinstance(value,dict):
                            refusal=value.get('peer_refusal')
                            if isinstance(refusal,dict):
                                check=refusal.get('check')
                                if check not in REFUSAL_CHECKS:raise ValueError('unknown refusal observation')
                                self.timeline.emit('server_refusal',self.origin,
                                    check if check in ('node_refused','node_call','session_exited') else 'other')
                            server=value.get('peer_candidate_server')
                            if isinstance(server,dict):
                                check=server.get('stage')
                                if check not in ('accept_stream','hello_header','grant_check','slot_admission','middle_connect','target_ready','middle_grant_recheck','serving','target_terminal_check','target_inner_handshake'):raise ValueError('unknown server observation stage')
                                failure=server.get('failure')
                                if failure not in (None,'connection_unavailable','local_contention','deadline','stream_or_application_closed','protocol_or_policy'):raise ValueError('unknown server observation failure')
                                event={'target_terminal_check':'server_terminal_check_returned','target_ready':'server_target_ready_returned'}.get(check,'server_check_returned')
                                self.timeline.emit(event,self.origin,failure or 'ok')
                        lifecycle=value.get('terminal_via_lifecycle') if isinstance(value,dict) else None
                        if isinstance(lifecycle,dict):
                            if lifecycle.get('incomplete') is True or len(self.lifecycle_observations)>=64:self.lifecycle_incomplete=True
                            elif (set(lifecycle)=={'stage','operation','error_class','elapsed_us'} and type(lifecycle['elapsed_us']) is int and lifecycle['elapsed_us']>=0
                                  and lifecycle['stage'] in {'action_started','action_reply','action_failed','response_published','carrier_close_started','carrier_close_finished','endpoint_close_started','endpoint_close_finished'}
                                  and lifecycle['operation'] in {'none','attach','read','input','receipt','detach','write_ready','keep_alive'}
                                  and lifecycle['error_class'] in {None,'deadline','operation_failed'}):
                                self.lifecycle_observations.append(dict(lifecycle,observed_at=time.monotonic()))
                            else:self.lifecycle_incomplete=True
                        stage=value.get('peer_fallback',{}).get('stage') if isinstance(value,dict) else None
                        candidate=value.get('peer_candidate') if isinstance(value,dict) else None
                        if isinstance(candidate,dict):
                            allowed={'candidate_started','cancelled_primary_or_drop','cancelled_progress','setup_completed','setup_failed','primary_priority_during_prepare','primary_only_after_prepare','primary_priority_after_ready','ready_cancelled_progress','primary_only_after_ready','binding_restore_started','peer_business_started','peer_business_completed','candidate_budget_exhausted','prepare_rearmed_after_progress'}
                            if candidate.get('stage') not in allowed:raise ValueError('unknown candidate diagnostic stage')
                            if candidate.get('failure') not in (None,'connection_unavailable','local_contention','deadline','stream_or_application_closed','protocol_or_policy'):raise ValueError('unknown candidate failure category')
                            if self.timeline is not None:
                                observed={'candidate_started':'candidate_started','setup_failed':'candidate_setup_failed','setup_completed':'candidate_setup_completed'}.get(candidate['stage'])
                                if observed:self.timeline.emit(observed,result=candidate.get('failure') or 'none')
                            self.events.append(dict(offset=self.offset,stage=candidate['stage'],at=time.monotonic(),**({'setup':candidate['setup']} if 'setup' in candidate else {}),**({'failure':candidate['failure']} if 'failure' in candidate else {})))

                        if isinstance(value,dict) and 'business_handoff' in value:stage='handoff_decided'
                        if isinstance(value,dict) and value.get('business_recovery',{}).get('path_report')=='accepted':stage='ip_retired'
                        if stage in ('candidate_ready','restored_original_binding','handoff_decided','ip_retired'):
                            if self.timeline is not None:self.timeline.emit('binding_restored' if stage=='restored_original_binding' else stage)
                            self.events.append(dict(offset=self.offset,stage=stage,at=time.monotonic()))
                        if self.observer is not None:self.observer(value,self.offset)
                        self.offset+=len(line)+1
                    self.changed.notify_all()
        except Exception as error:
            with self.changed:self.error=error
            if self.timeline is not None:
                result='scope_error' if isinstance(error,ValueError) else 'other'
                self.timeline.emit('trace_error',self.origin if self.origin in ('middle','target') else 'fixture',result)
                self.timeline.fail(result)
        finally:
            with self.changed:self.closed=True;self.changed.notify_all()

    def snapshot(self):
        with self.changed:
            if self.error:raise self.error
            return bytes(self.data)

    def wait(self, marker, within, after=0, prerequisite=None):
        deadline=time.monotonic()+within
        with self.changed:
            while marker not in self.data[after:]:
                if prerequisite is not None and not prerequisite():
                    raise AssertionError('scenario_not_reached: fixture prerequisite invalidated before marker')
                if self.error:raise self.error
                if self.closed:raise AssertionError('scenario_not_reached: stderr closed before required marker')
                remaining=deadline-time.monotonic()
                if remaining<=0:raise TimeoutError('scenario_not_reached: required marker was not observed')
                self.changed.wait(min(remaining,.025) if prerequisite is not None else remaining)
            if prerequisite is not None and not prerequisite():
                raise AssertionError('scenario_not_reached: fixture prerequisite invalidated at marker')
            if time.monotonic()>=deadline:raise TimeoutError('scenario_not_reached: late marker')
            return bytes(self.data[after:])

    def finish(self):
        self.reader.join(timeout=3)
        if self.reader.is_alive():raise RuntimeError('scenario_not_reached: stderr observer did not stop')
        return self.snapshot()


def controls():
    assert refusal_rows(b'{"peer_refusal":{"check":"grant_expired"}}', 'target') == [dict(origin='target',check='grant_expired')]
    try:refusal_rows(b'{"peer_refusal":{"check":"arbitrary-private-text"}}', 'middle')
    except AssertionError:pass
    else:raise AssertionError('unknown refusal vocabulary passed')
    # Real local pipes: the marker must be visible while the writer remains open.
    read,write=os.pipe();stream=os.fdopen(read,'rb',buffering=0);trace=LocalTrace(stream)
    try:
        os.write(write,b'candidate_');os.write(write,b'ready\n')
        trace.wait(b'candidate_ready',1)
        assert not trace.closed and trace.snapshot()==b'candidate_ready\n'
        # Even a real marker cannot rescue an invalidated fixture barrier.
        for marker in (b'candidate_ready', b'not_yet_ready'):
            try:trace.wait(marker,1,prerequisite=lambda:False)
            except AssertionError:pass
            else:raise AssertionError('invalid prerequisite passed')
        trace.wait(b'candidate_ready',1,prerequisite=lambda:True)
        os.write(write,b'{"peer_candidate":{"stage":"setup_failed","setup":{"phase":"inner_connect","total_ms":12,"steps":[]}}}\n')
        trace.wait(b'setup_failed',1)
        assert trace.events[-1]['stage']=='setup_failed'
        assert trace.events[-1]['setup']['phase']=='inner_connect'
        offset=len(trace.snapshot())
        try:trace.wait(b'candidate_ready',0,after=offset)
        except TimeoutError:pass
        else:raise AssertionError('stale marker passed')
        os.write(write,b'candidate_ready\n');trace.wait(b'candidate_ready',1,after=offset)
        try:trace.wait(b'missing',0)
        except TimeoutError:pass
        else:raise AssertionError('missing marker passed')
    finally:os.close(write);trace.finish();stream.close()
    read,write=os.pipe();stream=os.fdopen(read,'rb',buffering=0);trace=LocalTrace(stream)
    os.close(write)
    try:
        try:trace.wait(b'absent',1)
        except AssertionError:pass
        else:raise AssertionError('closed pipe passed')
    finally:trace.finish();stream.close()
    read,write=os.pipe();stream=os.fdopen(read,'rb',buffering=0);trace=LocalTrace(stream,limit=4)
    os.write(write,b'overflow');os.close(write)
    try:
        try:trace.wait(b'overflow',1)
        except RuntimeError:pass
        else:raise AssertionError('overflow passed')
    finally:
        trace.reader.join(timeout=1);stream.close()


controls()
if __name__=='__main__':print('local trace controls passed')
