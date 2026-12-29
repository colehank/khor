#!/usr/bin/env python3
"""Known-owned subset footprint and interval CPU; always incomplete application group."""
import argparse
import json
import hashlib
import os
from pathlib import Path
import subprocess
import sys
from owned_evidence import parse_sample

KEYS = ('physical_bytes','resident_bytes','user_ticks','system_ticks','start_abstime','monotonic_ns','timebase_numer','timebase_denom')


def validate(value):
    if not isinstance(value,dict): raise ValueError('invalid_sample')
    if value.get('status') != 'sampled' or any(type(value.get(k)) is not int or value[k] < 0 for k in KEYS):
        raise ValueError('invalid_sample')
    if not value['timebase_numer'] or not value['timebase_denom']: raise ValueError('invalid_timebase')
    if value['start_abstime'] == 0: raise ValueError('invalid_identity')
    return {k:value[k] for k in KEYS}


def interval(before, after):
    if before['start_abstime'] != after['start_abstime']: raise ValueError('identity_changed')
    elapsed=after['monotonic_ns']-before['monotonic_ns']
    cpu=(after['user_ticks']+after['system_ticks'])-(before['user_ticks']+before['system_ticks'])
    if elapsed <= 0 or any(after[k] < before[k] for k in ('user_ticks','system_ticks')): raise ValueError('counter_regression')
    if (before['timebase_numer'],before['timebase_denom']) != (after['timebase_numer'],after['timebase_denom']): raise ValueError('timebase_changed')
    cpu_ns=cpu*after['timebase_numer']//after['timebase_denom']
    return dict(interval_ns=elapsed,cpu_ticks=cpu,cpu_ns=cpu_ns,cpu_percent_one_core=100*cpu_ns/elapsed)


def spec(value):
    pid, marker=value.split(':',1)
    if not pid.isdecimal() or int(pid)<=1 or not marker.startswith('/') or len(marker)<12:
        raise ValueError('invalid_owned_spec')
    return int(pid),marker


def context_digest(pid, marker):
    # Context consistency only, not authentication of a caller-provided manifest.
    return hashlib.sha256(json.dumps(['browser-owned-cost-v2',pid,marker],separators=(',',':')).encode()).hexdigest()


def baseline(value, specs):
    if (not isinstance(value,dict) or type(value.get('schema')) is not int
            or value['schema']!=2 or value.get('mode')!='sample'
            or value.get('subset_valid') is not True or value.get('complete') is not False
            or value.get('closed_subset_verified') is not None):
        raise ValueError('invalid_baseline')
    rows=value.get('owned')
    if not isinstance(rows,list) or not rows: raise ValueError('invalid_baseline')
    expected={pid:context_digest(pid,marker) for pid,marker in specs}
    found={}
    for item in rows:
        if not isinstance(item,dict): raise ValueError('invalid_baseline')
        pid=item.get('pid')
        if type(pid) is not int or pid<=1 or pid in found or pid not in expected:
            raise ValueError('invalid_baseline_pid')
        if item.get('context_sha256')!=expected[pid] or 'error' in item or 'absent' in item:
            raise ValueError('invalid_baseline_context')
        data=item.get('sample')
        if not isinstance(data,dict) or set(data)!=set(KEYS): raise ValueError('invalid_baseline_sample')
        validate(dict(status='sampled',**data))
        found[pid]=item
    if set(found)!=set(expected): raise ValueError('invalid_baseline_pid_set')
    return found


def sample(pid, marker, sampler):
    def identity():
        result=subprocess.run(['ps','-ww','-p',str(pid),'-o','rss=,pcpu=,lstart=,pid=,ppid=,command='],capture_output=True,text=True,timeout=3)
        if result.returncode: raise ValueError('identity_unavailable')
        parsed=parse_sample(result.stdout,marker)
        if parsed['pid']!=pid: raise ValueError('identity_changed')
        return parsed['fingerprint']
    before=identity()
    result=subprocess.run([str(sampler),str(pid)],capture_output=True,text=True,timeout=3)
    if result.returncode: raise ValueError('sampler_unavailable')
    data=validate(json.loads(result.stdout))
    if identity()!=before: raise ValueError('identity_changed')
    return data


def gone(pid):
    try: os.kill(pid,0)
    except ProcessLookupError: return True
    except PermissionError: return None
    return False


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--owned',action='append',required=True,help='PID:absolute-exclusive-run-marker')
    parser.add_argument('--sampler',type=Path)
    parser.add_argument('--previous',type=Path)
    parser.add_argument('--closed',action='store_true')
    parser.add_argument('--output',type=Path,required=True)
    args=parser.parse_args()
    specs=[spec(v) for v in args.owned]
    if len({p for p,_ in specs})!=len(specs): parser.error('duplicate PID')
    if args.closed and not args.previous: parser.error('--closed requires a previously sampled owned PID set')
    if not args.closed and not args.sampler: parser.error('--sampler required')
    previous=None
    if args.previous is not None:
        try: previous=baseline(json.loads(args.previous.read_text()),specs)
        except (ValueError, OSError, TypeError, KeyError): parser.error('previous is not a valid same-context sampled baseline')
    os.umask(0o077)
    rows=[]; valid=True
    for pid,marker in specs:
        row={'pid':pid,'context_sha256':context_digest(pid,marker)}
        try:
            if args.closed:
                row['absent']=gone(pid)
                valid &= row['absent'] is True
            else:
                row['sample']=sample(pid,marker,args.sampler.resolve())
                if previous is not None:
                    old=previous[pid]
                    row['interval']=interval(old['sample'],row['sample'])
        except (ValueError, KeyError, OSError, subprocess.SubprocessError):
            row['error']='unconfirmed_sample_or_identity'; valid=False
        rows.append(row)
    report=dict(schema=2,mode='closed' if args.closed else 'sample',owned=rows,subset_valid=valid,complete=False,
                excluded='WebKit/XPC and any unlisted auxiliary service: no reliable ownership proof supplied',
                footprint_sum_bytes=sum(r['sample']['physical_bytes'] for r in rows if 'sample' in r) if valid and not args.closed else None,
                closed_subset_verified=valid if args.closed else None)
    # A sum of process ledgers is not unique group RAM. Never claim XPC reclaimed.
    with args.output.open('x') as output: json.dump(report,output,indent=2)
    return 0 if valid else 1


if __name__=='__main__': raise SystemExit(main())
