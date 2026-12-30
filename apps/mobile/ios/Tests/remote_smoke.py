"""Provision the disposable simulator identity and verify real remote operations."""
import json
import os
import stat
from pathlib import Path
import shutil
import subprocess
import sys
import time

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parents[4] / "tests/mobile"))
from transport import devices
from journal_capture import CaptureError, capture as capture_journal, failed as journal_capture_failed
from interrupted_input_summary import capture_interruption_controls

BUNDLE = "dev.khor.rebuild.terminal"


def simulator(*args):
    return subprocess.check_output(["xcrun", "simctl", *args], text=True, timeout=30).strip()


def require_batch_proof(row):
    if not row['passed']:return
    common={'batch_stopped_after_deadline','late_delivery_did_not_release_queue',
            'original_input_once','read_progress_after_deadline','original_receipt_number_preserved','no_overdue_poll_started','late_reply_did_not_restore_control'}
    if row['name'] in ('batch_deadline_blocks_late_return','batch_deadline_skips_overdue_poll'):
        if (row.get('native_error') or any(row.get(k) is not True for k in common)
            or row.get('pending_zero_shortcuts')!=0 or row.get('overdue_poll_calls')!=0 or row.get('batch_deadline_ms')!=5000 or not 5800<=row.get('observed_elapsed_ms',-1)<=15000):
            raise RuntimeError('missing batch proof')
        completed=row.get('completed_receipt_calls',-1);started=row.get('automatic_receipt_calls',-1)
        if not 1<=completed<=started<=5:raise RuntimeError('missing batch completion')
        if row['name']=='batch_deadline_blocks_late_return':
            if (row.get('late_original_reply_completed') is not True
                or not 0<=row.get('late_receipt_started_ms',-1)<5000
                or not 5000<row.get('late_receipt_finished_ms',-1)<=row['observed_elapsed_ms']
                or row.get('explicit_receipt_calls')!=1
                or any(row.get(k) is not True for k in ('expired_reconnect_exposes_original_check','explicit_original_check_confirmed','no_replay_after_explicit_check'))):
                raise RuntimeError('late original reply unobserved')
        elif (row.get('no_overdue_poll_started') is not True or row.get('overdue_poll_calls')!=0
            or row.get('four_checks_completed_before_deadline') is not True
            or completed!=4 or started!=4 or not 0<row.get('last_receipt_finished_ms',-1)<5000
            or row.get('read_used_remaining_budget') is not True):
            raise RuntimeError('overdue polling unproven')
    elif row['name']=='batch_receipt_preserves_authority_scope':
        if row.get('explicit_refusal_retired') is not True or row.get('changed_binding_preserved') is not True:
            raise RuntimeError('batch authority proof missing')
    elif row['name']=='unknown_discard_requires_correction':
        keys=('held_text_before_suffix','held_return_before_suffix','held_no_discard_prefix','coalesced_text_preserved','original_batch_preserved','next_edit_accepted_without_replay','discarded_text_latched','discarded_return_latched','no_discard_restores_input',
              'following_return_blocked','notice_until_acknowledged','acknowledgement_sent_no_bytes',
              'accepted_prefix_preserved','original_binding_preserved','original_input_once',
              'explicit_original_check_confirmed','no_replay_after_explicit_check')
        if row.get('native_error') or any(row.get(key) is not True for key in keys):
            raise RuntimeError('unknown discard proof missing')
    elif row['name']=='batch_receipt_foreground_rechecks_original':
        if any(row.get(k) is not True for k in ('background_reply_did_not_enable','foreground_rechecked_original','queued_return_not_replayed')):
            raise RuntimeError('batch foreground proof missing')


def capture_slow_controls(docs, evidence):
    path=docs/'slow-input-controls.json'
    fd=os.open(path,os.O_RDONLY|os.O_NOFOLLOW)
    with os.fdopen(fd,'rb') as source:
        if not stat.S_ISREG(os.fstat(source.fileno()).st_mode):raise RuntimeError('invalid slow-input report')
        raw=source.read(16385)
    if len(raw)>16384:raise RuntimeError('slow-input report bound')
    value=json.loads(raw)
    expected={'schema','controlled_backend','real_network','system_keyboard','product_session_and_pump','checks'}
    if (not isinstance(value,dict) or set(value)!=expected or type(value['schema']) is not int or value['schema']!=1
        or value['controlled_backend'] is not True or value['real_network'] is not False
        or value['system_keyboard'] is not False or value['product_session_and_pump'] is not True):
        raise RuntimeError('invalid slow-input report')
    rows=value['checks']; names={'blocked_confirmation_noop_boundaries','full_queue_preserves_accepted_prefix','overload_blocks_following_return','oversized_edit_blocks_following_return','batch_deadline_blocks_late_return','batch_deadline_skips_overdue_poll','batch_receipt_preserves_authority_scope','batch_receipt_foreground_rechecks_original','unknown_discard_requires_correction'}
    fields={'name','passed','native_error','payload_order_preserved','queued_text_coalesced','read_before_next_batch','fast_write_budget_preserved',
            'accepted_prefix_preserved','original_binding_preserved','rejected_edit_visible','terminal_view_preserved','next_edit_accepted_without_replay','following_return_blocked','notice_until_acknowledged','acknowledgement_sent_no_bytes','correction_epoch_scoped','remote_status_preserved','dismissal_did_not_acknowledge','bracketed_paste_preserved','oversized_edit_latched','batch_stopped_after_deadline','late_delivery_did_not_release_queue','original_input_once','read_progress_after_deadline','explicit_refusal_retired','changed_binding_preserved','late_original_reply_completed','original_receipt_number_preserved','no_overdue_poll_started','four_checks_completed_before_deadline','late_reply_did_not_restore_control'}
    metrics={'batch_deadline_ms':5000,'observed_elapsed_ms':15000,'automatic_receipt_calls':5,'completed_receipt_calls':5,'overdue_poll_calls':5,'late_receipt_started_ms':5000,'late_receipt_finished_ms':15000,'last_receipt_finished_ms':15000,'pending_zero_shortcuts':5,'explicit_receipt_calls':5}
    fields |= {'held_text_before_suffix','held_return_before_suffix','held_no_discard_prefix','coalesced_text_preserved','original_batch_preserved','discarded_text_latched','discarded_return_latched','no_discard_restores_input'}
    fields |= set(metrics)
    fields |= {'background_reply_did_not_enable','foreground_rechecked_original','queued_return_not_replayed'}
    fields |= {'expired_reconnect_exposes_original_check','explicit_original_check_confirmed','no_replay_after_explicit_check','read_used_remaining_budget'}
    if (not isinstance(rows,list) or len(rows)!=9 or {row.get('name') for row in rows if isinstance(row,dict) and isinstance(row.get('name'),str)}!=names
        or any(not isinstance(row,dict) or not {'name','passed','native_error'}<=set(row)<=fields
               or any((type(item) is not int or not 0<=item<=metrics[key] or (key=='batch_deadline_ms' and item!=5000)) if key in metrics else type(item) is not bool for key,item in row.items() if key!='name') for row in rows)):
        raise RuntimeError('invalid slow-input report')
    for row in rows:require_batch_proof(row)
    evidence.mkdir(parents=True,exist_ok=True)
    # Never overwrite an earlier real RED or unrelated evidence.
    descriptor=os.open(evidence/'slow-input-controls.json',os.O_WRONLY|os.O_CREAT|os.O_EXCL|os.O_NOFOLLOW,0o600)
    with os.fdopen(descriptor,'w') as output:json.dump(value,output);output.write('\n')


def main(sim, binary, evidence, device_qa=False):
    data = Path(simulator("get_app_container", sim, BUNDLE, "data"))
    support = data / "Library/Application Support"
    support.mkdir(parents=True, exist_ok=True)
    docs = data / "Documents"
    docs.mkdir(exist_ok=True)
    parent = Path.home() / "Khor/mobile-test"
    parent.mkdir(mode=0o700, parents=True, exist_ok=True)
    with devices(binary.resolve(), parent, support / "device") as (launch, lab, session, permit, _):
        permit()
        # The device creates its own key inside this disposable application
        # container. The profile contains no credential and grants no access.
        profile = support / "mobile-selection.json"
        with profile.open("x") as config:
            json.dump(launch["selection"], config)
        simulator("launch", sim, BUNDLE)
        captured=False
        journal_attempted=False
        interruption_captured=False
        try:
            deadline = time.monotonic() + 50
            revoked = False
            while time.monotonic() < deadline:
                if (docs / "revoke").exists() and not revoked:
                    permit(False)
                    revoked = True
                if (docs / "remote-result").exists():
                    status = (docs / "remote-result").read_text()
                    if (docs/'slow-input-controls.json').exists():
                        capture_slow_controls(docs,evidence);captured=True
                    elif status=='PASS':raise RuntimeError('missing slow-input controls')
                    if (docs/'interrupted-input-controls.json').exists():
                        capture_interruption_controls(docs,evidence);interruption_captured=True
                    elif status=='PASS':raise RuntimeError('missing interrupted-input controls')
                    if status != "PASS":
                        raise RuntimeError(status)
                    break
                time.sleep(0.05)
            else:
                raise RuntimeError("no simulator result")
            assert revoked
            assert (lab.root / "side-effect").read_bytes() == b"X"
            history = lab.call({"History": {"session": session["id"]}})
            assert history["session"]["shell_pid"] == session["shell_pid"]
            evidence.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(docs / "remote.png", evidence / "remote.png")
            if device_qa:
                journal_attempted=True
                try:capture_journal(support,evidence)
                except CaptureError as error:
                    journal_capture_failed(evidence,error,native_outcome='passed')
                    raise
            print(json.dumps(dict(simulator=True, transport="authenticated loopback QUIC",
                                  file_bytes=20480, lifecycle_callback=True,
                                  path_callback=True, same_pid=True, input_side_effects=1,
                                  revoked="cleared", snapshot=str(evidence / "remote.png"))))
        finally:
            try:
                try:
                    if not captured and (docs/'slow-input-controls.json').exists():capture_slow_controls(docs,evidence)
                finally:
                    if not interruption_captured and (docs/'interrupted-input-controls.json').exists():
                        capture_interruption_controls(docs,evidence)
            finally:
                try:
                    if device_qa and not journal_attempted:
                        primary_failure=sys.exc_info()[0] is not None
                        try:capture_journal(support,evidence)
                        except CaptureError as error:
                            if not primary_failure:raise
                            journal_capture_failed(evidence,error)
                finally:
                    subprocess.run(["xcrun", "simctl", "terminate", sim, BUNDLE], timeout=15, check=False)


if __name__ == "__main__":
    import argparse
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('sim');parser.add_argument('binary',type=Path);parser.add_argument('evidence',type=Path)
    parser.add_argument('--device-qa',action='store_true',help='require the owned synthetic Simulator journal')
    args=parser.parse_args()
    try:main(args.sim,args.binary,args.evidence,device_qa=args.device_qa)
    except CaptureError as error:
        print(json.dumps(dict(device_qa_capture='failed',category=error.category)),file=sys.stderr)
        raise SystemExit(1)
