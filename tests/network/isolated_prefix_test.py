"""Pure isolation/policy controls; never invoke unshare, ip or a Khor binary."""
import copy
import json
from pathlib import Path
import socket
import stat
import subprocess
import sys
import tempfile
import unittest
from types import SimpleNamespace
from unittest.mock import Mock,patch
sys.dont_write_bytecode=True
import isolated_prefix as qa
from address_flow import AddressFlow,_bind_routes


class IsolationControls(unittest.TestCase):
    def test_new_user_and_network_namespaces_and_exact_mapping_are_required(self):
        qa.namespace_proof((1,10),(1,11),(1,12),(1,13),'0 1000 1\n',1000)
        for net,user,mapping,uid in (((1,10),(1,13),'0 1000 1',1000),
                                     ((1,12),(1,11),'0 1000 1',1000),
                                     ((1,12),(1,13),'0 0 4294967295',1000),
                                     ((1,12),(1,13),'0 1000 1\n1 1001 1',1000),
                                     ((1,12),(1,13),'0 1001 1',1000),
                                     ((1,12),(1,13),'0 0 1',0)):
            with self.subTest(net=net,user=user,mapping=mapping),self.assertRaises(qa.IsolationFailure):
                qa.namespace_proof((1,10),(1,11),net,user,mapping,uid)

    @staticmethod
    def inventory():
        return ([dict(ifname='lo',link_type='loopback')],
                [dict(ifname='lo',addr_info=[dict(local='127.0.0.1',prefixlen=8),dict(local='::1',prefixlen=128)])],
                [dict(dev='lo',dst='127.0.0.0/8'),dict(dev='lo',dst='::1')])

    def test_only_lo_no_other_address_default_route_gateway_or_interface(self):
        qa.inventory(*self.inventory())
        for change in range(7):
            links,addresses,routes=copy.deepcopy(self.inventory())
            if change==0:links.append(dict(ifname='eth0',link_type='ether'))
            elif change==1:links[0]['link_type']='ether'
            elif change==2:addresses[0]['addr_info'].append(dict(local='192.0.2.3',prefixlen=32))
            elif change==3:routes.append(dict(dev='lo',dst='default'))
            elif change==4:routes.append(dict(dev='lo',dst='192.0.2.0/24',gateway='192.0.2.1'))
            elif change==5:routes.append(dict(dev='eth0',dst='192.0.2.0/24'))
            else:routes.append(dict(dev='lo',dst='192.0.2.0/24',nexthops=[dict(dev='lo')]))
            with self.subTest(change=change),self.assertRaises(qa.IsolationFailure):qa.inventory(links,addresses,routes)

    def test_configured_documentation_addresses_must_really_be_present_with_host_masks(self):
        links,addresses,routes=self.inventory()
        with self.assertRaises(qa.IsolationFailure):qa.inventory(links,addresses,routes,('2001:db8:aa::2',))
        addresses[0]['addr_info'].append(dict(local='2001:db8:aa::2',prefixlen=128))
        qa.inventory(links,addresses,routes,('2001:db8:aa::2',))
        addresses[0]['addr_info'][-1]['prefixlen']=64
        with self.assertRaises(qa.IsolationFailure):qa.inventory(links,addresses,routes,('2001:db8:aa::2',))

    def test_parent_validated_tool_is_pinned_even_when_host_root_uid_is_unmapped(self):
        record=SimpleNamespace(st_dev=1,st_ino=200,st_mode=stat.S_IFREG|0o755,st_uid=65534)
        with patch.object(qa.Path,'stat',return_value=record):
            self.assertEqual(qa.approved_tool('/system/ip',[1,200,0o755]),Path('/system/ip'))
            for path,identity in (('relative-ip',[1,200,0o755]),('/system/ip',[1,201,0o755]),('/system/ip',None)):
                with self.assertRaises(qa.IsolationFailure):qa.approved_tool(path,identity)
        record.st_mode=stat.S_IFREG|0o777
        with patch.object(qa.Path,'stat',return_value=record),self.assertRaises(qa.IsolationFailure):
            qa.approved_tool('/system/ip',[1,200,0o777])

    def test_namespace_guard_failure_precedes_every_network_command_or_socket(self):
        with patch.object(qa.sys,'platform','linux'),patch.object(qa.os,'geteuid',return_value=0), \
                patch.object(qa.Path,'read_text',return_value='0 1000 1\n'), \
                patch.object(qa,'namespace',side_effect=lambda path:(1,12) if path.endswith('/net') else (1,13)), \
                patch.object(qa.socket,'if_nameindex',return_value=[(1,'lo'),(2,'eth0')]), \
                patch.object(qa.subprocess,'run') as command,patch.object(qa.socket,'socket') as bind:
            scenario=qa.IsolatedScenario('ipv6-identifier',(1,10),(1,11),(1,12),(1,13),1000,Path('/system/ip'))
            with self.assertRaises(qa.IsolationFailure):scenario.configure()
            command.assert_not_called();bind.assert_not_called()

    def test_direct_child_flag_without_owned_controller_never_runs_network_commands(self):
        args=SimpleNamespace(control_fd=None,parent_net_fd=None,parent_user_fd=None)
        with patch.object(qa.sys,'platform','linux'),patch.object(qa.os,'geteuid',return_value=0), \
                patch.object(qa.subprocess,'run') as command,patch.object(qa.socket,'socket') as bind:
            with self.assertRaises(qa.IsolationFailure):qa.child(args)
            command.assert_not_called();bind.assert_not_called()

    def test_root_or_missing_reviewed_cleanup_rejects_before_launch(self):
        args=SimpleNamespace()
        with patch.object(qa.sys,'platform','linux'),patch.object(qa.os,'getuid',return_value=0), \
                patch.object(qa.os,'geteuid',return_value=0),patch.object(qa.subprocess,'Popen') as launch:
            with self.assertRaises(qa.IsolationFailure):qa.launch(args)
            launch.assert_not_called()
        with patch.object(qa.sys,'platform','linux'),patch.object(qa.os,'getuid',return_value=1000), \
                patch.object(qa.os,'geteuid',return_value=1000),patch.object(qa,'fixture_api',side_effect=RuntimeError('synthetic missing cleanup')), \
                patch.object(qa,'system_tool') as tool,patch.object(qa.subprocess,'Popen') as launch:
            with self.assertRaises(RuntimeError):qa.launch(args)
            tool.assert_not_called();launch.assert_not_called()

    def test_normal_loopback_entry_still_rejects_documentation_addresses_before_sockets(self):
        for client,target,second in ((('192.0.2.2',40000),('127.0.0.1',40001),None),
                                     (('127.0.0.1',40000),('192.0.2.3',40001),None),
                                     (('127.0.0.1',40000),('127.0.0.1',40001),'192.0.2.3')):
            with patch('address_flow.socket.socket') as bind,self.assertRaises(AssertionError):
                AddressFlow(socket.AF_INET,client,target,second_host=second)
            bind.assert_not_called()

    def test_same_port_routes_hold_a_distinct_numeric_loopback_reservation(self):
        class Owned:
            next_port=40000
            def __init__(self,*_):self.bound=None;self.closed=False
            def setsockopt(self,*_):pass
            def setblocking(self,*_):pass
            def bind(self,address):
                host,port=address
                if not port:Owned.next_port+=1;port=Owned.next_port
                self.bound=(host,port)
            def getsockname(self):return self.bound
            def close(self):self.closed=True
        made=[]
        def create(*args):owned=Owned(*args);made.append(owned);return owned
        with patch('address_flow.socket.socket',side_effect=create):
            sockets,reservations=_bind_routes(socket.AF_INET6,'::1',['2001:db8:aa::2','2001:db8:aa::3'],same_port=True)
        self.assertEqual(len(sockets),3);self.assertEqual(len(reservations),1)
        self.assertEqual(sockets[1].bound[1],sockets[2].bound[1])
        self.assertEqual(reservations[0].bound,('::1',sockets[1].bound[1]))
        self.assertNotEqual(sockets[0].bound[1],sockets[1].bound[1])
        for owned in made:owned.close()

    def test_failed_documentation_bind_closes_every_owned_socket_and_reservation(self):
        made=[]
        class Owned:
            def __init__(self,*_):self.closed=False;made.append(self)
            def setsockopt(self,*_):pass
            def setblocking(self,*_):pass
            def getsockname(self):return ('::1',40000)
            def bind(self,address):
                if address[0]=='2001:db8:aa::3':raise OSError('synthetic bind failure')
            def close(self):self.closed=True
        with patch('address_flow.socket.socket',side_effect=Owned),self.assertRaises(OSError):
            _bind_routes(socket.AF_INET6,'::1',['2001:db8:aa::2','2001:db8:aa::3'],same_port=True)
        self.assertEqual(len(made),4)
        self.assertTrue(all(owned.closed for owned in made))

    def test_tuple_configuration_is_not_claimed_as_observed_change(self):
        scenario=qa.IsolatedScenario.__new__(qa.IsolatedScenario)
        scenario.family,scenario.old,scenario.new,scenario.relation=qa.CHANGES['ipv6-identifier']
        routes=[Mock(),Mock()]
        routes[0].getsockname.return_value=(scenario.old,40000)
        routes[1].getsockname.return_value=(scenario.new,40000)
        flow=Mock(routes=routes)
        for active,sent,received,actual in ((0,0,0,False),(1,1,0,False),(1,1,1,True)):
            flow.snapshot.return_value=dict(active=active,routes=[{},dict(sent=sent,received=received)])
            proof=scenario.tuple_proof(flow)
            self.assertEqual(proof['actual_source_address_change'],actual)
            self.assertEqual(proof['configured_prefix_relation'],'same_64')
            self.assertNotIn('2001:',json.dumps(proof))
        routes[1].getsockname.return_value=(scenario.new,40001)
        with self.assertRaises(qa.IsolationFailure):scenario.tuple_proof(flow)

    def test_child_cli_missing_controller_has_fixed_failure_and_no_fixture_directory(self):
        with tempfile.TemporaryDirectory() as parent:
            root=Path(parent)/'must-not-exist'
            command=[sys.executable,'-BS',str(Path(qa.__file__)),'--namespace-child','--change','ipv6-identifier','--case','rebind','--root',str(root)]
            for name in ('peer','node','host','gate'):command+=['--'+name,'never-executed-private-control']
            result=subprocess.run(command,capture_output=True,text=True,timeout=3)
            self.assertNotEqual(result.returncode,0)
            self.assertFalse(root.exists());self.assertEqual(result.stdout,'')
            self.assertNotIn('never-executed-private-control',result.stderr)
            self.assertFalse(list(Path(parent).rglob('__pycache__')))
            self.assertFalse(json.loads(result.stderr)['passed'])

class DualControls(unittest.TestCase):
    def test_exact_one_test_and_one_matching_proof_are_both_required(self):
        marker=b'G6_DUAL_RESULT={"passed":true,"case":"v4-v6"}\n'
        passed=b'test result: ok. 1 passed; 0 failed; 0 ignored;\n'
        self.assertTrue(qa.network_result(marker+passed,0,'v4-v6')['passed'])
        class LegacyLine(bytes):
            def removeprefix(self,*_):raise AssertionError('Python 3.8 has no removeprefix')
        class LegacyOutput(bytes):
            def splitlines(self):return [LegacyLine(line) for line in super().splitlines()]
        self.assertTrue(qa.network_result(LegacyOutput(marker+passed),0,'v4-v6')['passed'])
        for output,code,case in ((marker,0,'v4-v6'),(passed,0,'v4-v6'),
                                 (marker+passed,1,'v4-v6'),(marker+passed,0,'v6-v4'),
                                 (marker+marker+passed,0,'v4-v6'),
                                 (marker+b'0 passed; 0 failed; 0 ignored;',0,'v4-v6')):
            with self.subTest(code=code,case=case),self.assertRaises(qa.IsolationFailure):
                qa.network_result(output,code,case)

    def test_dual_requires_explicit_case_and_binary_scope_before_preparation(self):
        with tempfile.TemporaryDirectory() as parent:
            root=Path(parent)/'never-created'
            base=[sys.executable,'-BS',str(Path(qa.__file__)),'--gate','never-executed','--root',str(root)]
            for flags in (['--change','native-dual','--case','rebind'],
                          ['--change','native-dual','--case','v4-v6'],
                          ['--change','ipv4-address','--case','stable','--network-test-bin','never-executed'],
                          ['--change','native-dual','--case','v4-v6','--network-test-bin','never-executed','--peer','never-executed']):
                result=subprocess.run(base+flags,capture_output=True,text=True,timeout=3)
                self.assertNotEqual(result.returncode,0);self.assertFalse(root.exists())
                self.assertEqual(result.stdout,'');self.assertNotIn('never-executed',result.stderr)
                self.assertEqual(json.loads(result.stderr)['stage'],'preflight')

    def test_monitor_enums_are_independent_and_still_require_owned_namespace(self):
        with tempfile.TemporaryDirectory() as parent:
            root=Path(parent)/'never-created'
            for case in ('monitor-v4-v6','monitor-v6-v4','monitor-relay'):
                command=[sys.executable,'-BS',str(Path(qa.__file__)),'--namespace-child','--change','native-dual',
                         '--case',case,'--network-test-bin','never-executed','--gate','never-executed','--root',str(root)]
                result=subprocess.run(command,capture_output=True,text=True,timeout=3)
                self.assertNotEqual(result.returncode,0);self.assertFalse(root.exists())
                self.assertFalse(json.loads(result.stderr)['passed']);self.assertEqual(result.stdout,'')
                self.assertNotIn('never-executed',result.stderr)
                marker=('G6_DUAL_RESULT='+json.dumps(dict(passed=True,case=case))+'\n1 passed; 0 failed; 0 ignored;').encode()
                self.assertEqual(qa.network_result(marker,0,case)['case'],case)
                with self.assertRaises(qa.IsolationFailure):qa.network_result(marker,0,'v4-v6')

    def test_owned_network_process_is_killed_and_reaped_on_controller_interruption(self):
        with tempfile.TemporaryDirectory() as parent:
            args=SimpleNamespace(network_test_bin=Path('/owned/test'),root=Path(parent)/'new',gate=Path('/owned/gate'),
                                 parent_net_fd=10,parent_user_fd=11,case='v4-v6')
            process=Mock(returncode=None)
            process.wait.side_effect=[InterruptedError('synthetic controller cancellation'),None]
            process.poll.return_value=None
            with patch.object(qa.subprocess,'Popen',return_value=process) as launch, \
                    self.assertRaises(InterruptedError):qa.run_network(args,1000)
            process.kill.assert_called_once();self.assertEqual(process.wait.call_count,2)
            self.assertEqual(launch.call_args.kwargs['pass_fds'],(10,11))
            self.assertNotIn('--peer',launch.call_args.args[0])
            for name in ('dual.udp','network.stdout','network.stderr'):
                self.assertEqual(stat.S_IMODE((args.root/name).stat().st_mode),0o600)

    def test_dual_configured_inventory_requires_both_families_and_exact_host_masks(self):
        links,addresses,routes=IsolationControls.inventory()
        approved=('2001:db8:aa::2','2001:db8:bb::3','192.0.2.2','192.0.2.3')
        for address in approved:
            addresses[0]['addr_info'].append(dict(local=address,prefixlen=128 if ':' in address else 32))
        qa.inventory(links,addresses,routes,approved)
        addresses[0]['addr_info'].pop()
        with self.assertRaises(qa.IsolationFailure):qa.inventory(links,addresses,routes,approved)

if __name__=='__main__':unittest.main()
