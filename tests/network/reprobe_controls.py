#!/usr/bin/env python3
"""The experimental foreground retry cannot widen private/strict/admin entries."""
import json
import os
from pathlib import Path
import subprocess
import sys
if not __debug__:raise RuntimeError('run without -O')
peer,route=[str(Path(p).resolve()) for p in sys.argv[1:3]]
root=Path(sys.argv[3]).resolve();root.mkdir(mode=0o700);os.umask(0o077)
for binary in [peer,route]:
    for mode in ['relay_only','auto_direct_relay']:
        profile=root/(Path(binary).name+'-'+mode+'.json')
        value={'mode':mode}
        if mode!='direct_private':value['relay_url']='http://127.0.0.1:9/'
        profile.write_text(json.dumps(value))
        data=root/(Path(binary).name+'-'+mode)
        command=[binary,'--active-direct-reprobe','--network',str(profile),'init',str(data)]
        result=subprocess.run(command,capture_output=True,timeout=5)
        assert result.returncode!=0 and b'--active-direct-reprobe requires' in result.stderr
        assert not data.exists(), 'flag must not initialize an admin identity'
    data=root/(Path(binary).name+'-no-profile')
    result=subprocess.run([binary,'--active-direct-reprobe','init',str(data)],capture_output=True,timeout=5)
    assert result.returncode!=0 and b'--active-direct-reprobe requires' in result.stderr
    assert not data.exists()
    data=root/(Path(binary).name+'-server')
    profile=root/(Path(binary).name+'-auto_direct_relay.json')
    result=subprocess.run([binary,'--network',str(profile),'--active-direct-reprobe','serve',str(data),'127.0.0.1:0'],capture_output=True,timeout=5)
    assert result.returncode!=0 and b'--active-direct-reprobe requires' in result.stderr
    assert not data.exists()
print(json.dumps({'foreground_optin_controls':8,'private_strict_and_admin_unchanged':True}))
