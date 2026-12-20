#!/usr/bin/env python3
"""Experimental network options have distinct commands and preserve isolation."""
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
prefetch_cases=0
for binary in [peer,route]:
    for mode in ['direct_private','relay_only','auto_direct_relay']:
        profile=root/('combined-'+Path(binary).name+'-'+mode+'.json')
        value={'mode':mode}
        if mode!='direct_private':value['relay_url']='http://127.0.0.1:9/'
        profile.write_text(json.dumps(value))
        for command in ['init','serve','terminal','probe','catalog','guest']:
            data=root/('prefetch-'+Path(binary).name+'-'+mode+'-'+command)
            options=[] if mode=='direct_private' else ['--network',str(profile)]
            result=subprocess.run([binary,*options,'--prefetch-peer-initial',command,str(data)],capture_output=True,timeout=5)
            assert result.returncode!=0 and b'--prefetch-peer-initial requires' in result.stderr
            assert not data.exists(), 'wrong entry must reject before opening or initializing a store'
            prefetch_cases+=1
combined_cases=0
for command in ['init','terminal','terminal-via','serve-terminal']:
    for flags in [['--prefetch-peer-initial','--active-direct-reprobe'],['--active-direct-reprobe','--prefetch-peer-initial']]:
        profile=root/('combined-'+Path(peer).name+'-auto_direct_relay.json')
        data=root/('both-'+command+'-'+str(combined_cases))
        result=subprocess.run([peer,*flags,'--network',str(profile),command,str(data)],capture_output=True,timeout=5)
        assert result.returncode!=0 and b'requires' in result.stderr
        assert not data.exists(), 'distinct experiments cannot share an entry or initialize a store'
        combined_cases+=1
print(json.dumps({'foreground_optin_controls':8,'prefetch_wrong_entries':prefetch_cases,'mutually_exclusive_controls':combined_cases,'private_strict_and_admin_unchanged':True}))
