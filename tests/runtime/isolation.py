#!/usr/bin/env python3
"""Real bounded Runtime admission regression. Only this lab's Node/Hosts are signalled."""
import argparse
import concurrent.futures
import json
import os
from pathlib import Path
import signal
import threading
import time
from verify import Lab, wait_for, wire


def main():
    parser=argparse.ArgumentParser()
    parser.add_argument('node',type=Path)
    parser.add_argument('host',type=Path)
    parser.add_argument('root',type=Path)
    parser.add_argument('--case',choices=('paused','history','same-session','saturated'))
    args=parser.parse_args()
    root=args.root.resolve();root.mkdir(mode=0o700);os.umask(0o077)
    rows=[];idle={}
    for mode in ([args.case] if args.case else ('paused','history','same-session','saturated')):
        lab=Lab(root/mode,args.node,args.host)
        os.environ.update(HOME=str(lab.root),ENV='/dev/null',HISTFILE='/dev/null')
        owner=lab.start();paused=None
        peak={'threads':0,'rss_kib':0,'hwm_kib':0};stop=threading.Event()
        def sample():
            try:
                lines=Path('/proc',str(owner.pid),'status').read_text().splitlines()
                values={line.split(':')[0]:int(line.split()[1]) for line in lines if line.startswith(('Threads:','VmRSS:','VmHWM:'))}
                for field,key in [('threads','Threads'),('hwm_kib','VmHWM')]:peak[field]=max(peak[field],values[key])
                rollup=Path('/proc',str(owner.pid),'smaps_rollup').read_text().splitlines()
                rss=next(int(line.split()[1]) for line in rollup if line.startswith('Rss:'))
                peak['rss_kib']=max(peak['rss_kib'],rss)
            except FileNotFoundError:pass
        def monitor():
            while not stop.wait(.005):sample()
        sampler=threading.Thread(target=monitor);sampler.start()
        try:
            lab.ready();endpoint=lab.endpoint()
            def idle_sample():
                status=Path('/proc',str(owner.pid),'status').read_text().splitlines()
                values={line.split(':')[0]:int(line.split()[1]) for line in status if line.startswith(('Threads:','VmRSS:','VmHWM:'))}
                rollup=Path('/proc',str(owner.pid),'smaps_rollup').read_text().splitlines()
                values['Pss']=next(int(line.split()[1]) for line in rollup if line.startswith('Pss:'))
                values['SmapsRss']=next(int(line.split()[1]) for line in rollup if line.startswith('Rss:'))
                return values
            time.sleep(.8)
            idle[mode]={'before':idle_sample()}
            side=lab.create('background');live=lab.create('foreground')
            if mode=='history':
                lab.input(side,1,"head -c 1200000 /dev/zero | tr '\\000' z; printf 'DONE\\n'\n")
                wait_for(lambda:lab.read(side)['gap'])
                lab.input(side,2,"printf 'TAIL\\n'; exit\n")
                final=lab.root/'sessions'/side['id']/'final.json'
                wait_for(final.exists)
                assert final.stat().st_size>4_000_000
                assert lab.call({'History':{'session':side['id']}})['output']['exited']
            def observed(op):
                started=time.monotonic()
                try: reply=wire(endpoint,op)
                except (OSError,RuntimeError) as error:reply={'ok':False,'value':type(error).__name__}
                return reply,(time.monotonic()-started)*1000
            time.sleep(.8)
            idle_threads=len(list(Path('/proc',str(owner.pid),'task').iterdir()))
            assert idle_threads==2, 'blocking workers failed to return to idle'
            target=side if mode=='same-session' else live
            counter=lab.root/'effects';sequence=0
            with concurrent.futures.ThreadPoolExecutor(max_workers=40) as pool:
                for reads in ((40,) if mode=='saturated' else (16,20)):
                    for cycle in range(1 if mode=='saturated' else 3):
                        sequence+=1
                        before=counter.stat().st_size if counter.exists() else 0
                        barrier=threading.Barrier(reads+1)
                        def background():
                            barrier.wait(timeout=5)
                            return observed({'History':{'session':side['id']}} if mode=='history' else {'Read':lab.target(side,cursor=0)})
                        timer=None
                        if mode!='history':
                            paused=side['host_pid'];os.kill(paused,signal.SIGSTOP)
                            wait_for(lambda:Path('/proc',str(paused),'stat').read_text().split(') ')[1].startswith('T'))
                        pending=[pool.submit(background) for _ in range(reads)]
                        barrier.wait(timeout=5)
                        time.sleep(.004 if mode=='history' else .08)
                        if paused:
                            pid=paused
                            timer=threading.Timer(.55,lambda:os.kill(pid,signal.SIGCONT));timer.start()
                        result,elapsed=observed({'Input':lab.target(target,request=str(sequence),bytes=list(f"printf X >> effects; printf 'ACK_%s\\n' \"$(({sequence}+1000))\"\n".encode()))})
                        ping,ping_ms=observed('Ping')
                        receipt,receipt_ms=observed({'Receipt':lab.target(target,request=str(sequence))})
                        history,history_ms=observed({'History':{'session':live['id']}})
                        expected=f'ACK_{sequence+1000}\r\n'.encode()
                        started=time.monotonic()
                        def echo():
                            value=lab.read(target)
                            return value if expected in bytes(value['bytes']) else None
                        wait_for(echo,timeout=1)
                        echo_ms=(time.monotonic()-started)*1000
                        if timer:timer.join(timeout=2)
                        if paused:os.kill(paused,signal.SIGCONT);paused=None
                        read_results=[p.result(timeout=5)[0] for p in pending]
                        metrics=Path('/proc',str(owner.pid),'status').read_text().splitlines()
                        measured={line.split(':')[0]:int(line.split()[1]) for line in metrics if line.startswith(('Threads:','VmRSS:'))}
                        row={'case':mode,'readers':reads,'input_ok':result['ok'],'input_ms':round(elapsed,2),'ping_ok':ping['ok'],'ping_ms':round(ping_ms,2),'receipt_ok':receipt['ok'],'receipt_ms':round(receipt_ms,2),'other_history_ok':history['ok'],'other_history_ms':round(history_ms,2),'echo_ms':round(echo_ms,2),'read_ok':sum(r['ok'] for r in read_results),'read_rejected':sum(not r['ok'] for r in read_results),'node_threads':measured['Threads'],'node_rss_kib':measured['VmRSS'],'peak_node_threads':peak['threads'],'node_hwm_kib':peak['hwm_kib'],'sampled_peak_rss_kib':peak['rss_kib'],'idle_threads':idle_threads}
                        rows.append(row);print(json.dumps(row),flush=True)
                        if mode=='saturated':
                            rejected=[r for r in read_results if not r['ok']]
                            assert rejected and any(r['ok'] for r in read_results)
                            expected=('temporary lane overload; request not accepted','temporary session read overload; request not accepted','node connection limit; request not accepted')
                            assert all(r['value'] in expected for r in rejected),rejected
                            assert history['ok'], 'another session lost its reserved read queue space'
                        else:
                            assert all(r['ok'] for r in read_results), 'ordinary short read burst was not fully served'
                            assert history['ok'], 'ordinary unrelated history was rejected'
                        assert result['ok'], 'foreground Input squeezed out by reads: '+str(result)
                        assert ping['ok'] and receipt['ok'],'foreground query squeezed out by reads'
                        assert elapsed<1500 and ping_ms<1000 and receipt_ms<1000 and history_ms<1000
                        # Query the original token only; never retry a business write.
                        wait_for(lambda:lab.receipt_delivered(target,sequence))
                        wait_for(lambda:counter.exists() and counter.stat().st_size==before+1)
                        assert counter.read_bytes()==b'X'*sequence
                        assert lab.call({'Receipt':lab.target(target,request=str(sequence))})['state']=='delivered'
                        assert peak['threads']<=10 and max(peak['hwm_kib'],peak['rss_kib'])<32768,'admission resource budget exceeded'
                time.sleep(.8)
                sample()
                assert len(list(Path('/proc',str(owner.pid),'task').iterdir()))==2,'workers failed to retire after the burst'
                idle[mode]['after']=idle_sample()
                assert lab.call({'History':{'session':live['id']}})['session']==live
                assert len(list((lab.root/'sessions').glob('*/session.json')))==2
        finally:
            stop.set();sampler.join(timeout=2)
            if paused:os.kill(paused,signal.SIGCONT)
            lab.cleanup()
    (root/'result.json').write_text(json.dumps({'passed':True,'samples':rows,'idle':idle},indent=2)+'\n')


if __name__=='__main__':
    main()
