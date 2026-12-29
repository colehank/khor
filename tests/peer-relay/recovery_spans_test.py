import json
import unittest
from recovery_spans import records


def trace(key,row):return json.dumps({key:row}).encode()+b'\n'


class RecoverySpans(unittest.TestCase):
    def test_permission_timeout_keeps_missing_end_null(self):
        row=dict(reply_available_us=10,permission_begin_us=11,permission_end_us=None,elapsed_us=5000000,outcome='permission_deadline')
        self.assertEqual(records(trace('qa_recovery_spans',row))['recovery'],[row])
        for key,value in (('permission_end_us',9),('reply_available_us',None),('outcome','complete'),('elapsed_us',False)):
            invalid=dict(row);invalid[key]=value
            with self.assertRaises(ValueError):records(trace('qa_recovery_spans',invalid))

    def test_fixed_schema_saturation_and_no_private_fields(self):
        row=dict(operation='read',event='authority_record_begin',elapsed_us=3)
        self.assertEqual(records(trace('qa_input',row))['input_events'],[row])
        invalid=dict(row,credential='secret')
        with self.assertRaises(ValueError):records(trace('qa_input',invalid))
        self.assertTrue(records(trace('qa_recovery_spans',dict(incomplete=True)))['incomplete'])
        self.assertTrue(records(trace('qa_input',row)*256)['incomplete'])
        with self.assertRaises(ValueError):records(b'{"qa_input":bad')
        self.assertEqual(records(b'ordinary diagnostic\n')['input_events'],[])


if __name__=='__main__':unittest.main()
