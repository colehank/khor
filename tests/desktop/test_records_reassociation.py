"""Pure synthetic UI-report controls: no GUI, subprocess, network or owner store."""
import copy
import unittest
import json
from pathlib import Path
import tempfile
from records_reassociation import Retention, EvidenceError, reassociate, manual_refresh_retained, confirmed_cold_wait, first_association


def rows():
    def view(source, profile):
        return dict(profile='cli-records',source=source,visible=True,retired=False,
                    reloading=False,stream_confirmed=True,output_bytes=100,input_bytes=12,
                    fixture_profile0=profile==0,fixture_profile1=profile==1,
                    session='owned' if profile==0 else 'other-owned',generation='original',
                    host_pid=201 if profile==0 else 202,shell_pid=301 if profile==0 else 302)
    return dict(wide=view('old',0),narrow=view('old',0),other=view('independent',1))


def transition():
    value=rows()
    for name in ('wide','narrow'):
        value[name].update(source=None,reloading=True,stream_confirmed=False)
    return value


def completed():
    value=rows()
    for name in ('wide','narrow'):value[name]['source']='new'
    return value


class RetentionTests(unittest.TestCase):
    def test_observed_transition_then_new_confirmation_is_required(self):
        tracker=Retention(rows());tracker.observe(transition());tracker.observe(completed())
        result=tracker.result('new')
        self.assertTrue(result['passed'])
        self.assertEqual(result['transition_samples'],dict(wide=1,narrow=1))
        self.assertFalse(result['continuously_rendered_pixels_proven'])

    def test_eventual_success_without_transition_is_not_evidence(self):
        tracker=Retention(rows());tracker.observe(completed())
        with self.assertRaisesRegex(EvidenceError,'transition_not_observed'):tracker.result('new')

    def test_commit_metadata_does_not_silently_replace_the_original_transition_gate(self):
        tracker=Retention(rows());value=completed()
        for name in ('wide','narrow'):
            value[name]['replacement_commit']=dict(old_body_visible=True,new_confirmed=True)
        tracker.observe(value)
        with self.assertRaisesRegex(EvidenceError,'transition_not_observed'):tracker.result('new')

    def test_one_window_transition_does_not_cover_the_other(self):
        tracker=Retention(rows());value=transition();value['narrow']=rows()['narrow']
        tracker.observe(value);tracker.observe(completed())
        with self.assertRaisesRegex(EvidenceError,'transition_not_observed'):tracker.result('new')

    def test_status_only_or_changed_body_cannot_pass(self):
        for change in [dict(visible=False),dict(retired=True),dict(output_bytes=0),
                       dict(output_bytes=99),dict(fixture_profile0=False),dict(input_bytes=0),
                       dict(session='different'),dict(generation='different'),dict(shell_pid=999)]:
            tracker=Retention(rows());value=transition();value['wide'].update(change)
            with self.subTest(change=change),self.assertRaises(EvidenceError):tracker.observe(value)

    def test_other_authorized_window_must_remain_unchanged(self):
        for change in [dict(source='new'),dict(reloading=True),dict(fixture_profile1=False),dict(stream_confirmed=False)]:
            tracker=Retention(rows());value=transition();value['other'].update(change)
            with self.subTest(change=change),self.assertRaises(EvidenceError):tracker.observe(value)

    def test_old_binding_or_unconfirmed_replacement_cannot_pass(self):
        tracker=Retention(rows());tracker.observe(transition())
        self.assertFalse(tracker.complete('new'))
        with self.assertRaises(EvidenceError):tracker.result('new')
        with self.assertRaises(EvidenceError):tracker.result('old')
        value=completed();value['wide']['stream_confirmed']=False;tracker.observe(value)
        self.assertFalse(tracker.complete('new'))

    def test_old_binary_without_qa_marker_capability_is_not_accepted(self):
        value=rows();value['wide'].pop('reloading')
        with self.assertRaises(EvidenceError):Retention(value)
        value=rows();value['wide'].pop('fixture_profile0')
        with self.assertRaises(EvidenceError):Retention(value)

    def test_baseline_is_not_modified_by_later_observations(self):
        initial=rows();saved=copy.deepcopy(initial);tracker=Retention(initial)
        tracker.observe(transition());tracker.observe(completed())
        self.assertEqual(initial,saved)


class OwnerOperationTests(unittest.TestCase):
    def test_refused_owner_configuration_is_one_request_not_a_replay(self):
        calls=[]
        def call(endpoint, operation):
            calls.append(operation)
            return dict(ok=False)
        with tempfile.TemporaryDirectory() as directory:
            output=Path(directory)/'evidence.json'
            with self.assertRaises(EvidenceError):
                reassociate(call, {}, dict(session='owned',generation='original'),
                            dict(native_id='synthetic'), rows, output)
            self.assertEqual(len(calls),1)
            configured=calls[0]['CliObservationConfigure']
            self.assertEqual(configured['expected'],'old')
            self.assertEqual(configured['generation'],'original')
            self.assertFalse(json.loads(output.read_text())['passed'])

    def test_wrong_receipt_generation_is_not_new_authority(self):
        calls=[]
        def call(endpoint, operation):
            calls.append(operation)
            if 'CliObservationConfigure' in operation:return dict(ok=True)
            return dict(ok=True,value=dict(state='configured',binding=dict(
                id='new',generation='different',native_id='synthetic')))
        with tempfile.TemporaryDirectory() as directory:
            output=Path(directory)/'evidence.json'
            with self.assertRaisesRegex(EvidenceError,'configured_scope_changed'):
                reassociate(call, {}, dict(session='owned',generation='original'),
                            dict(native_id='synthetic'), rows, output)
            self.assertEqual([next(iter(value)) for value in calls],
                             ['CliObservationConfigure','CliObservationReceipt'])
            original=calls[0]['CliObservationConfigure']['request']
            self.assertEqual(calls[1]['CliObservationReceipt']['request'],original)
            self.assertFalse(json.loads(output.read_text())['passed'])


class ManualRefreshTests(unittest.TestCase):
    def observation(self):
        return dict(serial=7,before_visible=True,before_confirmed=True,before_retired=False,before_fixture=True,
                    before_bytes=100,after_visible=True,after_retired=False,after_fixture=True,
                    after_bytes=100,same_scroll=True,same_focus=True,reloading=True)

    def test_actual_same_handler_outcome_must_be_present(self):
        manual_refresh_retained(self.observation(),7)
        for value in [None,{},dict(self.observation(),serial=8)]:
            with self.assertRaisesRegex(EvidenceError,'handler_not_observed'):manual_refresh_retained(value,7)

    def test_real_cleared_body_is_not_hidden_by_eventual_ready(self):
        value=dict(self.observation(),after_visible=False,after_bytes=0,after_fixture=False,reloading=False)
        with self.assertRaisesRegex(EvidenceError,'cleared_original_body'):manual_refresh_retained(value,7)

    def test_preexisting_uncertainty_or_withdrawal_is_not_a_manual_refresh_red(self):
        for change in [dict(before_confirmed=False),dict(before_visible=False),dict(before_retired=True),dict(before_bytes=0)]:
            with self.subTest(change=change),self.assertRaisesRegex(EvidenceError,'requires_original_verified_body'):
                manual_refresh_retained(dict(self.observation(),**change),7)

    def test_focus_scroll_marker_and_reload_are_required(self):
        for change in [dict(same_focus=False),dict(same_scroll=False),dict(after_fixture=False),dict(reloading=False)]:
            with self.subTest(change=change),self.assertRaises(EvidenceError):
                manual_refresh_retained(dict(self.observation(),**change),7)


class ColdFirstAssociationTests(unittest.TestCase):
    def cold(self):
        return dict(pid=123,active_session=dict(profile='cli-records',source=None,source_seen=False,
            records_active=True,blocked=False,retired=False,visible=False,output_bytes=0,
            stream_confirmed=False,reloading=False,cold_wait_confirmations=1,waiting_for_first_source=True,
            session='original-session',generation='original',host_pid=201,shell_pid=301,input_bytes=21))

    def ready(self):
        value=self.cold()
        value['active_session'].update(source='fresh',source_seen=True,visible=True,output_bytes=100,
            stream_confirmed=True,fixture_profile1=True,native_id='same-native')
        return value

    def binding(self):return dict(id='fresh',generation='original',native_id='same-native')

    def test_completed_cold_info_then_normal_first_binding_on_same_window(self):
        self.assertTrue(confirmed_cold_wait(self.cold()['active_session']))
        result=first_association(self.cold(),self.ready(),self.binding())
        self.assertTrue(result['passed']);self.assertEqual(result['configuration_requests'],1)

    def test_early_snapshot_without_actual_info_result_does_not_pass(self):
        for counter in [0,None,True,-1]:
            value=self.cold();value['active_session']['cold_wait_confirmations']=counter
            self.assertFalse(confirmed_cold_wait(value['active_session']))
            with self.assertRaises(EvidenceError):first_association(value,self.ready(),self.binding())

    def test_retired_blocked_inactive_or_known_source_is_not_cold_waiting(self):
        for change in [dict(retired=True),dict(blocked=True),dict(records_active=False),
                       dict(source_seen=True),dict(reloading=True),dict(source='old'),dict(visible=True),dict(waiting_for_first_source=False)]:
            value=self.cold()['active_session'];value.update(change)
            with self.subTest(change=change):self.assertFalse(confirmed_cold_wait(value))

    def test_new_window_session_process_or_draft_cannot_stand_in_for_first_configuration(self):
        for change in [dict(session='different'),dict(generation='different'),dict(host_pid=999),
                       dict(shell_pid=999),dict(input_bytes=0),dict(source='different'),dict(fixture_profile1=False)]:
            value=self.ready();value['active_session'].update(change)
            with self.subTest(change=change),self.assertRaises(EvidenceError):
                first_association(self.cold(),value,self.binding())
        value=self.ready();value['pid']=999
        with self.assertRaises(EvidenceError):first_association(self.cold(),value,self.binding())

    def test_unconfirmed_config_or_missing_marker_cannot_pass(self):
        for change in [dict(stream_confirmed=False),dict(visible=False),dict(retired=True),
                       dict(blocked=True),dict(source_seen=False),dict(output_bytes=0)]:
            value=self.ready();value['active_session'].update(change)
            with self.subTest(change=change),self.assertRaises(EvidenceError):
                first_association(self.cold(),value,self.binding())


if __name__=='__main__':unittest.main()
