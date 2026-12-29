"""The existing ready-race entry runs all three hard business competitors and the blocked-native control."""
import json
from pathlib import Path
import subprocess
import sys
sys.path.insert(0,str(Path(__file__).resolve().parents[1]/"recovery"))
from gate_timeline import leaf_failure

CASES=('ready-race','retired-ip-dual-udp','ready-one-way-loss','retired-ip-blocked-control')


def run(fixture, binaries, root):
    rows=[]
    for case in CASES:
        directory=root/case
        argv=[sys.executable,str(fixture),*binaries,str(directory),case]
        if case=='ready-race':argv.append('--ready-matrix-child')
        with (root/(case+'.log')).open('wb') as log:
            result=subprocess.run(argv,stdout=log,stderr=subprocess.STDOUT)
        observation=directory/'business-observation.json'
        value=json.loads(observation.read_text()) if observation.exists() else {}
        passed=result.returncode==0 and value.get('passed') is True
        timeline=directory/'gate-timeline.json'
        try:timing=json.loads(timeline.read_text())
        except (OSError,ValueError):timing={}
        rows.append(dict(failure=None if passed else leaf_failure(timing),case=case,passed=passed,exit=result.returncode,
            actual_mode=value.get('actual_mode') if value.get('actual_mode') in ('auto_direct_relay','peer_relay') else None,
            original_read_dispatches=value.get('original_read_dispatches'),
            input_dispatches=value.get('input_dispatches')))
    result=dict(case='ready-race',passed=all(row['passed'] for row in rows),cases=rows)
    (root/'ready-matrix.json').write_text(json.dumps(result,indent=2)+'\n')
    print(json.dumps(result))
    return 0 if result['passed'] else 1
