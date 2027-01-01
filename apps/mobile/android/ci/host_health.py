"""Owned hosted-AVD process/resource evidence only. No ADB, logs or device IO."""
import argparse
import json
import os
from pathlib import Path
import stat
from hosted import require_hosted

UNKNOWN='unobserved'


def read(path):
    with path.open('rb') as source:raw=source.read(4097)
    if len(raw)>4096:raise ValueError('bounded host metric')
    return raw.decode('ascii').strip()


def process(pid,proc=Path('/proc')):
    try:
        fields=read(proc/str(pid)/'stat').rsplit(') ',1)[1].split()
        return dict(start=int(fields[19]),state=fields[0])
    except FileNotFoundError:return None


def cgroup(proc=Path('/proc'),sysfs=Path('/sys/fs/cgroup')):
    rows=read(proc/'self/cgroup').splitlines()
    entries=[row[3:] for row in rows if row.startswith('0::')]
    if len(entries)!=1:raise ValueError('cgroup v2 unavailable')
    relative=Path(entries[0])
    if not relative.is_absolute() or '..' in relative.parts:raise ValueError('cgroup scope')
    base=sysfs.joinpath(*relative.parts[1:])
    result={}
    for line in read(base/'memory.events').splitlines():
        key,value=line.split()
        if key in {'oom','oom_kill','high','max'} and value.isdecimal():result[key]=int(value)
    if not {'oom','oom_kill'}<=set(result):raise ValueError('cgroup counters missing')
    current=read(base/'memory.current');limit=read(base/'memory.max')
    if not current.isdecimal() or not (limit.isdecimal() or limit=='max'):raise ValueError('cgroup memory')
    return dict(identity=str(relative),events=result,current=int(current),limit=int(limit) if limit!='max' else 'unlimited')


def memory(proc=Path('/proc')):
    wanted={'MemTotal':'host_memory_total_kib','MemAvailable':'host_memory_available_kib',
            'SwapTotal':'host_swap_total_kib','SwapFree':'host_swap_free_kib'}
    result={}
    for line in read(proc/'meminfo').splitlines():
        parts=line.split()
        if len(parts)==3 and parts[0].rstrip(':') in wanted and parts[1].isdecimal() and parts[2]=='kB':
            result[wanted[parts[0][:-1]]]=int(parts[1])
    if len(result)!=4:raise ValueError('host memory unavailable')
    return result


def load(path):
    # The shell creates this exclusive private anchor beside its one owned AVD.
    directory=path.parent;meta=directory.lstat()
    if directory.is_symlink() or not stat.S_ISDIR(meta.st_mode) or meta.st_uid!=os.getuid() or meta.st_mode&0o077:
        raise ValueError('private health root')
    fd=os.open(path,os.O_RDONLY|os.O_NOFOLLOW|os.O_NONBLOCK)
    with os.fdopen(fd,'rb') as source:
        meta=os.fstat(source.fileno());raw=source.read(4097)
    if not stat.S_ISREG(meta.st_mode) or meta.st_uid!=os.getuid() or meta.st_nlink!=1 or meta.st_mode&0o077 or len(raw)>4096:
        raise ValueError('private health anchor')
    value=json.loads(raw)
    if (type(value)is not dict or set(value)!={'pid','start','cgroup'}
        or type(value['pid'])is not int or not 1<value['pid']<2**31
        or not (value['start'] is None or (type(value['start'])is int and 0<=value['start']<2**64))):
        raise ValueError('health identity')
    return value


def snapshot(anchor,phase,*,proc=Path('/proc'),sysfs=Path('/sys/fs/cgroup'),exit_status=UNKNOWN):
    if phase not in {'launch','first-adb-failure','before-cleanup'}:raise ValueError('health phase')
    result=dict(scope='owned-hosted-avd-health',phase=phase,owned_process=UNKNOWN,
        guest_health=UNKNOWN,app_health=UNKNOWN,adb_server_health=UNKNOWN,
        owned_exit_status=exit_status if type(exit_status)is int and 0<=exit_status<=255 else UNKNOWN,
        cgroup_scope=UNKNOWN,cgroup_counter_relation=UNKNOWN)
    try:
        current=process(anchor['pid'],proc)
        result['owned_process']=('not_present' if current is None else UNKNOWN if anchor['start'] is None else 'identity_changed' if current['start']!=anchor['start']
            else 'zombie' if current['state']=='Z' else 'same_alive')
    except (OSError,ValueError,IndexError,KeyError,TypeError):pass
    try:result.update(memory(proc))
    except (OSError,ValueError):pass
    try:
        now=cgroup(proc,sysfs);old=anchor['cgroup']
        result['cgroup_scope']='root_cgroup' if now['identity']=='/' else 'runner_self_cgroup'
        if old is not None and now['identity']==old['identity']:
            result.update(cgroup_memory_current_bytes=now['current'],cgroup_memory_limit_bytes=now['limit'])
            deltas={key:now['events'][key]-old['events'][key] for key in ('oom','oom_kill')}
            if min(deltas.values())>=0:
                result.update(cgroup_oom_delta=deltas['oom'],cgroup_oom_kill_delta=deltas['oom_kill'],cgroup_counter_relation='same_monotonic')
            else:result['cgroup_counter_relation']='counter_reset'
        else:result['cgroup_counter_relation']='changed_or_missing'
    except (OSError,ValueError,KeyError,TypeError):pass
    return result


class FailureHealth:
    def __init__(self,anchor,*,observe=snapshot,emit=print):
        self.anchor=anchor;self.observe=observe;self.emit=emit;self.seen=False
    def failure(self,_summary):
        if self.seen:return
        self.seen=True
        try:value=self.observe(self.anchor,'first-adb-failure')
        except Exception:value=dict(scope='owned-hosted-avd-health',phase='first-adb-failure',owned_process=UNKNOWN)
        self.emit(json.dumps(value),flush=True)


def from_environment():
    value=os.environ.get('KHOR_ANDROID_HEALTH_ANCHOR')
    if not value:return None
    try:return FailureHealth(load(Path(value)))
    except (OSError,ValueError,KeyError,TypeError,RecursionError):return FailureHealth(None)


def main():
    require_hosted()
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('operation',choices=('start','finish'))
    parser.add_argument('--anchor',type=Path,required=True)
    parser.add_argument('--pid',type=int)
    parser.add_argument('--exit-status',type=int)
    args=parser.parse_args()
    if args.operation=='start':
        if args.pid is None or args.pid<=1:raise ValueError('owned pid required')
        try:current=process(args.pid)
        except (OSError,ValueError,IndexError):current=None
        try:group=cgroup()
        except (OSError,ValueError):group=None
        anchor=dict(pid=args.pid,start=current['start'] if current else None,cgroup=group)
        fd=os.open(args.anchor,os.O_WRONLY|os.O_CREAT|os.O_EXCL|os.O_NOFOLLOW,0o600)
        with os.fdopen(fd,'w') as output:json.dump(anchor,output)
        print(json.dumps(snapshot(anchor,'launch')),flush=True)
    else:
        print(json.dumps(snapshot(load(args.anchor),'before-cleanup',exit_status=args.exit_status)),flush=True)


if __name__=='__main__':
    try:main()
    except Exception:
        # Never print a path, PID, cgroup name or exception text.
        print(json.dumps(dict(scope='owned-hosted-avd-health',observation=UNKNOWN)),flush=True)
        raise SystemExit(1)
