import json
from pathlib import Path
import tempfile
import unittest
from remote_smoke import capture_slow_controls


def report():
    return dict(schema=1,controlled_backend=True,real_network=False,system_keyboard=False,
        product_session_and_pump=True,checks=[dict(name=name,passed=False,native_error=False) for name in
        ('blocked_confirmation_noop_boundaries','full_queue_preserves_accepted_prefix','overload_blocks_following_return','oversized_edit_blocks_following_return','batch_deadline_blocks_late_return','batch_deadline_skips_overdue_poll','batch_receipt_preserves_authority_scope','batch_receipt_foreground_rechecks_original','unknown_discard_requires_correction')])


class CaptureTest(unittest.TestCase):
    def test_foreground_success_requires_fresh_original_lookup_and_no_replay(self):
        keys=('background_reply_did_not_enable','foreground_rechecked_original','queued_return_not_replayed')
        for missing in (None,*keys):
            with tempfile.TemporaryDirectory() as directory:
                docs=Path(directory);value=report();row=value['checks'][7]
                row.update(passed=True,**dict.fromkeys(keys,True))
                if missing:row.pop(missing)
                (docs/'slow-input-controls.json').write_text(json.dumps(value))
                if missing:
                    with self.assertRaises(RuntimeError):capture_slow_controls(docs,docs/'out')
                else:capture_slow_controls(docs,docs/'out')

    def test_discard_success_requires_text_return_and_no_loss_controls(self):
        keys=('held_text_before_suffix','held_return_before_suffix','held_no_discard_prefix','coalesced_text_preserved','original_batch_preserved','next_edit_accepted_without_replay','discarded_text_latched','discarded_return_latched','no_discard_restores_input',
              'following_return_blocked','notice_until_acknowledged','acknowledgement_sent_no_bytes',
              'accepted_prefix_preserved','original_binding_preserved','original_input_once',
              'explicit_original_check_confirmed','no_replay_after_explicit_check')
        for missing in (None,*keys):
            with tempfile.TemporaryDirectory() as directory:
                docs=Path(directory);value=report();row=value['checks'][8]
                row.update(passed=True,**dict.fromkeys(keys,True))
                if missing:row.pop(missing)
                (docs/'slow-input-controls.json').write_text(json.dumps(value))
                if missing:
                    with self.assertRaises(RuntimeError):capture_slow_controls(docs,docs/'out')
                else:capture_slow_controls(docs,docs/'out')

    def test_real_red_metadata_is_preserved_without_relabel_or_overwrite(self):
        with tempfile.TemporaryDirectory() as directory:
            docs=Path(directory)/'docs';docs.mkdir();out=Path(directory)/'evidence'
            (docs/'slow-input-controls.json').write_text(json.dumps(report()))
            capture_slow_controls(docs,out)
            self.assertEqual(json.loads((out/'slow-input-controls.json').read_text()),report())
            with self.assertRaises(FileExistsError):capture_slow_controls(docs,out)

    def test_batch_timing_is_bounded_numeric_evidence_not_boolean_or_private_text(self):
        for value in (True,-1,15001,'private'):
            with tempfile.TemporaryDirectory() as directory:
                docs=Path(directory);row=report();row['checks'][4]['observed_elapsed_ms']=value
                (docs/'slow-input-controls.json').write_text(json.dumps(row))
                with self.assertRaises(RuntimeError):capture_slow_controls(docs,docs/'out')
        with tempfile.TemporaryDirectory() as directory:
            docs=Path(directory);row=report()
            row['checks'][4].update(batch_deadline_ms=5000,observed_elapsed_ms=5800,automatic_receipt_calls=4,
                batch_stopped_after_deadline=False,late_delivery_did_not_release_queue=False)
            (docs/'slow-input-controls.json').write_text(json.dumps(row))
            capture_slow_controls(docs,docs/'out')
            self.assertEqual(json.loads((docs/'out'/'slow-input-controls.json').read_text()),row)

    def test_late_completion_success_requires_actual_original_completed_timing(self):
        base=dict(name='batch_deadline_blocks_late_return',passed=True,native_error=False,
            batch_stopped_after_deadline=True,late_delivery_did_not_release_queue=True,original_input_once=True,
            read_progress_after_deadline=True,original_receipt_number_preserved=True,batch_deadline_ms=5000,
            no_overdue_poll_started=True,late_reply_did_not_restore_control=True,pending_zero_shortcuts=0,overdue_poll_calls=0,
            observed_elapsed_ms=5800,automatic_receipt_calls=4,completed_receipt_calls=4,
            late_original_reply_completed=True,late_receipt_started_ms=4160,late_receipt_finished_ms=5360,
            expired_reconnect_exposes_original_check=True,explicit_original_check_confirmed=True,
            no_replay_after_explicit_check=True,explicit_receipt_calls=1)
        changes=[{},dict(late_original_reply_completed=False),dict(completed_receipt_calls=0),
            dict(original_receipt_number_preserved=False),dict(pending_zero_shortcuts=1),dict(late_reply_did_not_restore_control=False),dict(late_receipt_started_ms=5000),
            dict(late_receipt_finished_ms=5000),dict(observed_elapsed_ms=5200),dict(explicit_receipt_calls=0),
            dict(expired_reconnect_exposes_original_check=False),dict(explicit_original_check_confirmed=False),
            dict(no_replay_after_explicit_check=False)]
        for change in changes:
            with tempfile.TemporaryDirectory() as directory:
                docs=Path(directory);data=report();data['checks'][4]=dict(base,**change)
                (docs/'slow-input-controls.json').write_text(json.dumps(data))
                if not change:capture_slow_controls(docs,docs/'out')
                else:
                    with self.assertRaises(RuntimeError):capture_slow_controls(docs,docs/'out')

    def test_infeasible_next_backoff_and_inflight_lateness_have_separate_evidence(self):
        row=dict(name='batch_deadline_skips_overdue_poll',passed=True,native_error=False,
            batch_stopped_after_deadline=True,late_delivery_did_not_release_queue=True,original_input_once=True,
            read_progress_after_deadline=True,original_receipt_number_preserved=True,batch_deadline_ms=5000,
            late_reply_did_not_restore_control=True,pending_zero_shortcuts=0,
            observed_elapsed_ms=5800,automatic_receipt_calls=4,completed_receipt_calls=4,
            no_overdue_poll_started=True,overdue_poll_calls=0,four_checks_completed_before_deadline=True,
            last_receipt_finished_ms=4720,read_used_remaining_budget=True)
        for change in ({},dict(automatic_receipt_calls=5),dict(last_receipt_finished_ms=5000),dict(overdue_poll_calls=1),dict(read_used_remaining_budget=False)):
            with tempfile.TemporaryDirectory() as directory:
                docs=Path(directory);data=report();data['checks'][5]=dict(row,**change)
                (docs/'slow-input-controls.json').write_text(json.dumps(data))
                if not change:capture_slow_controls(docs,docs/'out')
                else:
                    with self.assertRaises(RuntimeError):capture_slow_controls(docs,docs/'out')

    def test_private_or_wrong_fields_cannot_be_exported(self):
        for change in (dict(secret='private'),dict(real_network=True),dict(system_keyboard=True),dict(schema=True),dict(checks=[]),dict(checks=[dict(name=[]),{}])):
            with tempfile.TemporaryDirectory() as directory:
                docs=Path(directory);out=docs/'out'
                (docs/'slow-input-controls.json').write_text(json.dumps(dict(report(),**change)))
                with self.assertRaises(RuntimeError):capture_slow_controls(docs,out)
                self.assertFalse(out.exists())


if __name__=='__main__':unittest.main()
