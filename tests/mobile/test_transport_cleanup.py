"""Pure owned-process cleanup controls; never signal or launch actual processes."""
from pathlib import Path
import unittest
from unittest.mock import patch
import transport


class Lab:
    def __init__(self):
        self.root=Path('private-fixture')
        self.sessions=[dict(id='owned',generation='first',shell_pid=11,host_pid=12)]
        self.calls=[];self.final=False;self.gone=set()
    def target(self,session):return dict(session=session['id'],generation=session['generation'])
    def call(self,op):
        self.calls.append(op)
        if len(self.calls)>1:raise AssertionError('original acknowledged End was sent again')
        return 'ending'


class CleanupTests(unittest.TestCase):
    def run_cleanup(self,lab):
        observations=[]
        def wait(predicate):
            observations.append(predicate())
            # Model the real asynchronous final publication, then actual exits.
            if not lab.final:lab.final=True
            else:lab.gone.update((11,12))
            self.assertTrue(predicate())
        with patch.object(Path,'is_file',side_effect=lambda:lab.final), \
                patch('transport.exited',side_effect=lambda pid:pid in lab.gone), \
                patch('transport.wait_for',side_effect=wait):
            transport.finish_sessions(lab)
        self.assertEqual(len(observations),3)
        self.assertEqual(lab.sessions,[])

    def test_acknowledged_end_with_final_not_yet_published_is_not_sent_again(self):
        lab=Lab();session=lab.sessions[0]
        self.assertEqual(transport.end_session(lab,session),'ending')
        self.assertFalse(lab.final)
        self.run_cleanup(lab)
        self.assertEqual(lab.calls,[{'End':dict(session='owned',generation='first')}])
        self.assertEqual(lab._mobile_ended_sessions,set())

    def test_normal_not_ended_session_still_gets_one_end_then_final_and_both_exits(self):
        lab=Lab()
        self.run_cleanup(lab)
        self.assertEqual(len(lab.calls),1)

    def test_final_or_either_live_process_still_fails_and_keeps_ownership(self):
        for missing in ('final',11,12):
            lab=Lab();transport.end_session(lab,lab.sessions[0])
            lab.final=missing!='final';lab.gone={11,12}-{missing}
            def wait(predicate):self.assertTrue(predicate())
            with patch.object(Path,'is_file',side_effect=lambda:lab.final), \
                    patch('transport.exited',side_effect=lambda pid:pid in lab.gone), \
                    patch('transport.wait_for',side_effect=wait), self.assertRaises(AssertionError):
                transport.finish_sessions(lab)
            self.assertEqual(len(lab.calls),1)
            self.assertEqual(len(lab.sessions),1)

    def test_failed_or_malformed_end_is_not_recorded_as_success(self):
        for result in ('not-ending',None):
            lab=Lab();lab.call=lambda op:result
            with self.assertRaises(RuntimeError):transport.end_session(lab,lab.sessions[0])
            self.assertFalse(getattr(lab,'_mobile_ended_sessions',set()))
        lab=Lab()
        def failed(op):raise AssertionError('actual refusal')
        lab.call=failed
        with self.assertRaises(AssertionError):transport.end_session(lab,lab.sessions[0])
        self.assertFalse(getattr(lab,'_mobile_ended_sessions',set()))

    def test_confirmation_never_carries_to_replaced_generation_or_foreign_session(self):
        lab=Lab();transport.end_session(lab,lab.sessions[0])
        changed=dict(lab.sessions[0],generation='replacement')
        with self.assertRaises(RuntimeError):transport.end_session(lab,changed)
        lab.sessions=[changed]
        self.assertNotIn(transport.session_end_key(changed),lab._mobile_ended_sessions)
        lab.calls.clear()
        self.run_cleanup(lab)
        self.assertEqual(lab.calls,[{'End':dict(session='owned',generation='replacement')}])


if __name__=='__main__':unittest.main()
