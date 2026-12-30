"""Synthetic Task Context observer, independent of the migrated PTY carrier.

Only existing khor-task/khor-peer application commands. No protocol or routing
implementation, no Task/Run/receipt/result file fabrication.
"""
import json
import os
import subprocess
import time


class TaskObservationFailure(RuntimeError):pass


def require(value):
    if not value:raise TaskObservationFailure('original Task observation unconfirmed')


def confirmed(reply):
    require(type(reply) is dict and reply.get('state')=='confirmed' and 'value' in reply)
    return reply['value']


def denied(reply):
    require(type(reply) is dict and reply.get('state')=='denied' and reply.get('value') is None)


def context(reply,reference,binding,progress=None,visible=True):
    value=confirmed(reply)
    require(type(value) is dict and set(value)=={'progress','plan','sessions'})
    require(binding.get('task')==reference and binding.get('node')==reference.get('node'))
    current=value['progress']
    require(type(current) is dict and set(current)=={'task','revision','input_version','phase','latest_run'}
            and current.get('phase')=='draft' and current.get('task')==reference and type(current.get('revision')) is int
            and current['revision']==binding['revision'] and current.get('latest_run') is None)
    if progress is not None:require(current==progress)
    require(value['plan'] is None) # No body/goal grant is inferred from progress.
    require(value['sessions']==[dict(binding=binding,writable=False)] if visible else value['sessions']==[])
    return current


class Observer:
    def __init__(self,task_binary):
        self.binary=task_binary.resolve(strict=True)
        self.serial=0
        self.report=dict(schema=1,scope='independent_task_observer_not_pty_carrier_migration',
            context_uses_changed_terminal_carrier=False,progress_kind='bound_terminal_without_run',
            task_submissions=0,bindings_created=0,runs_started=0,terminal_inputs=0,
            original_context_before=False,original_context_after=False,
            readonly_binding_confirmed=False,write_binding_denied=False,
            terminal_withdrawal_keeps_progress=False,old_terminal_binding_denied=False,
            restored_read_binding_confirmed=False,progress_withdrawal_denied=False,
            old_binding_denied_with_live_terminal_read=False,paired_info_still_confirmed=False,
            owner_original_progress_unchanged=False,original_store_still_current=False,
            passed=False,operations=[])

    def command(self,*args):
        # One existing application command; no retry, stderr/body publication.
        deadline=time.monotonic()+5
        reply=subprocess.run([str(self.binary),*map(str,args)],capture_output=True,timeout=5)
        require(time.monotonic()<deadline and reply.returncode==0 and len(reply.stdout)<=262144)
        lines=reply.stdout.splitlines();require(len(lines)==1)
        value=json.loads(lines[0])
        require(time.monotonic()<deadline)
        return value

    def action(self,role,action,admin=False):
        require(action.get('op') in {'info','submit','bind_session','progress_access','context','session'})
        if action['op'] in {'progress_access','context','session'}:require(action.get('task')==self.reference)
        if action['op']=='bind_session':require(action.get('binding')==self.binding)
        require(self.serial<64)
        require(role in (self.creator,self.reader,self.provider) and (not admin or role==self.provider))
        self.serial+=1
        path=self.root/('task-action-%d.json'%self.serial)
        fd=os.open(path,os.O_WRONLY|os.O_CREAT|os.O_EXCL,0o600)
        with os.fdopen(fd,'w') as stream:json.dump(action,stream)
        began=time.monotonic_ns();state='failed'
        role_label='owner' if admin else 'creator' if role==self.creator else 'reader'
        try:
            args=('admin',self.provider,path) if admin else ('call',role,self.bind,self.provider_id,self.target,path)
            reply=self.command(*args)
            state=reply.get('state') if type(reply) is dict and reply.get('state') in {'confirmed','denied'} else 'unconfirmed'
        finally:
            self.report['operations'].append(dict(ordinal=self.serial,operation=action['op'],role=role_label,state=state,
                resource='original_store' if action['op']=='info' else 'original_task',elapsed_us=(time.monotonic_ns()-began)//1000))
        return reply

    def prepare(self,*,root,lab,session,provider,provider_id,host,peer):
        self.root=root;self.lab=lab;self.session=session;self.provider=provider
        self.provider_id=provider_id;self.bind='[%s]:0'%host if ':' in host else host+':0';self.peer=peer
        self.creator=root/'task-creator';self.reader=root/'task-reader'
        creator_id,reader_id=[peer('init',store)[0]['id'] for store in (self.creator,self.reader)]
        require(len({creator_id,reader_id,provider_id})==3)
        for store,other in ((self.creator,provider_id),(provider,creator_id),(self.reader,provider_id),(provider,reader_id)):
            peer('pair',store,other)
        self.reader_id=reader_id;self.creator_id=creator_id
        peer('grant-terminal',provider,lab.root,creator_id,session['id'],'write')
        peer('grant-terminal',provider,lab.root,reader_id,session['id'],'read')
        require(self.command('init',provider)=={'initialized':True})

    def server_command(self,bind,runtime):
        return [self.binary,'serve',self.provider,bind,runtime]

    def ready(self,target):
        self.target=target
        info=confirmed(self.action(self.creator,{'op':'info'}))
        self.store=info['identity']['generation']
        submitted=confirmed(self.action(self.creator,dict(op='submit',store=self.store,request='address-original-task',
            definition=dict(goal='Synthetic existing-terminal address continuity',criteria=['original terminal'],
                            execution=dict(node=self.provider_id,capability='terminal')))))
        self.report['task_submissions']+=1
        self.reference=submitted['progress']['task']
        require(self.reference['node']==self.provider_id and self.reference['store']==self.store)
        self.binding=dict(task=self.reference,revision=1,node=self.provider_id,
                          session=self.session['id'],generation=self.session['generation'])
        require(confirmed(self.action(self.creator,dict(op='bind_session',binding=self.binding)))==self.binding)
        self.report['bindings_created']+=1
        self.peer('grant-terminal',self.provider,self.lab.root,self.creator_id,self.session['id'],'read')
        require(confirmed(self.action(self.provider,dict(op='progress_access',task=self.reference,allowed=True),admin=True))=={'updated':True})
        self.progress=context(self.action(self.reader,dict(op='context',task=self.reference)),self.reference,self.binding)
        self.report['original_context_before']=True
        require(confirmed(self.action(self.creator,dict(op='session',task=self.reference,write=False)))==self.binding)
        self.report['readonly_binding_confirmed']=True
        denied(self.action(self.creator,dict(op='session',task=self.reference,write=True)))
        self.report['write_binding_denied']=True

    def after_change(self):
        context(self.action(self.reader,dict(op='context',task=self.reference)),self.reference,self.binding,self.progress)
        self.report['original_context_after']=True
        # Terminal visibility and Task progress are separately authorized.
        self.peer('revoke-terminal',self.provider,self.reader_id,self.session['id'])
        self.peer('revoke-terminal',self.provider,self.creator_id,self.session['id'])
        context(self.action(self.reader,dict(op='context',task=self.reference)),self.reference,self.binding,self.progress,visible=False)
        self.report['terminal_withdrawal_keeps_progress']=True
        denied(self.action(self.creator,dict(op='session',task=self.reference,write=False)))
        self.report['old_terminal_binding_denied']=True
        self.peer('grant-terminal',self.provider,self.lab.root,self.reader_id,self.session['id'],'read')
        self.peer('grant-terminal',self.provider,self.lab.root,self.creator_id,self.session['id'],'read')
        require(confirmed(self.action(self.creator,dict(op='session',task=self.reference,write=False)))==self.binding)
        self.report['restored_read_binding_confirmed']=True
        require(confirmed(self.action(self.provider,dict(op='progress_access',task=self.reference,allowed=False),admin=True))=={'updated':True})
        denied(self.action(self.reader,dict(op='context',task=self.reference)))
        self.report['progress_withdrawal_denied']=True
        denied(self.action(self.creator,dict(op='session',task=self.reference,write=False)))
        self.report['old_binding_denied_with_live_terminal_read']=True
        info=confirmed(self.action(self.reader,{'op':'info'}))
        require(info['identity']['generation']==self.store)
        self.report['paired_info_still_confirmed']=True
        denied(self.action(self.creator,dict(op='context',task=self.reference)))
        owner=confirmed(self.action(self.provider,dict(op='context',task=self.reference),admin=True))
        require(owner['progress']==self.progress)
        self.report['owner_original_progress_unchanged']=True
        require(confirmed(self.action(self.creator,{'op':'info'}))['identity']['generation']==self.store)
        self.report['original_store_still_current']=True
        required=('original_context_before','original_context_after','readonly_binding_confirmed','write_binding_denied',
                  'terminal_withdrawal_keeps_progress','old_terminal_binding_denied','restored_read_binding_confirmed',
                  'progress_withdrawal_denied','old_binding_denied_with_live_terminal_read','paired_info_still_confirmed',
                  'owner_original_progress_unchanged','original_store_still_current')
        require(all(self.report[key] for key in required))
        require(self.report['task_submissions']==self.report['bindings_created']==1)
        self.report['passed']=True
