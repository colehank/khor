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

BUNDLE = "dev.khor.rebuild.terminal"


def simulator(*args):
    return subprocess.check_output(["xcrun", "simctl", *args], text=True, timeout=30).strip()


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
    rows=value['checks']; names={'blocked_confirmation_noop_boundaries','full_queue_preserves_accepted_prefix','overload_blocks_following_return','oversized_edit_blocks_following_return'}
    fields={'name','passed','native_error','payload_order_preserved','queued_text_coalesced','read_before_next_batch','fast_write_budget_preserved',
            'accepted_prefix_preserved','original_binding_preserved','rejected_edit_visible','terminal_view_preserved','next_edit_accepted_without_replay','following_return_blocked','notice_until_acknowledged','acknowledgement_sent_no_bytes','correction_epoch_scoped','remote_status_preserved','dismissal_did_not_acknowledge','bracketed_paste_preserved','oversized_edit_latched'}
    if (not isinstance(rows,list) or len(rows)!=4 or {row.get('name') for row in rows if isinstance(row,dict) and isinstance(row.get('name'),str)}!=names
        or any(not isinstance(row,dict) or not {'name','passed','native_error'}<=set(row)<=fields
               or any(type(item) is not bool for key,item in row.items() if key!='name') for row in rows)):
        raise RuntimeError('invalid slow-input report')
    evidence.mkdir(parents=True,exist_ok=True)
    # Never overwrite an earlier real RED or unrelated evidence.
    descriptor=os.open(evidence/'slow-input-controls.json',os.O_WRONLY|os.O_CREAT|os.O_EXCL|os.O_NOFOLLOW,0o600)
    with os.fdopen(descriptor,'w') as output:json.dump(value,output);output.write('\n')


def main(sim, binary, evidence):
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
            print(json.dumps(dict(simulator=True, transport="authenticated loopback QUIC",
                                  file_bytes=20480, lifecycle_callback=True,
                                  path_callback=True, same_pid=True, input_side_effects=1,
                                  revoked="cleared", snapshot=str(evidence / "remote.png"))))
        finally:
            try:
                if not captured and (docs/'slow-input-controls.json').exists():capture_slow_controls(docs,evidence)
            finally:
                subprocess.run(["xcrun", "simctl", "terminate", sim, BUNDLE], timeout=15, check=False)


if __name__ == "__main__":
    main(sys.argv[1], Path(sys.argv[2]), Path(sys.argv[3]))
