#!/usr/bin/env python3
"""Native iOS one-GET creator -> offline -> existing real GPUI discovery.

Simulator owns only its newly created UDID. Phone mode never accesses a device;
operator files are locators/attestations, never acceptance results.
"""
import argparse
import base64
from contextlib import contextmanager
import http.server
import json
import os
from pathlib import Path
import platform
import plistlib
import re
import select
import signal
import stat
import subprocess
import sys
import threading
import time
from uuid import UUID, uuid4

sys.dont_write_bytecode = True
from device_handoff import Fixture, FixtureCleanup, actor_id, private_json, relay_origin
from taskref_handoff import (Simulator, BUNDLE, read_event, provider_ready, failure_report,
                             task_reference, wait_checkpoint, check_single_session)
ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / 'tests/desktop'))
import task_discovery_gui as desktop
from detached import BODY

STAGE='setup'
FAILED_STAGE=None
OWNER_ACTIONS={'info','context','inspect','run','body','progress_access','body_grant','body_access'}


def stage(name):
    global STAGE
    STAGE=name
    print(json.dumps(dict(stage=name)),file=sys.stderr,flush=True)


def owner_action(action):
    if not isinstance(action,dict) or action.get('op') not in OWNER_ACTIONS:
        raise RuntimeError('coordinator cannot create or dispatch work')
    return action


def native_json(path):
    # App-created files can be 0644 inside the exclusively owned fresh sandbox.
    # Unlike operator files they are not required to have controller's 0600 mode.
    fd=os.open(path,os.O_RDONLY|os.O_NOFOLLOW)
    with os.fdopen(fd,'rb') as source:
        info=os.fstat(source.fileno())
        if (not stat.S_ISREG(info.st_mode) or info.st_uid!=os.getuid()
                or info.st_mode & 0o022 or info.st_size>16384):
            raise RuntimeError('unsafe native fixture observation')
        return json.loads(source.read(16385))


def original_hold(started,counts,now):
    if len(started)!=1 or counts!=['/detached'] or not 0<=now-started[0]<12:
        raise RuntimeError('original controlled response budget unavailable')


def absent(path):
    if path.exists() or path.is_symlink():
        raise RuntimeError('future operator checkpoint already exists')


def report_failure(error):
    result=failure_report(error)
    if result.get('phase')!='provider_preparation':result['phase']=FAILED_STAGE or STAGE
    return result


def emit(event, **fields):
    print(json.dumps(dict(event=event, **fields)), flush=True)


def checkpoint(root, name, seconds):
    print(name, file=sys.stderr, flush=True)
    wait_checkpoint(root / name, seconds=seconds)
    # Empty files attest an operator action only. Never accept user-written
    # booleans, phases, receipts, payloads or a PASS verdict as product evidence.
    path = root / name
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW)
    with os.fdopen(fd, 'rb') as source:
        info=os.fstat(source.fileno())
        if (not stat.S_ISREG(info.st_mode) or info.st_uid!=os.getuid()
                or info.st_mode & 0o077 or source.read(1)):
            raise RuntimeError('operator checkpoint must be empty')


def working(progress, task):
    run = progress.get('latest_run')
    if (progress.get('task') != task or progress.get('revision') != 2
            or progress.get('phase') != 'running' or not isinstance(run, dict)
            or run.get('executor') != task['node'] or run.get('task_revision') != 2
            or run.get('phase') != 'working' or run.get('artifacts') != []
            or not FixtureCleanup._valid_id(run.get('id'))
            or not isinstance(run.get('operation'),str) or not run['operation'].isdigit()
            or not 0<int(run['operation'])<2**64
            or not isinstance(run.get('input_version'),str)
            or re.fullmatch('[0-9a-f]{64}',run['input_version']) is None):
        raise RuntimeError('original native working Run not confirmed')
    return run


def accepted_matches(accepted, task, session, run):
    if (not isinstance(accepted, dict) or set(accepted) != {'task','binding','attempt','run'}
            or accepted['task'] != task or accepted['run'] != run['id']
            or accepted['binding'] != dict(task=task, node=task['node'], revision=1,
                session=session['id'], generation=session['generation'])):
        raise RuntimeError('native acceptance substituted original task or Shell')
    attempt = accepted['attempt']
    if (not isinstance(attempt,dict) or set(attempt) != {'revision','request','operation'} or attempt['revision'] != 2
            or type(attempt['operation']) is not int or not 0 < attempt['operation'] < 2**64
            or str(attempt['operation']) != run['operation']
            or not FixtureCleanup._valid_id(attempt['request'])):
        raise RuntimeError('native acceptance substituted original operation')


def completed_matches(original, final, task):
    if ({k:v for k,v in final.items() if k not in ('phase','artifacts')}
            != {k:v for k,v in original.items() if k not in ('phase','artifacts')}
            or final.get('phase') != 'completed' or len(final.get('artifacts', [])) != 2):
        raise RuntimeError('original Run did not complete unchanged')
    seen=set()
    for artifact in final['artifacts']:
        ref=artifact.get('reference',{})
        if (set(ref)!={'task','artifact','version'} or not FixtureCleanup._valid_id(ref.get('artifact'))
                or ref['artifact'] in seen or not isinstance(ref.get('version'),str)
                or re.fullmatch('[0-9a-f]{64}',ref['version']) is None):
            raise RuntimeError('artifact reference invalid or duplicated')
        seen.add(ref['artifact'])
        if (ref.get('task') != task or artifact.get('run') != original['id']
                or artifact.get('task_revision') != 2
                or artifact.get('input_version') != original['input_version']):
            raise RuntimeError('original artifact scope changed')
    first = final['artifacts'][0]
    if first.get('kind') != 'http_response' or first.get('byte_len') != len(BODY):
        raise RuntimeError('original response metadata differs')
    return first['reference']


def recovered_locator(value, task, run):
    # The normal copy action returns Task JSON then Run ID, never a grant.
    lines = value.splitlines()
    if len(lines) != 2 or json.loads(lines[0]) != task or lines[1] != run:
        raise RuntimeError('phone recovery locator differs from original')
    if set(json.loads(lines[0])) != {'node','store','task'}:
        raise RuntimeError('phone recovery supplied more than a locator')


class NativeSimulator(Simulator):
    def prepare(self, fixture):
        self.device = str(UUID(self.call('create', 'Khor-P45-Discovery-' + uuid4().hex[:12], self.model)))
        self.call('bootstatus', self.device, '-b')
        self.call('install', self.device, self.app)
        data = Path(self.call('get_app_container', self.device, BUNDLE, 'data'))
        self.support, self.docs = data / 'Library/Application Support', data / 'Documents'
        for path in (self.support, self.docs):
            path.mkdir(parents=True, exist_ok=True)
            if any(path.iterdir()):
                raise RuntimeError('requires a fresh simulator installation')
        actor = fixture.run('khor-route', 'init', self.support / 'device')['id']
        fixture.pair(actor)
        fixture.run('khor-route', 'pair', self.support / 'device', fixture.node_id)
        fixture.grant()
        catalog = fixture.run('khor-route','catalog',self.support / 'device','127.0.0.1:0',fixture.node_id,fixture.hint)
        file = next(row for row in catalog['entries'] if row['kind'] == 'file')
        self.selection = dict(actor=actor,node=fixture.node_id,session=fixture.session['id'],
            generation=fixture.session['generation'],attachment='mobile-view',write=True,
            bind='127.0.0.1:0',hint=fixture.hint,
            file=dict(resource=file['resource'],generation=file['generation']))
        private_json(self.support / 'mobile-selection.json', self.selection)

    def exercise(self, choice, phase):
        # Existing Swift test drives production TaskListController and writes
        # its own outcome. Controller writes only one-shot test inputs.
        sys.path.insert(0, str(ROOT / 'apps/mobile/ios/Tests'))
        from detached_smoke import exercise
        exercise(self.device, self.docs, self.selection, choice, phase)

    def submit(self, choice):
        self.exercise(choice, 'submit')  # Existing finally waits for terminate.
        return native_json(self.docs / 'accepted.json')

    def recover(self, choice):
        (self.support / 'mobile-selection.json').unlink()
        self.exercise(choice, 'lookup')


@contextmanager
def exit_resource(fixture, *, task_exit=False):
    """Same original 12s controlled response and 120s grants as detached.py."""
    entered, release, counts, started = threading.Event(), threading.Event(), [], []
    class Target(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            counts.append(self.path); started.append(time.monotonic()); entered.set()
            if self.path != '/detached' or not release.wait(12):
                self.send_error(400); return
            self.send_response(200); self.send_header('Content-Length',str(len(BODY))); self.end_headers()
            self.wfile.write(BODY); self.wfile.flush(); self.close_connection=True
        def log_message(self,*_):pass
    target=http.server.ThreadingHTTPServer(('127.0.0.1',0),Target)
    target.daemon_threads=True
    worker=threading.Thread(target=target.serve_forever,daemon=True);worker.start()
    child=None
    try:
        home=fixture.root / 'exit'
        identity=fixture.run('khor-route','init',home)['id']
        if identity in {fixture.actor,fixture.node_id}:raise RuntimeError('exit identity collision')
        fixture.run('khor-route','pair',fixture.store,identity)
        fixture.run('khor-route','pair',home,fixture.node_id)
        destination='127.0.0.1:'+str(target.server_port)
        publication=fixture.run('khor-route','publish-exit',home,'lab-exit',destination)
        network=['--network',str(fixture.root / 'network.json')] if fixture.origin else []
        bind='relay' if fixture.origin else '127.0.0.1:0'
        gateway = 'khor-task' if task_exit else 'khor-route'
        if task_exit:
            fixture.run('khor-task', 'init', home)
        with (fixture.root / 'exit.stderr').open('x') as log:
            child=subprocess.Popen([str(fixture.binary / gateway),*network,'serve',str(home),bind],
                env=fixture.env,stdout=subprocess.PIPE,stderr=log,text=True)
        if not select.select([child.stdout],[],[],10)[0]:raise TimeoutError('exit startup deadline')
        status=json.loads(child.stdout.readline(8193))
        if status['id']!=identity:raise RuntimeError('exit identity changed')
        if fixture.origin:
            if status['addresses']!=[]:raise RuntimeError('relay exit exposed direct address')
            hint='relay'
        else:
            hint,=status['addresses']
            if not hint.startswith('127.0.0.1:'):raise RuntimeError('non-loopback exit')
        choice=fixture.run('khor-route','publish-route',fixture.store,'mobile-run',identity,hint,
                           'lab-exit',publication['generation'],destination)
        fixture.run('khor-route','grant-route',fixture.store,'mobile-run',fixture.actor,120000)
        fixture.run('khor-route','grant-exit',home,'lab-exit',fixture.node_id,fixture.actor,120000)
        yield choice,entered,release,counts,started
    finally:
        release.set()
        try:
            if child is not None:
                desktop.stop_children([child])
        finally:
            target.shutdown();target.server_close();worker.join(timeout=5)
            if worker.is_alive():raise RuntimeError('owned HTTP worker did not close')


def provider(args):
    global FAILED_STAGE
    fixture=Fixture(args.bins,args.root,listen=args.listen,origin=args.relay_origin)
    simulator=NativeSimulator(args.sim_app,args.model) if args.sim_app else None
    serial=0
    def rpc(action):
        nonlocal serial
        owner_action(action)
        serial+=1;path=args.root / ('action-'+str(serial)+'.json');private_json(path,action)
        reply=fixture.run('khor-task','admin',fixture.store,path)
        if reply.get('state')!='confirmed':raise RuntimeError('owner action not confirmed')
        return reply['value']
    passed=False
    try:
        stage('setup');fixture.start()
        if simulator:simulator.prepare(fixture)
        else:
            fixture.pair(args.actor)
            checkpoint(args.root,'operator-paired',900)
            fixture.grant()
            # This input is a locator only. Actual current binding/Run/body are
            # read below from the owned live Host, never from an operator result.
            checkpoint(args.root,'operator-task-ready',900)
        generation=rpc(dict(op='info'))['identity']['generation']
        before_session=(fixture.lab.root / 'sessions' / fixture.session['id'] / 'session.json').read_bytes()
        stage('native_start')
        with exit_resource(fixture) as (choice,entered,release,counts,started):
            if simulator:
                accepted=simulator.submit(choice)
                task=task_reference(accepted['task'],fixture.node_id,generation)
            else:
                task=task_reference(FixtureCleanup._load(args.root / 'mobile-task.json'),fixture.node_id,generation)
                context=rpc(dict(op='context',task=task))
                expected=dict(task=task,node=fixture.node_id,revision=1,session=fixture.session['id'],generation=fixture.session['generation'])
                if (context['progress']['revision']!=1 or context['progress']['latest_run'] is not None
                        or not any(row['binding']==expected for row in context['sessions'])):
                    raise RuntimeError('phone Task not bound to original Shell before Start')
                private_json(args.root / 'phone-get.json',dict(path='/detached',route=choice,
                    instruction='Confirm one GET; then actually take this phone offline. Do not repeat Start.'))
                absent(args.root / 'operator-offline')
                absent(args.root / 'operator-recovered')
                absent(args.root / 'phone-recovered-locator.txt')
                print('operator_start_once_then_offline',file=sys.stderr,flush=True)
            if not entered.wait(100 if simulator else 120):raise TimeoutError('original GET did not enter')
            if counts!=['/detached']:raise RuntimeError('GET missing or duplicated')
            stage('offline_working')
            original=working(rpc(dict(op='inspect',task=task)),task)
            if simulator:accepted_matches(accepted,task,fixture.session,original)
            else:
                print(json.dumps(dict(stage='operator_offline_budget',
                    remaining_ms=max(0,int((started[0]+12-time.monotonic())*1000)))),file=sys.stderr,flush=True)
                checkpoint(args.root,'operator-offline',max(0,started[0]+12-time.monotonic()))
            original_hold(started,counts,time.monotonic())
            # GET exists and original Run is working while creator is absent.
            if working(rpc(dict(op='inspect',task=task)),task)!=original:
                raise RuntimeError('working Run changed before release')
            original_hold(started,counts,time.monotonic())
            release.set()
            stage('original_completion')
            def complete():
                run=rpc(dict(op='run',task=task,run=original['id']))
                return run if run['phase']=='completed' else None
            final=desktop.wait(complete,10)
            reference=completed_matches(original,final,task)
            body=rpc(dict(op='body',reference=reference))
            if body.get('reference')!=reference or base64.b64decode(body['bytes_base64'],validate=True)!=BODY:raise RuntimeError('actual original body differs')
            fixture.run('khor-peer','revoke-terminal',fixture.store,fixture.actor,fixture.session['id'])
            stage('desktop_discovery')
            emit('mobile_ready')
            reader=actor_id(read_event(sys.stdin,'identity')['actor'])
            if reader in {fixture.actor,fixture.node_id,choice['exit']['node']}:raise RuntimeError('reader identity collision')
            fixture.run('khor-peer','pair',fixture.store,reader)
            emit('ready',node=fixture.node_id,hint=fixture.hint,creator_offline=True)
            read_event(sys.stdin,'denied');rpc(dict(op='progress_access',task=task,allowed=True))
            emit('shared');read_event(sys.stdin,'body_denied')
            if not simulator:
                # The original Task/Run is now actually observed on the desktop
                # while the phone was absent. Human recovery can overlap the
                # remaining independent desktop policy checks; no wait grows.
                print('operator_recovery_available',file=sys.stderr,flush=True)
            rpc(dict(op='body_grant',reference=reference,device=reader,ttl_seconds=60))
            emit('granted');read_event(sys.stdin,'preview_live')
            rpc(dict(op='body_access',reference=reference,allowed=False))
            emit('body_revoked');read_event(sys.stdin,'progress_revoke')
            rpc(dict(op='progress_access',task=task,allowed=False))
            emit('progress_revoked');read_event(sys.stdin,'hidden')
            rpc(dict(op='progress_access',task=task,allowed=True))
            emit('restored');read_event(sys.stdin,'grant_not_revived')
            stage('native_recovery')
            if simulator:simulator.recover(choice)
            else:
                checkpoint(args.root,'operator-recovered',20)
                path=args.root / 'phone-recovered-locator.txt'
                fd=os.open(path,os.O_RDONLY|os.O_NOFOLLOW)
                with os.fdopen(fd,'r') as text:
                    info=os.fstat(text.fileno())
                    if (not stat.S_ISREG(info.st_mode) or info.st_uid!=os.getuid()
                            or info.st_mode & 0o077 or info.st_size>4096):
                        raise RuntimeError('unsafe recovery locator')
                    recovered_locator(text.read(4097),task,original['id'])
            stage('creator_repair')
            fixture.run('khor-peer','revoke',fixture.store,fixture.actor)
            fixture.run('khor-peer','pair',fixture.store,fixture.actor)
            emit('creator_repaired');read_event(sys.stdin,'cleared')
            if rpc(dict(op='run',task=task,run=original['id']))!=final or counts!=['/detached']:
                raise RuntimeError('original Run changed or GET repeated')
            check_single_session(fixture)
            if (fixture.lab.root / 'sessions' / fixture.session['id'] / 'session.json').read_bytes()!=before_session:
                raise RuntimeError('original Shell changed')
            current=fixture.lab.call({'History':{'session':fixture.session['id']}})['session']
            if any(current[k]!=fixture.session[k] for k in ('id','generation','host_pid','shell_pid')):
                raise RuntimeError('original process changed')
            passed=True
            emit('verified');read_event(sys.stdin,'client_closed')
    except BaseException:
        FAILED_STAGE=STAGE
        raise
    finally:
        signal.alarm(0)
        signal.signal(signal.SIGTERM,signal.SIG_IGN);signal.signal(signal.SIGINT,signal.SIG_IGN)
        stage('cleanup')
        try:
            try:fixture.close()
            finally:
                if simulator:simulator.close()
        except BaseException:
            FAILED_STAGE='cleanup'
            raise
    if not passed:raise RuntimeError('provider did not complete')
    private_json(args.root / 'result.json',dict(passed=True,native_creator=True,gets=1,
        original_run_unchanged=True,original_shell_unchanged=True,desktop_role_protocol_finished=True,
        creator_recovered='native_simulator' if simulator else 'operator_attested_with_matching_locator',
        creator_absence='terminated_owned_simulator_app' if simulator else 'operator_attested_actual_offline',
        physical_devices_verified=False,phone_mode=simulator is None,
        full_approval_chain=False,publication_exercised=False))
    emit('provider_closed')


def local(args):
    args.root.mkdir(mode=0o700)
    children={}
    def launch(role,command):
        with (args.root / (role+'.stderr')).open('x') as log:
            child=subprocess.Popen(command,stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=log,text=True)
        children[role]=child;return child
    try:
        command=[sys.executable,'-BS',str(Path(__file__).resolve()),'provider','--bins',str(args.bins),
                 '--root',str(args.root / 'p'),'--listen',args.listen,'--model',args.model]
        command+=['--sim-app',str(args.sim_app)] if args.sim_app else ['--actor',args.actor]
        if args.relay_origin:command+=['--relay-origin',args.relay_origin]
        owner=launch('provider',command)
        provider_ready(owner,900 if args.mode=='phone' else 300)
        emit('mobile_ready')
        command=[sys.executable,'-BS',str(ROOT / 'tests/desktop/task_discovery_gui.py'),'client',
                 '--bins',str(args.bins),'--root',str(args.root / 'c')]
        if args.relay_origin:command+=['--network',str(args.root / 'p/network.json')]
        launch('client',command)
        for sender,receiver,expected in desktop.EVENTS:
            value=read_event(children[sender].stdout,expected)
            children[receiver].stdin.write(json.dumps(value)+'\n');children[receiver].stdin.flush()
            emit(expected)
        if any(child.wait(timeout=15)!=0 for child in children.values()):raise RuntimeError('owned role failed')
        provider_result=FixtureCleanup._load(args.root / 'p/result.json')
        client_result=FixtureCleanup._load(args.root / 'c/result.json')
        cleanup=FixtureCleanup._load(args.root / 'p/fixture-cleanup.json')
        if (provider_result.get('passed') is not True or client_result.get('passed') is not True
                or cleanup.get('confirmed')!=1 or cleanup.get('ended')!=1 or cleanup.get('failures')!=[]):
            raise RuntimeError('owned result or cleanup missing')
        private_json(args.root / 'result.json',dict(passed=True,native_ios_creator=True,real_gpui=True,
            gets=1,no_task_or_run_locator_to_desktop=True,mode=args.mode,
            physical_device_actions='operator_attested' if args.mode=='phone' else 'not_exercised',
            full_approval_chain=False,publication_exercised=False))
    finally:
        for child in children.values():
            if child.poll() is None:child.terminate()
        for child in children.values():
            try:child.wait(timeout=30)
            except subprocess.TimeoutExpired:
                child.kill();child.wait(timeout=5);raise RuntimeError('owned cleanup deadline')


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('mode',choices=('simulator','phone','provider'))
    parser.add_argument('--bins',type=Path,required=True);parser.add_argument('--root',type=Path,required=True)
    parser.add_argument('--sim-app',type=Path);parser.add_argument('--model',default='iPhone 17e')
    parser.add_argument('--actor');parser.add_argument('--listen',default='127.0.0.1');parser.add_argument('--relay-origin')
    args=parser.parse_args()
    if not __debug__:parser.error('requires assertions')
    args.bins=args.bins.resolve(strict=True);args.root=args.root.absolute()
    if len(os.fsencode(args.root))>50:parser.error('use a new short evidence root of at most 50 bytes')
    if args.mode=='simulator' and not args.sim_app:parser.error('simulator requires explicit detached-fixture app')
    if args.sim_app:
        if args.mode=='phone' or args.relay_origin or args.listen!='127.0.0.1':parser.error('simulator is owned loopback only')
        args.sim_app=args.sim_app.resolve(strict=True)
        with (args.sim_app / 'Info.plist').open('rb') as file:
            if plistlib.load(file).get('CFBundleIdentifier')!=BUNDLE:parser.error('unexpected test package')
    else:
        actor_id(args.actor or '')
        if args.relay_origin:relay_origin(args.relay_origin)
        else:parser.error('this phone/discovery composition requires an explicit authorized HTTPS relay')
    if args.mode!='provider' and platform.system()!='Darwin':parser.error('requires a logged-in macOS desktop')
    def interrupted(*_):raise RuntimeError('owned fixture interrupted')
    for sig in (signal.SIGTERM,signal.SIGINT,signal.SIGALRM):signal.signal(sig,interrupted)
    os.umask(0o077)
    if args.mode=='provider':signal.alarm(900);provider(args)
    else:local(args)


if __name__=='__main__':
    try:main()
    except Exception as error:
        print(json.dumps(report_failure(error)),file=sys.stderr,flush=True);sys.exit(1)
