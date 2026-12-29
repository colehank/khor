import unittest
from receipt_schedule import delay, Trace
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

if __name__=='__main__': unittest.main()
