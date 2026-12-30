"""Pure negative controls, no SDK, App, device, process or network acceptance."""
from copy import deepcopy
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
import ios_discovery as qa

TASK=dict(node='executor',store='store',task='original')
SESSION=dict(id='shell',generation='generation')
RUN=dict(id='run',executor='executor',task_revision=2,input_version='a'*64,
         operation='101',phase='working',artifacts=[])
PROGRESS=dict(task=TASK,revision=2,phase='running',latest_run=RUN)
ACCEPTED=dict(task=TASK,run='run',binding=dict(task=TASK,node='executor',revision=1,
             session='shell',generation='generation'),attempt=dict(revision=2,request='once',operation=101))


def final():
    result=deepcopy(RUN);result['phase']='completed'
    result['artifacts']=[dict(reference=dict(task=TASK,artifact=name,version=name*64),run='run',
        task_revision=2,input_version='a'*64,kind=kind,byte_len=len(qa.BODY))
        for name,kind in [('b','http_response'),('c','text_report')]]
    return result


class NativeDiscoveryControls(unittest.TestCase):
    def test_only_live_working_original_and_exact_native_pins_are_accepted(self):
        self.assertEqual(qa.working(PROGRESS,TASK),RUN)
        qa.accepted_matches(ACCEPTED,TASK,SESSION,RUN)
        for field,value in [('task',dict(TASK,task='replacement')),('revision',3),('phase','results_available'),('latest_run',None)]:
            with self.subTest(field=field),self.assertRaises(RuntimeError):qa.working(dict(PROGRESS,**{field:value}),TASK)
        for field,value in [('executor','other'),('task_revision',1),('phase','completed'),('artifacts',[{}]),('operation','unknown'),('input_version','bad')]:
            with self.subTest(field=field),self.assertRaises(RuntimeError):qa.working(dict(PROGRESS,latest_run=dict(RUN,**{field:value})),TASK)
        for field,value in [('task',dict(TASK,task='other')),('run','other'),('binding',dict(ACCEPTED['binding'],generation='other')),
                            ('attempt',dict(ACCEPTED['attempt'],operation=102)),('attempt',dict(ACCEPTED['attempt'],operation=True))]:
            with self.subTest(field=field),self.assertRaises(RuntimeError):qa.accepted_matches(dict(ACCEPTED,**{field:value}),TASK,SESSION,RUN)

    def test_original_completion_and_artifacts_cannot_be_substituted(self):
        qa.completed_matches(RUN,final(),TASK)
        for field,value in [('id','replacement'),('executor','other'),('operation','102'),('phase','needs_reconciliation'),('artifacts',[])]:
            with self.subTest(field=field),self.assertRaises(RuntimeError):qa.completed_matches(RUN,dict(final(),**{field:value}),TASK)
        for field,value in [('run','other'),('task_revision',3),('input_version','d'*64),('byte_len',1),('kind','text_report'),
                            ('reference',dict(task=dict(TASK,task='other'),artifact='b',version='b'*64))]:
            wrong=final();wrong['artifacts'][0][field]=value
            with self.subTest(field=field),self.assertRaises(RuntimeError):qa.completed_matches(RUN,wrong,TASK)

    def test_duplicate_and_malformed_versioned_artifact_are_not_completion(self):
        for mutate in ('duplicate','version'):
            wrong=final()
            if mutate=='duplicate':wrong['artifacts'][1]=wrong['artifacts'][0]
            else:wrong['artifacts'][0]['reference']['version']='not-versioned'
            with self.subTest(mutate=mutate),self.assertRaises(RuntimeError):qa.completed_matches(RUN,wrong,TASK)

    def test_deadline_never_restarts_and_duplicate_get_is_failure(self):
        qa.original_hold([10],['/detached'],21.999)
        for started,calls,now in [([10],['/detached'],22),([10],['/detached'],9),([],[],10),
                                  ([10,11],['/detached','/detached'],11),([10],['/other'],11)]:
            with self.subTest(now=now),self.assertRaises(RuntimeError):qa.original_hold(started,calls,now)

    def test_operator_can_supply_only_empty_attestation_and_exact_recovery_locator(self):
        qa.recovered_locator(json.dumps(TASK)+'\nrun',TASK,'run')
        for text in ['PASS',json.dumps(dict(passed=True)),json.dumps(TASK)+'\nother',
                     json.dumps(dict(TASK,grant='forbidden'))+'\nrun']:
            with self.subTest(text=text),self.assertRaises((RuntimeError,ValueError)):qa.recovered_locator(text,TASK,'run')
        with tempfile.TemporaryDirectory() as directory:
            root=Path(directory);path=root/'operator-offline';path.touch(mode=0o600)
            with patch.object(qa,'wait_checkpoint'):
                qa.checkpoint(root,'operator-offline',1)
                path.write_text('PASS')
                with self.assertRaises(RuntimeError):qa.checkpoint(root,'operator-offline',1)
                path.unlink();path.symlink_to(root/'missing')
                with self.assertRaises(RuntimeError):qa.absent(path)

    def test_coordinator_owner_rpc_cannot_submit_start_bind_prepare_or_approve(self):
        for action in ['submit','start','revise','bind_session','coordination','reconcile']:
            with self.subTest(action=action),self.assertRaises(RuntimeError):qa.owner_action(dict(op=action))
        for action in qa.OWNER_ACTIONS:self.assertEqual(qa.owner_action(dict(op=action)),dict(op=action))

    def test_existing_desktop_guard_rejects_handoff_locator_and_unconfirmed_empty(self):
        ready=dict(event='ready',node='executor',hint='relay',creator_offline=True)
        qa.desktop.validate_ready(ready,'reader',True)
        for key in ['task','run','locator','binding','token']:
            with self.subTest(key=key),self.assertRaises(ValueError):qa.desktop.validate_ready(dict(ready,**{key:'forbidden'}),'reader',True)
        self.assertFalse(qa.desktop.confirmed_listing(dict(discovered_tasks=0,discovering=False),0))
        self.assertFalse(qa.desktop.denied_preview(dict(preview=False,phase='completed',checking=False)))

    def test_native_observation_is_bounded_regular_owned_and_not_a_controller_result(self):
        with tempfile.TemporaryDirectory() as directory:
            path=Path(directory)/'native.json';path.write_text(json.dumps(ACCEPTED));path.chmod(0o644)
            self.assertEqual(qa.native_json(path),ACCEPTED)
            path.write_text('x'*16385)
            with self.assertRaises(RuntimeError):qa.native_json(path)
            path.unlink();path.symlink_to(Path(directory)/'missing')
            with self.assertRaises(OSError):qa.native_json(path)

    def test_failure_report_never_exports_arbitrary_error_text(self):
        result=qa.report_failure(RuntimeError('private body token identity path'))
        self.assertEqual(result,dict(event='failed',kind='RuntimeError',phase=qa.STAGE))
        self.assertNotIn('private',json.dumps(result))
        with patch.object(qa,'FAILED_STAGE','native_start'),patch.object(qa,'STAGE','cleanup'):
            self.assertEqual(qa.report_failure(RuntimeError('private'))['phase'],'native_start')


if __name__=='__main__':unittest.main()
