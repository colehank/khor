#!/usr/bin/env python3
"""Keep vendored source review and upstream registry advisory coverage inseparable."""
import argparse
from copy import deepcopy
import hashlib
import json
import os
import shutil
import tarfile
import tempfile
from pathlib import Path, PurePosixPath
import subprocess
try:
    import tomllib
except ImportError:
    import tomli as tomllib

ROOT = Path(__file__).resolve().parents[2]
AUDIT = ROOT / 'tools/architecture/upstream-audit'
INDEX = json.loads((ROOT / 'docs/architecture/evidence/vendor-reviews.json').read_text())

def require(ok, message):
    if not ok:
        raise ValueError(message)

def local(path):
    value = Path(path)
    require(not value.is_absolute() and '..' not in value.parts, 'vendor review path escapes repository')
    return ROOT / value

require(INDEX['schema'] == 1 and len(INDEX['reviews']) == len(set(INDEX['reviews'])), 'invalid vendor registration index')
REVIEWS = [json.loads(local(path).read_text()) for path in INDEX['reviews']]
require(len({row['name'] for row in REVIEWS}) == len(REVIEWS), 'duplicate vendor review')

def check_graph(graph):
    packages = {p['id']: p for p in graph['packages']}
    nodes = {n['id']: n for n in graph['resolve']['nodes']}
    registered = set()
    for row in REVIEWS:
        matches = [p for p in packages.values() if p['name'] == row['name']]
        require(len(matches) == 1, 'vendored crate must have exactly one reviewed version')
        package = matches[0]
        registered.add(package['id'])
        require(package['version'] == row['version'] and package['license'] == row['license'], 'vendor version/license changed')
        require(package['source'] is None and Path(package['manifest_path']).resolve() == local(row['path']) / 'Cargo.toml', 'vendor source changed')
        roots = set()
        for root in graph['workspace_members']:
            pending, seen = [root], set()
            while pending:
                current = pending.pop()
                if current in seen:
                    continue
                seen.add(current)
                if current == package['id']:
                    roots.add(packages[root]['name'])
                pending.extend(d['pkg'] for d in nodes[current]['deps'])
        require(roots == set(row['allowed_workspace_roots']), 'vendor escaped reviewed workspace roles')
    external_paths = {p['id'] for p in packages.values() if p['source'] is None and p['id'] not in graph['workspace_members']}
    require(external_paths == registered, 'unregistered path dependency bypasses upstream advisory mirror')

def check_sources(row, files=None):
    if files is None:
        directory = local(row['path'])
        paths = list(directory.rglob('*'))
        require(not directory.is_symlink() and not any(p.is_symlink() for p in paths), 'vendored source must not contain symlinks')
        files = {p.relative_to(directory).as_posix(): hashlib.sha256(p.read_bytes()).hexdigest() for p in paths if p.is_file()}
    require(files == row['files'], 'vendor source changed; review exact upstream patch')

def file_hashes(directory):
    paths = list(directory.rglob('*'))
    require(not directory.is_symlink() and not any(p.is_symlink() for p in paths), 'vendor source contains symlinks')
    return {p.relative_to(directory).as_posix():hashlib.sha256(p.read_bytes()).hexdigest() for p in paths if p.is_file()}

def reconstruct_upstream(row):
    require(len(row['patches']) == len(set(row['patches'])), 'duplicate native patch')
    temporary_root = os.environ.get('RUNNER_TEMP') or os.environ.get('TMPDIR')
    with tempfile.TemporaryDirectory(prefix='khor-vendor-',dir=temporary_root) as temporary:
        copy = Path(temporary)/'package'
        shutil.copytree(local(row['path']),copy)
        require(file_hashes(copy)==row['files'], 'vendor changed while copying')
        for patch in reversed(row['patches']):
            path = local(patch)
            require(path.is_file() and not path.is_symlink(), 'missing native patch')
            for options in (['--reverse','--check'],['--reverse']):
                result = subprocess.run(['git','apply','--unidiff-zero',*options,str(path)],cwd=copy,capture_output=True,text=True,timeout=10,env={**os.environ,'GIT_CONFIG_NOSYSTEM':'1','GIT_CONFIG_GLOBAL':os.devnull})
                require(result.returncode==0, 'native patch does not reverse onto reviewed source: '+patch)
        require(file_hashes(copy)==row['upstream_files'], 'native patch does not reconstruct exact published file set')

def verify_archives():
    cargo_home = Path(os.environ.get('CARGO_HOME',str(Path.home()/'.cargo')))
    for row in REVIEWS:
        matches = list((cargo_home/'registry/cache').glob('*/'+row['name']+'-'+row['version']+'.crate'))
        matched = [p for p in matches if hashlib.sha256(p.read_bytes()).hexdigest()==row['checksum']]
        require(matched, 'verified upstream crate archive missing from isolated CARGO_HOME')
        files = {}
        prefix = row['name']+'-'+row['version']
        with tarfile.open(matched[0]) as archive:
            for member in archive:
                if member.isdir():continue
                require(member.isfile(), 'unsupported published archive entry')
                path = PurePosixPath(member.name)
                require(not path.is_absolute() and '..' not in path.parts and path.parts[0]==prefix, 'published archive path escaped package')
                relative = PurePosixPath(*path.parts[1:]).as_posix()
                files[relative] = hashlib.sha256(archive.extractfile(member).read()).hexdigest()
        require(files==row['upstream_files'], 'upstream file review differs from checksum-verified published archive')

def check_audit(manifest=None, lock=None):
    if manifest is None:
        manifest = tomllib.loads((AUDIT / 'Cargo.toml').read_text())
    if lock is None:
        lock = tomllib.loads((AUDIT / 'Cargo.lock').read_text())
    require(manifest.get('package', {}).get('name') == 'khor-upstream-advisory-audit' and manifest['package'].get('publish') is False, 'audit mirror became a product')
    require('workspace' in manifest and not manifest.get('patch') and not manifest.get('replace'), 'audit mirror must use unpatched upstream packages')
    expected = {row['name']: {'version':'='+row['version'], 'default-features':row['audit_default_features'], 'features':row['audit_features']} for row in REVIEWS}
    require(manifest.get('dependencies') == expected and not manifest.get('target') and not manifest.get('dev-dependencies') and not manifest.get('build-dependencies'), 'upstream audit dependencies changed')
    for row in REVIEWS:
        require(row['source'] == 'registry+https://github.com/rust-lang/crates.io-index', 'unreviewed upstream advisory source')
        matches = [p for p in lock['package'] if p['name'] == row['name']]
        require(len(matches) == 1 and matches[0]['version'] == row['version'] and matches[0].get('source') == row['source'] and matches[0].get('checksum') == row['checksum'], 'upstream audit version/source/checksum changed')

def check_audit_graph(graph):
    packages={p['id']:p for p in graph['packages']}
    require({packages[p]['name'] for p in graph['workspace_members']}=={'khor-upstream-advisory-audit'}, 'audit graph escaped its independent workspace')
    for row in REVIEWS:
        matches=[p for p in packages.values() if p['name']==row['name']]
        require(len(matches)==1 and matches[0]['version']==row['version'] and matches[0]['source']==row['source'], 'actual upstream audit graph is not the reviewed registry baseline')

def check_configuration():
    for row in REVIEWS:
        check_sources(row)
        reconstruct_upstream(row)
    check_audit()

def negative_controls(graph):
    for row in REVIEWS:
        for mutation in ('version','source','second-version','core','headless','host'):
            bad = deepcopy(graph)
            package = next(p for p in bad['packages'] if p['name'] == row['name'])
            if mutation == 'version':
                package['version'] = '99.0.0'
            elif mutation == 'source':
                package['source'] = row['source']
            elif mutation == 'second-version':
                duplicate = deepcopy(package);duplicate['id'] += '-duplicate';duplicate['version'] = '0.0.0';bad['packages'].append(duplicate)
            else:
                role = {'core':'khor-runtime','headless':'khor-host','host':'khor-session-host'}[mutation]
                if role in row['allowed_workspace_roots']:
                    continue
                target = next(p for p in bad['packages'] if p['name'] == role)
                next(n for n in bad['resolve']['nodes'] if n['id'] == target['id'])['deps'].append({'name':row['name'],'pkg':package['id'],'dep_kinds':[{'kind':None,'target':None}]})
            must_reject(lambda:check_graph(bad), 'vendor graph/'+mutation)
        for mutation in ('change','missing','extra'):
            files = deepcopy(row['files']);name = next(iter(files))
            if mutation == 'change':files[name] = '0'*64
            elif mutation == 'missing':del files[name]
            else:files['unreviewed.rs'] = '0'*64
            must_reject(lambda:check_sources(row,files), 'vendor files/'+mutation)
        changed = deepcopy(row);name=next(iter(changed['upstream_files']));changed['upstream_files'][name]='0'*64
        must_reject(lambda:reconstruct_upstream(changed), 'upstream reconstructed bytes')
        if row['patches']:
            changed=deepcopy(row);changed['patches']=[]
            must_reject(lambda:reconstruct_upstream(changed), 'missing native patch')
        manifest = tomllib.loads((AUDIT/'Cargo.toml').read_text())
        lock = tomllib.loads((AUDIT/'Cargo.lock').read_text())
        for mutation in ('version','source','checksum','missing','duplicate'):
            bad = deepcopy(lock);package = next(p for p in bad['package'] if p['name'] == row['name'])
            if mutation == 'version':package['version'] = '99.0.0'
            elif mutation == 'source':package.pop('source')
            elif mutation == 'checksum':package['checksum'] = '0'*64
            elif mutation == 'missing':bad['package'].remove(package)
            else:bad['package'].append(deepcopy(package))
            must_reject(lambda:check_audit(manifest,bad), 'upstream audit/'+mutation)
        bad = deepcopy(manifest);bad['dependencies'][row['name']]['version'] = '*'
        must_reject(lambda:check_audit(bad,lock), 'upstream audit manifest version')
        bad = deepcopy(manifest);bad['patch'] = {'crates-io':{row['name']:{'path':str(local(row['path']))}}}
        must_reject(lambda:check_audit(bad,lock), 'upstream audit patched source')

def must_reject(operation, label):
    try:
        operation()
    except ValueError:
        return
    raise ValueError('negative control accepted: '+label)

def advisory_negative_control(binary):
    temporary_root = os.environ.get('RUNNER_TEMP') or os.environ.get('TMPDIR')
    with tempfile.TemporaryDirectory(prefix='khor-advisory-',dir=temporary_root) as temporary:
        directory = Path(temporary);repository=directory/'test-db';repository.mkdir()
        identifiers=[]
        for index,row in enumerate(REVIEWS):
            identifier='RUSTSEC-2026-'+str(9000+index)
            identifiers.append(identifier)
            folder=repository/'crates'/row['name'];folder.mkdir(parents=True)
            text='```toml\n[advisory]\nid = '+json.dumps(identifier)+'\npackage = '+json.dumps(row['name'])+'\ndate = "2026-01-01"\nurl = "https://example.invalid/test-only-vendor-audit"\n\n[versions]\npatched = []\nunaffected = []\n```\n\n# Test-only vendor advisory coverage sentinel\n\nThis is an isolated test fixture, not an actual vulnerability.\n'
            (folder/(identifier+'.md')).write_text(text)
        fixture_url='https://khor-vendor-audit.invalid/database'
        home=directory/'home';home.mkdir()
        git_config=home/'.gitconfig';git_config.write_text('[url '+json.dumps(repository.as_uri())+']\n    insteadOf = '+fixture_url+'\n[protocol "file"]\n    allow = always\n')
        environment={**os.environ,'HOME':str(home),'GIT_CONFIG_NOSYSTEM':'1','GIT_CONFIG_GLOBAL':str(git_config),'GIT_AUTHOR_NAME':'Khor audit fixture','GIT_COMMITTER_NAME':'Khor audit fixture','GIT_AUTHOR_EMAIL':'audit-fixture@invalid','GIT_COMMITTER_EMAIL':'audit-fixture@invalid'}
        subprocess.run(['git','init','-q',str(repository)],check=True,env=environment)
        subprocess.run(['git','-C',str(repository),'symbolic-ref','HEAD','refs/heads/main'],check=True,env=environment)
        subprocess.run(['git','-C',str(repository),'add','crates'],check=True,env=environment)
        subprocess.run(['git','-C',str(repository),'-c','user.name=Khor audit fixture','-c','user.email=audit-fixture@invalid','commit','--no-gpg-sign','-q','-m','test-only advisory coverage'],check=True,env=environment)
        original=(ROOT/'deny.toml').read_text()
        require(original.count('[advisories]')==1, 'advisory fixture cannot locate original settings')
        additions='[advisories]\ndb-urls = ['+json.dumps(fixture_url)+']\ndb-path = '+json.dumps(str(directory/'db-cache'))
        config=directory/'deny.toml';config.write_text(original.replace('[advisories]',additions,1))
        result=subprocess.run([str(binary),'--format','json','--locked','--manifest-path',str(AUDIT/'Cargo.toml'),'--config',str(config),'check','advisories'],cwd=ROOT.anchor,env=environment,capture_output=True,text=True,timeout=60)
        diagnostic=result.stdout+result.stderr
        rejected=[]
        for line in diagnostic.splitlines():
            try:entry=json.loads(line)
            except ValueError:continue
            fields=entry.get('fields',{})
            if fields.get('code')=='vulnerability' and fields.get('severity')=='error':rejected.append(json.dumps(fields))
        require(result.returncode!=0 and all(any(identifier in item and row['name'] in item and row['version'] in item for item in rejected) for identifier,row in zip(identifiers,REVIEWS)), 'actual cargo-deny did not emit matching vulnerability diagnostics for upstream mirror: '+diagnostic[-2000:])
        print('Actual cargo-deny rejected test-only upstream advisories for '+', '.join(row['name'] for row in REVIEWS))

if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--deny', type=Path, help='fixed cargo-deny binary; use the same global deny.toml')
    parser.add_argument('--offline-advisories', action='store_true', help='reuse the fresh database from the preceding full-product deny check')
    args = parser.parse_args()
    check_configuration()
    graph = json.loads(subprocess.check_output(['cargo','metadata','--locked','--offline','--all-features','--format-version','1','--manifest-path',str(ROOT/'Cargo.toml')],cwd=ROOT.anchor))
    check_graph(graph);negative_controls(graph)
    if args.deny:
        audit_graph=json.loads(subprocess.check_output(['cargo','metadata','--locked','--format-version','1','--manifest-path',str(AUDIT/'Cargo.toml')],cwd=ROOT.anchor))
        check_audit_graph(audit_graph)
        command=[str(args.deny.resolve()),'--locked','--manifest-path',str(AUDIT/'Cargo.toml'),'--config',str(ROOT/'deny.toml')]
        if args.offline_advisories:command.append('--offline')
        subprocess.run(command+['check','advisories'],cwd=ROOT.anchor,check=True)
        verify_archives()
        advisory_negative_control(args.deny.resolve())
    print('Vendored sources, product roles and unpatched registry advisory mirrors verified')
