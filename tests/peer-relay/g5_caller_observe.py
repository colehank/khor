"""Opt-in real caller negative controls; no replacement of original fault gates."""
import array
import fcntl
import signal
import termios
import threading
import time
from g5_business_support import PendingReply


def pipe_size(child):
    if not hasattr(fcntl,'F_SETPIPE_SZ') or not hasattr(fcntl,'F_GETPIPE_SZ'):
        raise RuntimeError('owned_pipe_size_unsupported')
    fcntl.fcntl(child.stdout.fileno(),fcntl.F_SETPIPE_SZ,4096)
    return fcntl.fcntl(child.stdout.fileno(),fcntl.F_GETPIPE_SZ)


def queued_bytes(child):
    count=array.array('i',[0])
    fcntl.ioctl(child.stdout.fileno(),termios.FIONREAD,count,True)
    return count[0]


def publication(trace):
    with trace.changed:
        if trace.error or trace.lifecycle_incomplete:return None
        rows=list(trace.lifecycle_observations)
    last=next((i for i in range(len(rows)-1,-1,-1) if rows[i]['stage']=='action_started' and rows[i]['operation']=='read'),None)
    if last is None:return None
    rows=rows[last:]
    completed=next((row['elapsed_us'] for row in rows if row['stage']=='action_reply'),None)
    published=next((row['elapsed_us'] for row in rows if row['stage']=='response_published'),None)
    if completed is not None and published is not None and published<completed:return None
    return dict(action_reply_seen=completed is not None,response_published_seen=published is not None,
        source_publication_ms=None if completed is None or published is None else (published-completed)/1000)


def read(owned,client,mode):
    try:return _read(owned,client,mode)
    except Exception as error:
        return None,dict(mode=mode,stage='controlled_caller_setup',errors=[type(error).__name__],
            consumer_received_within_budget=False,pipe_backpressure_proven=None)


def _read(owned,client,mode):
    assert mode in ('normal','source-cpu-stop','consumer-backpressure')
    capacity=pipe_size(client) if mode=='consumer-backpressure' else None
    if mode=='source-cpu-stop':owned.freeze(client)
    release=threading.Event()
    if mode!='consumer-backpressure':release.set()
    started=time.monotonic()
    def receive(left):
        if not release.wait(max(0,started+8-time.monotonic())):raise TimeoutError('controlled_consumer_not_released')
        return owned.receive(client,max(.001,started+8-time.monotonic()))
    pending=PendingReply(receive,started);pending.child=client;owned.observers.append(pending)
    result=dict(mode=mode,external_budget_ms=5000,consumer_received_within_budget=False,
        controlled_release_after_admission_ms=None,pipe_capacity_bytes=capacity,
        pipe_queued_at_five_seconds=None,publication_at_five_seconds=None,errors=[])
    try:
        owned.send(client,dict(op='read',cursor=0))
        try:
            value=pending.before(started+5)
            result['consumer_received_within_budget']=True
        except (TimeoutError,EOFError,OSError) as error:
            result['first_result_error']=type(error).__name__
            if mode=='normal':raise
        if mode!='normal':
            if mode=='consumer-backpressure':
                result['pipe_queued_at_five_seconds']=queued_bytes(client)
                result['publication_at_five_seconds']=publication(owned.traces[client.pid])
            # Keep the exact negative control for six seconds, then recover it;
            # late success is an observation and never changes the five-second red.
            left=started+6-time.monotonic()
            if left>0:time.sleep(left)
            if mode=='source-cpu-stop':
                client.send_signal(signal.SIGCONT);owned.stopped.remove(client)
            release.set()
            result['controlled_release_after_admission_ms']=(time.monotonic()-started)*1000
            value=pending.before(started+8)
        result['actual_consumer_result_ms']=(pending.completed-started)*1000
        result['publication_after_result']=publication(owned.traces[client.pid])
        if capacity is not None:
            at=result['publication_at_five_seconds']
            result['pipe_backpressure_proven']=(result['pipe_queued_at_five_seconds']==capacity
                and at is not None and at['action_reply_seen'] and not at['response_published_seen'])
            result['pipe_backpressure_incomplete']=not result['pipe_backpressure_proven']
            if result['pipe_backpressure_incomplete']:result['errors'].append('pipe_backpressure_not_proven')
        return value,result
    except Exception as error:
        result['errors'].append(type(error).__name__)
        return None,result
    finally:
        release.set()
        if client in owned.stopped:
            try:client.send_signal(signal.SIGCONT);owned.stopped.remove(client)
            except OSError:result['errors'].append('owned_resume_failed')
