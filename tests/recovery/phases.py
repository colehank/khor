"""Fixed public classifications; inputs may be untrusted JSON."""
PHASES = frozenset('verify_bootstrap fixture_cleanup setup session_created paired status attach_reply attached input_reply input_confirmation effect_wait input_delivered backup_prepare backup_fault backup_wait_report backup_wait_evidence backup_restore backup_status backup_read backup_receipt'.split())
ERRORS = frozenset('AssertionError TimeoutError RuntimeError BrokenPipeError OSError ValueError KeyError IndexError FileNotFoundError PermissionError SystemExit OtherError'.split())


def classification(value, fallback='child_exit_without_record'):
    result={'phase':fallback}
    if not isinstance(value,dict):return result
    phase=value.get('phase');error=value.get('error')
    if isinstance(phase,str) and phase in PHASES:result['phase']=phase
    if isinstance(error,str) and error in ERRORS:result['error']=error
    return result


def launch_failure():
    return {'record_available':False,'phase':'child_launch','error':'OSError'}
