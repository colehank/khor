"""Exact additive common-layer views; original proofs and lock hashes stay immutable."""
from contextlib import contextmanager
from copy import deepcopy
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

ROOT=Path(__file__).resolve().parents[3]
MANIFEST='docs/architecture/evidence/network-common43/layers.json'
SCOPES={
 ('g6-prune45', 'iroh'):{'src/socket/remote_map/remote_state.rs'},
 ('g6-prune45', 'noq-proto'):{'src/connection/path_move_contract.rs', 'src/tests/path_move.rs', 'src/connection/mod.rs'},
 ('g6-prune45', 'noq'):{'src/connection.rs', 'src/path.rs'},
 ('g6-prune45-red', 'iroh'):{'src/socket/remote_map/remote_state.rs'},
 ('g6-prune45-red', 'noq-proto'):{'src/tests/mod.rs'},
 ('g6-prune45-red', 'noq'):{'src/connection.rs'},
 ('g1-conditional38','noq-proto'):{'src/connection/mod.rs','src/connection/path_move.rs','src/connection/path_move_contract.rs','src/lib.rs','src/tests/mod.rs','src/tests/path_move.rs'},
 ('g1-conditional38','iroh'):{'src/socket/ack_observation.rs','src/socket/ack_optimization.rs','src/socket/remote_map/remote_state.rs'},
 ('g1-conditional38','noq'):{'src/connection.rs','src/lib.rs'},
 ('g1-optimization38','iroh'):{'src/endpoint.rs','src/socket.rs','src/socket/ack_observation.rs','src/socket/ack_optimization.rs','src/socket/remote_map/remote_state.rs'},
 ('g1-observation38','noq-proto'):{'src/config/transport.rs','src/connection/ack_observer.rs','src/connection/mod.rs','src/connection/stats.rs','src/lib.rs'},
 ('g1-observation38','iroh'):{'src/endpoint.rs','src/endpoint/quic.rs','src/socket.rs','src/socket/ack_observation.rs','src/socket/remote_map/remote_state.rs'},
}
LOCK_PATCHES={
 'docs/architecture/evidence/network-common43/zbus-lock.patch':'Cargo.lock',
 'docs/architecture/evidence/network-common43/noq-root-lock.patch':'Cargo.lock',
 'docs/architecture/evidence/network-common43/noq-audit-lock.patch':'tools/architecture/upstream-audit/Cargo.lock',
}


def digest(raw):return hashlib.sha256(raw).hexdigest()


def registry(policy):
    data=json.loads(policy.local(MANIFEST).read_text())
    policy.require(data['schema']==1 and set(data)=={'schema','historical_groups','preserved_files','lock_overlays','review_snapshots'},'unknown common-layer registry')
    policy.require(set(data['historical_groups'])<=set(group for group,_ in SCOPES),'unregistered historical source group')
    for path,sha in data['preserved_files'].items():
        policy.require(digest(policy.local(path).read_bytes())==sha,'protected rebuild/evidence bytes changed')
    for group,sha in data['historical_groups'].items():
        path='docs/architecture/evidence/'+group+'/provenance.json'
        policy.require(digest(policy.local(path).read_bytes())==sha,'historical common proof changed')
    policy.require(len(data['lock_overlays'])<=8,'unbounded lock overlay graph')
    for layer in data['lock_overlays']:
        policy.require(set(layer)=={'path','patch','patch_sha256','before_sha256','after_sha256'},'unknown lock overlay fields')
        policy.require(layer['patch'] in LOCK_PATCHES and layer['path']==LOCK_PATCHES[layer['patch']],'unregistered lock overlay scope')
        policy.require(digest(policy.local(layer['patch']).read_bytes())==layer['patch_sha256'],'lock overlay patch changed')
    policy.require(len(data['review_snapshots'])<=8,'unbounded historical review snapshots')
    for snapshot in data['review_snapshots']:
        policy.require(set(snapshot)=={'historical_path','path','sha256'},'unknown historical review snapshot fields')
        policy.require(snapshot['path'].startswith('docs/architecture/evidence/network-common43/'),'historical review escaped additive evidence')
    return data


def apply(policy,copy,path,reverse=False):
    opts=['--reverse'] if reverse else []
    for check in (['--check'],[]):
        result=subprocess.run(['git','apply','--unidiff-zero',*check,*opts,str(policy.local(path))],cwd=copy,
            capture_output=True,timeout=10,env={**os.environ,'GIT_CONFIG_NOSYSTEM':'1','GIT_CONFIG_GLOBAL':os.devnull})
        policy.require(result.returncode==0,'registered common layer failed exact inverse/replay')


def prepare(policy,current,copy,target):
    data=registry(policy)
    policy.require(target in current['patches'],'historical target absent')
    row=deepcopy(current)
    while row['patches'][-1]!=target:
        matches=[]
        for group in data['historical_groups']:
            proof=json.loads(policy.local('docs/architecture/evidence/'+group+'/provenance.json').read_text())
            matches.extend((group,layer) for layer in proof['layers'] if layer['name']==row['name'] and layer['patch']==row['patches'][-1])
        policy.require(len(matches)==1,'unknown/reordered common source tail')
        group,layer=matches[0]
        expected=[entry['path'] for entry in layer['prior_patches']]+[layer['patch']]
        policy.require(row['patches']==expected,'common source prefix/order changed')
        policy.require({key:row[key] for key in layer['baseline_policy']}==layer['baseline_policy'],'common source registry/roles/license/audit changed')
        policy.require(row['files']==layer['after_files'] and policy.file_hashes(copy)==row['files'],'complete common source tree changed')
        for entry in layer['prior_patches']+[dict(path=layer['patch'],sha256=layer['patch_sha256'])]:
            policy.require(digest(policy.local(entry['path']).read_bytes())==entry['sha256'],'common source patch bytes changed')
        changed={name for name in set(row['files'])|set(layer['baseline_files']) if row['files'].get(name)!=layer['baseline_files'].get(name)}
        policy.require(changed==SCOPES[(group,row['name'])],'common layer escaped reviewed source scope')
        apply(policy,copy,layer['patch'],True)
        policy.require(policy.file_hashes(copy)==layer['baseline_files'],'common inverse differs from exact full predecessor')
        row['patches']=expected[:-1];row['files']=layer['baseline_files']
    return row


@contextmanager
def reviewed(policy,current,target):
    policy.check_sources(current)
    with tempfile.TemporaryDirectory(prefix='khor-common-source-',dir=os.environ.get('RUNNER_TEMP') or os.environ.get('TMPDIR')) as temporary:
        copy=Path(temporary)/'source';shutil.copytree(policy.local(current['path']),copy)
        baseline=prepare(policy,current,copy,target)
        yield baseline,copy
        policy.require(current['patches'][:len(baseline['patches'])]==baseline['patches'],'common replay prefix changed')
        for path in current['patches'][len(baseline['patches']):]:apply(policy,copy,path)
        policy.require(policy.file_hashes(copy)==current['files'],'common replay did not restore current complete source')


def historical_review(policy,historical_path,expected):
    data=registry(policy)
    matches=[row for row in data['review_snapshots'] if row['historical_path']==historical_path and row['sha256']==expected]
    policy.require(len(matches)==1,'unknown historical review snapshot')
    snapshot=matches[0]
    raw=policy.local(snapshot['path']).read_bytes()
    policy.require(digest(raw)==expected,'historical review snapshot changed')
    row=json.loads(raw)
    current=next(review for review in policy.REVIEWS if review['name']==row['name'])
    with reviewed(policy,current,row['patches'][-1]) as (prepared,_):
        policy.require(prepared==row,'historical ledger does not match full current source predecessor')


def locks(policy,proof):
    data=registry(policy)
    policy.require(any(proof==json.loads(policy.local('docs/architecture/evidence/'+group+'/provenance.json').read_text())
        for group in data['historical_groups']),'lock target is not an immutable registered historical proof')
    for path,expected in proof['locks'].items():
        pending=[policy.local(path).read_bytes()];seen=set();matched=False
        while pending:
            raw=pending.pop();sha=digest(raw)
            if sha==expected:matched=True;break
            if sha in seen:continue
            seen.add(sha)
            for layer in data['lock_overlays']:
                if layer['path']!=path or layer['after_sha256']!=sha:continue
                with tempfile.TemporaryDirectory(prefix='khor-common-lock-',dir=os.environ.get('RUNNER_TEMP') or os.environ.get('TMPDIR')) as temporary:
                    copy=Path(temporary);file=copy/path;file.parent.mkdir(parents=True,exist_ok=True);file.write_bytes(raw)
                    apply(policy,copy,layer['patch'],True)
                    restored=file.read_bytes()
                    policy.require(digest(restored)==layer['before_sha256'],'lock inverse differs from exact registered predecessor')
                    before=policy.tomllib.loads(restored.decode());after=policy.tomllib.loads(raw.decode())
                    policy.require({k:v for k,v in before.items() if k!='package'}=={k:v for k,v in after.items() if k!='package'},'lock overlay changed format or metadata')
                    if layer['patch'].endswith('/zbus-lock.patch'):
                        old={(p['name'],p['version']):p for p in before['package']};new={(p['name'],p['version']):p for p in after['package']}
                        changed={key[0] for key in old.keys()|new.keys() if old.get(key)!=new.get(key)}
                        policy.require(changed=={'zbus','zbus_macros','zbus_utils','zruntime','zocket','zoter'},'zbus increment escaped its exact dependency chain')
                        policy.require({k:v for k,v in before.items() if k!='package'}=={k:v for k,v in after.items() if k!='package'},'lock overlay changed format or metadata')
                    else:
                        old={(p['name'],p['version']):p for p in before['package']};new={(p['name'],p['version']):p for p in after['package']}
                        policy.require(old.keys()==new.keys(),'Noq overlay added/removed package versions')
                        key=('noq','1.7.0') if path=='Cargo.lock' else ('khor-upstream-advisory-audit','0.0.0')
                        policy.require({k:v for k,v in old.items() if k!=key}=={k:v for k,v in new.items() if k!=key},'Noq overlay changed unrelated packages')
                        wanted=deepcopy(old[key])
                        if path=='Cargo.lock':
                            policy.require(wanted.pop('source')=='registry+https://github.com/rust-lang/crates.io-index','Noq registry changed')
                            policy.require(wanted.pop('checksum')=='89e91d0e85b20fd0d66cada5764e57c072812060005b731d4aa9513a11027753','Noq checksum changed')
                        else:
                            policy.require('noq' not in wanted['dependencies'],'Noq audit dependency already present')
                            wanted['dependencies']=sorted(wanted['dependencies']+['noq'])
                        policy.require(new[key]==wanted,'Noq overlay escaped exact source/audit root transition')
                    pending.append(restored)
        policy.require(matched,'current lock cannot reconstruct exact immutable historical proof')
