#!/usr/bin/env python3
"""Original address-change PTY plus an independent, scoped Task Context observer."""
import argparse
import json
import os
from pathlib import Path
import sys
sys.dont_write_bytecode=True
import address_change
import isolated_prefix as qa
from task_context_observer import Observer


def run_case(args,*,isolated=None):
    qa.require(args.task is not None,'task_binary_required')
    observer=Observer(args.task)
    return address_change.run_case(args,isolated=isolated,application=observer)


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    for name in ('peer','node','host','gate','root'):parser.add_argument('--'+name,type=Path,required=True)
    parser.add_argument('--task',type=Path,default=os.environ.get('KHOR_QA_TASK_ADDRESS_BIN'))
    parser.add_argument('--change',choices=('ipv4-address','ipv6-identifier','ipv6-prefix'),required=True)
    parser.add_argument('--case',choices=('stable','rebind','blackhole'),required=True)
    parser.add_argument('--namespace-child',action='store_true',help=argparse.SUPPRESS)
    for name in ('control-fd','parent-net-fd','parent-user-fd'):parser.add_argument('--'+name,type=int,help=argparse.SUPPRESS)
    args=parser.parse_args();args.phase='preflight';args.child_exit_code=None
    qa.run_case=run_case;qa.__file__=__file__
    try:
        qa.require(args.task is not None,'task_binary_required')
        args.task=args.task.resolve(strict=True)
        if args.namespace_child:qa.child(args)
        else:
            qa.require(all(value is None for value in (args.control_fd,args.parent_net_fd,args.parent_user_fd)),'unexpected_controller')
            os.environ['KHOR_QA_TASK_ADDRESS_BIN']=str(args.task)
            qa.launch(args)
    except (Exception,KeyboardInterrupt):
        print(json.dumps(dict(passed=False,stage=args.phase,failure='original_task_address_case_unconfirmed')),file=sys.stderr)
        return 1
    return 0

if __name__=='__main__':raise SystemExit(main())
