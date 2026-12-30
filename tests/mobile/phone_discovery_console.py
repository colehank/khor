#!/usr/bin/env python3
"""Operator-only checkpoint/locator console. No device, clipboard, RPC or process access."""
import argparse
import json
import os
from pathlib import Path
import select
import stat
import sys
import time
from device_handoff import FixtureCleanup
from taskref_handoff import task_reference

MARKERS={'operator-paired','operator-task-ready','operator_start_once_then_offline','operator_recovery_available'}
NAMES={'operator-paired','mobile-task.json','operator-task-ready','operator-offline',
       'phone-recovered-locator.txt','operator-recovered','operator-console.json'}


def marker_state(raw):
    if len(raw)>65536:raise RuntimeError('provider observation bound')
    markers=set();failed=False
    for line in raw.splitlines():
        try:text=line.decode('utf-8')
        except UnicodeError:continue
        if text in MARKERS:markers.add(text)
        try:value=json.loads(text)
        except ValueError:continue
        if isinstance(value,dict) and value.get('event')=='failed':failed=True
    return markers,failed


def read_log(path):
    fd=os.open(path,os.O_RDONLY|os.O_NOFOLLOW)
    with os.fdopen(fd,'rb') as source:
        info=os.fstat(source.fileno())
        if not stat.S_ISREG(info.st_mode) or info.st_uid!=os.getuid() or info.st_mode&0o077:
            raise RuntimeError('provider log must be private')
        return marker_state(source.read(65537))


class PrivateProvider:
    def __init__(self,path):
        self.path=path;self.identity=FixtureCleanup._directory(path)
        self.fd=os.open(path,os.O_RDONLY|os.O_DIRECTORY|os.O_NOFOLLOW)
        info=os.fstat(self.fd)
        if (info.st_dev,info.st_ino)!=self.identity:
            os.close(self.fd);raise RuntimeError('provider directory changed')
    def close(self):os.close(self.fd)
    def write(self,name,contents=''):
        if name not in NAMES:raise RuntimeError('not an operator locator or checkpoint')
        if FixtureCleanup._directory(self.path)!=self.identity:raise RuntimeError('provider directory changed')
        descriptor=os.open(name,os.O_WRONLY|os.O_CREAT|os.O_EXCL|os.O_NOFOLLOW,0o600,dir_fd=self.fd)
        with os.fdopen(descriptor,'w') as output:output.write(contents)


def locator(text,node,*,with_run=False,expected_task=None):
    lines=text.strip().splitlines()
    if len(lines)!=(2 if with_run else 1):raise RuntimeError('only an original locator is accepted')
    task=json.loads(lines[0])
    if not isinstance(task,dict):raise RuntimeError('invalid Task locator')
    task_reference(task,node,task.get('store'))
    if expected_task is not None and task!=expected_task:raise RuntimeError('recovery substituted the original Task')
    if with_run and not FixtureCleanup._valid_id(lines[1]):raise RuntimeError('invalid original Run locator')
    return json.dumps(task,separators=(',',':'))+('\n'+lines[1] if with_run else '')+'\n'


def wait_marker(path,name,deadline):
    while time.monotonic()<deadline:
        try:markers,failed=read_log(path)
        except FileNotFoundError:markers,failed=set(),False
        if failed:raise RuntimeError('provider failed; no checkpoint written')
        if name in markers:return
        time.sleep(.05)
    raise TimeoutError('operator console ownership bound')


def line(prompt,log,deadline):
    print(prompt,flush=True)
    while time.monotonic()<deadline:
        _,failed=read_log(log)
        if failed:raise RuntimeError('provider failed; no checkpoint written')
        if select.select([sys.stdin],[],[],.1)[0]:
            value=sys.stdin.readline(4097)
            if not value or len(value)>4096:raise RuntimeError('missing or oversized operator input')
            return value.rstrip('\r\n')
    raise TimeoutError('operator console ownership bound')


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--provider-root',type=Path,required=True)
    parser.add_argument('--provider-log',type=Path,required=True)
    args=parser.parse_args()
    if not __debug__:parser.error('assertions required')
    deadline=time.monotonic()+900  # The original provider keeps its own earlier lease/deadlines.
    owner=PrivateProvider(args.provider_root)
    steps=[]
    try:
        setup=FixtureCleanup._load(args.provider_root/'phone-setup.json')
        node=setup['executor']
        wait_marker(args.provider_log,'operator-paired',deadline)
        if line('手机已取消首次预览、重预览并确认同一严格Relay执行端后，输入 paired。',args.provider_log,deadline)!='paired':
            raise RuntimeError('operator pairing attestation missing')
        owner.write('operator-paired');steps.append('paired')
        wait_marker(args.provider_log,'operator-task-ready',deadline)
        task=line('在普通手机UI创建并绑定一个任务；用复制任务引用粘贴其单行JSON（不是结果）。',args.provider_log,deadline)
        original=locator(task,node)
        original_task=json.loads(original)
        owner.write('mobile-task.json',original);owner.write('operator-task-ready');steps.append('task_locator')
        wait_marker(args.provider_log,'operator_start_once_then_offline',deadline)
        if line('只确认一次GET /detached，看到原接受后立即真实离线；完成后输入 offline。原12s不延长。',args.provider_log,deadline)!='offline':
            raise RuntimeError('operator offline attestation missing')
        owner.write('operator-offline');steps.append('offline')
        wait_marker(args.provider_log,'operator_recovery_available',deadline)
        task=line('现在恢复同一手机并查询原任务；看到原完成结果后粘贴复制引用的第一行Task JSON。',args.provider_log,deadline)
        run=line('粘贴该复制动作的第二行原Run编号。只查询，勿重新Start。',args.provider_log,deadline)
        owner.write('phone-recovered-locator.txt',locator(task+'\n'+run,node,with_run=True,expected_task=original_task))
        owner.write('operator-recovered');steps.append('recovered_locator')
        print('人工检查点已记录；仍须原provider、GPUI和cleanup全部完成。此控制台不判定通过。',flush=True)
    finally:
        try:owner.write('operator-console.json',json.dumps(dict(scope='operator_attestations_only',
            completed_steps=steps,physical_devices_verified=False,product_verdict_written=False))+'\n')
        finally:owner.close()


if __name__=='__main__':
    try:main()
    except Exception as error:
        print(json.dumps(dict(operator_console_failure=type(error).__name__)),file=sys.stderr)
        raise SystemExit(1)
