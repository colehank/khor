"""Lightweight controls for actual second-leg attribution; no product execution."""
import unittest
from g5_business_support import LegEvidence


class Attribution(unittest.TestCase):
    def test_inner_custom_or_first_leg_cannot_prove_second_leg_relay(self):
        proof=LegEvidence();middle='11'*32;target='22'*32;source='33'*32
        proof.bind(middle,target)
        self.assertFalse(proof.confirmed())
        # Header direction and packet opcode must agree; QUIC/custom labels do
        # not enter this evidence API at all.
        proof.observe(True,b'\x04'+bytes.fromhex(target)+b'\x00ignored')
        proof.observe(False,b'\x06'+bytes.fromhex(middle)+b'\x00ignored')
        proof.observe(False,b'\x05'+bytes.fromhex(target)+b'\x00') # truncated batch
        self.assertFalse(proof.confirmed());self.assertEqual(sum(proof.counts),0)
        for from_server,opcode in ((False,4),(False,5),(True,6),(True,7)):
            for peer in (middle,target):
                header=b'\x00\x00\x04' if opcode in (5,7) else b'\x00'
                proof.observe(from_server,bytes([opcode])+bytes.fromhex(peer)+header+b'quic')
        self.assertTrue(proof.confirmed())
        self.assertEqual(proof.snapshot(),dict(out_to_middle=2,out_to_target=2,in_from_middle=2,in_from_target=2,foreign=0))
        proof.observe(True,b'\x06'+bytes.fromhex(source)+b'\x00quic')
        self.assertFalse(proof.confirmed())
        self.assertNotIn(source,str(proof.snapshot()))
    def test_missing_registration_truncated_or_unpaired_data_is_not_zero_proof(self):
        proof=LegEvidence();proof.observe(False,b'\x04'+b'1'*32)
        self.assertFalse(proof.confirmed())
        proof.bind('11'*32,'22'*32)
        proof.observe(True,b'\x06'+b'1'*31)
        self.assertFalse(proof.confirmed())
        self.assertEqual(sum(proof.counts),0)
        with self.assertRaises((AssertionError,ValueError)):proof.bind('bad','22'*32)


if __name__=='__main__':unittest.main()


class ResponseObservation(unittest.TestCase):
    def test_listener_is_armed_before_send_and_late_observation_never_passes_gate(self):
        import threading,time
        from g5_business_support import PendingReply
        listening,release=threading.Event(),threading.Event()
        def receive(left):
            self.assertTrue(0<left<=8);listening.set()
            self.assertTrue(release.wait(.5));return dict(ok=False)
        pending=PendingReply(receive,time.monotonic())
        self.assertTrue(listening.wait(.5))
        expired=time.monotonic()-.001
        with self.assertRaises(TimeoutError):pending.before(expired)
        release.set();observed=pending.finish()
        self.assertEqual(observed['kind'],'reply');self.assertFalse(observed['ok'])
        with self.assertRaises(TimeoutError):pending.before(expired)
    def test_eof_and_missing_or_private_lifecycle_are_not_fabricated_replies(self):
        import json,time
        from g5_business_support import PendingReply,lifecycle_rows
        def eof(left):raise EOFError()
        pending=PendingReply(eof,time.monotonic())
        with self.assertRaises(EOFError):pending.before(time.monotonic()+.5)
        self.assertEqual(pending.finish()['kind'],'eof')
        row=dict(stage='action_failed',operation='read',error_class='deadline',elapsed_us=5_000_000)
        data=json.dumps(dict(terminal_via_lifecycle=row)).encode()
        self.assertEqual(lifecycle_rows(data),dict(events=[row],incomplete=False))
        self.assertEqual(lifecycle_rows(b''),dict(events=None,incomplete=True))
        row['private']='never export'
        self.assertEqual(lifecycle_rows(json.dumps(dict(terminal_via_lifecycle=row)).encode()),dict(events=None,incomplete=True))


class LocalReadClassification(unittest.TestCase):
    def test_local_uncertainty_is_not_remote_refusal_or_delivered(self):
        from g5_business_support import local_read_outcome
        row=dict(version=1,status='unconfirmed',cause='deadline',remote_result='unknown',cleanup='pending')
        self.assertEqual(local_read_outcome(dict(local_read_outcome=row)),row)
        self.assertIsNone(local_read_outcome(dict(ok=False,value='denied')))
        for key,value in [('version',True),('status','delivered'),('remote_result','confirmed'),('cleanup','completed'),('cause','private unknown')]:
            bad=dict(row);bad[key]=value
            self.assertIsNone(local_read_outcome(dict(local_read_outcome=bad)))
        self.assertIsNone(local_read_outcome(dict(local_read_outcome=row,ok=False)))
