"""Lightweight loopback controls; no Khor binary or system settings."""
import copy
import socket
import sys
import subprocess
import tempfile
from pathlib import Path
import time
import unittest
from address_flow import AddressFlow,loopback,migration_proof


def wait(predicate):
    end=time.monotonic()+1
    while time.monotonic()<end:
        if predicate():return
        time.sleep(.005)
    raise AssertionError('owned control deadline')


class FlowControls(unittest.TestCase):
    def exercise(self,family,blackhole,change=False):
        host='127.0.0.1' if family==socket.AF_INET else '::1'
        client=socket.socket(family,socket.SOCK_DGRAM);server=socket.socket(family,socket.SOCK_DGRAM)
        client.bind((host,0));server.bind((host,0));client.settimeout(.1);server.settimeout(.1)
        flow=None
        try:
            flow=AddressFlow(family,client.getsockname(),server.getsockname(),second_host='127.0.0.2' if change else None)
            client.sendto(b'first',flow.hint);body,old=server.recvfrom(64);self.assertEqual(body,b'first')
            server.sendto(body,old);self.assertEqual(client.recvfrom(64)[0],b'first')
            before=flow.switch(blackhole=blackhole)
            client.sendto(b'next',flow.hint)
            if blackhole:
                with self.assertRaises(socket.timeout):server.recvfrom(64)
                wait(lambda:flow.snapshot()['discarded']>0)
            else:
                body,new=server.recvfrom(64);self.assertEqual(body,b'next');self.assertNotEqual(new,old)
                self.assertEqual(new[:2],flow.routes[1].getsockname()[:2])
                server.sendto(body,new);self.assertEqual(client.recvfrom(64)[0],b'next')
            server.sendto(b'late',old)
            wait(lambda:flow.snapshot()['routes'][0]['retired']>0)
            with self.assertRaises(socket.timeout):client.recvfrom(64)
            migration_proof(before,flow.snapshot(),blackhole=blackhole)
            with self.assertRaises(AssertionError):flow.switch()
        finally:
            if flow is not None:flow.close()
            client.close();server.close()
        self.assertTrue(flow.snapshot()['closed'])

    def test_ipv4_actual_port_rebinding(self):self.exercise(socket.AF_INET,False)
    @unittest.skipUnless(sys.platform.startswith('linux'),'127.0.0.2 requires pre-existing Linux loopback semantics')
    def test_ipv4_actual_address_and_port_change(self):self.exercise(socket.AF_INET,False,True)
    def test_ipv6_actual_port_rebinding(self):self.exercise(socket.AF_INET6,False)
    def test_blackhole_does_not_naturally_forward_on_the_retired_path(self):self.exercise(socket.AF_INET,True)

    def test_foreign_client_or_target_never_gets_forwarded(self):
        with socket.socket(socket.AF_INET,socket.SOCK_DGRAM) as client,socket.socket(socket.AF_INET,socket.SOCK_DGRAM) as target,socket.socket(socket.AF_INET,socket.SOCK_DGRAM) as foreign:
            for owned in (client,target,foreign):owned.bind(('127.0.0.1',0));owned.settimeout(.1)
            flow=AddressFlow(socket.AF_INET,client.getsockname(),target.getsockname())
            try:
                foreign.sendto(b'other-client',flow.hint)
                foreign.sendto(b'other-target',flow.routes[0].getsockname())
                wait(lambda:flow.snapshot()['foreign']==2)
                for receiver in (client,target):
                    with self.assertRaises(socket.timeout):receiver.recvfrom(64)
            finally:flow.close()

    def test_missing_changed_or_one_way_evidence_and_foreign_traffic_are_rejected(self):
        before=dict(active=0,blackhole=False,routes=[dict(sent=1,received=1),dict(sent=0,received=0)],foreign=0,discarded=0,errors=0)
        good=copy.deepcopy(before);good['active']=1;good['routes'][1]=dict(sent=2,received=1)
        migration_proof(before,good)
        for patch in ('unchanged','old_sent','old_received','no_sent','no_received','foreign','error'):
            bad=copy.deepcopy(good)
            if patch=='unchanged':bad['active']=0
            elif patch=='old_sent':bad['routes'][0]['sent']+=1
            elif patch=='old_received':bad['routes'][0]['received']+=1
            elif patch=='no_sent':bad['routes'][1]['sent']=0
            elif patch=='no_received':bad['routes'][1]['received']=0
            elif patch=='foreign':bad['foreign']=1
            else:bad['errors']=1
            with self.assertRaises(AssertionError):migration_proof(before,bad)
        with self.assertRaises(AssertionError):migration_proof(before,good,blackhole=True)

    def test_missing_or_incompatible_cleanup_rejects_before_writes_and_processes(self):
        source=Path(__file__).parent
        for stub in ('class Lab: pass',
                     'class FixtureCleanup:\n @staticmethod\n def _valid_id(value): return True'):
            with tempfile.TemporaryDirectory() as parent:
                root=Path(parent);network=root/'tests/network';runtime=root/'tests/runtime'
                network.mkdir(parents=True);runtime.mkdir()
                for name in ('address_change.py','address_flow.py'):(network/name).write_bytes((source/name).read_bytes())
                (runtime/'verify.py').write_text(stub)
                fixture=root/'must-not-exist'
                command=[sys.executable,str(network/'address_change.py'),'--family','ipv4','--case','rebind','--root',str(fixture)]
                for name in ('peer','node','host','gate'):command+=['--'+name,str(root/'never-executed')]
                result=subprocess.run(command,capture_output=True,text=True,timeout=3)
                self.assertNotEqual(result.returncode,0)
                self.assertIn('requires reviewed cleanup integration',result.stderr)
                self.assertEqual(result.stdout,'')
                self.assertFalse(fixture.exists())
                self.assertFalse(list(root.rglob('__pycache__')))

    def test_nonloopback_wrong_family_and_unbound_targets_fail_before_sockets(self):
        for address,family in [(('192.0.2.1',1234),socket.AF_INET),(('127.0.0.1',0),socket.AF_INET),(('::1',1234),socket.AF_INET)]:
            with self.assertRaises(AssertionError):loopback(address,family)


if __name__=='__main__':unittest.main()
