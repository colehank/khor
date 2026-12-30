"""Pure contract selection controls; no product process, device or network."""
import hashlib
import json
from pathlib import Path
import re
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch
import device_handoff as device
import taskref_handoff as qa


class StopBeforeStart(RuntimeError):pass


class ContractTests(unittest.TestCase):
    def selected_before_start(self,root,simulator):
        args=SimpleNamespace(bins=root,root=root/('simulator' if simulator else 'phone'),
            listen='127.0.0.1',relay_origin=None if simulator else 'https://relay.invalid/',
            sim_app=Path('owned-synthetic.app') if simulator else None,model='synthetic',actor='ab'*32)
        fixture=device.Fixture(args.bins,args.root,listen=args.listen,origin=args.relay_origin)
        selected=[]
        def start():
            selected.append(fixture.expected_input)
            raise StopBeforeStart()
        fixture.start=start;fixture.close=Mock()
        with patch.object(qa,'Fixture',return_value=fixture),patch.object(qa.signal,'alarm'), \
                patch.object(qa.signal,'signal'),self.assertRaises(StopBeforeStart):qa.provider(args)
        fixture.close.assert_called_once()
        self.assertFalse(args.root.exists())
        return selected[0]

    def test_simulator_selects_its_declared_cr_command_before_start(self):
        with tempfile.TemporaryDirectory() as directory:
            selected=self.selected_before_start(Path(directory),True)
            self.assertTrue(selected==qa.MOBILE_LINE.encode(),'Simulator inherited the ordinary LF input contract')

    def test_phone_selects_its_declared_cr_command_before_start(self):
        with tempfile.TemporaryDirectory() as directory:
            selected=self.selected_before_start(Path(directory),False)
            self.assertTrue(selected==qa.MOBILE_LINE.encode(),'Phone inherited the ordinary LF input contract')

    def test_taskref_selection_never_changes_ordinary_fixture_or_phone_contract(self):
        with tempfile.TemporaryDirectory() as directory:
            root=Path(directory)
            ordinary=device.Fixture(root,root/'ordinary')
            for simulator in (True,False):self.selected_before_start(root,simulator)
            later=device.Fixture(root,root/'later')
            self.assertTrue(ordinary.expected_input==later.expected_input==device.COMMAND.encode())
            ordinary.pair=Mock(side_effect=StopBeforeStart())
            with self.assertRaises(StopBeforeStart):device.phone(ordinary,'ab'*32)
            self.assertTrue(ordinary.expected_input==device.COMMAND.replace('\n','\r').encode())
            self.assertTrue(later.expected_input==device.COMMAND.encode())

    def test_native_swift_literal_matches_only_the_declared_taskref_command(self):
        source=(qa.REPO/'apps/mobile/ios/Tests/TaskRefHandoffTests.swift').read_text()
        literal=re.search(r'let line = ("(?:[^"\\]|\\.)*")',source)
        self.assertIsNotNone(literal)
        self.assertTrue(json.loads(literal.group(1)).encode()==qa.MOBILE_LINE.encode())

    def test_original_digest_contract_keeps_wrong_command_newline_sequence_and_extra_keys_red(self):
        expected=qa.MOBILE_LINE.encode()
        def chunks(values):return [(index+1,hashlib.sha256(value).hexdigest()) for index,value in enumerate(values)]
        device.verify_declared_input(chunks([expected]),expected)
        device.verify_declared_input(chunks([expected[:1],expected[1:]]),expected)
        for wrong in (device.COMMAND.encode(),device.COMMAND.replace('\n','\r').encode(),
                      expected[:-1]+b'\n',expected+b'\r',expected+b'X'):
            with self.assertRaises(device.InputContractMismatch):device.verify_declared_input(chunks([wrong]),expected)
        digest=hashlib.sha256(expected).hexdigest()
        for values in ([(2,digest)],[(1,digest),(1,digest)],[]):
            with self.assertRaises(device.InputContractMismatch):device.verify_declared_input(values,expected)

    def after_desktop_receipt(self,root,valid):
        args=SimpleNamespace(bins=root,root=root/'provider',listen='127.0.0.1',relay_origin=None,
            sim_app=Path('owned-synthetic.app'),model='synthetic',actor=None)
        fixture=device.Fixture(args.bins,args.root)
        session=dict(id='original',generation='generation',shell_pid=7,host_pid=8)
        runtime=args.root/'runtime';records=runtime/'sessions/original/receipts'
        for path in (args.root,runtime,runtime/'sessions',records.parent,records):path.mkdir(mode=0o700)
        (runtime/'khor-qa-effect').write_bytes(b'X');(runtime/'original-pid').write_bytes(b'7')
        qa.private_json(records.parent/'session.json',session)
        def receipt(data):return dict(generation='generation',state='delivered',digest=hashlib.sha256(data).hexdigest())
        qa.private_json(records/'1',receipt(qa.MOBILE_LINE.encode()))
        reference=dict(node='ef'*32,store='store',task='task')
        fixture.node_id=reference['node'];fixture.actor='ab'*32;fixture.hint='127.0.0.1:1'
        fixture.store=args.root/'executor';fixture.session=session
        def call(value):
            if 'History' in value:return dict(session=session)
            if 'WriteOffer' in value:return dict(offer=dict(sequence=2))
            raise AssertionError('unexpected synthetic Runtime operation')
        def delivered(_,number):
            value=qa.FixtureCleanup._load(records/str(number))
            return value if valid else dict(value,digest='0'*64)
        fixture.lab=SimpleNamespace(root=runtime,call=call,endpoint=lambda:'synthetic',
            target=lambda _,request=None:dict(request=request),receipt_delivered=delivered)
        fixture.start=Mock();fixture.close=Mock()
        def run(name,*fields):
            if name=='khor-task':
                action=qa.FixtureCleanup._load(fields[-1])
                value=(dict(identity=dict(generation='store')) if action['op']=='info' else
                       dict(task=reference,revision=1,latest_run=None) if action['op']=='inspect' else {})
                return dict(state='confirmed',value=value)
            return {}
        fixture.run=run
        selected=[]
        def verify():
            selected.append(fixture.expected_input)
            count=device.Fixture.verify(fixture)
            if len(selected)==3:raise StopBeforeStart()
            return count
        fixture.verify=verify
        def event(_,expected,*a,**kw):
            if expected=='delivered':
                (runtime/'desktop-proof').write_bytes(b'7X')
                qa.private_json(records/'2',receipt((qa.DESKTOP_LINE+'\r').encode()))
            return dict(event=expected,**(dict(actor='cd'*32) if expected=='identity' else {}))
        queries=[]
        def wire(_,value,**kw):
            self.assertEqual(set(value),{'Receipt'})
            queries.append(value['Receipt']['request'])
            return dict(ok=True,value=qa.FixtureCleanup._load(records/value['Receipt']['request']))
        simulator=Mock();simulator.start.return_value=reference
        error=None
        with patch.object(qa,'Fixture',return_value=fixture),patch.object(qa,'Simulator',return_value=simulator), \
                patch.object(qa,'read_event',event),patch.object(qa,'emit'),patch.object(qa.signal,'alarm'), \
                patch.object(qa.signal,'signal'),patch.object(device,'wire',wire):
            try:qa.provider(args)
            except RuntimeError as caught:error=caught
        fixture.close.assert_called_once();simulator.close.assert_called_once()
        return fixture,selected,queries,error

    def test_actual_provider_extends_only_after_verified_desktop_receipt(self):
        with tempfile.TemporaryDirectory() as directory:
            fixture,selected,queries,error=self.after_desktop_receipt(Path(directory),True)
            self.assertIsInstance(error,StopBeforeStart,'desktop stage retained mobile-only input contract')
            mobile=qa.MOBILE_LINE.encode();complete=mobile+(qa.DESKTOP_LINE+'\r').encode()
            self.assertTrue(selected==[mobile,mobile,complete])
            self.assertEqual(queries,['1','1','1','2'])
            self.assertTrue(fixture.expected_input==complete)

    def test_refused_original_desktop_receipt_cannot_extend_contract(self):
        with tempfile.TemporaryDirectory() as directory:
            fixture,selected,queries,error=self.after_desktop_receipt(Path(directory),False)
            self.assertIsInstance(error,RuntimeError)
            self.assertNotIsInstance(error,StopBeforeStart)
            self.assertTrue(selected==[qa.MOBILE_LINE.encode()]*2)
            self.assertTrue(fixture.expected_input==qa.MOBILE_LINE.encode())
            self.assertEqual(queries,['1','1'])


if __name__=='__main__':unittest.main()
