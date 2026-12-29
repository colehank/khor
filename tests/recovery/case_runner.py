"""Retain bootstrap failure classification without publishing exception text."""
import json
from pathlib import Path
import runpy
import sys
from phases import classification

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
                    phase=classification({'phase':candidate},phase)['phase']
                trace=trace.tb_next
            evidence=classification({'phase':phase,'error':type(error).__name__},phase)
            evidence.setdefault('error','OtherError')
            try:
                record.write_text(json.dumps(evidence)+'\n')
            except OSError:
                # Evidence persistence must never replace the original traceback.
                pass
    raise
