"""Fixed, bounded cleanup classifications; no exception text or process identity."""
import json
import os
from pathlib import Path
import stat

from fixture_cleanup import STAGES, ERRORS, note_failure


def _unique(pairs):
    result={}
    for key,value in pairs:
        if key in result:raise ValueError('ambiguous cleanup record')
        result[key]=value
    return result


def cleanup_context(runtime):
    """Read only the known private runtime report, never a log or arbitrary path."""
    unavailable={'record_available':False}
    descriptor=None
    directory=None
    try:
        runtime=Path(runtime)
        directory=os.open(runtime,os.O_RDONLY|os.O_DIRECTORY|os.O_NOFOLLOW)
        info=os.fstat(directory)
        if not stat.S_ISDIR(info.st_mode) or info.st_uid!=os.getuid() or info.st_mode & 0o077:return unavailable
        descriptor=os.open('fixture-cleanup.json',os.O_RDONLY|os.O_NOFOLLOW|os.O_NONBLOCK,dir_fd=directory)
        info=os.fstat(descriptor)
        if not stat.S_ISREG(info.st_mode) or info.st_uid!=os.getuid() or info.st_mode & 0o077 or info.st_size>32768:return unavailable
        with os.fdopen(descriptor,'rb') as source:
            descriptor=None
            raw=source.read(32769)
            if len(raw)>32768:return unavailable
            value=json.loads(raw,object_pairs_hook=_unique)
        if not isinstance(value,dict):return unavailable
    except (OSError,ValueError,RecursionError):return unavailable
    finally:
        if descriptor is not None:os.close(descriptor)
        if directory is not None:os.close(directory)
    result={'record_available':True}
    for key in ('registered','confirmed','ended','not_accepted'):
        item=value.get(key)
        if type(item) is int and 0<=item<=64:result[key]=item
    item=value.get('owned_node_exit')
    if type(item) is int and -255<=item<=255:result['owned_node_exit']=item
    failures=value.get('failures')
    if isinstance(failures,list):result['failure_count']=min(len(failures),64)
    details=value.get('failure_details')
    if isinstance(details,list):
        result['failure_details']=[{'stage':entry['stage'],'error':entry['error']}
            for entry in details[:64] if isinstance(entry,dict)
            and isinstance(entry.get('stage'),str) and entry['stage'] in STAGES
            and isinstance(entry.get('error'),str) and entry['error'] in ERRORS]
    return result
