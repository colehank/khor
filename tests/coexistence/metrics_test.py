"""Pure bounded-sample and admission controls. No service processes or network."""
import ast
import copy
from pathlib import Path
import unittest
import json
import signal
import subprocess
import threading
import time
from unittest.mock import Mock
from metrics import summary, evaluate, resource_summary, fairness, wait_for_overlap, OverlapFailure, CancellationFailure, ClockTrace, safe_returncode


class MetricsTests(unittest.TestCase):
    def test_finite_samples_do_not_invent_tails(self):
        self.assertIsNone(summary([1]*5)['p95_ms'])
        self.assertEqual(summary(list(range(1,21)))['p95_ms'],19)
        self.assertIsNone(summary(list(range(1,21)))['p99_ms'])
        self.assertEqual(summary(list(range(1,101)))['p99_ms'],99)
        for values in ([], [-1], [float('nan')], [float('inf')]):
            with self.assertRaises(AssertionError):summary(values)

    def test_numeric_gate_is_frozen_explicit_and_rejects_regression(self):
        a=dict(latency={key:summary([10]*20) for key in ('input_reply_ms','receipt_ms','read_ms')})
        b=dict(latency={key:summary([15]*20) for key in a['latency']},effective_payload_bytes_per_second=1000)
        self.assertIsNone(evaluate([a,b],None,None,None)['passed'])
        self.assertTrue(evaluate([a,b],20,2,500)['passed'])
        self.assertFalse(evaluate([a,b],14,2,500)['passed'])
        self.assertFalse(evaluate([a,b],20,1.1,500)['passed'])
        self.assertFalse(evaluate([a,b],20,2,2000)['passed'])
        self.assertFalse(evaluate([a,b],20,2,500,100)['passed'])
        c=copy.deepcopy(a);c['latency']['read_ms']=summary([0]*20)
        self.assertFalse(evaluate([c,b],20,2,500)['passed'])

    def test_resource_missing_and_replaced_are_not_zero_cost(self):
        self.assertFalse(resource_summary([None],100,1)['observed'])
        row=dict(start_ticks=1,cpu_ticks=10,pss_kib=None,fd_count=3,threads=2)
        end=dict(row,cpu_ticks=60,pss_kib=123)
        result=resource_summary([row,end],100,2)
        self.assertEqual(result['cpu_seconds'],.5)
        self.assertEqual(result['cpu_percent_one_core'],25)
        self.assertEqual(result['sampled_peak_pss_kib'],123)
        self.assertFalse(resource_summary([row,dict(end,start_ticks=2)],100,2)['observed'])
        self.assertIsNone(resource_summary([row,row],100,1)['sampled_peak_pss_kib'])

    def test_effect_command_and_rpc_are_single_line(self):
        tree=ast.parse(Path(__file__).with_name('verify.py').read_text())
        node=next(n for n in ast.walk(tree) if isinstance(n,ast.Assign) and any(isinstance(t,ast.Name) and t.id=='payload' for t in n.targets))
        scope={'token':'000001'}
        exec(compile(ast.Module(body=[node],type_ignores=[]),'synthetic','exec'),scope)
        value=scope['payload']
        self.assertEqual(value.count(b'\n'),1)
        self.assertTrue(value.endswith(b'\n'))
        self.assertIn(b'%s\\n',value)
        self.assertIn(b'$$',value)
        self.assertIn(b'COEX000001',value)
        self.assertEqual(fairness([1,1]),1)
        self.assertEqual(fairness([0,1]),.5)
        self.assertIsNone(fairness([0,0]))


class OverlapControls(unittest.TestCase):
    def snapshot(self,**changes):
        return dict(dict(active=0,errors=[],unstarted_chunks=20,worker_states=['spawning','between'],worker_child_states=['unregistered','unregistered'],
                         live_workers=2,completed=12,bytes=12*16384),**changes)

    def exercise(self,states,deadline=5):
        now=[0.0];seen=[]
        def snapshot():
            result=copy.deepcopy(states[min(len(seen),len(states)-1)])
            seen.append(result);return result
        def pause(seconds):now[0]+=seconds
        return wait_for_overlap(snapshot,deadline,clock=lambda:now[0],pause=pause),seen,now

    def test_healthy_handoff_waits_for_actual_live_process(self):
        initial=self.snapshot()
        answer,seen,now=self.exercise([initial,self.snapshot(active=1,worker_states=['request','spawning'])])
        self.assertEqual(len(seen),2)
        self.assertEqual(answer['counters']['active'],1)
        self.assertEqual(answer['initial']['active'],0)
        self.assertEqual(answer['overlap_wait_ms'],1)
        self.assertEqual(now[0],.001)

    def test_successful_exited_child_can_naturally_validate_before_handoff(self):
        states=[self.snapshot(worker_states=['request','spawning'],worker_child_states=['exited_ok','unregistered']),
                self.snapshot(worker_states=['validating','spawning'],worker_child_states=['exited_ok','unregistered']),
                self.snapshot(active=1,worker_states=['spawning','request'],worker_child_states=['unregistered','live'])]
        answer,seen,_=self.exercise(states)
        self.assertEqual(len(seen),3)
        self.assertEqual(answer['overlap_wait_ms'],2)
        self.assertEqual(answer['counters']['active'],1)
        with self.assertRaises(OverlapFailure) as raised:self.exercise([states[0]])
        self.assertEqual(raised.exception.check,'overlap_deadline')

    def test_exited_failure_or_unbound_validation_never_gets_handoff_wait(self):
        for children,check in ((['exited_error','unregistered'],'overlap_worker_failed'),
                               (['unregistered','unregistered'],'overlap_not_handoff')):
            state=self.snapshot(worker_states=['validating','spawning'],worker_child_states=children)
            with self.assertRaises(OverlapFailure) as raised:
                wait_for_overlap(lambda:state,5,clock=lambda:0,pause=lambda seconds:self.fail('unexpected wait'))
            self.assertEqual(raised.exception.check,check)

    def test_errors_exhaustion_and_nonhandoff_fail_without_wait(self):
        for state,check in ((self.snapshot(errors=[dict(stage='file_validation',kind='AssertionError')]),'overlap_worker_failed'),
                            (self.snapshot(unstarted_chunks=0,worker_states=['exhausted','exhausted']),'overlap_exhausted'),
                            (self.snapshot(worker_states=['request','validating']),'overlap_not_handoff'),
                            (self.snapshot(live_workers=0),'overlap_not_handoff')):
            seen=[]
            with self.assertRaises(OverlapFailure) as raised:
                wait_for_overlap(lambda:(seen.append(1) or state),5,clock=lambda:0,pause=lambda seconds:self.fail('unexpected wait'))
            self.assertEqual(raised.exception.check,check)
            self.assertEqual(len(seen),1)

    def test_stuck_handoff_and_original_deadline_are_hard_bounds(self):
        for deadline,maximum in ((5,50),(.002,2)):
            with self.assertRaises(OverlapFailure) as raised:self.exercise([self.snapshot()],deadline)
            self.assertEqual(raised.exception.check,'overlap_deadline')
            self.assertLessEqual(raised.exception.facts['overlap_wait_ms'],maximum+.000001)
            self.assertEqual(raised.exception.facts['last']['active'],0)

    def test_per_sample_progress_gate_rejects_no_validated_work(self):
        tree=ast.parse(Path(__file__).with_name('verify.py').read_text())
        gate=next(node for node in ast.walk(tree) if isinstance(node,ast.Assert) and isinstance(node.msg,ast.Constant) and node.msg.value=='no validated bulk progress inside sample')
        program=compile(ast.Module(body=[gate],type_ignores=[]),'sample-progress','exec')
        with self.assertRaises(AssertionError):exec(program,dict(after=dict(completed=12),send_counters=dict(completed=12)))
        exec(program,dict(after=dict(completed=13),send_counters=dict(completed=12)))


class ClockControls(unittest.TestCase):
    def test_relative_clock_stability_rollback_forward_and_constant_space(self):
        now=[100_000_000_000,10_000_000_000]
        trace=ClockTrace(lambda:tuple(now))
        for _ in range(1000):
            now[0]+=1_000_000;now[1]+=1_000_000;trace.observe('input_reply')
        self.assertEqual(trace.report()['latest']['wall_minus_monotonic_ms'],0)
        self.assertIsNone(trace.report()['first_increment_at_least_250ms'])
        now[0]-=9_000_000_000;now[1]+=1_000_000_000
        event=trace.observe('bulk_reply_failure')
        self.assertEqual(event['increment_ms'],-10000)
        self.assertEqual(event['wall_minus_monotonic_ms'],-10000)
        frozen=trace.report()
        now[0]+=20_000_000_000;now[1]+=1_000_000_000;trace.observe('cleanup_complete')
        result=trace.report()
        self.assertEqual(result['minimum']['wall_minus_monotonic_ms'],-10000)
        self.assertEqual(result['maximum']['wall_minus_monotonic_ms'],9000)
        self.assertEqual(result['first_increment_at_least_250ms']['check'],'bulk_reply_failure')
        self.assertEqual(frozen['latest']['check'],'bulk_reply_failure')
        self.assertEqual(set(result),{'observations','measurement','latest','minimum','maximum','first_increment_at_least_250ms'})
        with self.assertRaises(AssertionError):trace.observe('private identity or path')
        self.assertEqual(trace.report()['observations'],1003)
        for value in (None,True,'private stderr',999999,-999999):self.assertIsNone(safe_returncode(value))
        for value in (0,1,-signal.SIGINT,255):self.assertEqual(safe_returncode(value),value)

    def test_real_worker_keeps_original_refusal_and_only_safe_diagnostics(self):
        tree=ast.parse(Path(__file__).with_name('verify.py').read_text())
        node=next(n for n in tree.body if isinstance(n,ast.ClassDef) and n.name=='Bulk')
        times=iter(((100_000_000_000,10_000_000_000),(100_000_000_000,10_000_000_000),(91_000_000_000,11_000_000_000)))
        trace=ClockTrace(lambda:next(times))
        process=Mock(returncode=1)
        process.communicate.return_value=(b'private body',b'private error identity address cookie')
        process.poll.return_value=1
        fake=Mock(PIPE=subprocess.PIPE);fake.Popen.return_value=process
        scope=dict(threading=threading,subprocess=fake,signal=signal,json=json,safe_returncode=safe_returncode)
        exec(compile(ast.Module(body=[node],type_ignores=[]),'synthetic','exec'),scope)
        bulk=scope['Bulk'](lambda offset:['synthetic'],b'x'*16384,1,1,{},clock=trace)
        for thread in bulk.threads:thread.join(timeout=1)
        self.assertFalse(any(thread.is_alive() for thread in bulk.threads))
        self.assertEqual(bulk.completed,0)
        with self.assertRaises(AssertionError):bulk.counters()
        error=bulk.errors[0]
        self.assertEqual(set(error),{'stage','kind','returncode','clock'})
        self.assertEqual((error['stage'],error['kind'],error['returncode']),('file_reply','AssertionError',1))
        self.assertEqual(error['clock']['wall_minus_monotonic_ms'],-10000)
        self.assertNotIn('private',json.dumps(bulk.snapshot()))
        self.assertEqual(fake.Popen.call_count,1)


class BulkControls(unittest.TestCase):
    def test_real_worker_accepts_exact_chunk_and_rejects_corruption(self):
        tree=ast.parse(Path(__file__).with_name('verify.py').read_text())
        node=next(n for n in tree.body if isinstance(n,ast.ClassDef) and n.name=='Bulk')
        content=b'x'*16384
        for mutation,expected_count in (({},1),({'bytes':[0]*16384},0),({'revision':'other'},0),({'offset':1},0)):
            reply=dict(node='synthetic',revision='fixed',offset=0,length=len(content),bytes=list(content))
            reply.update(mutation)
            process=Mock(returncode=0)
            process.communicate.return_value=(json.dumps(reply).encode(),b'')
            process.poll.return_value=0
            fake=Mock(PIPE=subprocess.PIPE)
            fake.Popen.return_value=process
            scope=dict(threading=threading,subprocess=fake,signal=signal,json=json,safe_returncode=safe_returncode)
            exec(compile(ast.Module(body=[node],type_ignores=[]),'synthetic','exec'),scope)
            bulk=scope['Bulk'](lambda offset:['synthetic'],content,1,1,dict(node='synthetic',revision='fixed'))
            for thread in bulk.threads:thread.join(timeout=1)
            self.assertFalse(any(thread.is_alive() for thread in bulk.threads))
            self.assertEqual(bulk.completed,expected_count)
            self.assertEqual(fake.Popen.call_count,1)
            self.assertEqual(bulk.jobs,[])
            if expected_count:
                self.assertEqual(bulk.counters()['bytes'],len(content))
            else:
                self.assertEqual(bulk.errors,[dict(stage='file_validation',kind='AssertionError',returncode=0)])
                with self.assertRaises(AssertionError):bulk.counters()

    def test_process_handoff_gap_stays_red_and_freezes_trigger(self):
        tree=ast.parse(Path(__file__).with_name('verify.py').read_text())
        node=next(n for n in tree.body if isinstance(n,ast.ClassDef) and n.name=='Bulk')
        namespace=dict(threading=threading,subprocess=subprocess,signal=signal,json=json)
        exec(compile(ast.Module(body=[node],type_ignores=[]),'synthetic','exec'),namespace)
        bulk=namespace['Bulk'].__new__(namespace['Bulk'])
        bulk.lock=threading.Lock();bulk.jobs=[];bulk.errors=[];bulk.completed=12;bulk.bytes=12*16384
        bulk.worker_chunks=[6,6];bulk.worker_started=[6,6];bulk.worker_states=['spawning','between'];bulk.limit=2048
        bulk.threads=[Mock(),Mock()]
        for thread in bulk.threads:thread.is_alive.return_value=True
        before=bulk.counters()
        self.assertEqual(before['active'],0)
        self.assertEqual(before['live_workers'],2)
        self.assertGreater(before['unstarted_chunks'],0)
        guards=[n for n in ast.walk(tree) if isinstance(n,ast.If) and any(isinstance(a,ast.Assert) and isinstance(a.msg,ast.Constant) and a.msg.value=='bulk exhausted before interactive sample' for a in n.body)]
        self.assertEqual(len(guards),1)
        observed=[]
        scope=dict(load=bulk,before=before,record=dict(samples=[]),seq=114,
                   mark=lambda name,facts:observed.append((name,facts)))
        with self.assertRaises(AssertionError):
            exec(compile(ast.Module(body=guards,type_ignores=[]),'synthetic','exec'),scope)
        # A later live process must not overwrite the exact failing snapshot.
        process=Mock();process.poll.return_value=None
        bulk.jobs=[dict(process=process,worker=0)];bulk.worker_states=['request','spawning']
        self.assertEqual(bulk.snapshot()['active'],1)
        self.assertEqual(observed[0][0],'bulk_active_before_input')
        self.assertEqual(observed[0][1]['counters']['active'],0)
        self.assertEqual(observed[0][1]['next_request'],115)
        self.assertNotIn('payload',scope)
        process.poll.return_value=0
        self.assertEqual(bulk.snapshot()['worker_child_states'][0],'exited_ok')
        process.poll.return_value=1
        self.assertEqual(bulk.snapshot()['worker_child_states'][0],'exited_error')

    def test_configured_cap_can_cover_p99_but_remains_finite(self):
        tree=ast.parse(Path(__file__).with_name('verify.py').read_text())
        guard=next(n for n in ast.walk(tree) if isinstance(n,ast.If) and isinstance(n.test,ast.BoolOp) and any(isinstance(k,ast.Attribute) and k.attr=='bulk_chunks' for k in ast.walk(n.test)))
        class Args: samples=100;bulk_workers=4;bulk_chunks=2048
        condition=compile(ast.Expression(guard.test),'synthetic','eval')
        self.assertFalse(eval(condition,{'args':Args()}))
        for amount in (7,2049):
            args=Args();args.bulk_chunks=amount
            self.assertTrue(eval(condition,{'args':args}))


class CancellationControls(unittest.TestCase):
    def fixture(self,exit_code=-signal.SIGINT):
        tree=ast.parse(Path(__file__).with_name('verify.py').read_text())
        node=next(n for n in tree.body if isinstance(n,ast.ClassDef) and n.name=='Bulk')
        scope=dict(threading=threading,subprocess=subprocess,signal=signal,json=json,time=time,
                   wait_for_overlap=wait_for_overlap,OverlapFailure=OverlapFailure,CancellationFailure=CancellationFailure)
        exec(compile(ast.Module(body=[node],type_ignores=[]),'synthetic','exec'),scope)
        bulk=scope['Bulk'].__new__(scope['Bulk'])
        bulk.lock=threading.Lock();bulk.stop=threading.Event();bulk.errors=[]
        bulk.completed=10;bulk.bytes=10*16384;bulk.limit=2048
        bulk.worker_started=[11];bulk.worker_chunks=[10];bulk.worker_states=['request']
        thread=Mock();thread.is_alive.return_value=True;bulk.threads=[thread]
        process=Mock();process.returncode=None;process.poll.side_effect=lambda:process.returncode
        def signal_once(value):
            self.assertEqual(value,signal.SIGINT)
            self.assertFalse(bulk.stop.is_set())
            process.returncode=exit_code
        process.send_signal.side_effect=signal_once
        bulk.jobs=[dict(worker=0,process=process,cancelled=False)];bulk.close=Mock()
        return bulk,process

    def test_one_signal_precedes_outer_stop_and_handoff_can_finish(self):
        bulk,process=self.fixture()
        original=bulk.snapshot;seen=[]
        def snapshot():
            result=original()
            if not seen:result.update(active=0,registered_jobs=0,registered_exited=0,worker_states=['spawning'],worker_child_states=['unregistered'])
            seen.append(result);return result
        bulk.snapshot=snapshot
        result=bulk.cancel_and_close(time.monotonic()+5)
        self.assertEqual(result['signal_attempts'],1)
        self.assertEqual(process.send_signal.call_count,1)
        self.assertTrue(bulk.stop.is_set())
        self.assertGreaterEqual(result['preparation_wait_ms'],1)
        self.assertEqual(bulk.close.call_count,1)

    def test_natural_completion_is_distinct_failure_and_never_reselected(self):
        bulk,process=self.fixture(exit_code=0)
        with self.assertRaises(CancellationFailure) as raised:bulk.cancel_and_close(time.monotonic()+5)
        self.assertEqual(raised.exception.check,'cancel_raced_natural')
        self.assertEqual(process.send_signal.call_count,1)
        self.assertTrue(bulk.stop.is_set())
        self.assertFalse(bulk.close.called)

    def test_no_active_at_selection_never_sends_or_stops_before_selection(self):
        bulk,process=self.fixture()
        process.poll.side_effect=[None,0]
        with self.assertRaises(CancellationFailure) as raised:bulk.cancel_and_close(time.monotonic()+5)
        self.assertEqual(raised.exception.check,'cancel_no_active')
        self.assertEqual(raised.exception.facts['signal_attempts'],0)
        self.assertFalse(process.send_signal.called)
        self.assertFalse(bulk.stop.is_set())

    def test_true_exhaustion_and_worker_error_are_not_cancellation(self):
        for failed in (False,True):
            bulk,process=self.fixture();process.returncode=0
            bulk.worker_states=['exhausted'];bulk.worker_started=[bulk.limit]
            if failed:bulk.errors=[dict(stage='file_validation',kind='AssertionError')]
            with self.assertRaises(CancellationFailure) as raised:bulk.cancel_and_close(time.monotonic()+5)
            self.assertEqual(raised.exception.check,'cancel_worker_failed' if failed else 'cancel_no_active')
            self.assertFalse(process.send_signal.called)
            self.assertFalse(bulk.stop.is_set())


class StrictResources(unittest.TestCase):
    def test_missing_middle_sample_is_invalid(self):
        row=dict(start_ticks=1,cpu_ticks=2,pss_kib=3,fd_count=4,threads=1)
        self.assertFalse(resource_summary([row,None,row],100,1)['observed'])

    def test_negative_cpu_and_invalid_duration_are_invalid(self):
        row=dict(start_ticks=1,cpu_ticks=2,pss_kib=3,fd_count=4,threads=1)
        for rows,elapsed in (([row,dict(row,cpu_ticks=1)],1),([row,row],0),([row,row],float('nan'))):
            self.assertFalse(resource_summary(rows,100,elapsed)['observed'])


if __name__=='__main__':unittest.main()
