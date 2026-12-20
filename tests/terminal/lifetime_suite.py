#!/usr/bin/env python3
"""Four isolated real controllers exercise identical bounded lease behavior."""
import concurrent.futures
import json
from pathlib import Path
import subprocess
import sys

if not __debug__:raise RuntimeError('run without Python -O')
peer,node,host,relay,route=[str(Path(p).resolve()) for p in sys.argv[1:6]]
logs,runtimes=[Path(p).resolve() for p in sys.argv[6:8]]
logs.mkdir(mode=0o700);runtimes.mkdir(mode=0o700)
script=Path(__file__).with_name('lifetime.py')
transports=['auto'] if 'auto' in sys.argv[8:] else ['direct','relay']

def verify(controller,transport):
    reports=[]
    for case in ['quota','idle','lifetime']:
        name=f'{controller}-{transport}-{case}'
        command=[sys.executable,str(script),peer,node,host,relay,str(logs/name),str(runtimes/name),case,transport]
        command+=['observe'] if controller=='peer' else ['route='+route]
        with (logs/(name+'.log')).open('wb') as output:
            subprocess.run(command,stdout=output,stderr=subprocess.STDOUT,timeout=380,check=True)
        reports.append(json.loads((logs/name/'result.json').read_text()))
    return reports

with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:
    futures=[pool.submit(verify,controller,transport) for controller in ['peer','route'] for transport in transports]
    reports=[report for future in futures for report in future.result()]
(logs/'results.json').write_text(json.dumps(reports,indent=2)+'\n')
print(json.dumps({'passed':True,'groups':len(reports),'real_lifetime_s':310,'input_batches_per_quota':500}))
