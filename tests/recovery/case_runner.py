"""Retain bootstrap failure classification without publishing exception text."""
import json
from pathlib import Path
import runpy
import sys

record=Path(sys.argv[1])
script=Path(sys.argv[2]).resolve()
sys.argv=sys.argv[2:]
sys.path.insert(0,str(script.parent))
try:
    runpy.run_path(str(script),run_name='__main__')
except BaseException as error:
    if not isinstance(error,SystemExit) or error.code not in (None,0):
        # Normal verify failures already have richer evidence. Never replace it.
        if not record.exists():
            phase='verify_bootstrap'
            trace=error.__traceback__
            while trace is not None:
                if trace.tb_frame.f_code.co_filename==str(script):
                    candidate=trace.tb_frame.f_locals.get('phase')
                    if candidate in {'fixture_cleanup','setup','session_created','status','attach_reply','attached','input_reply','input_confirmation','effect_wait','input_delivered','backup_prepare','backup_fault','backup_wait_report','backup_wait_evidence','backup_restore','backup_status','backup_read','backup_receipt'}:
                        phase=candidate
                trace=trace.tb_next
            name=type(error).__name__
            if name not in {'AssertionError','TimeoutError','RuntimeError','BrokenPipeError','OSError','ValueError','KeyError','IndexError','FileNotFoundError','PermissionError','SystemExit'}:name='OtherError'
            record.write_text(json.dumps({'phase':phase,'error':name})+'\n')
    raise
