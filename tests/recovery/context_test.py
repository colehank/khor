#!/usr/bin/env python3
"""Failure summaries retain fixed evidence and discard sensitive/untrusted text."""
import json
import os
from pathlib import Path
import sys
from suite import failure_context
if not __debug__:raise RuntimeError('run without -O')
os.umask(0o077)
root=Path(sys.argv[1]);root.mkdir(mode=0o700)
assert failure_context(root)=={'record_available':False}
value={'phase':'backup_wait_report','error':'TimeoutError','control_pongs':2,'dropped_relay_data_frames':3,'udp_drops':[4,0,5],
       'native_report_observed':True,'private_identity':'DO_NOT_PUBLISH','stderr':'DO_NOT_PUBLISH',
       'known_paths':[{'kind':'ip','selected':True,'rx_datagrams':6,'id':'DO_NOT_PUBLISH','address':'DO_NOT_PUBLISH'},
                      {'kind':{},'selected':True,'rx_datagrams':7}]}
(root/'failure.json').write_text(json.dumps(value))
summary=failure_context(root)
assert summary['phase']=='backup_wait_report' and summary['udp_drops']==[4,0,5]
assert summary['paths']==[{'kind':'ip','selected':True,'rx_datagrams':6}]
assert 'DO_NOT_PUBLISH' not in json.dumps(summary)
for phase in ['attach_reply','attached','input_reply','effect_wait','input_delivered']:
    value['phase']=phase
    (root/'failure.json').write_text(json.dumps(value))
    assert failure_context(root)['phase']==phase
value['udp_drops']=[1,2,3,4]
(root/'failure.json').write_text(json.dumps(value))
assert 'udp_drops' not in failure_context(root)
value.update(phase='DO_NOT_PUBLISH',error='DO_NOT_PUBLISH',control_pongs=True,udp_drops=['DO_NOT_PUBLISH'])
(root/'failure.json').write_text(json.dumps(value))
summary=failure_context(root)
assert all(key not in summary for key in ['phase','error','control_pongs','udp_drops'])
assert 'DO_NOT_PUBLISH' not in json.dumps(summary)
print(json.dumps({'failure_context':True,'private_and_untrusted_fields_removed':True,'original_checks_unchanged':True}))
