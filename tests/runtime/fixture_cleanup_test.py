"""Synthetic public-API cleanup controls; no product binaries or process signals."""
import json
import ast
import contextlib
import io
import fcntl
import os
import errno
from pathlib import Path
import tempfile
import unittest
from unittest.mock import Mock,patch
from fixture_cleanup import FixtureCleanup,require_cleanup,note_failure


class CleanupTests(unittest.TestCase):
    @staticmethod
    def proc_stat(pid):
        fields=['1']*20;fields[0]='S';fields[19]='12345'
        return str(pid)+' (synthetic) '+' '.join(fields)

    def test_proc_read_exit_race_requires_live_procfs_and_absent_pid_directory(self):
        own=os.getpid();target=own+1000000
        def read(path,*args,**kwargs):
            if path==Path('/proc')/str(target)/'stat':raise ProcessLookupError(errno.ESRCH,'PRIVATE_SENTINEL')
            self.assertEqual(path,Path('/proc')/str(own)/'stat')
            return self.proc_stat(own)
        with patch('fixture_cleanup.Path.read_text',read),patch('fixture_cleanup.Path.lstat',side_effect=FileNotFoundError):
            self.assertIsNone(FixtureCleanup._stamp(target))

    def test_proc_error_never_proves_exit_if_pid_directory_still_exists(self):
        own=os.getpid();target=own+1000000
        for error in (FileNotFoundError(),ProcessLookupError(errno.ESRCH,'PRIVATE_SENTINEL')):
            def read(path,*args,**kwargs):
                if path==Path('/proc')/str(target)/'stat':raise error
                return self.proc_stat(own)
            with patch('fixture_cleanup.Path.read_text',read),patch('fixture_cleanup.Path.lstat',return_value=Mock()):
                with self.assertRaises((RuntimeError,ProcessLookupError)):FixtureCleanup._stamp(target)

    def test_missing_procfs_is_not_process_exit_proof(self):
        target=os.getpid()+1000000
        with patch('fixture_cleanup.Path.read_text',side_effect=FileNotFoundError),patch('fixture_cleanup.Path.lstat',side_effect=FileNotFoundError):
            with self.assertRaises(RuntimeError):FixtureCleanup._stamp(target)

    def test_proc_permissions_and_wrong_or_malformed_identity_stay_failed(self):
        target=os.getpid()+1000000
        with patch('fixture_cleanup.Path.read_text',side_effect=PermissionError('PRIVATE_SENTINEL')):
            with self.assertRaises(PermissionError):FixtureCleanup._stamp(target)
        for raw in (self.proc_stat(target+1),'malformed',self.proc_stat(target).replace('12345','0')):
            with self.subTest(kind='identity'),patch('fixture_cleanup.Path.read_text',return_value=raw):
                with self.assertRaises(RuntimeError):FixtureCleanup._stamp(target)
    def test_publish_keeps_the_existing_safe_failure_stage_visible(self):
        with tempfile.TemporaryDirectory() as parent:
            fixture,_=self.fixture(parent)
            report=dict(registered=2,confirmed=2,ended=1,failures=[])
            note_failure(report,'process_exit',ProcessLookupError('PRIVATE_SENTINEL'))
            output=io.StringIO()
            with contextlib.redirect_stderr(output):fixture.publish(report,fixture.root/'fixture-cleanup.json')
            summary=json.loads(output.getvalue())
            self.assertEqual(summary['failure_details'],[dict(stage='process_exit',error='ProcessLookupError')])
            self.assertEqual((summary['confirmed'],summary['ended'],summary['failure_count']),(2,1,1))
            self.assertNotIn('PRIVATE_SENTINEL',output.getvalue())
            with self.assertRaises(RuntimeError):require_cleanup(report)

    def test_publish_summary_does_not_forward_arbitrary_details(self):
        with tempfile.TemporaryDirectory() as parent:
            fixture,_=self.fixture(parent)
            report=dict(confirmed=2,ended=1,failures=['PRIVATE_SENTINEL'],failure_details=[
                dict(stage='end',error='RuntimeError',body='PRIVATE_SENTINEL'),
                dict(stage='PRIVATE_SENTINEL',error='RuntimeError'),
                dict(stage='end',error='PRIVATE_SENTINEL'),dict(stage=[],error={})])
            output=io.StringIO()
            with contextlib.redirect_stderr(output):fixture.publish(report,fixture.root/'fixture-cleanup.json')
            summary=json.loads(output.getvalue())
            self.assertEqual(summary['failure_details'],[dict(stage='end',error='RuntimeError')])
            self.assertNotIn('PRIVATE_SENTINEL',output.getvalue())
    def fixture(self,parent):
        root=Path(parent)/'runtime';root.mkdir(mode=0o700)
        fixture=FixtureCleanup(root,'synthetic-node','synthetic-host')
        spec=dict(request='original',cwd=str(root),program='/bin/sh',args=['-i'])
        fixture.register(spec)
        for directory in (root/'creates',root/'sessions',root/'sessions'/'synthetic'):
            directory.mkdir(mode=0o700)
        for path,value in ((root/'creates'/'original',[spec,'synthetic']),
                           (root/'sessions'/'synthetic'/'start.json',spec)):
            path.write_text(json.dumps(value));path.chmod(0o600)
        return fixture,spec

    def test_registration_uses_protocol_valid_id_without_normalization(self):
        # khor_protocol::valid_id: ASCII alphanumeric or '-', 1..=128 bytes.
        with tempfile.TemporaryDirectory() as parent:
            fixture,spec=self.fixture(parent)
            for request in ('A','z','0','-','Az09-hyphen','a'*128):
                candidate=dict(spec,request=request)
                fixture.register(candidate)
                self.assertEqual(fixture.specs[request],candidate)
            before=dict(fixture.specs)
            for request in ('has_underscore','_', '', 'a'*129, 'a/b', '..', 'a.b',
                            'é', '全角', 'a\n', 'a\x00', 1, True, None, [], {}):
                with self.subTest(request=request),self.assertRaises(RuntimeError):
                    fixture.register(dict(spec,request=request))
                self.assertEqual(fixture.specs,before)

    def test_caller_invalid_request_cannot_be_registered_or_dispatched(self):
        from verify import Lab
        with tempfile.TemporaryDirectory() as parent:
            lab=Lab(Path(parent)/'lab',Path('synthetic-node'),Path('synthetic-host'))
            with patch.object(lab,'endpoint',side_effect=AssertionError('invalid request reached dispatch')) as endpoint:
                with self.assertRaises(RuntimeError):lab.create('invalid_request')
                self.assertFalse(endpoint.called)
            self.assertEqual(lab.fixture_cleanup.specs,{})

    def test_creation_record_session_id_has_the_same_protocol_boundary(self):
        with tempfile.TemporaryDirectory() as parent:
            fixture,spec=self.fixture(parent)
            session='synthetic_underscore'
            directory=fixture.root/'sessions'/session
            directory.mkdir(mode=0o700)
            path=directory/'start.json';path.write_text(json.dumps(spec));path.chmod(0o600)
            record=fixture.root/'creates'/'original'
            record.write_text(json.dumps([spec,session]));record.chmod(0o600)
            with self.assertRaises(RuntimeError):fixture._binding('original',spec)

    def run_case(self,fixture,*,pending=False,refuse=False,crashed=False,residual=False,allow_crash=True,proc_missing=False):
        calls=[];state={'live':True,'stopped':False,'reads':0,'queries':0}
        def invoke(action,timeout):
            self.assertGreater(timeout,0);calls.append(action)
            if action=='Stop':state['stopped']=True;return 'stopped'
            if action=='Ping':
                if state['stopped'] and calls.count('Ping')==1:raise OSError('stopped')
                return 'pong'
            if 'CreateReceipt' in action:
                state['queries']+=1
                if pending and state['queries']==1:return dict(request='original',state='unknown')
                return dict(request='original',state='confirmed',session=dict(id='synthetic',generation='generation',host_pid=123,shell_pid=124))
            if 'End' in action:
                if refuse:raise RuntimeError('refused')
                state['live']=False;return 'ended'
            if 'Read' in action:return dict(exited=not state['live'],next=0)
            self.fail('unexpected API')
        fixture._invoke=invoke
        fixture.allow_crash_exit=crashed and allow_crash
        fixture._stamp=lambda pid:None if proc_missing else 'original' if pid==os.getpid() or (residual and pid==124) or (state['live'] and not crashed) else None
        if crashed:
            original=fixture._invoke
            def crash_invoke(action,timeout):
                if isinstance(action,dict) and ('Read' in action or 'End' in action):raise RuntimeError('Host gone')
                return original(action,timeout)
            fixture._invoke=crash_invoke
        process=Mock()
        with patch('fixture_cleanup.subprocess.Popen',return_value=process) as launch, patch('fixture_cleanup.sys.platform','linux'):
            report=fixture.cleanup(timeout=.05 if residual or (crashed and not allow_crash) else 12)
        return report,calls,launch

    def test_retained_replay_does_not_consume_cleanup_deadline(self):
        with tempfile.TemporaryDirectory() as parent:
            fixture,_=self.fixture(parent)
            original=self.run_case
            invoke_clock=[0.0]
            # Model the real 1 MiB retained snapshot: bounded 16 KiB replies,
            # EOF only at its tail. CLI startup costs are charged deterministically.
            def clock():return invoke_clock[0]
            original_cleanup=fixture.cleanup
            def cleanup(*args,**kwargs):
                invoke=fixture._invoke
                def retained(action,timeout):
                    invoke_clock[0]+=.25
                    if isinstance(action,dict) and 'Read' in action:
                        cursor=action['Read']['cursor']
                        end=1024*1024
                        next_cursor=min(cursor+16384,end)
                        return dict(next=next_cursor,exited=next_cursor==end)
                    return invoke(action,timeout)
                fixture._invoke=retained
                return original_cleanup(*args,**kwargs)
            fixture.cleanup=cleanup
            with patch('fixture_cleanup.time.monotonic',side_effect=clock),patch('fixture_cleanup.time.sleep'):
                report,calls,_=original(fixture)
            require_cleanup(report)
            self.assertEqual(report['ended'],1)

    def test_unacknowledged_create_uses_original_receipt_then_end(self):
        with tempfile.TemporaryDirectory() as parent:
            fixture,_=self.fixture(parent)
            report,calls,launch=self.run_case(fixture,pending=True)
            require_cleanup(report)
            self.assertEqual(report['ended'],1)
            self.assertEqual(sum(isinstance(action,dict) and 'End' in action for action in calls),1)
            self.assertFalse(any(isinstance(action,dict) and ('Create' in action or 'Input' in action) for action in calls))
            self.assertEqual(launch.call_count,1)
            self.assertFalse(launch.return_value.terminate.called)

    def test_crash_without_final_read_requires_both_processes_gone(self):
        with tempfile.TemporaryDirectory() as parent:
            fixture,_=self.fixture(parent)
            report,_,_=self.run_case(fixture,crashed=True)
            require_cleanup(report)
            self.assertEqual(report['ended'],1)
            self.assertTrue(report['intentional_crash_exit_confirmed'])

    def test_crashed_host_with_live_shell_is_failure(self):
        with tempfile.TemporaryDirectory() as parent:
            fixture,_=self.fixture(parent)
            report,_,_=self.run_case(fixture,crashed=True,residual=True)
            self.assertEqual(report['ended'],0)
            with self.assertRaises(RuntimeError):require_cleanup(report)

    def test_unapproved_crash_still_requires_final_read(self):
        with tempfile.TemporaryDirectory() as parent:
            fixture,_=self.fixture(parent)
            report,_,_=self.run_case(fixture,crashed=True,allow_crash=False)
            self.assertEqual(report['ended'],0)
            with self.assertRaises(RuntimeError):require_cleanup(report)

    def test_crash_requires_readable_procfs(self):
        with tempfile.TemporaryDirectory() as parent:
            fixture,_=self.fixture(parent)
            report,_,_=self.run_case(fixture,crashed=True,proc_missing=True)
            self.assertEqual(report['ended'],0)
            self.assertNotIn('intentional_crash_exit_confirmed',report)
            with self.assertRaises(RuntimeError):require_cleanup(report)

    def test_end_refusal_is_explicit_not_success(self):
        with tempfile.TemporaryDirectory() as parent:
            fixture,_=self.fixture(parent)
            report,_,_=self.run_case(fixture,refuse=True)
            self.assertEqual(report['ended'],0)
            with self.assertRaises(RuntimeError):require_cleanup(report)

    def test_cross_run_or_modified_binding_never_sends_end(self):
        for mutation in ('spec','symlink','root'):
            with tempfile.TemporaryDirectory() as parent:
                fixture,spec=self.fixture(parent)
                if mutation=='spec':
                    path=fixture.root/'creates'/'original'
                    path.write_text(json.dumps([dict(spec,request='other'),'synthetic']))
                elif mutation=='symlink':
                    path=fixture.root/'sessions'/'synthetic'/'start.json'
                    other=fixture.root/'other';other.write_text(path.read_text());other.chmod(0o600)
                    path.unlink();path.symlink_to(other)
                else:
                    fixture.root.rename(Path(parent)/'original-runtime');fixture.root.mkdir(mode=0o700)
                report,calls,_=self.run_case(fixture)
                self.assertTrue(report['failures'])
                self.assertFalse(any(isinstance(action,dict) and 'End' in action for action in calls))

    def test_live_owner_lock_blocks_recovery_node_and_end(self):
        with tempfile.TemporaryDirectory() as parent:
            fixture,_=self.fixture(parent)
            descriptor=os.open(fixture.root/'node.lock',os.O_RDWR|os.O_CREAT,0o600)
            fcntl.flock(descriptor,fcntl.LOCK_EX)
            def invoke(action,timeout):
                if action=='Stop':return 'stopping'
                raise OSError('no listener')
            fixture._invoke=invoke
            try:
                with patch('fixture_cleanup.subprocess.Popen') as launch:
                    report=fixture.cleanup(timeout=.01)
                    self.assertFalse(launch.called)
                self.assertEqual(report['ended'],0)
                self.assertTrue(report['failures'])
            finally:os.close(descriptor)

    def test_lab_registers_create_before_missing_endpoint_and_preserves_failure(self):
        from verify import Lab
        with tempfile.TemporaryDirectory() as parent:
            lab=Lab(Path(parent)/'lab',Path('synthetic-node'),Path('synthetic-host'))
            with self.assertRaises(FileNotFoundError):lab.create('unacknowledged')
            self.assertEqual(list(lab.fixture_cleanup.specs),['unacknowledged'])
            failed=dict(confirmed=0,ended=0,failures=['RuntimeError'])
            with patch.object(lab.fixture_cleanup,'cleanup',return_value=failed):
                try:raise ValueError('original failure')
                except ValueError:
                    lab.cleanup()
                    import sys
                    self.assertIs(sys.exc_info()[0],ValueError)
            self.assertTrue((lab.root/'fixture-cleanup.json').exists())

    def test_real_inner_and_outer_report_calls_write_separate_receipts(self):
        with tempfile.TemporaryDirectory() as parent:
            outer_root=Path(parent)/'outer';outer_root.mkdir(mode=0o700)
            runtime_parent=outer_root/'runtime';runtime_parent.mkdir(mode=0o700)
            runtime=runtime_parent/'runtime';runtime.mkdir(mode=0o700)
            logs=outer_root/'logs';logs.mkdir(mode=0o700)
            inner=FixtureCleanup(runtime,'synthetic-node','synthetic-host')
            outer=FixtureCleanup(runtime,'synthetic-node','synthetic-host',anchor=outer_root)
            inner_report=dict(registered=1,confirmed=1,ended=0,failures=['TimeoutError'])
            outer_report=dict(registered=1,confirmed=1,ended=1,failures=[])
            recovery=Path(__file__).resolve().parents[1]/'recovery'
            for filename,fixture,report,root in (
                ('verify.py',inner,inner_report,logs),
                ('receipt_startup.py',outer,outer_report,outer_root)):
                # Execute the actual production call with real private roots and
                # real atomic/exclusive report creation, rather than text matching.
                tree=ast.parse((recovery/filename).read_text())
                calls=[node for node in ast.walk(tree) if isinstance(node,ast.Call) and isinstance(node.func,ast.Attribute) and node.func.attr=='publish']
                self.assertEqual(len(calls),1)
                with contextlib.redirect_stderr(io.StringIO()):
                    exec(compile(ast.fix_missing_locations(ast.Module(body=[ast.Expr(calls[0])],type_ignores=[])),'report-call','exec'),
                         dict(fixture_cleanup=fixture,cleanup_report=report,root=root))
            inside=runtime/'fixture-cleanup.json';outside=outer_root/'fixture-cleanup.json'
            self.assertEqual(json.loads(inside.read_text()),inner_report)
            self.assertEqual(json.loads(outside.read_text()),outer_report)
            self.assertFalse((logs/'fixture-cleanup.json').exists())
            self.assertEqual(inner_report['failures'],['TimeoutError'])
            self.assertEqual(outer_report['failures'],[])
            with self.assertRaises(RuntimeError):require_cleanup(inner_report)
            require_cleanup(outer_report)
            # Execute the real final outer check too: expected business failure
            # must not make a failed/missing inner cleanup acceptable.
            tree=ast.parse((recovery/'receipt_startup.py').read_text())
            guard=next(node for node in tree.body if isinstance(node,ast.If) and isinstance(node.test,ast.UnaryOp) and isinstance(node.test.operand,ast.Name) and node.test.operand.id=='baseline')
            program=compile(ast.Module(body=[guard],type_ignores=[]),'outer-cleanup-check','exec')
            scope=dict(baseline=False,fixture_cleanup=outer,json=json,require_cleanup=require_cleanup)
            with self.assertRaises(RuntimeError):exec(program,scope)
            inside.unlink()
            with self.assertRaises(RuntimeError):exec(program,scope)
            self.assertEqual(json.loads(outside.read_text()),outer_report)

    def test_report_still_refuses_sibling_log_directory(self):
        with tempfile.TemporaryDirectory() as parent:
            fixture,_=self.fixture(parent)
            logs=Path(parent)/'logs';logs.mkdir(mode=0o700)
            report=dict(confirmed=1,ended=1,failures=[])
            with contextlib.redirect_stderr(io.StringIO()):
                fixture.publish(report,logs/'fixture-cleanup.json')
            self.assertEqual(report['failures'],['RuntimeError'])
            self.assertFalse((logs/'fixture-cleanup.json').exists())
            with self.assertRaises(RuntimeError):require_cleanup(report)

    def test_publish_failure_does_not_replace_original_error(self):
        with tempfile.TemporaryDirectory() as parent:
            fixture,_=self.fixture(parent)
            report=dict(confirmed=0,ended=0,failures=['RuntimeError'])
            with patch.object(fixture,'_save',side_effect=OSError('private details')):
                try:raise ValueError('original')
                except ValueError:
                    fixture.publish(report,fixture.root/'fixture-cleanup.json')
                    import sys
                    self.assertIs(sys.exc_info()[0],ValueError)
            self.assertEqual(report['failures'],['RuntimeError','OSError'])


if __name__=='__main__':unittest.main()
