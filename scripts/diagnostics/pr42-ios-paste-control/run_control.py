import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys

variant, simulator, bundle, output = sys.argv[1:]
report = Path(output)
report.mkdir(parents=True, exist_ok=True)
result = subprocess.run([sys.executable, '-m', 'khor_lab.terminal_keyboard_probe', '--simulator', simulator,
                         bundle, '--out', output], text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
(report / 'terminal-keyboard-controlled-run.log').write_text(result.stdout)
print(result.stdout)
samples = json.loads((report / 'terminal-keyboard-samples.json').read_text())
notes = json.loads((report / 'terminal-keyboard-native-state.json').read_text())
pauses = [n for n in notes if n['event'] == 'controlled-observation-pause']
assert pauses, 'The controlled observation pause was never exercised'
assert samples.get('tab_key_edges') is True, 'Baseline did not reach the paste stage'
if variant == 'before':
    assert result.returncode != 0, 'The original waiter unexpectedly accepted a 25s observation gap'
    assert 'WKWebView did not answer an observation' in result.stdout, 'Wrong baseline failure'
    assert len(samples['tap_requests']) == 12, 'Baseline failed outside the first paste read'
    expected = 'original waiter fails on observation deadline before consent'
else:
    assert result.returncode == 0, 'The fixed waiter failed the unchanged native interaction checks'
    receipt = json.loads((report / 'terminal-keyboard-result.json').read_text())
    assert receipt['terminal_keyboard_verified'] is True
    assert samples['native_paste_twice'] is True
    assert len(samples['tap_requests']) == 13, 'Actual paste input was repeated or skipped'
    expected = 'fixed waiter completes all13trustednativeinputs and2UIKitpastes after25sobservationpause'
record = dict(variant=variant, expected=expected, actual_probe_exit=result.returncode,
              taps=len(samples['tap_requests']), pause_events=pauses,
              mobile_sha256=hashlib.sha256(Path('scripts/khor_lab/mobile.py').read_bytes()).hexdigest(),
              product_checkout=subprocess.check_output(['git','rev-parse','HEAD'],text=True).strip(),
              verification_checkout=subprocess.check_output(['git','-C','verification','rev-parse','HEAD'],text=True).strip())
(report / 'terminal-keyboard-control-proof.json').write_text(json.dumps(record,indent=2))
print(json.dumps({key:record[key] for key in ['variant','expected','actual_probe_exit','taps']}))
