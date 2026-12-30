"""Read-only IME-language metadata on one owned empty hosted AVD, never an IME pass."""
import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import sys

from hosted import require_hosted
from system_ime import emulator_only, isolated_avd, owned_probe, PACKAGE

BOOLS={'selected_known','selected_preinstalled','inventory_complete','chinese_keyboard_declared',
       'chinese_keyboard_enabled','current_subtype_known','current_subtype_chinese'}


def summarize(value):
    if (not isinstance(value,dict) or set(value)!=BOOLS|{'schema','engine'}
            or type(value['schema']) is not int or value['schema']!=1
            or value['engine'] not in {'gboard','aosp-latin','other-system','unknown'}
            or any(type(value[key]) is not bool for key in BOOLS)):
        raise RuntimeError('invalid fixed inventory record')
    if (value['selected_known'] is False and (value['engine']!='unknown' or value['selected_preinstalled']
            or value['chinese_keyboard_declared'] or value['chinese_keyboard_enabled'])):
        raise RuntimeError('inconsistent selected IME inventory')
    if value['current_subtype_chinese'] and not value['current_subtype_known']:
        raise RuntimeError('unobserved subtype cannot be Chinese')
    eligible=all(value[key] for key in ('selected_known','selected_preinstalled','inventory_complete',
                                      'chinese_keyboard_declared','chinese_keyboard_enabled'))
    reason=('candidate_ui_not_observed' if eligible else 'inventory_incomplete' if not value['inventory_complete'] else
            'selected_system_ime_missing' if not value['selected_known'] or not value['selected_preinstalled'] else
            'declared_chinese_subtype_missing' if not value['chinese_keyboard_declared'] else 'enabled_chinese_subtype_missing')
    return dict(scope='system-chinese-inventory-only',**value,status='manual' if eligible else 'missing',reason=reason,
                candidate_observed=False,candidate_visible=False,offline_lexicon_verified=False,
                system_candidate_verified=False,exact_commit_verified=False)


def require_instrumentation(output):
    matches=[]
    for line in output.splitlines():
        match=re.fullmatch(r'instrumentation:([^ ]+) \(target=([^ )]+)\)',line.strip())
        if match and match[2]==PACKAGE:
            matches.append(match[1])
    expected={PACKAGE+'/.SystemPinyinInventory',PACKAGE+'/'+PACKAGE+'.SystemPinyinInventory'}
    if sum(value in expected for value in matches)!=1:
        raise RuntimeError('owned APK lacks unique Pinyin instrumentation')


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--serial',required=True);parser.add_argument('--apk',required=True,type=Path)
    args=parser.parse_args()
    require_hosted();emulator_only(args.serial)
    if not args.apk.is_file():raise RuntimeError('owned APK missing')
    def adb(*values):
        result=subprocess.run(['adb','-s',args.serial,*values],capture_output=True,timeout=25)
        if result.returncode or len(result.stdout)>262144:raise RuntimeError('owned ADB query failed')
        return result.stdout.decode('utf-8',errors='strict').strip()
    inventory=subprocess.run(['adb','devices'],capture_output=True,text=True,timeout=10,check=True)
    if [row.split() for row in inventory.stdout.splitlines()[1:] if row.strip()]!=[[args.serial,'device']]:
        raise RuntimeError('requires one owned emulator')
    if adb('shell','getprop','ro.kernel.qemu')!='1':raise RuntimeError('requires emulator')
    isolated_avd(adb('emu','avd','name'),os.environ.get('ANDROID_AVD_HOME'),os.environ.get('RUNNER_TEMP'))
    if adb('shell','getprop','ro.build.version.sdk')!='36' or adb('shell','getconf','PAGE_SIZE')!='16384':
        raise RuntimeError('unexpected owned AVD configuration')
    selected=adb('shell','settings','get','secure','default_input_method')
    if not re.fullmatch('[A-Za-z0-9_.]+/[A-Za-z0-9_.]+',selected):raise RuntimeError('selected IME unknown')
    paths=adb('shell','pm','path',selected.split('/')[0]).splitlines()
    if not paths or not all(row.startswith(('package:/system/','package:/product/','package:/system_ext/','package:/apex/')) for row in paths):
        raise RuntimeError('selected IME is not preinstalled')
    with owned_probe(adb,args.apk):
        require_instrumentation(adb('shell','pm','list','instrumentation'))
        # No activity/UI is opened; only public language metadata is sampled.
        output=adb('shell','am','instrument','-w','-r',PACKAGE+'/.SystemPinyinInventory')
        if not re.search(r'(?m)^INSTRUMENTATION_CODE: 0\r?$',output):raise RuntimeError('inventory instrumentation failed')
        value=json.loads(adb('shell','run-as',PACKAGE,'cat','files/system-pinyin-inventory.json'))
        result=summarize(value)
        if not result['selected_preinstalled']:raise RuntimeError('native system-IME check failed')
    # Missing/manual is an inventory outcome, never success of the Chinese gate.
    print(json.dumps(result),flush=True)


if __name__=='__main__':
    try:main()
    except Exception:
        print(json.dumps(dict(scope='system-chinese-inventory-only',status='manual',
            reason='inventory_unavailable',system_candidate_verified=False,exact_commit_verified=False)),flush=True)
        sys.exit(1)
