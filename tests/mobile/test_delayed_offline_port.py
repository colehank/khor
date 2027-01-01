"""Synthetic role/SDK doubles through the actual staged coordinator; no devices."""
from contextlib import ExitStack
import io
import json
from pathlib import Path
import subprocess
import sys
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch
import delayed_handoff as qa


class OfflinePortControls(unittest.TestCase):
    def continuation(self, text='continue\n', *, readable='operator', elapsed=66):
        source=io.StringIO(text);owner=SimpleNamespace(stdout=io.StringIO())
        original=qa.gap_observation
        def select(streams,*args):
            self.assertEqual(streams,[source,owner.stdout])
            return ([source] if readable=='operator' else [owner.stdout] if readable=='owner' else [],[],[])
        with patch.object(qa.sys,'stdin',source),patch.object(qa.sys,'stdout',io.StringIO()), \
             patch.object(qa.time,'monotonic',return_value=0),patch.object(qa.select,'select',side_effect=select), \
             patch.object(qa,'gap_observation',side_effect=lambda start,minimum,maximum:original(start,minimum,maximum,now=lambda:elapsed)):
            qa.continuation(owner,65,300)
        return source

    def test_continue_is_one_explicit_control_input_not_replayed(self):
        source=self.continuation('continue\nnot-consumed\n')
        self.assertEqual(source.read(),'not-consumed\n')
        for text in ('','cancel\n','continue','continue\n'):
            with self.subTest(text=text):
                if text=='continue\n':
                    with self.assertRaises(RuntimeError):self.continuation(text,elapsed=300)
                else:
                    with self.assertRaises(RuntimeError):self.continuation(text)
        for readable in ('owner','none'):
            with self.assertRaises(RuntimeError):self.continuation(readable=readable)
        with self.assertRaises(RuntimeError):self.continuation(elapsed=64)

    def exercise_outer(self, root, *, cancel=False):
        events=[];container=root.parent/'sandbox'
        class Sim:
            device=None;model='synthetic';app='synthetic.app'
            def call(self,op,*args):
                events.append(('sim',op))
                if op=='create':return '00000000-0000-0000-0000-000000000001'
                if op=='get_app_container':return str(container)
                return ''
            def close(self):events.append(('sim','closed'))
        class CLI:
            def __init__(self,bins,location,store,origin,**fields):
                self.root,self.store,self.network=location,store,location/'network.json'
            def run(self,name,operation,*args):
                events.append(('local',operation))
                if operation=='init':
                    self.store.mkdir(mode=0o700,parents=True)
                    return dict(id='reader' if self.root.name=='reader' else 'creator')
                if operation=='--network':
                    return dict(entries=[dict(kind='file',resource='file',generation='file-generation')])
                return {}
        class Child:
            def __init__(self,role):self.role=role;self.stdin=io.StringIO();self.stdout=io.StringIO()
            def wait(self,timeout):events.append((self.role,'wait'));return 0
        owner=Child('executor');reader=Child('reader')
        def popen(command,**fields):
            role='executor' if command==['synthetic-executor'] else 'reader'
            events.append(('spawn',role))
            if role=='reader':
                self.assertIn('reader',command)
                self.assertNotIn('--task',command)
                self.assertNotIn('--run',command)
            return owner if role=='executor' else reader
        def receive(stream,event,*args):
            events.append(('receive',event))
            if event=='executor_ready':return dict(node='executor')
            if event=='creator_ready':return dict(node='executor',session=dict(id='shell',generation='generation'),route={})
            if event=='prepare_original':return dict(target={})
            if event=='reader_ready':return dict(node='executor')
            if event=='original_observed':return dict(actor='reader',task={'synthetic':True},run={'synthetic':True},body_denied=True)
            if event=='executor_closed':return dict(report=dict(passed=True,cleanup_confirmed=True,gets=1,published=0))
            return dict(event=event)
        def exercise(sim,docs,selection,route,phase,**fields):
            events.append(('native',phase))
            qa.private_json(docs/('accepted.json' if phase=='submit' else 'creator-accepted.json'),{'synthetic':True})
            # SDK termination is checked separately against the actual helper.
        def send(stream,event,**fields):events.append(('send',event))
        def continuation(*args):
            events.append(('operator','cancel' if cancel else 'continue'))
            if cancel:raise RuntimeError('synthetic explicit cancellation')
        args=SimpleNamespace(root=root,bins=root.parent,app=root.parent/'synthetic.app',model='synthetic',
            command=['--','synthetic-executor'],relay_origin='https://relay.invalid',minimum_gap=65,maximum_gap=300)
        with ExitStack() as stack:
            for name,value in [('Simulator',lambda *args:Sim()),('CLI',CLI),('receive',receive),
                               ('send',send),('exercise',exercise),('continuation',continuation),('actor_id',lambda x:x)]:
                stack.enter_context(patch.object(qa,name,value))
            stack.enter_context(patch.object(qa.subprocess,'Popen',side_effect=popen))
            stack.enter_context(patch.object(qa.signal,'signal'))
            stack.enter_context(patch.object(qa.sys,'stdout',io.StringIO()))
            if cancel:
                with self.assertRaises(RuntimeError):qa.outer(args)
            else:qa.outer(args)
        return events

    def test_original_creator_closes_before_gap_and_reader_is_a_new_process(self):
        with tempfile.TemporaryDirectory() as directory:
            root=Path(directory)/'owned';events=self.exercise_outer(root)
            self.assertEqual([event for event in events if event[0]=='native'],[('native','submit'),('native','creator')])
            self.assertEqual(events.count(('spawn','executor')),1)
            self.assertEqual(events.count(('spawn','reader')),1)
            self.assertLess(events.index(('sim','closed')),events.index(('operator','continue')))
            self.assertLess(events.index(('operator','continue')),events.index(('spawn','reader')))
            self.assertLess(events.index(('receive','phase_a_complete')),events.index(('operator','continue')))
            self.assertEqual(events.count(('send','begin_b')),1)
            phase=json.loads((root/'phase-a-summary.json').read_text())
            self.assertTrue(phase['creator_terminated'] and phase['owned_simulator_closed'])
            self.assertFalse(phase['reader_started'] or phase['physical_phone'])
            self.assertTrue((root/'delayed-summary.json').is_file())

    def test_cancel_after_native_offline_never_starts_reader_or_phase_b(self):
        with tempfile.TemporaryDirectory() as directory:
            root=Path(directory)/'owned';events=self.exercise_outer(root,cancel=True)
            self.assertEqual(events.count(('native','submit')),1)
            self.assertLess(events.index(('sim','closed')),events.index(('operator','cancel')))
            self.assertNotIn(('spawn','reader'),events)
            self.assertNotIn(('send','begin_b'),events)
            self.assertFalse((root/'delayed-summary.json').exists())
            failed=json.loads((root/'outer-failure.json').read_text())
            self.assertFalse(failed['passed']);self.assertEqual(failed['phase'],'offline_gap')
            self.assertTrue(failed['simulator_closed'] and failed['executor_reaped'])

    def test_actual_native_helper_terminates_after_one_launch_even_on_refusal(self):
        from detached_smoke import exercise
        for passed in (True,False):
            with tempfile.TemporaryDirectory() as directory:
                docs=Path(directory);calls=[]
                def simulator(op,*args):
                    calls.append(op)
                    if op=='launch':(docs/'detached-result').write_text('PASS' if passed else 'FAIL pin')
                with patch('detached_smoke.simulator',side_effect=simulator):
                    if passed:exercise('owned',docs,{}, {},'submit')
                    else:
                        with self.assertRaises(RuntimeError):exercise('owned',docs,{}, {},'submit')
                self.assertEqual(calls,['launch','terminate'])
                self.assertEqual(json.loads((docs/'detached-once.json').read_text())['phase'],'submit')

    def test_unauthorized_reader_and_unconfirmed_listing_never_pass(self):
        import test_delayed_handoff as controls
        runner=controls.DelayedControls()
        for reply in ({'state':'denied'},{'state':'unknown'},controls.confirmed([])):
            client=controls.Calls({0:reply})
            with self.subTest(reply=reply),self.assertRaises(RuntimeError):runner.run_reader(client)
            self.assertEqual(client.actions,['discover'])
        client=controls.Calls()
        client.run=lambda *args:dict(id='other-reader')
        with self.assertRaises(RuntimeError):runner.run_reader(client)
        self.assertEqual(client.actions,[])

    def test_owner_control_never_writes_or_dispatches_work(self):
        fixture=SimpleNamespace(root=Path('/unused'),store=Path('/unused/device'))
        invoke=qa.owner_rpc(fixture)
        for action in ({'op':'submit'},{'op':'input'},{'op':'terminal'},
                       {'op':'coordination','action':{'op':'dispatch'}},
                       {'op':'coordination','action':{'op':'resolve_review'}}):
            with self.subTest(action=action),self.assertRaises(RuntimeError):invoke(action)


if __name__=='__main__':unittest.main()
