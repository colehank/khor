"""Only the explicitly requested owned Simulator's content-free QA snapshot."""
import errno
import json
import os
import stat
from device_journal import reduce_document

LIMIT=65536


class CaptureError(RuntimeError):
    def __init__(self,category):
        self.category=category
        super().__init__('synthetic device journal '+category)


def unique_object(pairs):
    value={}
    for key,item in pairs:
        if key in value:raise ValueError('duplicate journal key')
        value[key]=item
    return value


def snapshot(path):
    try:
        fd=os.open(path,os.O_RDONLY|os.O_NOFOLLOW|os.O_NONBLOCK)
        with os.fdopen(fd,'rb') as source:
            info=os.fstat(source.fileno())
            if not stat.S_ISREG(info.st_mode) or info.st_uid!=os.getuid() or info.st_nlink!=1:
                raise CaptureError('unsafe')
            if info.st_size>LIMIT:raise CaptureError('bound')
            raw=source.read(LIMIT+1)
        if len(raw)>LIMIT:raise CaptureError('bound')
        value=json.loads(raw,object_pairs_hook=unique_object)
        reduced=reduce_document(value)
        if not value['events']:raise CaptureError('empty')
        return value,reduced
    except CaptureError:raise
    except FileNotFoundError:raise CaptureError('missing') from None
    except OSError as error:
        raise CaptureError('unsafe' if error.errno==errno.ELOOP else 'read_error') from None
    except (ValueError,TypeError,UnicodeError,RecursionError):
        raise CaptureError('invalid') from None


def exclusive(path,value):
    try:
        fd=os.open(path,os.O_WRONLY|os.O_CREAT|os.O_EXCL|os.O_NOFOLLOW,0o600)
        with os.fdopen(fd,'w') as target:json.dump(value,target,separators=(',',':'));target.write('\n')
    except FileExistsError:raise CaptureError('exists') from None
    except OSError:raise CaptureError('write_error') from None


def capture(support,evidence):
    value,reduced=snapshot(support/'device-qa.json')
    try:evidence.mkdir(mode=0o700,parents=True,exist_ok=True)
    except OSError:raise CaptureError('write_error') from None
    exclusive(evidence/'device-qa.json',value)
    exclusive(evidence/'device-qa-capture.json',dict(schema=1,source='owned_simulator',physical_device=False,
        scope='synthetic_remote_and_controlled_actors',snapshot_only=True,journal=reduced))


def failed(evidence,error,native_outcome='failed'):
    # An existing native failure stays primary, even if evidence storage fails.
    try:
        evidence.mkdir(mode=0o700,parents=True,exist_ok=True)
        exclusive(evidence/'device-qa-capture-failure.json',dict(schema=1,source='owned_simulator',
            physical_device=False,capture='failed',category=error.category,raw_exported=False,
            native_acceptance=native_outcome))
    except (CaptureError,OSError):pass
