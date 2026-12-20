#!/usr/bin/env python3
"""Negative controls for privileged fixture entry; never invokes ip or sudo."""
import importlib.util
import os
from pathlib import Path
import subprocess
import sys
from unittest.mock import patch

if not __debug__:
    raise RuntimeError('run without Python -O')
os.umask(0o077)
root = Path(sys.argv[1]).resolve()
root.mkdir(mode=0o700)
spec = importlib.util.spec_from_file_location('qad_namespace', Path(__file__).with_name('qad_namespace.py'))
namespace = importlib.util.module_from_spec(spec)
spec.loader.exec_module(namespace)

# Even a direct invocation of the internal entry cannot configure the caller's
# current network namespace. It must fail before looking up or executing ip.
with patch.object(namespace, 'system_tool') as tools, patch.object(namespace.subprocess, 'run') as run:
    try:
        namespace.inside([str(os.stat('/proc/self/ns/net').st_ino), str(os.getuid()),
                          str(os.getgid()), 'user', '1', sys.executable])
    except RuntimeError as error:
        assert 'host network namespace' in str(error)
    else:
        raise AssertionError('host namespace guard accepted configuration')
    tools.assert_not_called()
    run.assert_not_called()

for name, options, environment in [
    ('ordinary', [], {}),
    ('ordinary-opt-in', ['--allow-ci-sudo'], {}),
    ('self-hosted', ['--allow-ci-sudo'], {'GITHUB_ACTIONS': 'true', 'RUNNER_ENVIRONMENT': 'self-hosted'}),
    ('hosted-without-opt-in', [], {'GITHUB_ACTIONS': 'true', 'RUNNER_ENVIRONMENT': 'github-hosted'}),
]:
    with patch.dict(os.environ, environment, clear=True), \
         patch.object(namespace, 'system_tool', side_effect=lambda name: '/usr/bin/' + name) as tools, \
         patch.object(namespace.subprocess, 'run', return_value=subprocess.CompletedProcess([], 1)) as run:
        try:
            namespace.main(['peer', 'relay', 'observer', str(root / name), *options])
        except RuntimeError as error:
            assert 'sudo is restricted' in str(error)
        else:
            raise AssertionError('fixture attempted privileged fallback')
        assert [call.args[0] for call in tools.call_args_list] == ['unshare', 'python3']
        assert run.call_count == 1
        assert '--user' in run.call_args.args[0]
print('QAD namespace guards: host mutation and four unauthorized sudo fallbacks rejected')
