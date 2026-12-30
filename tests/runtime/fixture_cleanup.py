"""Own fresh-fixture cleanup through the ordinary authenticated Node CLI only."""
import json
import fcntl
import os
from pathlib import Path
import re
import stat
import subprocess
import sys
import time
# Keep this fixture independently loadable by spec_from_file_location and
# single-file test staging. The optional summary reader imports these definitions.
STAGES=frozenset('scope owner_stop owner_quiesce owner_lock recovery_start recovery_ready binding receipt process_identity tail_read end final_read process_exit recovery_stop recovery_wait report_publish udp_restore child_stop runtime_gate_close dispatch_observation relay_gate_close mapping_close mapping_file_close'.split())
ERRORS=frozenset('AssertionError TimeoutError RuntimeError BrokenPipeError OSError ValueError KeyError IndexError FileNotFoundError PermissionError ProcessLookupError TimeoutExpired OtherError'.split())


def note_failure(report, stage, error):
    # Preserve the original failure list and therefore every existing verdict.
    report['failures'].append(type(error).__name__)
    details=report.setdefault('failure_details',[])
    if len(details)<64:
        name=type(error).__name__
        details.append({'stage':stage if stage in STAGES else 'scope',
                        'error':name if name in ERRORS else 'OtherError'})


def safe_failure_details(report):
    # Reports can come from nested fixtures. Export only the same finite enums,
    # never arbitrary fields, exception text, paths, DTOs or process identity.
    details=report.get('failure_details')
    if not isinstance(details,list):return []
    return [{'stage':entry['stage'],'error':entry['error']} for entry in details[:64]
        if isinstance(entry,dict) and isinstance(entry.get('stage'),str) and entry['stage'] in STAGES
        and isinstance(entry.get('error'),str) and entry['error'] in ERRORS]


class FixtureCleanup:
    def __init__(self, runtime, node, host, *, anchor=None):
        self.root=Path(runtime).absolute()
        self.anchor=Path(anchor or runtime).absolute()
        self.relative=self.root.relative_to(self.anchor)
        self.identity=self._directory(self.anchor)
        self.node,self.host=str(node),str(host)
        self.specs={}
        self.allow_crash_exit=False

    @staticmethod
    def _directory(path):
        info=path.lstat()
        if not stat.S_ISDIR(info.st_mode) or info.st_uid!=os.getuid() or info.st_mode & 0o077:
            raise RuntimeError('unsafe fixture directory')
        return info.st_dev,info.st_ino

    def _scope(self):
        if self._directory(self.anchor)!=self.identity:raise RuntimeError('fixture root replaced')
        current=self.anchor
        for part in self.relative.parts:
            current=current/part;self._directory(current)
        self._directory(self.root)

    @staticmethod
    def _valid_id(value):
        # Match khor_protocol::valid_id exactly. Accepted IDs are ASCII, so its
        # 128-byte bound is also 128 characters; never normalize the caller's ID.
        return isinstance(value,str) and re.fullmatch(r'[A-Za-z0-9-]{1,128}',value) is not None

    def register(self, spec):
        request=spec['request']
        if not self._valid_id(request):
            raise RuntimeError('invalid fixture request')
        copied=json.loads(json.dumps(spec))
        if request in self.specs and self.specs[request]!=copied:raise RuntimeError('fixture request changed')
        if request not in self.specs and len(self.specs)>=64:raise RuntimeError('too many fixture creations')
        self.specs[request]=copied

    @staticmethod
    def _load(path):
        descriptor=os.open(path,os.O_RDONLY|os.O_NOFOLLOW)
        with os.fdopen(descriptor,'rb') as source:
            info=os.fstat(source.fileno())
            if not stat.S_ISREG(info.st_mode) or info.st_uid!=os.getuid() or info.st_mode & 0o077 or info.st_size>262144:
                raise RuntimeError('unsafe fixture record')
            return json.loads(source.read(262145))

    def _binding(self, request, spec):
        self._scope()
        self._directory(self.root/'creates');self._directory(self.root/'sessions')
        try:saved,session=self._load(self.root/'creates'/request)
        except FileNotFoundError:return None
        if saved!=spec or not self._valid_id(session):
            raise RuntimeError('fixture creation binding mismatch')
        directory=self.root/'sessions'/session
        self._directory(directory)
        if self._load(directory/'start.json')!=spec:raise RuntimeError('fixture start binding mismatch')
        return session

    def _invoke(self, action, timeout):
        result=subprocess.run([self.node,'request',str(self.root),json.dumps(action)],
                              capture_output=True,timeout=timeout)
        # Never include captured output, DTOs, paths or identities in errors.
        if result.returncode:raise RuntimeError('fixture Node request refused')
        reply=json.loads(result.stdout)
        if reply.get('ok') is not True:raise RuntimeError('fixture Node request not confirmed')
        return reply['value']

    @staticmethod
    def _stamp(pid):
        if type(pid) is not int or pid<=0:raise RuntimeError('invalid fixture process')
        try:raw=(Path('/proc')/str(pid)/'stat').read_text()
        except (FileNotFoundError,ProcessLookupError):
            # Linux can open proc/stat successfully and then return ESRCH on
            # read after the owned process exits. This error alone is not exit
            # proof: first verify procfs, then independently prove PID absence.
            if pid==os.getpid() or FixtureCleanup._stamp(os.getpid()) is None:
                raise RuntimeError('procfs unavailable') from None
            try:(Path('/proc')/str(pid)).lstat()
            except FileNotFoundError:return None
            raise RuntimeError('fixture process exit not verified') from None
        head,separator,tail=raw.rpartition(') ')
        fields=tail.split()
        if (len(raw)>4096 or not separator or not head.startswith(str(pid)+' (')
                or len(fields)<20 or not fields[19].isdigit() or int(fields[19])<=0):
            raise RuntimeError('invalid fixture proc identity')
        return None if fields[0]=='Z' else fields[19]

    def _save(self, report, path):
        # An unsafe/replaced root must not redirect even the scalar report.
        if self._directory(self.anchor)!=self.identity:raise RuntimeError('fixture root replaced')
        path=Path(path)
        if path.parent not in (self.anchor,self.root):raise RuntimeError('report outside fixture')
        if path.parent==self.root:self._scope()
        fd=os.open(path,os.O_WRONLY|os.O_CREAT|os.O_EXCL|os.O_NOFOLLOW,0o600)
        with os.fdopen(fd,'w') as output:output.write(json.dumps(report)+'\n')

    def publish(self, report, path):
        try:self._save(report,path)
        except Exception as error:note_failure(report,'report_publish',error)
        if report['failures']:
            details=safe_failure_details(report)
            print(json.dumps({'fixture_cleanup_failed':True,'confirmed':report['confirmed'],
                              'ended':report['ended'],'failure_count':len(report['failures']),
                              'failure_details':details,
                              'unclassified_failure_count':max(0,len(report['failures'])-len(details))}),file=sys.stderr)

    def cleanup(self, timeout=12):
        report=dict(registered=len(self.specs),confirmed=0,ended=0,not_accepted=0,
                    host_exit_observation='linux_owned_pid_only' if sys.platform.startswith('linux') else 'unknown',failures=[])
        if not self.specs:return report
        process=None
        stage='scope'
        deadline=time.monotonic()+timeout
        def remaining():
            left=deadline-time.monotonic()
            if left<=0:raise TimeoutError('fixture cleanup deadline')
            return min(left,4)
        try:
            try:self._scope()
            except FileNotFoundError:
                # A missing nested runtime means no Node was started there.
                # A replaced/missing anchor is never treated as an empty runtime.
                if self._directory(self.anchor)!=self.identity:raise RuntimeError('fixture root replaced')
                return report
            # Stop only this isolated Runtime through its normal authenticated API.
            # This quiesces unacknowledged Create before rediscovering its record.
            stage='owner_stop'
            try:
                self._invoke('Stop',remaining())
                stage='owner_quiesce'
                while True:
                    try:self._invoke('Ping',remaining())
                    except (OSError,RuntimeError,ValueError):break
                    remaining();time.sleep(.02)
            except (OSError,RuntimeError,ValueError):pass
            stage='scope'
            self._scope()
            # Prove the former Node released its own private ownership lock;
            # a failed Stop alone cannot establish quiescence.
            stage='owner_lock'
            descriptor=os.open(self.root/'node.lock',os.O_RDWR|os.O_CREAT|os.O_NOFOLLOW,0o600)
            try:
                info=os.fstat(descriptor)
                if not stat.S_ISREG(info.st_mode) or info.st_uid!=os.getuid() or info.st_mode & 0o077:
                    raise RuntimeError('unsafe fixture Node lock')
                while True:
                    try:fcntl.flock(descriptor,fcntl.LOCK_EX|fcntl.LOCK_NB);break
                    except BlockingIOError:remaining();time.sleep(.02)
                fcntl.flock(descriptor,fcntl.LOCK_UN)
            finally:os.close(descriptor)
            stage='recovery_start'
            process=subprocess.Popen([self.node,'serve',str(self.root),self.host],
                                     stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
            stage='recovery_ready'
            while True:
                try:self._invoke('Ping',remaining());break
                except (OSError,RuntimeError,ValueError):
                    remaining();time.sleep(.02)
            for request,spec in self.specs.items():
                try:
                    stage='binding'
                    session_id=self._binding(request,spec)
                    if session_id is None:report['not_accepted']+=1;continue
                    stage='receipt'
                    while True:
                        receipt=self._invoke({'CreateReceipt':{'request':request}},remaining())
                        if receipt.get('request')!=request:raise RuntimeError('fixture receipt mismatch')
                        if receipt.get('state')=='confirmed':break
                        if receipt.get('state') not in ('unknown','not_found'):raise RuntimeError('fixture receipt invalid')
                        remaining();time.sleep(.02)
                    session=receipt['session']
                    if session.get('id')!=session_id or not isinstance(session.get('generation'),str) or not session['generation']:
                        raise RuntimeError('fixture session mismatch')
                    stage='process_identity'
                    stamps={key:self._stamp(session[key]) for key in ('host_pid','shell_pid')} if sys.platform.startswith('linux') else {}
                    report['confirmed']+=1
                    target=dict(session=session_id,generation=session['generation'])
                    self._scope()
                    # Probe the tail rather than draining retained output through
                    # dozens of CLI processes. EOF still requires a final Read,
                    # followed by independent original-process exit proof.
                    cursor=(1 << 64)-1
                    stage='tail_read'
                    try:output=self._invoke({'Read':dict(target,cursor=cursor)},remaining())
                    except (OSError,RuntimeError,ValueError):output={}
                    stage='end'
                    try:self._invoke({'End':target},remaining())
                    except (OSError,RuntimeError,ValueError):
                        original_host_gone=(self._stamp(session['host_pid'])!=stamps['host_pid'] or stamps['host_pid'] is None) if stamps else True
                        if not original_host_gone:raise
                    stage='final_read'
                    while output.get('exited') is not True:
                        # A crashed Host cannot publish a final Read. Linux can
                        # instead prove both recorded processes are gone.
                        if self.allow_crash_exit and stamps:
                            # Missing/unreadable procfs is not evidence of exit.
                            if self._stamp(os.getpid()) is None:raise RuntimeError('procfs unavailable')
                            if all(self._stamp(session[key]) is None for key in stamps):
                                report['intentional_crash_exit_confirmed']=True
                                break
                        try:output=self._invoke({'Read':dict(target,cursor=cursor)},remaining())
                        except (OSError,RuntimeError,ValueError):output={}
                        if output.get('exited') is not True:remaining();time.sleep(.02)
                    stage='process_exit'
                    while any(self._stamp(session[key])==stamp and stamp is not None for key,stamp in stamps.items()):
                        remaining();time.sleep(.02)
                    report['ended']+=1
                except Exception as error:note_failure(report,stage,error)
        except Exception as error:note_failure(report,stage,error)
        finally:
            if process is not None:
                try:self._scope();self._invoke('Stop',remaining())
                except Exception as error:note_failure(report,'recovery_stop',error)
                try:
                    try:process.wait(timeout=4)
                    except subprocess.TimeoutExpired:
                        # Our Popen handle, never a reopened/scanned PID.
                        process.terminate()
                        try:process.wait(timeout=2)
                        except subprocess.TimeoutExpired:process.kill();process.wait(timeout=2)
                    if type(process.returncode) is int:report['owned_node_exit']=process.returncode
                except Exception as error:note_failure(report,'recovery_wait',error)
        return report


def require_cleanup(report):
    if report['failures']:raise RuntimeError('isolated fixture cleanup not confirmed')
