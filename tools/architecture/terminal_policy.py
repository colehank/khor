"""The selected Zed terminal backend stays confined to Desktop."""
from copy import deepcopy
import json
from pathlib import Path
import vendor_policy
ROOT = Path(__file__).resolve().parents[2]
REVIEW = json.loads((ROOT/'docs/architecture/evidence/p42/terminal-backend.json').read_text())

def check_graph(graph):
    reviewed = REVIEW['backend']
    packages = {p['id']:p for p in graph['packages']}
    found = [p for p in packages.values() if p['name'] == reviewed['name']]
    vendor_policy.require(len(found)==1, 'terminal backend must have exactly one reviewed version')
    package = found[0]
    vendor_policy.require(package['version']==reviewed['version'] and package['source']==reviewed['source'] and package['license']==reviewed['license'], 'terminal backend version/source/license changed')
    nodes = {n['id']:n for n in graph['resolve']['nodes']}
    roots = set()
    for root in graph['workspace_members']:
        pending,seen = [root],set()
        while pending:
            current = pending.pop()
            if current in seen:continue
            seen.add(current)
            if current==package['id']:roots.add(packages[root]['name'])
            pending.extend(d['pkg'] for d in nodes[current]['deps'])
    vendor_policy.require(roots==set(REVIEW['allowed_workspace_roots']), 'terminal backend escaped Desktop-only reachability')
    vendor_policy.require(REVIEW['parser']['review'] in vendor_policy.INDEX['reviews'], 'terminal parser lost upstream advisory coverage')

def negative_controls(graph):
    for mutation in ('version','source','second-version','core','headless','host'):
        bad = deepcopy(graph);package = next(p for p in bad['packages'] if p['name']==REVIEW['backend']['name'])
        if mutation=='version':package['version']='99.0.0'
        elif mutation=='source':package['source']='git+https://unreviewed.invalid/backend'
        elif mutation=='second-version':
            duplicate=deepcopy(package);duplicate['id']+='-duplicate';duplicate['version']='0.0.0';bad['packages'].append(duplicate)
        else:
            role={'core':'khor-runtime','headless':'khor-host','host':'khor-session-host'}[mutation]
            target=next(p for p in bad['packages'] if p['name']==role)
            next(n for n in bad['resolve']['nodes'] if n['id']==target['id'])['deps'].append({'name':package['name'],'pkg':package['id'],'dep_kinds':[{'kind':None,'target':None}]})
        vendor_policy.must_reject(lambda:check_graph(bad), 'terminal backend/'+mutation)
