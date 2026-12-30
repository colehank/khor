"""Real native artifact page: unavailable transport vs exact Host progress refusal."""
import json
import os
from pathlib import Path
import sys
import threading
import time
from uuid import uuid4

sys.dont_write_bytecode=True
from remote_smoke import BUNDLE,devices,simulator
from detached_smoke import exercise
from detached import resources,check_reader
from transport import run,BIND

STAGE="setup"
EXPLICIT_DENIAL=False
NATIVE_FAILURE="unobserved"


def explicit_denial(reply):
    if (not isinstance(reply,dict) or reply.get('state')!='denied'
            or reply.get('error')!='not_visible' or reply.get('value') is not None):
        raise RuntimeError('exact authenticated progress refusal missing')


def wait_marker(docs,name,errors):
    global STAGE,NATIVE_FAILURE
    STAGE=name
    end=time.monotonic()+20
    while time.monotonic()<end:
        path=docs/name
        if path.is_file() and not path.is_symlink():return
        result=docs/'detached-result'
        if result.is_file() and result.read_text()!='PASS':
            if result.read_text()=='FAIL artifact refusal':NATIVE_FAILURE='artifact_refusal'
            raise RuntimeError('native artifact assertion failed')
        if errors:raise RuntimeError('native artifact test stopped')
        time.sleep(.05)
    raise TimeoutError('native artifact stage deadline')


def main(sim,binary,evidence):
    global EXPLICIT_DENIAL
    rows=json.loads(simulator('list','devices','booted','-j'))['devices']
    if not any(row['udid']==sim and row['name'].startswith('Khor-P45-') for group in rows.values() for row in group):
        raise RuntimeError('requires newly owned Simulator')
    data=Path(simulator('get_app_container',sim,BUNDLE,'data'))
    support,docs=data/'Library/Application Support',data/'Documents'
    for path in (support,docs):
        path.mkdir(parents=True,exist_ok=True)
        if any(path.iterdir()):raise RuntimeError('requires fresh installation')
    parent=Path.home()/'Khor/mobile-test';parent.mkdir(mode=0o700,parents=True,exist_ok=True)
    gateways=[]
    with devices(binary.resolve(),parent,support/'device',tasks=True,observe_gateway=gateways.append) as fixture:
        launch,lab,session,permit,source,restart=fixture
        selection=launch['selection'];permit()
        profile=support/'mobile-selection.json'
        with profile.open('x') as output:json.dump(selection,output)
        with resources(binary,source,selection) as (choice,entered,release,calls,reader,viewer):
            exercise(sim,docs,selection,choice,'submit')
            if not entered.wait(5):raise RuntimeError('original GET missing')
            accepted=json.loads((docs/'accepted.json').read_text())
            check_reader(binary,source,selection,accepted,reader,viewer,release)
            permit(False);profile.unlink()
            errors=[]
            def native():
                try:exercise(sim,docs,selection,choice,'artifact-refusal')
                except BaseException as error:errors.append(type(error).__name__)
            worker=threading.Thread(target=native,daemon=True);worker.start()
            try:
                wait_marker(docs,'artifact-page-ready',errors)
                gateway=gateways[-1];gateway.terminate();gateway.wait(timeout=10)
                (docs/'artifact-exchange-unavailable').touch(exist_ok=False)
                wait_marker(docs,'artifact-exchange-retained',errors)
                restart()
                (docs/'artifact-exchange-restored').touch(exist_ok=False)
                wait_marker(docs,'artifact-refusal-ready',errors)
                def action(data,admin=False):
                    path=source.parent/(uuid4().hex+'.json')
                    with path.open('x') as output:
                        os.fchmod(output.fileno(),0o600);json.dump(data,output)
                    command=('admin',source.parent/'b') if admin else ('call',support/'device',BIND,selection['node'],selection['hint'])
                    return run(binary/'khor-task',*command,path)
                reply=action(dict(op='progress_access',task=accepted['task'],allowed=False),True)
                if reply.get('state')!='confirmed':raise RuntimeError('owner withdrawal unconfirmed')
                explicit_denial(action(dict(op='inspect',task=accepted['task'])))
                EXPLICIT_DENIAL=True
                (docs/'artifact-progress-denied').touch(exist_ok=False)
                wait_marker(docs,'artifact-refusal-cleared',errors)
                worker.join(timeout=10)
                if worker.is_alive() or errors or (docs/'detached-result').read_text()!='PASS':
                    raise RuntimeError('native artifact verdict failed')
                if calls!=['/detached']:raise RuntimeError('original GET repeated')
                current=lab.call({'History':{'session':session['id']}})['session']
                if any(current[key]!=session[key] for key in ('id','generation','host_pid','shell_pid')):
                    raise RuntimeError('original Shell changed')
            finally:
                if worker.is_alive():
                    simulator('terminate',sim,BUNDLE)
                    worker.join(timeout=5)
                if worker.is_alive():raise RuntimeError('native test worker did not close')
    # The counterpart context manager has completed its original cleanup.
    outcome=dict(scope='ios-original-artifact-refusal',simulator=True,physical_phone=False,
        native_page=True,gets=1,temporary_exchange_retained=True,explicit_progress_refusal=True,
        refused_artifact_metadata_cleared=True,unrelated_native_task_retained=True,same_shell=True)
    evidence.mkdir(parents=True,exist_ok=True)
    path=evidence/('artifact-refusal-'+uuid4().hex+'.json')
    with path.open('x') as output:json.dump(outcome,output)
    print(json.dumps(outcome))


if __name__=='__main__':
    try:main(sys.argv[1],Path(sys.argv[2]),Path(sys.argv[3]))
    except Exception:
        print(json.dumps(dict(scope='ios-original-artifact-refusal',passed=False,
            failure='native_or_authority_stage_failed',stage=STAGE,
            explicit_progress_refusal=EXPLICIT_DENIAL,native_failure=NATIVE_FAILURE)),file=sys.stderr,flush=True)
        sys.exit(1)
