"""Pure public-reply controls; no product process, network or private evidence."""
from copy import deepcopy
from pathlib import Path
from types import SimpleNamespace
import json
import os
import sys
import tempfile
import unittest
from unittest.mock import patch
import task_context_observer as qa
import task_address_change as driver


REF=dict(node='provider',store='original-store',task='original-task')
BIND=dict(task=REF,revision=1,node='provider',session='original-shell',generation='original-generation')
PROGRESS=dict(task=REF,revision=1,input_version=None,phase='draft',latest_run=None)


def reply(value,state='confirmed'):return dict(state=state,value=value)


def context(visible=True):
    return reply(dict(progress=deepcopy(PROGRESS),plan=None,sessions=[dict(binding=deepcopy(BIND),writable=False)] if visible else []))


class PublicModel(qa.Observer):
    def __init__(self,root):
        path=root/'synthetic-task';path.write_bytes(b'')
        super().__init__(path);self.progress_visible=False;self.grants={};self.actions=[];self.bad_context=None
    def command(self,*args):
        if args[0]=='init':return {'initialized':True}
        raise AssertionError('pure control never executes a public binary')
    def peer_call(self,*args):
        if args[0]=='init':return [dict(id='creator' if args[1].name=='task-creator' else 'reader')]
        if args[0]=='grant-terminal':self.grants[args[3]]=args[5]
        elif args[0]=='revoke-terminal':self.grants.pop(args[2],None)
        elif args[0]!='pair':raise AssertionError('unexpected synthetic operation')
        return []
    def action(self,role,action,admin=False):
        self.actions.append((role.name,deepcopy(action),admin))
        op=action['op']
        if op=='info':return reply(dict(identity=dict(generation='original-store')))
        if op=='submit':return reply(dict(progress=deepcopy(PROGRESS)))
        if op=='bind_session':
            self._test.assertEqual(action['binding'],BIND);return reply(deepcopy(BIND))
        self._test.assertEqual(action['task'],REF)
        if op=='progress_access':
            self._test.assertTrue(admin);self._test.assertEqual(role,self.provider)
            self.progress_visible=action['allowed'];return reply(dict(updated=True))
        creator=role==self.creator
        if not admin and not self.progress_visible:return reply(None,'denied')
        if op=='context':
            if self.bad_context is not None and not creator and self.report['original_context_before']:
                return self.bad_context
            if creator or admin:return reply(dict(progress=deepcopy(PROGRESS),plan=None,sessions=[]))
            return context(self.grants.get('reader')=='read')
        if op=='session':
            if not creator or self.grants.get('creator')!='read' or action['write']:return reply(None,'denied')
            return reply(deepcopy(BIND))
        raise AssertionError('unexpected synthetic public action')


class TaskContextControls(unittest.TestCase):
    def test_full_same_entity_and_independent_permissions_use_no_terminal_input_or_run(self):
        with tempfile.TemporaryDirectory() as directory:
            root=Path(directory);observer=PublicModel(root);observer._test=self
            session=dict(id='original-shell',generation='original-generation')
            observer.prepare(root=root,lab=SimpleNamespace(root=root/'runtime'),session=session,
                provider=root/'provider',provider_id='provider',host='127.0.0.1',peer=observer.peer_call)
            observer.ready('127.0.0.1:1');observer.after_change()
            self.assertTrue(observer.report['passed'])
            self.assertFalse(observer.report['context_uses_changed_terminal_carrier'])
            self.assertEqual(observer.report['task_submissions'],1);self.assertEqual(observer.report['bindings_created'],1)
            self.assertEqual(observer.report['terminal_inputs'],0);self.assertEqual(observer.report['runs_started'],0)
            self.assertEqual(sum(action['op']=='submit' for _,action,_ in observer.actions),1)
            self.assertEqual(sum(action['op']=='bind_session' for _,action,_ in observer.actions),1)
            self.assertFalse(observer.progress_visible)
            self.assertEqual(observer.grants['reader'],'read')
            self.assertEqual(observer.grants['creator'],'read') # Live terminal grant cannot revive old Task visibility.

    def test_denial_is_explicit_not_error_timeout_empty_success_or_foreign_body(self):
        qa.denied(reply(None,'denied'))
        for value in (reply(None),reply({},'denied'),reply(None,'unknown'),reply(None,'unsupported'),
                      {'ok':False},None,reply(None,'rejected')):
            with self.subTest(value=value),self.assertRaises(qa.TaskObservationFailure):qa.denied(value)

    def test_context_pins_original_task_store_revision_session_generation_and_readonly(self):
        self.assertEqual(qa.context(context(),REF,BIND),PROGRESS)
        for mutate in (
            lambda v:v['value']['progress']['task'].update(store='another'),
            lambda v:v['value']['progress'].update(revision=True),
            lambda v:v['value']['progress'].update(phase='working'),
            lambda v:v['value']['progress'].update(latest_run={'id':'replacement'}),
            lambda v:v['value']['sessions'][0]['binding'].update(session='replacement'),
            lambda v:v['value']['sessions'][0]['binding'].update(generation='replacement'),
            lambda v:v['value']['sessions'][0].update(writable=True),
            lambda v:v['value'].update(plan={'goal':'not granted'}),
            lambda v:v.update(state='unknown'),
        ):
            value=context();mutate(value)
            with self.assertRaises(qa.TaskObservationFailure):qa.context(value,REF,BIND,PROGRESS)
        self.assertEqual(qa.context(context(False),REF,BIND,PROGRESS,False),PROGRESS)
        with self.assertRaises(qa.TaskObservationFailure):qa.context(context(False),REF,BIND,PROGRESS)

    def test_late_or_wrong_original_progress_cannot_finish_the_supplement(self):
        for invalid in (reply(None,'unknown'),reply(None,'denied'),context()):
            with tempfile.TemporaryDirectory() as directory:
                root=Path(directory);observer=PublicModel(root);observer._test=self
                observer.prepare(root=root,lab=SimpleNamespace(root=root/'runtime'),session={'id':'original-shell','generation':'original-generation'},
                    provider=root/'provider',provider_id='provider',host='127.0.0.1',peer=observer.peer_call)
                observer.ready('127.0.0.1:1')
                invalid=deepcopy(invalid)
                if invalid['state']=='confirmed':invalid['value']['progress']['revision']=2
                observer.bad_context=invalid
                with self.assertRaises(qa.TaskObservationFailure):observer.after_change()
                self.assertFalse(observer.report['passed'])

    def test_one_public_command_keeps_original_budget_through_json_decode(self):
        with tempfile.TemporaryDirectory() as directory:
            root=Path(directory);binary=root/'owned';binary.write_bytes(b'')
            observer=qa.Observer(binary)
            process=SimpleNamespace(returncode=0,stdout=b'{"state":"confirmed","value":null}')
            with patch.object(qa.subprocess,'run',return_value=process) as run,patch.object(qa.time,'monotonic',side_effect=[0,4.99,5.01]):
                with self.assertRaises(qa.TaskObservationFailure):observer.command('call','fixed')
                run.assert_called_once();self.assertEqual(run.call_args.kwargs['timeout'],5)

    def test_public_action_is_pinned_and_unknown_operation_fails_before_writes(self):
        with tempfile.TemporaryDirectory() as directory:
            root=Path(directory);binary=root/'owned';binary.write_bytes(b'')
            observer=qa.Observer(binary);observer.reference=REF;observer.binding=BIND
            for action in (dict(op='terminal_input'),dict(op='context',task=dict(REF,task='other')),
                           dict(op='session',task=dict(REF,store='other')),dict(op='bind_session',binding=dict(BIND,generation='new'))):
                with self.assertRaises(qa.TaskObservationFailure):observer.action(root,action)
            self.assertEqual(observer.serial,0);self.assertEqual(list(root.iterdir()),[binary])

    def test_actual_action_adapter_preserves_resource_and_owner_boundary(self):
        with tempfile.TemporaryDirectory() as directory:
            root=Path(directory);binary=root/'owned';binary.write_bytes(b'')
            observer=qa.Observer(binary);observer.root=root;observer.reference=REF;observer.binding=BIND
            observer.creator=root/'creator';observer.reader=root/'reader';observer.provider=root/'provider'
            observer.bind='127.0.0.1:0';observer.provider_id='provider';observer.target='127.0.0.1:1'
            action=dict(op='context',task=deepcopy(REF))
            with patch.object(observer,'command',return_value=reply(None,'denied')) as command:
                qa.denied(observer.action(observer.reader,action))
                args=command.call_args.args
                self.assertEqual(args[:5],('call',observer.reader,observer.bind,'provider',observer.target))
                self.assertEqual(json.loads(args[5].read_text()),action)
                self.assertEqual(args[5].stat().st_mode&0o777,0o600)
                self.assertEqual(observer.report['operations'][0]['state'],'denied')
                self.assertEqual(observer.report['operations'][0]['resource'],'original_task')
                with self.assertRaises(qa.TaskObservationFailure):observer.action(observer.reader,action,admin=True)
                self.assertEqual(command.call_count,1)
                self.assertEqual(observer.serial,1)
                observer.action(observer.provider,action,admin=True)
                self.assertEqual(command.call_args.args[:2],('admin',observer.provider))
                self.assertEqual(observer.report['operations'][1]['role'],'owner')

    def test_existing_isolation_launcher_receives_task_binary_without_generic_controller_edits(self):
        with tempfile.TemporaryDirectory() as directory:
            binary=Path(directory)/'owned-task';binary.write_bytes(b'')
            for child in (False,True):
                captured=[];args=['task_address_change.py','--peer','p','--node','n','--host','h','--gate','g','--root','unused',
                    '--change','ipv6-prefix','--case','rebind']
                if child:args+=['--namespace-child']
                else:args+=['--task',str(binary)]
                env={'KHOR_QA_TASK_ADDRESS_BIN':str(binary)} if child else {}
                with patch.dict(os.environ,env,clear=True),patch.object(sys,'argv',args), \
                     patch.object(driver.qa,'__file__',driver.qa.__file__),patch.object(driver.qa,'run_case',driver.qa.run_case), \
                     patch.object(driver.qa,'launch',side_effect=lambda args:captured.append((args.task,os.environ.get('KHOR_QA_TASK_ADDRESS_BIN')))), \
                     patch.object(driver.qa,'child',side_effect=lambda args:captured.append((args.task,os.environ.get('KHOR_QA_TASK_ADDRESS_BIN')))):
                    self.assertEqual(driver.main(),0)
                self.assertEqual(captured,[(binary.resolve(),str(binary) if child else str(binary.resolve()))])

if __name__=='__main__':unittest.main()
