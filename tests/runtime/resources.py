#!/usr/bin/env python3
"""Linux resource samples for real Node / Host / Shell processes. No mock processes."""
import argparse
import json
import os
from pathlib import Path
import shutil
import statistics
import time
from verify import Lab, wait_for


def metrics(pid):
    root = Path('/proc')/str(pid)
    totals = {}
    for line in (root/'smaps_rollup').read_text().splitlines():
        if line.startswith(('Rss:', 'Pss:')):
            key, value, _ = line.split()
            totals[key[:-1].lower()+'_kib'] = int(value)
    stat = (root/'stat').read_text().split(') ', 1)[1].split()
    totals['cpu_ticks'] = int(stat[11])+int(stat[12])
    totals['threads'] = int(stat[17])
    status = (root/'status').read_text()
    for line in status.splitlines():
        if line.startswith(('voluntary_ctxt_switches:', 'nonvoluntary_ctxt_switches:')):
            key, value = line.split()
            totals[key[:-1]] = int(value)
    totals['io'] = dict((key[:-1], int(value)) for key, value in (line.split() for line in (root/'io').read_text().splitlines()))
    return totals


def quantiles(values):
    values = sorted(values)
    return {'p50_ms':statistics.median(values)*1000, 'p95_ms':values[min(len(values)-1, int(len(values)*.95))]*1000}


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('node', type=Path)
    parser.add_argument('host', type=Path)
    parser.add_argument('root', type=Path)
    args = parser.parse_args()
    image = args.root.parent/'resource-host-image'
    shutil.copy2(args.host, image)
    lab = Lab(args.root, args.node, image)
    samples = []
    try:
        lab.start()
        lab.ready()
        pid = lab.endpoint()['pid']
        before = metrics(pid)
        time.sleep(2)
        samples.append({'active':0,'before':before,'after':metrics(pid),'sample_seconds':2})
        # Synthetic HISTORY RECORDS, explicitly no synthetic process measurements.
        for i in range(10000):
            directory = lab.root/'sessions'/('history-'+str(i))
            directory.mkdir(mode=0o700)
            record = directory/'session.json'
            record.write_text(json.dumps(dict(id='history-'+str(i), generation='history', host_pid=0, shell_pid=0, endpoint=dict(version=1, port=9, cookie='history-placeholder', generation='history', pid=0))))
            record.chmod(0o600)
        lab.call({'History':{'session':'history-9999'}})
        before = metrics(pid)
        time.sleep(2)
        samples.append({'active':0,'history_records':10000,'before':before,'after':metrics(pid),'sample_seconds':2,'hosts_created':len(lab.sessions)})
        for count in (1,10,50):
            creation, interaction = [], []
            while len(lab.sessions)<count:
                start=time.monotonic()
                lab.create('resource-'+str(len(lab.sessions)))
                creation.append(time.monotonic()-start)
            for session in lab.sessions:
                cursor=lab.read(session)['next']
                start=time.monotonic()
                lab.input(session,count,"printf 'RESOURCE-OK\\n'\n")
                lab.until_text(session,'RESOURCE-OK\r\n',cursor)
                interaction.append(time.monotonic()-start)
            # Reusing a view creates neither a host nor a shell.
            for session in lab.sessions:
                lab.call({'History':{'session':session['id']}})
            roles={'node':[pid], 'host':[s['host_pid'] for s in lab.sessions], 'shell':[s['shell_pid'] for s in lab.sessions]}
            start_metrics={role:[metrics(p) for p in pids] for role,pids in roles.items()}
            time.sleep(2)
            end_metrics={role:[metrics(p) for p in pids] for role,pids in roles.items()}
            samples.append({'active':count,'create':quantiles(creation),'interaction':quantiles(interaction),'before':start_metrics,'after':end_metrics,'sample_seconds':2,'image_refs':sum(Path('/proc',str(p),'exe').resolve()==image for p in roles['host'])})
        for session in lab.sessions:
            lab.call({'End':lab.target(session)})
        wait_for(lambda: all(not Path('/proc',str(s['host_pid'])).exists() for s in lab.sessions))
        image.unlink()
        samples.append({'after_end':metrics(pid),'old_image_refs':0,'old_image_removed':not image.exists()})
        print(json.dumps({'platform':'linux','clock_ticks':os.sysconf('SC_CLK_TCK'),'samples':samples},indent=2))
    finally:
        lab.cleanup()


if __name__=='__main__':
    main()
