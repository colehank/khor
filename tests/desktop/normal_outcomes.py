#!/usr/bin/env python3
"""Owned ordinary two-window Shell outcomes; no proxy or fault scenarios."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import plistlib
import subprocess
import sys
import time
sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'runtime'))
from verify import Lab, wire
from fixture_cleanup import FixtureCleanup
from soak import effects


def line(number):
    return f"printf '%s %s\\n' '{number}' $$ >> effects.log; printf 'OUTCOME-{number} %s\\n' $$"


def require(value):
    if not value:raise AssertionError('ordinary_outcome_not_verified')


def offered_query(session,request,digest,record):
    """Same original-record pattern as device_handoff; no legacy fallback."""
    require(set(record)=={'generation','digest','state','offered'})
    require(record['generation']==session['generation'] and record['digest']==digest and record['state']=='intent_bound')
    binding=record['offered']
    require(isinstance(binding,dict) and set(binding)=={'intent','state'})
    require(FixtureCleanup._valid_id(binding['intent']) and binding['state'] in ('unknown','delivered'))
    return {'ReceiptOffered':dict(session=session['id'],generation=session['generation'],request=request,intent=binding['intent'])}


def offered_value(reply,query,digest):
    if reply.get('ok') is not True:return None
    value=reply['value'];target=query['ReceiptOffered']
    require(isinstance(value,dict) and set(value)=={'request','intent','receipt'})
    require(value['request']==target['request'] and value['intent']==target['intent'])
    receipt=value['receipt']
    require(set(receipt)=={'generation','digest','state'} and receipt['generation']==target['generation'] and receipt['digest']==digest)
    require(receipt['state'] in ('unknown','delivered'))
    return receipt


def run(args):
    require(sys.platform=='darwin' and __debug__ and args.root.is_absolute() and not args.root.exists())
    os.umask(0o077);args.root.mkdir(mode=0o700);root=args.root
    (root/'home').mkdir();(root/'scratch').mkdir()
    os.environ.clear();os.environ.update(HOME=str(root/'home'),TMPDIR=str(root/'scratch'),PATH='/usr/bin:/bin',LANG='en_US.UTF-8')
    result=dict(schema=2,passed=False,failures=[],receipt_unknown='not_observed',ui_pending_snapshots=0,
        access_revocation='separate_existing_task_results_acceptance_not_covered',operations=[],node_transitions=[])
    result['binary_sha256']={}
    for name in ('khor-desktop','khor-node','khor-session-host'):
        with (args.bins/name).open('rb') as source:
            result['binary_sha256'][name]=hashlib.file_digest(source,'sha256').hexdigest()
    result['fixture_sha256']={name:hashlib.sha256(Path(__file__).with_name(name).read_bytes()).hexdigest()
        for name in ('normal_outcomes.py','check_normal_outcomes.py')}
    lab=None;windows=[];events=[];started=time.monotonic();phase='setup';original=None
    def observe():
        rows=[]
        for window in windows:
            value=json.loads(window['report'].read_text());state=value['active_session']
            require(value['pid']==window['child'].pid and window['child'].poll() is None)
            if original:
                require(all(state[key]==original[key] for key in ('session','generation','host_pid','shell_pid')))
                require(not state['retired'])
            selected={key:state[key] for key in ('session','generation','host_pid','shell_pid','pending','sending','checking','input_bytes','cursor','retired','ready_sequence')}
            rows.append(dict(window=window['name'],desktop_pid=window['child'].pid,command_serial=value['command_serial'],**selected))
        record=dict(phase=phase,elapsed_seconds=time.monotonic()-started,windows=rows)
        if not events or events[-1]['phase']!=phase or events[-1]['windows']!=rows:events.append(record)
        return rows
    def until(fn,seconds=20,before=None):
        deadline=before if before is not None else time.monotonic()+seconds
        while time.monotonic()<deadline:
            try:
                value=fn()
                if value and time.monotonic()<deadline:return value
            except (OSError,KeyError,TypeError,ValueError):pass
            time.sleep(.025)
        raise TimeoutError('ordinary_observation_deadline')
    def send(window,**values):
        window['serial']+=1
        temp=window['commands'].with_suffix('.new')
        temp.write_text(json.dumps(dict(serial=window['serial'],**values)));temp.replace(window['commands'])
        until(lambda:json.loads(window['report'].read_text())['command_serial']>=window['serial'])
    try:
        lab=Lab(root/'runtime',args.bins/'khor-node',args.bins/'khor-session-host')
        owner=lab.start();lab.ready();session=lab.create('ordinary-two-windows',args=['-i'])
        original=dict(session=session['id'],generation=session['generation'],host_pid=session['host_pid'],shell_pid=session['shell_pid'])
        result['original']=original
        for name,size in (('wide','820x600'),('narrow','400x500')):
            bundle=root/(name+'.app');exe=bundle/'Contents/MacOS/khor-desktop';exe.parent.mkdir(parents=True);exe.symlink_to(args.bins/'khor-desktop')
            (bundle/'Contents/Info.plist').write_bytes(plistlib.dumps(dict(CFBundleExecutable='khor-desktop',CFBundleIdentifier='org.khor.qa.outcome.'+name,CFBundleName='Khor Outcome QA',CFBundlePackageType='APPL',NSPrincipalClass='NSApplication')))
            report=root/(name+'.json');commands=root/(name+'-commands.json')
            log=(root/(name+'.log')).open('w')
            child=subprocess.Popen([str(exe),'--node-data',str(lab.root),'--session',session['id'],'--session-generation',session['generation'],
                '--acceptance-report',str(report),'--acceptance-commands',str(commands),'--window-size',size],stdout=log,stderr=log)
            windows.append(dict(name=name,report=report,commands=commands,child=child,log=log,serial=0))
            until(lambda:len(observe())==len(windows) and all(row['ready_sequence'] for row in observe()))
        result['desktop_pids']=[w['child'].pid for w in windows]
        cursor=0
        for number in range(1,5):
            if number==3:
                phase='handoff_before_stop'
                for window in windows:send(window,text='synthetic retained draft',focus=True)
                expected_draft=len('synthetic retained draft'.encode())
                before=until(lambda:(rows:=observe()) and all(r['input_bytes']==expected_draft for r in rows) and rows)
                old=owner.pid;owner.terminate();owner.wait(timeout=4)
                if owner.stderr:owner.stderr.close()
                owner=lab.start()
                until(lambda:lab.endpoint()['pid']==owner.pid and wire(lab.endpoint(),'Ping')['ok'])
                require(lab.call({'History':{'session':session['id']}})['session']==session)
                phase='handoff_after_ready'
                for window in windows:send(window,refresh=True)
                after=until(lambda:observe())
                require(all(r['input_bytes']==expected_draft for r in after))
                result['node_transitions'].append(dict(old_pid=old,new_pid=owner.pid,original_session=True,new_node_ready=True,
                    before_draft_bytes=[r['input_bytes'] for r in before],after_draft_bytes=[r['input_bytes'] for r in after],
                    before_command_serials=[r['command_serial'] for r in before],after_command_serials=[r['command_serial'] for r in after]))
            phase='input_'+str(number)
            for window in windows:send(window,refresh=True)
            before=until(lambda:(rows:=observe()) and all(r['ready_sequence'] and not r['pending'] for r in rows) and rows)
            index=(number-1)%2;window=windows[index];request=str(before[index]['ready_sequence'])
            operation=dict(number=number,window=window['name'],request=request,dispatches=1,
                expected_digest=hashlib.sha256((line(number)+'\n').encode()).hexdigest(),
                ui_settled_within_window=False,receipt_observations=[])
            result['operations'].append(operation)
            send(window,text=line(number),focus=True,send=True)
            observation_deadline=time.monotonic()+20
            def completed():
                rows=observe()
                if 'receipt_query' not in operation:
                    directory=lab.root/'sessions'/session['id']/'receipts'
                    try:
                        for path in (lab.root,lab.root/'sessions',directory.parent,directory):FixtureCleanup._directory(path)
                        record=FixtureCleanup._load(directory/request)
                    except FileNotFoundError:
                        return False  # No original intent visible yet; never query a guessed family.
                    operation['receipt_query']=offered_query(session,request,operation['expected_digest'],record)
                    operation['intent']=operation['receipt_query']['ReceiptOffered']['intent']
                    operation['request_source']='ui_offer_sequence_and_original_intent_bound_record'
                reply=wire(lab.endpoint(),operation['receipt_query'])
                value=offered_value(reply,operation['receipt_query'],operation['expected_digest'])
                receipt_state=value['state'] if value is not None else 'query_unavailable'
                if receipt_state not in ('unknown','delivered'):receipt_state='query_unavailable'
                if not operation['receipt_observations'] or operation['receipt_observations'][-1]['state']!=receipt_state:
                    operation['receipt_observations'].append(dict(state=receipt_state,elapsed_seconds=time.monotonic()-started))
                if receipt_state=='query_unavailable':return False
                require(value['generation']==session['generation'] and value['digest']==operation['expected_digest'])
                if receipt_state=='unknown':return False
                operation['receipt']=value
                operation['receipt_envelope']=reply['value']
                text=(lab.root/'effects.log').read_text()
                if len(text.splitlines())<number:return False
                effects(text,number,session['shell_pid'])
                operation['actual_effect_count']=number
                if rows[index]['pending'] or rows[index]['input_bytes']!=0:return False
                require(rows[1-index]['input_bytes']==before[1-index]['input_bytes'])
                if time.monotonic()>=observation_deadline:return False
                operation.update(receipt=value,ui_settled_within_window=True,other_draft_retained=True)
                return True
            until(completed,before=observation_deadline)
            output=lab.until_text(session,f"OUTCOME-{number} {session['shell_pid']}\r\n",cursor);cursor=output['next']
            until(lambda:all(r['cursor']>=cursor for r in observe()))
            operation['both_views_observed_output']=True
        phase='completed'
        effects((lab.root/'effects.log').read_text(),4,session['shell_pid'])
        result['final_effects']=4
        for window in windows:
            # Existing QA action closes only this owned workspace; no global UI input.
            window['serial']+=1;temp=window['commands'].with_suffix('.new')
            temp.write_text(json.dumps(dict(serial=window['serial'],browser_action='close_workspace')));temp.replace(window['commands'])
            require(window['child'].wait(timeout=8)==0)
        result['normal_window_close']=True
    except Exception as error:result['failures'].append(dict(phase=phase,kind=type(error).__name__))
    finally:
        for window in windows:
            if window['child'].poll() is None:
                result['failures'].append(dict(phase='forced_window_cleanup',kind='not_normal_close'))
                window['child'].terminate()
                try:window['child'].wait(timeout=5)
                except subprocess.TimeoutExpired:window['child'].kill();window['child'].wait(timeout=5)
            window['log'].close()
        if lab:
            try:
                lab.cleanup();result['cleanup']=json.loads((lab.root/'fixture-cleanup.json').read_text())
            except Exception as error:result['failures'].append(dict(phase='runtime_cleanup',kind=type(error).__name__))
        result['receipt_unknown']='observed' if any(row['state']=='unknown' for op in result['operations'] for row in op['receipt_observations']) else 'not_observed'
        result['ui_pending_snapshots']=sum(row['pending'] and not row['sending'] for event in events if event['phase'].startswith('input_')
            for row in event['windows'] if any(op['window']==row['window'] and event['phase']=='input_'+str(op['number']) for op in result['operations']))
        result['passed']=not result['failures'] and len(result['operations'])==4 and result.get('normal_window_close') is True
        (root/'window-events.json').write_text(json.dumps(events,indent=2)+'\n')
        (root/'result.json').write_text(json.dumps(result,indent=2)+'\n')
    print(json.dumps(dict(passed=result['passed'],delivered_inputs=sum(op.get('receipt',{}).get('state')=='delivered' for op in result['operations']),shell_effects=result.get('final_effects'),receipt_unknown=result['receipt_unknown'],ui_pending_snapshots=result['ui_pending_snapshots'],access_revocation=result['access_revocation'])))
    return result


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bins',type=Path,required=True);parser.add_argument('--root',type=Path,required=True)
    args=parser.parse_args();args.bins=args.bins.resolve(strict=True);args.root=args.root.absolute()
    if not run(args)['passed']:raise SystemExit(1)


if __name__=='__main__':main()
