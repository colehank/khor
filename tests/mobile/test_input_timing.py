import copy
import unittest
from input_timing import reduce_timing
from device_journal import reduce_document


def document(rows=None):
    return dict(clock='process_monotonic_relative_us', output_causality='unproven',
                presentation='main_thread_vt_frame_not_pixels', rows=[] if rows is None else rows,
                evicted=0, unobserved_commits=0, rejected_commits=0, discarded_commits=0, interrupted_presentations=0)


def row(**extra):
    return dict(commits=2, commit_first_us=10, commit_last_us=20, enqueue_first_us=11,
                enqueue_last_us=21, pump_begin_us=30, input_return_us=100,
                confirmed_us=120, read_begin_us=130, read_end_us=150, vt_feed_us=160,
                frame_applied_us=170, shared_read_batches=1, state='confirmed', **extra)


class InputTimingTests(unittest.TestCase):
    def test_valid_native_segments_never_claim_causal_echo_or_pixels(self):
        result=reduce_timing(document([row()]))
        sample=result['rows'][0]
        self.assertEqual(sample['durations'],dict(first_commit_to_enqueue_us=1,last_commit_to_enqueue_us=1,
            first_commit_to_pump_us=20,last_enqueue_to_pump_us=9,
            input_call_us=70,dispatch_to_confirm_us=90,input_return_to_confirm_us=20,read_call_us=20,read_to_vt_feed_us=10,
            feed_to_frame_application_us=10,commit_to_candidate_frame_us=160))
        self.assertTrue(sample['candidate_frame_observed'])
        self.assertEqual(sample['output_causality'],'unproven')
        self.assertEqual(sample['causal_echo_latency'],'unmeasured')
        self.assertEqual(result['physical_pixels'],'unmeasured')

    def test_empty_read_or_unrelated_refresh_cannot_supply_a_frame(self):
        value=row()
        for key in ('read_begin_us','read_end_us','vt_feed_us','frame_applied_us'):value.pop(key)
        value['shared_read_batches']=0
        self.assertFalse(reduce_timing(document([value]))['rows'][0]['candidate_frame_observed'])
        value['frame_applied_us']=170
        with self.assertRaises(ValueError):reduce_timing(document([value]))

    def test_read_before_confirmation_and_shared_read_are_not_single_key_echo(self):
        value=row();value['confirmed_us']=200;value['shared_read_batches']=8
        sample=reduce_timing(document([value]))['rows'][0]
        self.assertEqual(sample['shared_read_batches'],8)
        self.assertTrue(sample['read_preceded_confirmation'])
        self.assertEqual(sample['causal_echo_latency'],'unmeasured')
        self.assertNotIn('ack_to_echo_us',sample['durations'])

    def test_interruption_and_lost_sampling_remain_explicit(self):
        value=row();value.pop('frame_applied_us');value['state']='interrupted'
        for field in ('evicted','unobserved_commits','rejected_commits','discarded_commits','interrupted_presentations'):
            doc=document([value]);doc[field]=1
            result=reduce_timing(doc)
            self.assertEqual(result['history'],'partial')
            self.assertFalse(result['rows'][0]['candidate_frame_observed'])

    def test_unknown_and_absent_confirmation_never_become_ack(self):
        value=row();value.pop('confirmed_us');value['state']='unknown'
        sample=reduce_timing(document([value]))['rows'][0]
        self.assertNotIn('dispatch_to_confirm_us',sample['durations'])
        value['state']='confirmed'
        with self.assertRaises(ValueError):reduce_timing(document([value]))

    def test_strict_privacy_types_limits_and_chronology(self):
        invalid=[]
        for key,value in (('text','private'),('identity','private'),('batch','private'),('commits',True),
                          ('commits',33),('shared_read_batches',49),('frame_applied_us',159),
                          ('confirmed_us',99),('read_begin_us',29),('pump_begin_us',20),
                          ('state','private'),('input_return_us',None)):
            sample=row();sample[key]=value;invalid.append(document([sample]))
        for key in ('read_begin_us','read_end_us','vt_feed_us'):
            sample=row();sample.pop(key);invalid.append(document([sample]))
        invalid.extend([dict(document(),payload='private'),dict(document(),evicted=True),
                        dict(document(),rows=[row()]*49),dict(document(),clock='wall'),
                        dict(document(),output_causality='echo')])
        later=row();later['pump_begin_us']=31
        invalid.append(document([later,row()]))
        for doc in invalid:
            with self.subTest(doc=doc):
                with self.assertRaises(ValueError):reduce_timing(doc)

    def test_maximum_valid_capture_still_fits_existing_64k_file_budget(self):
        import json
        maximum=2**64-1;sample=row()
        for key in sample:
            if key.endswith('_us'):sample[key]=maximum
        sample['commits']=32;sample['shared_read_batches']=48
        timing=document([sample]*48)
        for key in ('evicted','unobserved_commits','rejected_commits','discarded_commits','interrupted_presentations'):
            timing[key]=maximum
        response=dict(event='response',elapsed_ms=maximum,operation='reconnect',
            selected_path_after_response='unknown',successful_response_ms=maximum,
            first_read=False,aggregated_reads=maximum)
        events=[response]*128+[dict(event='receiptConfirmed',elapsed_ms=maximum)]*128
        full=dict(schema=2,actual_route='unavailable',first_network_packet_ms=None,
                  events=events,input_timing=timing)
        self.assertLess(len(json.dumps(full,separators=(',',':')).encode()),65536)
        reduce_document(full)

    def test_old_journal_stays_valid_new_schema_requires_reviewed_timing(self):
        old=dict(schema=1,actual_route='unavailable',first_network_packet_ms=None,events=[])
        self.assertNotIn('input_timing',reduce_document(old))
        new=dict(old,schema=2,input_timing=document([row()]))
        self.assertIn('input_timing',reduce_document(new))
        for change in (dict(schema=True),dict(schema=3),dict(input_timing={'private':'text'})):
            with self.assertRaises(ValueError):reduce_document(dict(new,**change))
        with self.assertRaises(ValueError):reduce_document(dict(old,input_timing=document()))
        bad=copy.deepcopy(new);bad['input_timing']['rows'][0]['payload']='private'
        with self.assertRaises(ValueError):reduce_document(bad)


if __name__=='__main__':unittest.main()
