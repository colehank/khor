#!/usr/bin/env python3
"""Finite loopback file/PTY coexistence. Explicit owned binaries, no builds or SSH."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import select
import signal
import subprocess
import sys
import threading
import time
from metrics import summary, proc, resource_summary, evaluate, fairness, wait_for_overlap, OverlapFailure, CancellationFailure, ClockTrace, safe_returncode

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'routing'))
from terminal import Lab, receive, wait_for
from egress import run


class Bulk:
    def __init__(self, command, content, workers, limit, expected,clock=None):
        self.command, self.content, self.limit, self.expected = command, content, limit, expected
        self.clock=clock
        self.lock = threading.Lock()
        self.stop = threading.Event()
        self.ready = threading.Event()
        self.jobs, self.errors, self.threads = [], [], []
        self.completed = self.bytes = 0
        self.worker_chunks=[0]*workers
        self.worker_started=[0]*workers
        self.worker_states=['queued']*workers
        for index in range(workers):
            thread = threading.Thread(target=self.worker,args=(index,))
            self.threads.append(thread); thread.start()

    def state(self,index,value):
        with self.lock:self.worker_states[index]=value

    def worker(self,index):
        for number in range(self.limit):
            if self.stop.is_set():self.state(index,'stopped');return
            job = None
            step='spawn'
            try:
                self.state(index,'spawning')
                offset = (number % (len(self.content)//16384)) * 16384
                process = subprocess.Popen(self.command(offset), stdout=subprocess.PIPE, stderr=subprocess.PIPE)
                job = dict(process=process, cancelled=False,worker=index)
                with self.lock:
                    self.jobs.append(job);self.worker_started[index]+=1;self.worker_states[index]='request'
                step='file_reply'
                output, _ = process.communicate(timeout=15)
                if job['cancelled'] and process.returncode == -signal.SIGINT:
                    self.state(index,'cancelled');return
                assert process.returncode == 0, 'bulk request failed'
                step='file_validation';self.state(index,'validating')
                result = json.loads(output)
                assert all(result.get(key)==value for key,value in self.expected.items()), 'bulk identity/revision mismatch'
                assert result['offset'] == offset and result['length'] == len(self.content)
                assert bytes(result['bytes']) == self.content[offset:offset+16384], 'bulk data mismatch'
                with self.lock:
                    self.completed += 1; self.bytes += len(result['bytes']);self.worker_chunks[index]+=1
                self.ready.set()
            except BaseException as error:
                facts=dict(stage=step,kind=type(error).__name__,returncode=safe_returncode(job['process'].returncode) if job else None)
                if self.clock:
                    checkpoint={'spawn':'bulk_spawn_failure','file_reply':'bulk_reply_failure','file_validation':'bulk_validation_failure'}[step]
                    facts['clock']=self.clock.observe(checkpoint)
                with self.lock:
                    self.errors.append(facts);self.worker_states[index]='failed'
                self.ready.set(); return
            finally:
                if job is not None:
                    try:
                        if job['process'].poll() is None:
                            job['process'].terminate(); job['process'].wait(timeout=5)
                    except BaseException as error:
                        facts=dict(stage='worker_cleanup',kind=type(error).__name__,returncode=safe_returncode(job['process'].returncode))
                        if self.clock:facts['clock']=self.clock.observe('bulk_cleanup_failure')
                        with self.lock:self.errors.append(facts)
                    finally:
                        with self.lock:
                            self.jobs.remove(job)
                            if self.worker_states[index] not in ('failed','cancelled'):self.worker_states[index]='between'
        self.state(index,'exhausted')

    def _snapshot_locked(self):
        children=['unregistered']*len(self.worker_states)
        for job in self.jobs:
            code=job['process'].poll()
            children[job['worker']]='live' if code is None else 'exited_ok' if code==0 else 'exited_error'
        active=children.count('live')
        return dict(completed=self.completed, bytes=self.bytes,active=active,
                    registered_jobs=len(self.jobs),registered_exited=len(self.jobs)-active,
                    worker_chunks=list(self.worker_chunks),worker_started=list(self.worker_started),
                    unstarted_chunks=sum(self.limit-count for count in self.worker_started),
                    worker_states=list(self.worker_states),worker_child_states=children,live_workers=sum(thread.is_alive() for thread in self.threads),
                    errors=list(self.errors))

    def snapshot(self):
        with self.lock:return self._snapshot_locked()

    def counters(self):
        snapshot=self.snapshot()
        assert not snapshot['errors'], 'bulk worker failed'
        return snapshot

    def cancel_and_close(self,deadline):
        selection_deadline=min(time.monotonic()+.05,deadline)
        try:prepared=wait_for_overlap(self.snapshot,selection_deadline)
        except OverlapFailure as error:
            check='cancel_worker_failed' if error.check=='overlap_worker_failed' else 'cancel_no_active'
            raise CancellationFailure(check,dict(error.facts,preparation_check=error.check,signal_attempts=0)) from None
        with self.lock:
            selected=self._snapshot_locked()
            if time.monotonic()>=selection_deadline:
                raise CancellationFailure('cancel_no_active',dict(selected=selected,preparation_check='overlap_deadline',signal_attempts=0))
            if selected['errors'] or 'exited_error' in selected['worker_child_states']:
                raise CancellationFailure('cancel_worker_failed',dict(selected=selected,signal_attempts=0))
            active=[job for job in self.jobs if selected['worker_child_states'][job['worker']]=='live']
            if not active:raise CancellationFailure('cancel_no_active',dict(selected=selected,signal_attempts=0))
            job=active[0];job['cancelled']=True
            at=time.monotonic()
            try:job['process'].send_signal(signal.SIGINT)
            except OSError:
                raise CancellationFailure('cancel_signal_failed',dict(selected=selected,signal_attempts=1)) from None
            finally:self.stop.set()  # Never stop the handoff before selecting/signaling.
        try:job['process'].wait(timeout=5)
        except subprocess.TimeoutExpired:
            raise CancellationFailure('cancel_exit_deadline',dict(selected=selected,signal_attempts=1)) from None
        if job['process'].returncode!=-signal.SIGINT:
            check='cancel_raced_natural' if job['process'].returncode==0 else 'cancel_unexpected_exit'
            raise CancellationFailure(check,dict(selected=selected,signal_attempts=1))
        exited_ms=(time.monotonic()-at)*1000
        drained=time.monotonic();self.close()
        return dict(client_exit_ms=exited_ms, worker_drain_ms=(time.monotonic()-drained)*1000, signal='SIGINT',
                    signal_attempts=1,preparation_wait_ms=prepared['overlap_wait_ms'],selection=selected,
                    remote_completion=None, remote_completion_reason='no_cancellation_receipt_exposed')

    def close(self):
        self.stop.set()
        for thread in self.threads: thread.join(timeout=20)
        assert not any(thread.is_alive() for thread in self.threads), 'bulk worker did not stop'
        self.counters()


def controlled_cancel(command, evidence):
    """Linux-only client-output backpressure; no claim about remote work."""
    import array
    import fcntl
    import termios
    read_fd,write_fd=os.pipe()
    child=None
    evidence.update(mode='controlled_client_output_backpressure',signal_attempts=0,passed=False)
    try:
        fcntl.fcntl(write_fd,fcntl.F_SETPIPE_SZ,4096)
        capacity=fcntl.fcntl(write_fd,fcntl.F_GETPIPE_SZ)
        assert capacity==4096, 'private pipe capacity mismatch'
        child=subprocess.Popen(command,stdout=write_fd,stderr=subprocess.DEVNULL)
        os.close(write_fd);write_fd=None
        deadline=time.monotonic()+5
        while True:
            pending=array.array('i',[0])
            fcntl.ioctl(read_fd,termios.FIONREAD,pending,True)
            state=proc(child.pid)
            waiting=Path('/proc',str(child.pid),'wchan').read_text().strip()
            assert child.poll() is None, 'controlled request completed before cancellation'
            if pending[0]==capacity and state and state['state']=='S' and waiting=='pipe_write':break
            assert time.monotonic()<deadline, 'controlled output backpressure deadline'
            time.sleep(.001)
        evidence.update(pipe_capacity=capacity,pending_reply_bytes=pending[0],waiting_state=state['state'],wait_channel=waiting,owned_start_ticks=state['start_ticks'])
        at=time.monotonic()
        evidence['signal_attempts']=1
        child.send_signal(signal.SIGINT)  # Exactly one signal; never reselect.
        child.wait(timeout=5)
        evidence['returncode']=child.returncode
        assert child.returncode==-signal.SIGINT, 'controlled request did not exit by SIGINT'
        evidence['passed']=True
        evidence.update(dict(mode='controlled_client_output_backpressure',pipe_capacity=capacity,
                    pending_reply_bytes=pending[0],waiting_state=state['state'],wait_channel=waiting,
                    signal_attempts=1,returncode=child.returncode,client_exit_ms=(time.monotonic()-at)*1000,
                    remote_completion=None,remote_completion_reason='reply_already_started_not_remote_abort_proof'))
        return evidence
    finally:
        os.close(read_fd)
        if write_fd is not None:os.close(write_fd)
        if child is not None and child.poll() is None:
            child.kill();child.wait(timeout=5)


def rpc(client, action, deadline):
    client.stdin.write(json.dumps(action)+'\n'); client.stdin.flush()
    left = deadline-time.monotonic()
    assert left > 0 and select.select([client.stdout], [], [], left)[0], 'terminal request deadline'
    line = client.stdout.readline()
    assert line, 'terminal client closed'
    return json.loads(line)


def verify(args):
    root, bins = args.root, args.bins
    route, peer = bins/'khor-route', bins/'khor-peer'
    result = dict(passed=False,functional_passed=False, source_commit_declared=args.source_commit, storage_label_declared=args.storage_label,
        mode=args.mode,cancellation_mode=args.cancellation_mode, frozen_limits=dict(max_p95_ms=args.max_p95_ms,max_p95_ratio=args.max_p95_ratio,min_bulk_bps=args.min_bulk_bps,max_p99_ms=args.max_p99_ms),
        workload=dict(samples_per_phase=args.samples, bulk_workers=args.bulk_workers,overlap_wait_limit_ms=50,overlap_observation_limit=64,overlap_poll_ms=1,
                      bulk_chunk_limit_per_worker=args.bulk_chunks, total_bulk_chunk_limit=args.bulk_workers*args.bulk_chunks, file_bytes=1048576, chunk_bytes=16384),
        scope=dict(loopback=True, same_server_process=True, separate_connections=True,
                   same_quic_connection=False, client_model='persistent_terminal_and_cold_file_cli', filesystem_directory_listing=False,
                   pools=dict(terminal_general_io=4, routing_io=8, routing_files=4),
                   pool_counts_are_static_capacities=True, all_network_gate=False),
        unknown=dict(server_queue_occupancy=None, transport_queue_occupancy=None,
                     wire_throughput=None, bulk_child_resource_peaks=None, exact_resource_peaks=None), phases=[])
    clock=ClockTrace()
    lab = Lab(root/'runtime', bins/'khor-node', bins/'khor-session-host')
    services, roles, load = [], {}, None
    stage = 'setup'
    check='setup'
    trigger=None
    def mark(name,facts=None):
        nonlocal check,trigger
        check,trigger=name,facts
        clock.observe(name)
    error = None
    try:
        node = lab.start(); lab.ready()
        shell = lab.create('coexist-shell', args=['-i'])
        original_record = (lab.root/'sessions'/shell['id']/'session.json').read_bytes()
        a, b = root/'client', root/'provider'
        aid, bid = (run(route, 'init', path)['id'] for path in (a,b))
        run(route, 'pair', a, bid); run(route, 'pair', b, aid)
        with (root/'provider.log').open('w') as log:
            server=subprocess.Popen(list(map(str,[route,'serve',b,'127.0.0.1:0',lab.root])),
                                    stdout=subprocess.PIPE,stderr=log,text=True)
        services.append(server)  # Own the handle before readiness can fail.
        address=receive(server)['addresses'][0]
        run(peer, 'grant-terminal', b, lab.root, aid, shell['id'], 'write')
        content = b''.join(index.to_bytes(4,'big')*4096 for index in range(64))
        source = root/'synthetic-file'; source.write_bytes(content)
        run(peer, 'publish-resource', b, 'file', 'document', source)
        run(peer, 'grant-resource', b, 'file', 'document', aid, 120000)
        run(peer, 'publish-resource', b, 'file', 'hidden-document', source)
        entries = run(route, 'catalog', a, '127.0.0.1:0', bid, address)['entries']
        assert not any(row['resource']=='hidden-document' for row in entries), 'ungranted resource visible'
        generation = next(row['generation'] for row in entries if row['resource']=='document' and row['kind']=='file')
        with (root/'terminal.stderr').open('w') as log:
            client = subprocess.Popen([str(route), 'terminal', str(a), '127.0.0.1:0', bid, address,
                shell['id'], shell['generation'], 'coexist-view', 'write'],
                stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=log, text=True)
        services.append(client)
        attached = receive(client)
        assert attached['ok'] and attached['value']['session']['shell_pid']==shell['shell_pid']
        roles = dict(server=server.pid, node=node.pid, host=shell['host_pid'], shell=shell['shell_pid'], terminal_client=client.pid)
        identity = {role: proc(pid) for role,pid in roles.items()}
        result['binaries_sha256'] = {name: hashlib.sha256((bins/name).read_bytes()).hexdigest()
            for name in ('khor-route','khor-peer','khor-node','khor-session-host')}
        def file_command(offset):
            return list(map(str,[route,'file',a,'127.0.0.1:0',bid,address,'document',generation,offset]))
        first = run(*file_command(0))
        assert first['node']==bid and first['offset']==0 and first['length']==len(content) and bytes(first['bytes'])==content[:16384]
        revision = first['revision']
        def command(offset): return file_command(offset)+[revision]
        def owned_window(label):
            # Fixed quiet observation: no protocol requests or background observer.
            before={role:proc(pid) for role,pid in roles.items()}
            started=time.monotonic()
            time.sleep(1)
            elapsed=time.monotonic()-started
            observed={role:resource_summary([before[role],proc(pid)],os.sysconf('SC_CLK_TCK'),elapsed)
                      for role,pid in roles.items()}
            result.setdefault('quiet_windows',[]).append(dict(label=label,elapsed_seconds=elapsed,resources=observed,
                protocol_requests=0,remote_work_quiescence=None,packets=None,wakeups=None))
            assert all(row['observed'] for row in observed.values()), 'invalid quiet resource measurement'
        assert sys.platform.startswith('linux'), 'owned resource acceptance requires Linux proc'
        owned_window('before_workload')
        seq = 0
        cursor = 0
        expected = b''
        for phase in ('alone','coexist'):
            stage = phase
            mark('phase_setup')
            if phase=='coexist':
                load = Bulk(command, content, args.bulk_workers, args.bulk_chunks,dict(node=bid,resource='document',generation=generation,revision=revision),clock=clock)
                mark('bulk_startup_ready')
                assert load.ready.wait(10), 'bulk never made progress'
                mark('bulk_startup_progress')
                assert load.counters()['completed']>0, 'bulk startup failed'
            counters = load.counters() if load else dict(completed=0,bytes=0,active=0,worker_chunks=[])
            record = dict(phase=phase, samples=[], resources={}, bulk_before=counters)
            result['phases'].append(record)
            started = time.monotonic(); phase_deadline = started+120
            samples = {role: [proc(pid)] for role,pid in roles.items()}
            for _ in range(args.samples):
                mark('phase_deadline')
                assert time.monotonic()<phase_deadline, 'finite phase deadline'
                catalog_at=time.monotonic()
                catalog=run(route,'catalog',a,'127.0.0.1:0',bid,address)
                assert not any(row['resource']=='hidden-document' for row in catalog['entries']), 'ungranted resource visible'
                assert any(row['resource']=='document' and row['generation']==generation and row['kind']=='file' for row in catalog['entries']), 'authorized file absent'
                catalog_ms=(time.monotonic()-catalog_at)*1000
                at=time.monotonic();deadline=min(at+5,phase_deadline)
                mark('bulk_overlap_prepare')
                overlap=wait_for_overlap(load.snapshot,deadline) if load else dict(counters=counters,overlap_wait_ms=0,observations=0)
                before=overlap['counters']
                if load:
                    mark('bulk_active_before_input',dict(counters=before,phase_sample=len(record['samples']),next_request=seq+1))
                    assert before['active']>0, 'bulk exhausted before interactive sample'
                seq += 1
                token = f'{seq:06d}'
                payload = f"printf '{token}:%s\\n' $$ >> coexist-effects; printf 'COEX{token}\\n'\n".encode()
                expected += (token+':'+str(shell['shell_pid'])+'\n').encode()
                # Recheck immediately before the one Input send; do not wait or
                # replay if another process handoff races this final observation.
                mark('bulk_counters_at_send')
                send_counters=load.counters() if load else counters
                if load:
                    mark('bulk_active_at_send',dict(counters=send_counters,phase_sample=len(record['samples']),next_request=seq))
                    assert send_counters['active']>0, 'no live bulk process at Input send'
                mark('original_input_deadline')
                assert time.monotonic()<deadline, 'input preparation consumed original deadline'
                result['attempted_inputs']=seq
                send_at=time.monotonic()
                mark('input_reply')
                answer = rpc(client,dict(op='input',request=str(seq),bytes=list(payload)),deadline)
                reply_ms = (time.monotonic()-at)*1000
                transport_reply_ms=(time.monotonic()-send_at)*1000
                queries = 0
                while True:
                    mark('input_or_receipt_allowed')
                    assert answer['ok'], 'terminal input refused'
                    receipt = answer['value']
                    mark('receipt_identity')
                    assert receipt['generation']==shell['generation'] and receipt['digest']==hashlib.sha256(payload).hexdigest(), 'original receipt mismatch'
                    mark('receipt_state')
                    assert receipt['state'] in ('unknown','delivered'), 'invalid receipt state'
                    if receipt['state']=='delivered': break
                    mark('receipt_deadline')
                    assert deadline-time.monotonic()>.02, 'original receipt deadline'
                    time.sleep(.02); queries += 1
                    mark('original_receipt_reply')
                    answer = rpc(client,dict(op='receipt',request=str(seq)),deadline)
                confirmed_ms = (time.monotonic()-at)*1000
                mark('ordered_effect_confirmation')
                while not (lab.root/'coexist-effects').exists() or (lab.root/'coexist-effects').read_bytes()!=expected:
                    assert time.monotonic()<deadline, 'effect missing or out of order'
                    time.sleep(.01)
                read_at = time.monotonic()
                mark('terminal_read_reply')
                output = rpc(client,dict(op='read',cursor=cursor),min(read_at+5,phase_deadline))
                mark('terminal_read_marker')
                assert output['ok'] and ('COEX'+token).encode() in bytes(output['value']['bytes']), 'real terminal Read missing'
                cursor=output['value']['next']
                mark('bulk_counters_after_read')
                after = load.counters() if load else counters
                record['samples'].append(dict(request=seq,catalog_ms=catalog_ms,input_reply_ms=reply_ms,receipt_ms=confirmed_ms,
                    read_ms=(time.monotonic()-read_at)*1000,receipt_queries=queries,
                    overlap_wait_ms=overlap['overlap_wait_ms'],overlap_observations=overlap['observations'],
                    input_send_reply_ms=transport_reply_ms,bulk_active_before=before['active'],bulk_active_at_send=send_counters['active'],
                    bulk_completed_before=before['completed'],bulk_completed_at_send=send_counters['completed'],bulk_completed_after=after['completed'],
                    bulk_sample_validated_chunks=after['completed']-send_counters['completed'],
                    bulk_sample_validated_bytes=after['bytes']-send_counters['bytes']))
                if load:
                    mark('bulk_sample_progress',dict(at_send=send_counters,after_read=after,request=seq))
                    assert after['completed']>send_counters['completed'], 'no validated bulk progress inside sample'
                for role,pid in roles.items(): samples[role].append(proc(pid))
            elapsed = time.monotonic()-started
            mark('phase_final_counters')
            last = load.counters() if load else counters
            record.update(elapsed_seconds=elapsed, bulk_after=last,
                effective_payload_bytes_per_second=(last['bytes']-counters['bytes'])/elapsed if load else None,
                latency={key:summary([row[key] for row in record['samples']]) for key in ('input_reply_ms','receipt_ms','read_ms','catalog_ms')})
            record['resources'] = {role:resource_summary(rows,os.sysconf('SC_CLK_TCK'),elapsed)
                for role,rows in samples.items()} if sys.platform.startswith('linux') else dict(unknown='Linux proc metrics unavailable')
            assert all(row['observed'] for row in record['resources'].values()), 'invalid phase resource measurement'
            if load:
                chunk_deltas=[after-before for before,after in zip(counters['worker_chunks'],last['worker_chunks'])]
                record['bulk_worker_payload_bps']=[count*16384/elapsed for count in chunk_deltas]
                record['bulk_worker_jain_fairness']=fairness(chunk_deltas)
                mark('bulk_measured_progress')
                assert last['bytes']>counters['bytes'], 'no bulk progress during coexistence'
                stage = 'cancel'
                mark('bulk_cancel_and_close')
                if args.cancellation_mode=='natural':
                    result['cancellation'] = load.cancel_and_close(phase_deadline); load = None
                else:
                    load.close();load=None
                    result['cancellation']={}
                    controlled_cancel(command(0),result['cancellation'])
                owned_window('after_cancellation')
        stage = 'revoke'
        mark('withdrawal_checks')
        run(*command(0))  # Prove the file grant is live before explicit withdrawal.
        assert rpc(client,dict(op='read',cursor=cursor),time.monotonic()+5)['ok']
        run(peer,'grant-resource',b,'file','document',aid,0)
        run(*command(0),ok=False)
        run(route,'catalog',a,'127.0.0.1:0',bid,address)  # Provider still responds.
        run(peer,'revoke-terminal',b,aid,shell['id'])
        assert not rpc(client,dict(op='read',cursor=0),time.monotonic()+5)['ok'], 'withdrawn terminal still readable'
        denied = rpc(client,dict(op='input',request=str(seq+1),bytes=list(b'printf BAD >> coexist-effects\n')),time.monotonic()+5)
        assert not denied['ok'], 'withdrawn terminal still writable'
        mark('final_effect_and_session_identity')
        assert (lab.root/'coexist-effects').read_bytes()==expected
        assert (lab.root/'sessions'/shell['id']/'session.json').read_bytes()==original_record
        assert [path.name for path in (lab.root/'sessions').iterdir()]==[shell['id']]
        if sys.platform.startswith('linux'):
            for role,pid in roles.items():
                observed=proc(pid)
                assert identity[role] is not None and observed is not None and observed['start_ticks']==identity[role]['start_ticks']
        result['invariants'] = dict(same_original_shell=True,same_original_host=True,
            ordered_unique_effects=seq,original_receipts_checked=seq,denied_input_attempts=1,
            file_withdrawal_denied=True,terminal_withdrawal_denied=True,no_other_session=True)
        result['known_harness_counts']=dict(input_commands=seq,
            cli_commands_outstanding_limit=1,max_bulk_clients_observed=max(row['bulk_active_before'] for phase in result['phases'] for row in phase['samples']),
            original_receipt_queries=sum(row['receipt_queries'] for phase in result['phases'] for row in phase['samples']))
        result['functional_passed']=True
        result['performance']=evaluate(result['phases'],args.max_p95_ms,args.max_p95_ratio,args.min_bulk_bps,args.max_p99_ms)
        result['passed']=result['performance']['passed'] if args.mode=='gate' else None
        if args.mode=='gate':
            stage='performance'
            mark('frozen_performance_limits')
            assert result['passed'], 'frozen performance limits not met'
    except BaseException as caught:
        error = caught
        if isinstance(caught,OverlapFailure):
            check=caught.check;trigger=dict(caught.facts,phase_sample=len(record['samples']),next_request=seq+1)
        elif isinstance(caught,CancellationFailure):
            check=caught.check;trigger=caught.facts
        clock.observe('failure')
        result['clock_at_failure']=clock.report()
        result['failure'] = dict(stage=stage,kind=type(caught).__name__,check=check)
        if trigger is not None:result['failure_trigger']=trigger
        if load is not None:
            result['bulk_failure_snapshot']=load.snapshot()
    finally:
        cleanup_errors=[]
        def finish(action):
            try: action()
            except BaseException as caught: cleanup_errors.append(type(caught).__name__)
        if load: finish(load.close)
        for child in services:
            if child.poll() is None: finish(child.terminate)
        for child in services: finish(lambda child=child:child.wait(timeout=10))
        finish(lab.cleanup)
        if sys.platform.startswith('linux') and roles:
            def exited(role):
                now=proc(roles[role]);before=identity.get(role)
                return now is None or now['state']=='Z' or (before is not None and now['start_ticks']!=before['start_ticks'])
            for role in ('host','shell'):
                finish(lambda role=role:wait_for(lambda:exited(role)))
            result['host_shell_exit_observed']={role:exited(role) for role in ('host','shell')}
        else:result['host_shell_exit_observed']=None
        result['owned_process_handles_exited']=all(child.poll() is not None for child in services+lab.processes)
        if not result['owned_process_handles_exited']:cleanup_errors.append('OwnedProcessExitNotObserved')
        if cleanup_errors:
            result['passed']=False;result['functional_passed']=False;result['cleanup_failure']=cleanup_errors
            if error is None:error=RuntimeError('owned cleanup failed')
        clock.observe('cleanup_complete')
        result['clock']=clock.report()
        (root/'result.json').write_text(json.dumps(result,indent=2)+'\n')
    if error is not None: raise RuntimeError('coexistence failed; inspect private result') from None
    print(json.dumps(dict(passed=result['passed'],functional_passed=True,mode=args.mode,samples_per_phase=args.samples,result='result.json')))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bins',type=Path,required=True)
    parser.add_argument('--root',type=Path,required=True)
    parser.add_argument('--source-commit',required=True)
    parser.add_argument('--storage-label',default='unknown')
    parser.add_argument('--samples',type=int,default=20)
    parser.add_argument('--bulk-workers',type=int,default=2)
    parser.add_argument('--bulk-chunks',type=int,default=256)
    parser.add_argument('--cancellation-mode',choices=('natural','controlled-output'),default='natural')
    parser.add_argument('--mode',choices=('measure','gate'),default='measure')
    parser.add_argument('--max-p95-ms',type=float)
    parser.add_argument('--max-p95-ratio',type=float)
    parser.add_argument('--min-bulk-bps',type=float)
    parser.add_argument('--max-p99-ms',type=float)
    args = parser.parse_args()
    if not __debug__: parser.error('run without -O')
    if not 5<=args.samples<=100 or not 1<=args.bulk_workers<=4 or not 8<=args.bulk_chunks<=2048: parser.error('bounded workload required')
    if len(args.source_commit)!=40 or any(c not in '0123456789abcdef' for c in args.source_commit): parser.error('exact source commit required')
    import math
    limits=(args.max_p95_ms,args.max_p95_ratio,args.min_bulk_bps,args.max_p99_ms)
    if any(value is not None and (not math.isfinite(value) or value<=0) for value in limits):parser.error('positive finite limits required')
    if args.mode=='gate' and (any(value is None for value in limits[:3]) or args.samples<20):parser.error('gate needs frozen p95/ratio/throughput limits and at least20 samples')
    if args.max_p99_ms is not None and args.samples<100:parser.error('p99 gate needs100 samples')
    args.bins=args.bins.resolve(strict=True);args.root=args.root.resolve()
    os.umask(0o077);args.root.mkdir(mode=0o700)
    verify(args)


if __name__=='__main__': main()
