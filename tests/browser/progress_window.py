#!/usr/bin/env python3
"""Opt-in actual GPUI + packaged WKWebView + Host progress regressions; synthetic only."""
import argparse
import http.server
import hashlib
import json
import os
from pathlib import Path
import plistlib
import signal
import secrets
import subprocess
import sys
import threading
import time
from desktop import wait
sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'runtime'))
from owned_process import stop_owned_process
sys.dont_write_bytecode=True
SOFT='网页仍在载入。可以继续等待、重试或关闭。'
CASES=('first-open','navigate','partial','keepalive','late-get')


def late_write(stream,body):
    packet=b'HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: '+str(len(body)).encode('ascii')+b'\r\n\r\n'+body
    try:
        if stream.write(packet)!=len(packet):return 'write_failed'
        stream.flush()
        return 'write_completed'
    except (BrokenPipeError,ConnectionResetError):return 'peer_cancelled'


def revalidate_revoked_exit(action,browser,phase,clock=time.monotonic,waiter=wait):
    original=browser();url=(original.get('page') or {}).get('url');exit_label=original.get('active_exit')
    assert url and exit_label,'revocation_original_binding_missing'
    until=clock()+8
    phase('revocation_explicit_original_retry')
    action('retry')
    phase('revocation_original_exit_confirmation')
    remaining=until-clock()
    if remaining<=0:raise TimeoutError('revocation_original_exit_confirmation')
    value=waiter(browser,lambda row:(row.get('page') or {}).get('problem')=='ExitUnconfirmed','revocation_original_exit_confirmation',remaining)
    assert (value.get('page') or {}).get('url')==url and value.get('active_exit')==exit_label,'revocation_original_binding_changed'
    return value


def verify(args,case):
    lab=args.root/case;lab.mkdir(mode=0o700)
    report=lab/'gui.json';commands=lab/'commands.json';cache=lab/'cache'
    release=threading.Event();received=threading.Event();finished=threading.Event()
    requests=[];children=[];logs=[];serial=0;gui_pid=None;connection_durations=[]
    late=dict(outcome='not_released')
    proof_nonce=secrets.token_hex(32) if args.native_proof else None
    result=dict(case=case,passed=False,phase='setup',native_gui=True,
                controls_only=args.controls_only,native_pixels=None,native_late_reply_verified=None)
    class Target(http.server.BaseHTTPRequestHandler):
        protocol_version='HTTP/1.1'
        def setup(self):
            self.connection_started=time.monotonic();super().setup()
        def finish(self):
            connection_durations.append(time.monotonic()-self.connection_started);super().finish()
        def do_GET(self):
            requests.append(self.path)
            assert self.path in ('/seed','/hold','/partial','/keepalive','/late','/new')
            assert self.headers.get('Proxy-Authorization') is None
            body=(('<html data-khor-qa-proof="'+proof_nonce+'"><body>' if proof_nonce else '<html><body>')+('NEW PAGE' if self.path=='/new' else 'OLD PAGE' if self.path=='/late' else 'SYNTHETIC PAGE')+'</body></html>').encode()
            if self.path in ('/hold','/late'):
                received.set();assert release.wait(25)
            if self.path=='/late':
                try:late['outcome']=late_write(self.wfile,body)
                finally:finished.set()
                return
            self.send_response(200);self.send_header('Content-Type','text/html')
            self.send_header('Content-Length',str(len(body)));self.end_headers()
            try:
                if self.path=='/partial':
                    self.wfile.write(body[:20]);self.wfile.flush();received.set();assert release.wait(25)
                    self.wfile.write(body[20:])
                else:self.wfile.write(body)
                self.wfile.flush()
            except (BrokenPipeError,ConnectionResetError):
                assert self.path=='/late'
            finally:
                if self.path=='/late':finished.set()
        def log_message(self,*_):pass
    target=http.server.ThreadingHTTPServer(('127.0.0.1',0),Target)
    threading.Thread(target=target.serve_forever,daemon=True).start()
    def run(*cmd):
        p=subprocess.run([str(args.route),*map(str,cmd)],capture_output=True,text=True,timeout=20)
        assert p.returncode==0,'isolated_route_failed'
        return json.loads(p.stdout)
    def serve(cmd,data):
        log=(lab/('host-%d.stderr'%len(children))).open('w');logs.append(log)
        p=subprocess.Popen([str(args.route),cmd,str(data),'127.0.0.1:0'],stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=log,text=True)
        children.append(p)
        import select
        assert select.select([p.stdout],[],[],12)[0]
        ready=json.loads(p.stdout.readline());assert p.poll() is None
        return ready
    def state():return json.loads(report.read_text())
    def browser():return state().get('browser') or {}
    def action(name,**values):
        nonlocal serial
        serial+=1;pending=commands.with_suffix('.new')
        pending.write_text(json.dumps(dict(serial=serial,browser_action=name,**values)));pending.replace(commands)
        wait(state,lambda v:v.get('command_serial')==serial,'command_ack',5)
    def ready():return wait(browser,lambda v:(v.get('page') or {}).get('content')=='Ready' and not (v.get('page') or {}).get('problem'),'real_page_ready',12)
    def screenshot(name):
        # GPUI produces pixels of its own controls. Native content is captured
        # only after direct-child PID, exclusive helper path and window owner checks.
        image=lab/(name+'-controls.png');action('capture',path=str(image))
        wait(browser,lambda v:(v.get('glyph_pixels') or 0)>100,'owned_control_pixels',5)
        (lab/(name+'-state.json')).write_text(json.dumps(browser(),ensure_ascii=False))
        if args.controls_only or args.native_proof:return
        p=subprocess.run(['pgrep','-P',str(gui_pid)],capture_output=True,text=True)
        owned=[]
        for value in p.stdout.split():
            cmd=subprocess.run(['ps','-ww','-p',value,'-o','command='],capture_output=True,text=True,check=True).stdout.strip()
            if cmd.startswith(str(cache)+'/') and cmd.endswith('/MacOS/khor-browser'):owned.append(int(value))
        assert len(owned)==1,'one_owned_native_helper_required'
        rows=json.loads(subprocess.check_output(['swift',str(Path(__file__).with_name('owned_window.swift')),str(owned[0])],text=True))
        windows=[row for row in rows if row['layer']==0]
        assert len(windows)==1,'one_owned_native_window_required'
        subprocess.run(['screencapture','-x','-l',str(windows[0]['window']),str(lab/(name+'-native.png'))],check=True,timeout=10)
        result['native_pixels']='captured_for_independent_review'
    def native(slot):
        action('native-proof',slot=slot)
        observed=wait(browser,lambda value:any(row.get('slot')==slot for row in value.get('native_proof',[])),'native_proof_'+slot,5)
        rows=[row for row in observed['native_proof'] if row.get('slot')==slot]
        assert len(rows)==1 and 'error' not in rows[0],'owned_native_proof_refused'
        (lab/('native-'+slot+'-state.json')).write_text(json.dumps(observed,ensure_ascii=False))
        if slot!='revoked':
            from retry_view import proof_image
            path=lab/('qa-native-proof-'+slot+'.png');proof_image(path)
        return rows[0]
    def navigate(path):
        action('url',url=origin+path);action('open');action('barrier')
        wait(browser,lambda v:(v.get('barrier') or {}).get('serial')==serial,'current_navigation_fence',5)
    try:
        a,c=lab/'a',lab/'c';aid=run('init',a)['id'];cid=run('init',c)['id']
        run('pair',a,cid);run('pair',c,aid)
        exit=run('publish-exit',c,'progress-fixture','127.0.0.1:%d'%target.server_port)
        cr=serve('serve',c);serve('serve-browser',a)
        run('grant-exit',c,exit['resource'],aid,aid,600000)
        run('publish-route',a,'progress-route',cid,cr['addresses'][0],exit['resource'],exit['generation'],exit['target'])
        bundle=lab/'ProgressLab.app';exe=bundle/'Contents/MacOS/khor-desktop';exe.parent.mkdir(parents=True);exe.symlink_to(args.desktop)
        (bundle/'Contents/Info.plist').write_bytes(plistlib.dumps(dict(CFBundleExecutable='khor-desktop',CFBundleIdentifier='org.khor.progress.lab',CFBundleName='Khor Progress Lab',CFBundlePackageType='APPL',NSPrincipalClass='NSApplication')))
        fixture=lab/'selected.txt';fixture.write_text('synthetic progress task\n');fixture.chmod(0o600)
        proof_args=[]
        if args.native_proof:
            (lab/'qa-browser-proof.json').write_text(json.dumps(dict(version=1,port=target.server_port,nonce=proof_nonce)))
            (lab/'qa-browser-proof.json').chmod(0o600)
            proof_args=['--acceptance-browser-native-proof',str(lab.resolve())]
        subprocess.run(['open','-n','-o',str(lab/'gui.stdout'),'--stderr',str(lab/'gui.stderr'),str(bundle),'--args','--node-data',str(lab/'absent-node'),'--browser-manager',str(a),'--browser-cache',str(cache),'--open-text',str(fixture),'--acceptance-report',str(report),'--acceptance-commands',str(commands),*proof_args],check=True,timeout=20)
        initial=wait(state,lambda v:v.get('result') is not None,'owned_task')
        gui_pid=initial['pid'];original=(initial['active_task'],initial['result'])
        action('show');origin='http://borrowed.test:%d'%target.server_port
        path='/hold' if case=='first-open' else '/partial' if case=='partial' else '/keepalive' if case=='keepalive' else '/seed'
        action('url',url=origin+path);action('discover')
        wait(browser,lambda v:len(v.get('choices') or [])==1,'one_granted_exit')
        action('exit',index=0);started=time.monotonic();action('open')
        result['phase']='observe'
        if case in ('navigate','late-get'):
            ready();received.clear();started=time.monotonic();navigate('/hold' if case=='navigate' else '/late')
        if case in ('first-open','navigate','partial'):
            assert received.wait(8),'real_get_missing'
            # Preserve red screenshots before asserting the missing product state.
            remaining=started+5.5-time.monotonic()
            if remaining>0:time.sleep(remaining)
            observed=browser();result['soft_observed']=observed.get('status')==SOFT
            screenshot('incomplete')
            assert result['soft_observed'],'five_second_soft_state_missing'
            assert (observed.get('page') or {}).get('problem') not in ('ExitUnconfirmed','RendererUnavailable')
            release.set();ready();screenshot('recovered')
            assert requests.count('/hold' if case!='partial' else '/partial')==1
        elif case=='keepalive':
            ready();screenshot('completed')
            until=started+35
            while time.monotonic()<until:
                value=browser();assert (value.get('page') or {}).get('content')=='Ready' and not (value.get('page') or {}).get('problem'),'healthy_keepalive_misreported'
                time.sleep(.1)
            screenshot('idle-35s');assert requests==['/keepalive']
            # Early native idle close does not exercise a Host-held 30s tunnel.
            assert not connection_durations or min(connection_durations)>=29,'keepalive_prerequisite_not_reached'
        else:
            assert received.wait(8);navigate('/new');ready();screenshot('new-page')
            if args.native_proof:before=native('before')
            release.set();assert finished.wait(5);time.sleep(1)
            assert late['outcome'] in ('write_completed','peer_cancelled'),'late_response_outcome_unconfirmed'
            result['late_response_outcome']=late['outcome']
            assert (browser().get('page') or {}).get('url','').endswith('/new')
            ready();screenshot('after-late-reply');assert requests==['/seed','/late','/new']
            if args.native_proof:
                after=native('after')
                hashes=[hashlib.sha256((lab/('qa-native-proof-'+slot+'.png')).read_bytes()).hexdigest() for slot in ('before','after')]
                assert hashes[0]==hashes[1],'native_new_page_pixels_changed'
                result.update(native_pixels='same_gpui_owned_webview_two_snapshots',native_sha256=hashes,
                    native_late_reply_verified=late['outcome']=='write_completed',native_cancel_retention_verified=late['outcome']=='peer_cancelled')
                result['phase']='revocation_grant_withdrawal'
                run('grant-exit',c,exit['resource'],aid,aid,0)
                revalidate_revoked_exit(action,browser,lambda stage:result.update(phase=stage))
                result['phase']='revocation_native_refusal'
                revoked=native('revoked');assert revoked.get('revoked') is True and revoked.get('snapshot_taken') is False
                result['phase']='revocation_no_additional_get'
                assert requests==['/seed','/late','/new'],'revocation_sent_another_get'
                result['phase']='revocation_image_count'
                assert len(list(lab.glob('qa-native-proof-*.png')))==2,'revocation_created_pixels'
                result['native_revocation_refused']=True
                result['native_permission_boundary']='observed_after_explicit_original_retry'
        assert (state()['active_task'],state()['result'])==original
        result['controls_and_protocol_passed']=True
        result['passed']=not (args.controls_only and case=='late-get')
        if args.controls_only and case=='late-get':result['unverified']='late_reply_native_pixels'

    except Exception as error:
        result['error']=type(error).__name__
        if isinstance(error,AssertionError) and str(error) in ('five_second_soft_state_missing','healthy_keepalive_misreported','keepalive_prerequisite_not_reached'):
            result['failure']=str(error)
        elif result['phase'].startswith('revocation_'):result['failure']=result['phase']
        else:result['failure']='fixture_or_business_failure'
        if gui_pid is not None:
            try:
                result['failure_state']=browser();screenshot('failure')
            except Exception as capture_error:result['evidence_error']=type(capture_error).__name__
    finally:
        release.set()
        if gui_pid is not None:
            try:action('close');stop_owned_process(gui_pid,str(report))
            except Exception as error:result['cleanup_error']=type(error).__name__;result['passed']=False
        for p in children:
            if p.stdin:p.stdin.close()
            if p.poll() is None:
                p.send_signal(signal.SIGINT)
                try:p.wait(timeout=5)
                except subprocess.TimeoutExpired:p.kill();p.wait(timeout=5);result['passed']=False
            if p.stdout:p.stdout.close()
        for log in logs:log.close()
        target.shutdown();target.server_close()
        if case=='late-get' and requests!=['/seed','/late','/new']:
            result['passed']=False;result['failure']='late_get_count_changed_at_shutdown'
        result['requests']=requests
        result['connection_seconds']=connection_durations
        (lab/'result.json').write_text(json.dumps(result,indent=2))
    return result


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for name in ('desktop','route','root'):p.add_argument('--'+name,type=Path,required=True)
    p.add_argument('--case',choices=(*CASES,'all'),default='all')
    p.add_argument('--native-proof',action='store_true',help='Dedicated synthetic late-get only: own WKWebView snapshots, no system capture')
    p.add_argument('--controls-only',action='store_true',help='No system screenshot or native window inventory; native pixel acceptance stays unverified')
    args=p.parse_args()
    if args.native_proof and (args.controls_only or args.case!='late-get'):p.error('--native-proof requires --case late-get and is separate from --controls-only')
    assert sys.platform=='darwin';os.umask(0o077)
    args.root=args.root.resolve();args.desktop=args.desktop.resolve();args.route=args.route.resolve()
    assert not args.root.exists() and len(os.fsencode(args.root))<55
    args.root.mkdir(mode=0o700)
    rows=[verify(args,c) for c in (CASES if args.case=='all' else (args.case,))]
    (args.root/'summary.json').write_text(json.dumps(rows,indent=2))
    return 0 if all(v['passed'] for v in rows) else 1


if __name__=='__main__':raise SystemExit(main())
