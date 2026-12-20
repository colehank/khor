#!/usr/bin/env python3
"""The one-candidate opt-in cannot change strict/fixed/admin commands."""
import json
import os
from pathlib import Path
import subprocess
import sys
if not __debug__:raise RuntimeError('run without -O')
peer=str(Path(sys.argv[1]).resolve());root=Path(sys.argv[2]).resolve();root.mkdir(mode=0o700);os.umask(0o077)
checked=0
for mode in ['direct_private','relay_only','auto_direct_relay']:
    profile=root/(mode+'.json');profile.write_text(json.dumps(dict(mode=mode,relay_url='http://127.0.0.1:9/')))
    for command in ['init','serve','terminal-via','probe','catalog','guest','terminal']:
        if mode=='auto_direct_relay' and command=='terminal':continue
        data=root/('data-'+mode+'-'+command)
        options=[] if mode=='direct_private' else ['--network',str(profile)]
        p=subprocess.run([peer,*options,'--peer-relay-fallback',str(root/'missing.json'),command,str(data)],capture_output=True,timeout=5)
        assert p.returncode!=0 and b'--peer-relay-fallback requires' in p.stderr
        assert not data.exists();checked+=1
profile=root/'auto_direct_relay.json'
for value in [dict(enabled=False,middle='01'*32,hint='127.0.0.1:1',grant='explicit-grant'),dict(enabled=True,middle='01'*32,hint='https://not-a-hint.invalid/',grant='explicit-grant'),dict(enabled=True,middle='01'*32,hint='127.0.0.1:1',grant='explicit-grant',target='02'*32)]:
    path=root/f'invalid-{checked}.json';path.write_text(json.dumps(value));data=root/f'no-store-{checked}'
    p=subprocess.run([peer,'--network',str(profile),'--peer-relay-fallback',str(path),'terminal',str(data)],capture_output=True,timeout=5)
    assert p.returncode!=0 and not data.exists();checked+=1
print(json.dumps({'explicit_fallback_controls':checked,'strict_private_fixed_and_disabled_unchanged':True}))
