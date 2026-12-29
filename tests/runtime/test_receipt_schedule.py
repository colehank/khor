import unittest
from receipt_schedule import delay, Trace, Requests, error_category, summary
import errno
from concurrent.futures import ThreadPoolExecutor
import io
import json

class ScheduleTest(unittest.TestCase):
    def test_delays(self):
        self.assertEqual([delay('A',i) for i in range(5)],[0,.02,.02,.02,.02])
        self.assertEqual([delay('B',i) for i in range(8)],[0,.02,.05,.1,.5,1,2,4])
        self.assertEqual(delay('B',100),8)
    def test_missing_is_not_zero(self):
        trace=Trace(io.BytesIO(b'')); result=trace.result()
        self.assertFalse(result['complete'])
        self.assertIsNone(result['stages_us']['pty'])
    def test_unknown_stderr_not_exported(self):
        trace=Trace(io.BytesIO(b'private arbitrary content\n'))
        self.assertEqual(trace.result()['events'],[])
        self.assertFalse(trace.result()['complete'])

class VerdictTest(unittest.TestCase):
    def row(self):
        return dict(red=False, trace={'complete':True}, stopped=True,
                    effect_after_stop=True, failures=[], requests={'Read':8,'Input':1})
    def test_fail_closed(self):
        good=self.row()
        self.assertTrue(summary([good],1)['passed'])
        for patch in ({'red':True},{'trace':{'complete':False}}, {'stopped':False},
                      {'effect_after_stop':False}, {'failures':['cleanup_timeout']}):
            self.assertFalse(summary([dict(good,**patch)],1)['passed'])
        self.assertFalse(summary([good],2)['passed'])
        self.assertEqual(summary([good,good],2)['requests'],{'Read':16,'Input':2})
    def test_concurrent_counts(self):
        requests=Requests()
        with ThreadPoolExecutor(max_workers=8) as pool:
            list(pool.map(lambda _:requests.add('Read'),range(1000)))
        self.assertEqual(requests.counts['Read'],1000)
    def test_fixed_categories(self):
        self.assertEqual(error_category(OSError(errno.ENOSPC,'private path')), 'storage_full')
        self.assertEqual(error_category(TimeoutError('private')), 'timeout')
        self.assertEqual(error_category(ValueError('secret')), 'unexpected')

if __name__=='__main__': unittest.main()
