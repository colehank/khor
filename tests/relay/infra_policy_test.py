"""Source-only controls for the opt-in real Relay policy conformance driver."""
import ast
import json
from pathlib import Path
import shutil
import socket
import subprocess
import sys
import tempfile
import unittest
from types import SimpleNamespace
from unittest.mock import MagicMock,Mock

SOURCE=Path(__file__).with_name('verify.py').read_text()
TREE=ast.parse(SOURCE)


def definitions(*names,**scope):
    nodes=[node for node in TREE.body if isinstance(node,(ast.FunctionDef,ast.ClassDef)) and node.name in names]
    assert len(nodes)==len(names)
    exec(compile(ast.Module(body=nodes,type_ignores=[]),'synthetic-driver','exec'),scope)
    return scope


class InfrastructureControls(unittest.TestCase):
    def test_legacy_and_v1_profile_and_effective_switch_preserve_source(self):
        for selected in (False,True):
            scope=definitions('profile','set_infrastructure_enabled',json=json,shutil=shutil,infrastructure_v1=selected)
            with tempfile.TemporaryDirectory() as parent:
                path=scope['profile'](Path(parent),'http://127.0.0.1:12345/')
                value=json.loads(path.read_text())
                if not selected:
                    self.assertEqual(value,dict(mode='relay_only',relay_url='http://127.0.0.1:12345/',token_file='relay.token'))
                    with self.assertRaises(AssertionError):scope['set_infrastructure_enabled'](path,False)
                else:
                    self.assertEqual(value['mode'],'infrastructure_v1')
                    self.assertEqual(value['source']['selection'],'force')
                    self.assertEqual(value['source']['kind'],'self_hosted_relay')
                    self.assertEqual(value['source']['token_file'],'relay.token')
                    scope['set_infrastructure_enabled'](path,False)
                    disabled=json.loads(path.read_text())
                    self.assertIs(disabled['enabled'],False)
                    self.assertEqual(disabled['source'],value['source'])
                    scope['set_infrastructure_enabled'](path,True)
                    self.assertEqual(json.loads(path.read_text()),value)
                    before=path.read_bytes()
                    with self.assertRaises(AssertionError):scope['set_infrastructure_enabled'](path,'false')
                    self.assertEqual(path.read_bytes(),before)

    def test_missing_cleanup_rejects_before_driver_writes_or_product_processes(self):
        with tempfile.TemporaryDirectory() as parent:
            tree=Path(parent)/'tests/relay';tree.mkdir(parents=True)
            script=tree/'verify.py';script.write_text(SOURCE)
            root=Path(parent)/'must-not-be-created'
            result=subprocess.run([sys.executable,'-B',str(script),'missing-peer','missing-node','missing-host','missing-relay',str(root),'--infrastructure-v1'],capture_output=True,text=True)
            self.assertNotEqual(result.returncode,0)
            self.assertIn('requires reviewed cleanup prerequisite bf90c72da',result.stderr)
            self.assertFalse(root.exists())
            self.assertFalse(list(Path(parent).rglob('__pycache__')))
            self.assertEqual(result.stdout,'')
            result=subprocess.run([sys.executable,'-B',str(script),'missing-peer','missing-node','missing-host','missing-relay',str(root),'--unsupported'],capture_output=True,text=True)
            self.assertNotEqual(result.returncode,0)
            self.assertIn('unknown Relay fixture option',result.stderr)
            self.assertFalse(root.exists())

    def test_legacy_prelude_does_not_import_or_require_new_cleanup(self):
        prelude=[]
        for node in TREE.body:
            if isinstance(node,ast.Assign) and any(isinstance(name,ast.Name) and name.id=='root' for name in node.targets):break
            if isinstance(node,ast.Assign) and isinstance(node.targets[0],ast.Tuple):break
            if not isinstance(node,(ast.Import,ast.ImportFrom,ast.Expr)):prelude.append(node)
        scope=dict(sys=SimpleNamespace(argv=['verify.py','peer','node','host','relay','private-root']),Path=Path,__file__=str(Path(__file__).with_name('verify.py')))
        exec(compile(ast.Module(body=prelude,type_ignores=[]),'legacy-prelude','exec'),scope)
        self.assertFalse(scope['infrastructure_v1'])
        self.assertNotIn('FixtureCleanup',scope)

    def test_serde_schema_contains_the_required_fixture_fields(self):
        policy=Path(__file__).resolve().parents[2]/'crates/network/src/p2p/policy.rs'
        declaration=policy.read_text().split('enum FileConfig {',1)[1].split('RelayOnly {',1)[0]
        self.assertRegex(declaration,r'InfrastructureV1\s*\{[^}]*enabled:\s*bool')
        self.assertRegex(declaration,r'InfrastructureV1\s*\{[^}]*source:\s*InfrastructureSource')

    def test_receiver_counts_tcp_accept_even_without_an_http_request(self):
        scope=definitions('Trap',socket=socket)
        trap=scope['Trap'].__new__(scope['Trap'])
        trap.closed=False;trap.count=0;trap.location=None
        connection=MagicMock();connection.__enter__.return_value=connection
        connection.recv.side_effect=socket.timeout()
        trap.sock=Mock();trap.sock.accept.side_effect=[(connection,None),OSError()]
        trap.loop()
        self.assertEqual(trap.count,1)
        self.assertFalse(connection.sendall.called)

    def test_trap_close_requires_owned_thread_exit(self):
        scope=definitions('Trap',socket=socket)
        trap=scope['Trap'].__new__(scope['Trap']);trap.sock=Mock();trap.thread=Mock()
        trap.thread.is_alive.return_value=True
        with self.assertRaises(AssertionError):trap.close()
        trap.sock.close.assert_called_once()
        trap.thread.join.assert_called_once_with(timeout=3)


if __name__=='__main__':unittest.main()
