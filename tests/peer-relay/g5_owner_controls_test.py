"""QA-orchestrator negatives only, not fake protocol/network acceptance."""
import threading
import time
from types import SimpleNamespace
import unittest
from g5_owner_controls import controlled, require_original_barrier


class RevocationOrder(unittest.TestCase):
    def fixture(self,outcome):
        entered,release=threading.Event(),threading.Event();entered.armed_at=time.monotonic();entered.deadline=entered.armed_at+1.8;entered.set()
        gate=SimpleNamespace(calls=[],events=[],pause_operation=lambda *a,**kw:(entered,release))
        events=[]
        class Operations:
            def act(self,*a,**kw):return dict(ok=True,value=dict(writable=True,next_request=2))
            def send(self,child,value):
                events.append(value['op']);gate.calls.append(('Read',None))
            def run(self,*a,**kw):
                self_test.assertFalse(release.is_set(),'old Node response was released before revoke')
                self_test.assertTrue(0<kw['within']<=5)
                events.append(a[1]);return dict(revoked=True)
            def observe(self,child,started):
                operations=self
                return SimpleNamespace(before=lambda deadline:operations.receive(child,deadline-started))
            def receive(self,*a,**kw):
                self_test.assertTrue(release.is_set());events.append('original-result')
                if outcome=='eof':raise EOFError()
                return dict(ok=outcome)
        self_test=self
        c=SimpleNamespace(client=object(),result={},owned=Operations(),runtime_gate=gate,releases=[],peer='owned-peer',b='owned-target',m='owned-middle',mg='private-grant',aid='private-source',session=dict(id='owned-session'))
        return c,events,release
    def test_terminal_and_forward_revocation_precede_release_without_replay(self):
        for case,op in (('inflight-terminal-revoke','revoke-terminal'),('inflight-forward-revoke','forward-revoke')):
            c,events,_=self.fixture(False)
            self.assertIs(controlled(case,c),c.client)
            self.assertEqual(events,['read',op,'original-result'])
            self.assertTrue(c.result['inflight_permission_rejected'])
            self.assertEqual(c.runtime_gate.calls,[('Read',None)])
    def test_a_late_success_after_revocation_cannot_pass(self):
        c,_,_=self.fixture(True)
        with self.assertRaisesRegex(AssertionError,'revoked_original_reply_escaped'):controlled('inflight-terminal-revoke',c)
        self.assertNotIn('inflight_permission_rejected',c.result)
        c,events,_=self.fixture('eof');controlled('inflight-forward-revoke',c)
        self.assertEqual(events.count('read'),1)

    def test_expired_or_missing_barrier_cannot_prove_revocation(self):
        event=SimpleNamespace(armed_at=10.,deadline=11.8)
        self.assertAlmostEqual(require_original_barrier(event,11.799),1799.)
        for value in (11.8,11.8726,11.919267):
            with self.assertRaisesRegex(AssertionError,'missed_original_barrier'):require_original_barrier(event,value)
        for field in ('armed_at','deadline'):
            invalid=SimpleNamespace(armed_at=10.,deadline=11.8);setattr(invalid,field,None)
            with self.assertRaisesRegex(AssertionError,'timing_missing'):require_original_barrier(invalid,11.)


if __name__=='__main__':unittest.main()
