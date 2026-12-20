#!/usr/bin/env python3
"""Role-local GUI consumer for a separately owned physical provider.

Use remote_view.py init/provider on the other device. Only its public manifest
crosses devices. Fixed stdin commands invoke the real QA UI actions, not mouse
events. The operator controls only their own remote Host for fault/revoke tests.
"""
import argparse
import json
import os
from pathlib import Path
import plistlib
import selectors
import signal
import stat
import subprocess
import sys
import time
sys.dont_write_bytecode = True
if not __debug__: raise RuntimeError('run without Python -O')
from desktop import wait
sys.path.insert(0, str(Path(__file__).resolve().parents[1]/'runtime'))
from owned_process import stop_owned_process


def private(path):
    value=path.lstat()
    assert value.st_uid==os.getuid() and not value.st_mode&0o077 and not stat.S_ISLNK(value.st_mode)
    return value


def main(args):
    assert sys.platform=='darwin' and stat.S_ISDIR(private(args.root).st_mode)
    os.umask(0o077)
    assert len(os.fsencode(args.root/'data/browser.sock'))<100
    network=json.loads(args.network.read_text());private(args.network)
    assert network['mode']=='relay_only' and network.get('relay_url')
    selected=json.loads(args.manifest.read_text());private(args.manifest)
    assert set(selected)=={'exit','hint','authority','original_scope'} and selected['hint']=='relay'
    data=args.root/'data';assert data.is_dir(),'initialize the chosen identity explicitly before pairing the provider'
    report=args.root/'gui.json';commands=args.root/'commands.json';cache=args.root/'cache'
    assert not report.exists() and not commands.exists(),'use a fresh exclusive GUI role directory'
    prefix=[str(args.route),'--network',str(args.network)]
    def run(*values):
        result=subprocess.run([*prefix,*map(str,values)],capture_output=True,text=True,timeout=20)
        assert result.returncode==0,'role-local CLI failure; credentials and payloads are not printed'
        return json.loads(result.stdout)
    identity=run('id',data)['id'];provider=selected['exit']['node'];assert identity!=provider
    run('pair',data,provider)
    exit_info=selected['exit']
    run('publish-route',data,'physical-ui',provider,'relay',exit_info['resource'],exit_info['generation'],exit_info['target'])
    stderr=(args.root/'host.log').open('w')
    host=subprocess.Popen([*prefix,'serve-browser',str(data),'relay'],stdout=subprocess.PIPE,stderr=stderr,text=True)
    gui_pid=None;serial=0;original_scope=None
    def state():return json.loads(report.read_text())
    def browser():return state().get('browser') or {}
    def action(name,**values):
        nonlocal serial
        serial+=1;temporary=commands.with_suffix('.new')
        temporary.write_text(json.dumps(dict(serial=serial,browser_action=name,**values)));temporary.replace(commands)
        wait(state,lambda value:value.get('command_serial')==serial,'owned GUI action acknowledgement')
    def ready():return wait(browser,lambda value:(value.get('page') or {}).get('content')=='Ready','real packaged WebKit ready',30)
    def fence():
        action('barrier')
        return wait(browser,lambda value:(value.get('barrier') or {}).get('serial')==serial,'UI worker read fence')['barrier']
    def status(phase,extra=None):
        value=dict(phase=phase,relay_only=True,host_alive=host.poll() is None,
                   page=browser().get('page'),original_scope=original_scope,
                   choices=browser().get('choices'),qa_actions_not_mouse_events=True)
        if extra:value.update(extra)
        (args.root/'status.json').write_text(json.dumps(value))
        with (args.root/'observed.jsonl').open('a') as output:output.write(json.dumps(value)+'\n')
        print(json.dumps(value),flush=True)
    def choose():
        nonlocal original_scope
        if browser().get('client'):
            action('close');wait(browser,lambda value:value.get('client') is False,'old page closed')
        action('url',url='http://'+selected['authority']+'/marker');action('discover')
        listed=wait(browser,lambda value:len(value.get('choices') or [])==1 and not value.get('querying'),'one currently confirmed fixed provider',15)
        entry=listed['choices'][0];assert entry['node']==provider
        scope=entry['scope'];action('exit',index=0);action('open');ready()
        old=original_scope;original_scope=scope
        return dict(new_scope=old is not None and old!=scope)
    try:
        with selectors.DefaultSelector() as selector:
            selector.register(host.stdout,selectors.EVENT_READ);assert selector.select(10)
        line=host.stdout.readline()
        assert line, 'Host not ready; inspect the isolated host.log without retrying a page request'
        observed=json.loads(line)
        assert observed['id']==identity and observed['addresses']==[], 'strict relay Host must publish no direct IP address'
        bundle=args.root/'BrowserPeerLab.app';executable=bundle/'Contents/MacOS/khor-desktop'
        executable.parent.mkdir(parents=True);executable.symlink_to(args.desktop)
        (bundle/'Contents/Info.plist').write_bytes(plistlib.dumps(dict(CFBundleExecutable='khor-desktop',CFBundleIdentifier='org.khor.rebuild.browser.peer.lab',CFBundleName='Khor Browser Peer Lab',CFBundlePackageType='APPL',NSPrincipalClass='NSApplication')))
        fixture=args.root/'selected.txt';fixture.write_text('physical browser task\n')
        subprocess.run(['open','-n','-o',str(args.root/'gui.stdout'),'--stderr',str(args.root/'gui.stderr'),str(bundle),'--args','--node-data',str(args.root/'absent-node'),'--browser-manager',str(data),'--browser-cache',str(cache),'--open-text',str(fixture),'--acceptance-report',str(report),'--acceptance-commands',str(commands)],check=True,timeout=20)
        initial=wait(state,lambda value:value.get('result') is not None,'physical consumer task');gui_pid=initial['pid']
        original=(initial['active_task'],initial['result'])
        action('show');wait(browser,lambda value:value.get('manager') is True,'chosen local manager')
        started=time.monotonic();choose();status('opened',dict(seconds=round(time.monotonic()-started,3)))
        # A bounded operator-controlled test session. EOF or stop performs only
        # owned cleanup. No command reconnects, reauthorizes or retries itself.
        until=time.monotonic()+900
        with selectors.DefaultSelector() as selector:
            selector.register(sys.stdin,selectors.EVENT_READ)
            while time.monotonic()<until:
                if not selector.select(min(1,until-time.monotonic())):continue
                line=sys.stdin.readline(4097)
                if not line:break
                assert len(line)<=4096
                command=line.strip();started=time.monotonic()
                if command=='stop':break
                if command=='status':status('observed');continue
                if command=='retry':
                    action('retry')
                    # Read fences never resend a navigation. Poll its actual
                    # worker result, rather than accepting the previous Ready.
                    settled=wait(fence,lambda value:value['problem']=='ExitUnconfirmed' or value['content']=='Ready','same original user retry reaches a terminal observation',30)
                    status('retried',dict(worker_problem=settled['problem'],seconds=round(time.monotonic()-started,3)))
                elif command=='choose':status('chosen',choose())
                elif command=='capture':
                    path=args.root/f'controls-{serial}.png';action('capture',path=str(path))
                    wait(browser,lambda value:(value.get('glyph_pixels') or 0)>100,'owned controls pixels')
                    status('captured',dict(image=path.name))
                else:raise RuntimeError('unsupported fixed fixture command')
                current=state();assert (current['active_task'],current['result'])==original
                assert not (args.root/'absent-node').exists() and host.poll() is None
    finally:
        if gui_pid is not None:stop_owned_process(gui_pid,str(report))
        if host.poll() is None:
            host.send_signal(signal.SIGINT)
            try:host.wait(timeout=5)
            except subprocess.TimeoutExpired:host.kill();host.wait(timeout=5)
        stderr.close()


if __name__=='__main__':
    parser=argparse.ArgumentParser()
    for key in ('desktop','route','root','network','manifest'):parser.add_argument('--'+key,type=Path,required=True)
    arguments=parser.parse_args()
    for key,value in vars(arguments).items():setattr(arguments,key,value.resolve())
    main(arguments)
