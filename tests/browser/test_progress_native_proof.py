import unittest
from progress_window import late_write, revalidate_revoked_exit


class Stream:
    def __init__(self,error=None,short=False):self.error=error;self.short=short;self.calls=0
    def write(self,data):
        self.calls+=1
        if self.error:raise self.error
        return len(data)-1 if self.short else len(data)
    def flush(self):pass


class LateEvidence(unittest.TestCase):
    def test_complete_and_cancelled_are_distinct_and_only_one_write(self):
        value=Stream();self.assertEqual(late_write(value,b'OLD PAGE'),'write_completed');self.assertEqual(value.calls,1)
        for error in (BrokenPipeError(),ConnectionResetError()):self.assertEqual(late_write(Stream(error),b'OLD PAGE'),'peer_cancelled')
        self.assertEqual(late_write(Stream(short=True),b'OLD PAGE'),'write_failed')
        with self.assertRaises(OSError):late_write(Stream(OSError('unclassified')),b'OLD PAGE')


class RevalidationControls(unittest.TestCase):
    def test_retry_same_original_binding_and_total_eight_second_budget(self):
        times=iter((10.,10.25));events=[]
        old=dict(page=dict(url='http://borrowed.test:4567/new'),active_exit='synthetic-exit')
        def waiter(read,predicate,label,remaining):
            self.assertEqual(events,['retry','revocation_original_exit_confirmation'])
            self.assertEqual(remaining,7.75)
            value=dict(old,page=dict(url=old['page']['url'],problem='ExitUnconfirmed'))
            self.assertTrue(predicate(value));return value
        revalidate_revoked_exit(lambda name:events.append(name),lambda:old,
            lambda name:events.append(name) if name=='revocation_original_exit_confirmation' else None,
            clock=lambda:next(times),waiter=waiter)
    def test_slow_action_does_not_extend_gate_or_wait_again(self):
        times=iter((10.,18.));events=[]
        with self.assertRaises(TimeoutError):
            revalidate_revoked_exit(lambda name:events.append(name),lambda:dict(page=dict(url='synthetic'),active_exit='owned'),
                lambda _:None,clock=lambda:next(times),waiter=lambda *_:self.fail('late wait'))
        self.assertEqual(events,['retry'])
    def test_changed_original_binding_is_not_revocation_proof(self):
        old=dict(page=dict(url='synthetic'),active_exit='owned')
        def changed(*_):return dict(page=dict(url='other',problem='ExitUnconfirmed'),active_exit='local')
        with self.assertRaisesRegex(AssertionError,'binding_changed'):
            revalidate_revoked_exit(lambda _:None,lambda:old,lambda _:None,clock=lambda:0,waiter=changed)


if __name__=='__main__':unittest.main()
