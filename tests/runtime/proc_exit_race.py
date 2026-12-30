"""One real Linux procfd race using only an owned, cleanly exited child."""
import argparse
import errno
import json
import os
from pathlib import Path
import select
import subprocess
import sys
import time
from unittest.mock import patch
from fixture_cleanup import FixtureCleanup


def probe(expect):
    if not sys.platform.startswith('linux') or not __debug__:
        raise RuntimeError('unoptimized Linux probe required; no skipped acceptance')
    deadline=time.monotonic()+5
    process=None
    observed=[]
    original_read=Path.read_text
    try:
        process=subprocess.Popen([sys.executable,'-I','-S','-c',
            "import sys;print('ready',flush=True);sys.stdin.buffer.read(1)"],
            stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.DEVNULL)
        assert select.select([process.stdout],[],[],max(0,deadline-time.monotonic()))[0]
        assert process.stdout.readline()==b'ready\n'
        before=FixtureCleanup._stamp(process.pid)
        assert before is not None
        target=Path('/proc')/str(process.pid)/'stat'
        def raced_read(path,*args,**kwargs):
            if path!=target:return original_read(path,*args,**kwargs)
            # The fd is opened while the child is provably alive. Reap it
            # normally before read(), without signals or a scanned PID.
            with path.open('r') as stream:
                process.stdin.write(b'x');process.stdin.flush();process.stdin.close()
                assert process.wait(timeout=max(.001,deadline-time.monotonic()))==0
                try:return stream.read()
                except OSError as error:
                    observed.append(error.errno)
                    raise
        outcome='unconfirmed'
        with patch('fixture_cleanup.Path.read_text',raced_read):
            try:
                value=FixtureCleanup._stamp(process.pid)
                outcome='exit_confirmed' if value is None else 'still_present'
            except ProcessLookupError:outcome='proc_read_esrch'
        assert observed==[errno.ESRCH], 'kernel did not reproduce the requested procfd race'
        assert FixtureCleanup._stamp(os.getpid()) is not None
        assert not (Path('/proc')/str(process.pid)).exists()
        expected='proc_read_esrch' if expect=='red' else 'exit_confirmed'
        assert outcome==expected, 'procfd cleanup classification did not match acceptance mode'
        print(json.dumps(dict(scope='owned-procfd-exit-race',kernel_error='ESRCH',
            child_exit=0,procfs_available=True,owned_pid_absent=True,outcome=outcome,expected=expect)))
    finally:
        if process is not None:
            if process.poll() is None:process.kill()
            process.wait(timeout=2)
            if not process.stdin.closed:process.stdin.close()
            process.stdout.close()


if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--expect',choices=('red','green'),required=True)
    probe(parser.parse_args().expect)
