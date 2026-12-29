#!/usr/bin/env python3
"""Owned fresh user+network namespace: documentation-address source changes and opt-in native dual-stack streams."""
import argparse
import ipaddress
import json
import os
from pathlib import Path
import shutil
import signal
import socket
import stat
import struct
import subprocess
import sys
sys.dont_write_bytecode=True
from address_change import fixture_api,run_case
from address_flow import _Forwarder,_bind_routes,loopback

CHANGES={
    'ipv6-identifier':(socket.AF_INET6,'2001:db8:aa::2','2001:db8:aa::3','same_64'),
    'ipv6-prefix':(socket.AF_INET6,'2001:db8:aa::2','2001:db8:bb::3','different_64'),
    'ipv4-address':(socket.AF_INET,'192.0.2.2','192.0.2.3','not_applicable'),
    'native-dual':(socket.AF_INET6,'2001:db8:aa::2','2001:db8:bb::3','dual_stack_fixture'),
}

class IsolationFailure(RuntimeError):pass

def require(condition,label):
    if not condition:raise IsolationFailure(label)

def namespace(path):
    record=os.stat(path)
    return (record.st_dev,record.st_ino)

def mapping(text,uid):
    rows=[row.split() for row in text.splitlines() if row.strip()]
    require(type(uid) is int and uid>0 and rows==[['0',str(uid),'1']],'user_mapping')

def namespace_proof(parent_net,parent_user,current_net,current_user,uid_map,uid):
    for value in (parent_net,parent_user,current_net,current_user):
        require(isinstance(value,tuple) and len(value)==2 and all(type(n) is int and n>=0 for n in value) and value[1]>0,'namespace_identity')
    require(parent_net!=current_net and parent_user!=current_user,'namespace_not_new')
    mapping(uid_map,uid)

def inventory(links,addresses,routes,allowed=()):
    require(isinstance(links,list) and len(links)==1 and links[0].get('ifname')=='lo' and
            links[0].get('link_type')=='loopback','interfaces_not_only_lo')
    require(isinstance(addresses,list) and len(addresses)==1 and addresses[0].get('ifname')=='lo','address_interface')
    permitted={'127.0.0.1','::1',*allowed}
    present={row.get('local') for row in addresses[0].get('addr_info',[])}
    require(set(allowed)<=present,'configured_address_missing')
    for row in addresses[0].get('addr_info',[]):
        require(row.get('local') in permitted,'unexpected_address')
        if row.get('local') in allowed:
            require(row.get('prefixlen')==(32 if ipaddress.ip_address(row['local']).version==4 else 128),'address_prefix')
    require(isinstance(routes,list),'route_inventory')
    for row in routes:
        require(row.get('dev')=='lo' and not row.get('gateway') and not row.get('via') and
                row.get('dst') not in ('default','0.0.0.0/0','::/0') and not row.get('nexthops'),'external_route')


def system_tool(name):
    path=shutil.which(name)
    require(path is not None,'missing_'+name)
    path=Path(path).resolve(strict=True);record=path.stat()
    require(stat.S_ISREG(record.st_mode) and record.st_uid==0 and not record.st_mode&0o6022 and os.access(path,os.X_OK),'untrusted_'+name)
    return path


def approved_tool(path,identity):
    # Root-owned host files appear unmapped inside the new user namespace.
    # Trust the owning controller's prior UID check, not a child st_uid==0
    # test (which would instead mean the ordinary caller's mapped UID).
    require(isinstance(path,str) and Path(path).is_absolute(),'controller_tool')
    path=Path(path);record=path.stat()
    actual=[record.st_dev,record.st_ino,stat.S_IMODE(record.st_mode)]
    require(isinstance(identity,list) and identity==actual and stat.S_ISREG(record.st_mode) and
            not record.st_mode&0o6022 and record.st_mode&0o111,'controller_tool_changed')
    return path


class IsolatedScenario:
    def __init__(self,change,parent_net,parent_user,expected_net,expected_user,uid,ip):
        require(change in CHANGES,'change')
        self.change=change;self.family,self.old,self.new,self.relation=CHANGES[change]
        self.parent_net=tuple(parent_net);self.parent_user=tuple(parent_user)
        self.expected_net=tuple(expected_net);self.expected_user=tuple(expected_user);self.uid=uid;self.ip=ip
        namespace_proof(self.parent_net,self.parent_user,self.expected_net,self.expected_user,
                        Path('/proc/self/uid_map').read_text(),uid)
        self.addresses=(self.old,self.new,'192.0.2.2','192.0.2.3') if change=='native-dual' else (self.old,self.new)
        self.configured=False

    def recheck(self):
        require(sys.platform.startswith('linux') and os.geteuid()==0,'isolated_linux_required')
        require(namespace('/proc/self/ns/net')==self.expected_net and
                namespace('/proc/self/ns/user')==self.expected_user,'namespace_changed')
        namespace_proof(self.parent_net,self.parent_user,self.expected_net,self.expected_user,
                        Path('/proc/self/uid_map').read_text(),self.uid)
        require([name for _,name in socket.if_nameindex()]==['lo'],'interfaces_not_only_lo')
        def read(*args):
            result=subprocess.run([str(self.ip),'-j',*args],capture_output=True,timeout=5)
            require(result.returncode==0 and len(result.stdout)<=65536,'inventory_command')
            return json.loads(result.stdout)
        inventory(read('link','show'),read('address','show'),
                  read('-4','route','show','table','all')+read('-6','route','show','table','all'),
                  self.addresses if self.configured else ())

    def configure(self):
        self.recheck()
        # The only mutations in this entire driver. Every one rechecks that we
        # still occupy the controller-verified fresh namespace containing only lo.
        commands=[['link','set','dev','lo','up']]
        for host in self.addresses:
            ipv6=ipaddress.ip_address(host).version==6
            commands.append(['address','add',host+('/128' if ipv6 else '/32'),'dev','lo']+(['nodad'] if ipv6 else []))
        for command in commands:
            require(namespace('/proc/self/ns/net')==self.expected_net and
                    namespace('/proc/self/ns/user')==self.expected_user and
                    [name for _,name in socket.if_nameindex()]==['lo'],'namespace_changed')
            result=subprocess.run([str(self.ip),*command],capture_output=True,timeout=5)
            require(result.returncode==0,'address_configuration')
        self.configured=True
        self.recheck()
        # Bind, not route discovery or an external request. Requested family
        # unavailability is a preparation failure, never a successful skip.
        for host in self.addresses:
            family=socket.AF_INET6 if ipaddress.ip_address(host).version==6 else socket.AF_INET
            with socket.socket(family,socket.SOCK_DGRAM) as owned:
                if family==socket.AF_INET6:owned.setsockopt(socket.IPPROTO_IPV6,socket.IPV6_V6ONLY,1)
                owned.bind((host,0))

    def flow(self,family,client,target):
        require(self.configured and family==self.family,'unconfigured_family')
        self.recheck()
        client=loopback(client,family);target=loopback(target,family)
        base='127.0.0.1' if family==socket.AF_INET else '::1'
        sockets,reservations=_bind_routes(family,base,[self.old,self.new],same_port=True)
        flow=_Forwarder()
        try:
            flow._start(family,client,target,sockets,reservations)
            self.tuple_proof(flow)
        except BaseException:
            if hasattr(flow,'thread') and flow.thread.is_alive():flow.close()
            else:
                for owned in sockets+reservations:owned.close()
            raise
        return flow

    def tuple_proof(self,flow):
        old,new=[route.getsockname()[:2] for route in flow.routes]
        require(old[0]==self.old and new[0]==self.new and old[0]!=new[0] and old[1]==new[1],'tuple_not_changed')
        if self.family==socket.AF_INET6:
            same=ipaddress.ip_network(old[0]+'/64',strict=False)==ipaddress.ip_network(new[0]+'/64',strict=False)
            require(same==(self.relation=='same_64'),'prefix_relation')
        snapshot=flow.snapshot();new=snapshot['routes'][1]
        observed=new['sent']>0 and new['received']>0
        return dict(configured_sources_distinct=True,configured_source_port_preserved=True,
                    configured_prefix_relation=self.relation,forwarding_route_changed=snapshot['active']==1,
                    actual_source_address_change=observed,new_source_bidirectional_packets=observed)

    def summary(self):
        return dict(scope='owned_new_namespace_documentation_addresses',namespace_isolated=True,
                    interface_scope='new_namespace_lo_only',change=self.change,
                    configured_prefix_relation=self.relation,prefix_change='not_observed',physical_nic='unmeasured',dual_stack='unmeasured',nat64='unmeasured')


def packet(control):
    data=b''
    while b'\n' not in data:
        part=control.recv(4096-len(data));require(bool(part),'namespace_controller_closed')
        data+=part;require(len(data)<4096,'namespace_control_size')
    require(data.endswith(b'\n') and data.count(b'\n')==1,'namespace_control_shape')
    return json.loads(data)


def clean_environment():
    env=dict(os.environ)
    for key in ('HTTP_PROXY','HTTPS_PROXY','ALL_PROXY','http_proxy','https_proxy','all_proxy','NO_PROXY','no_proxy','LD_PRELOAD','KHOR_TEST_UDP_GATE'):
        env.pop(key,None)
    return env


def child(args):
    require(sys.platform.startswith('linux') and __debug__ and os.geteuid()==0,'isolated_linux_required')
    require(all(type(fd) is int and fd>2 for fd in (args.control_fd,args.parent_net_fd,args.parent_user_fd)),'missing_controller')
    with socket.socket(fileno=args.control_fd) as control:
        control.settimeout(10)
        require(control.family==socket.AF_UNIX and control.type==socket.SOCK_STREAM,'controller_socket')
        parent=struct.unpack('3i',control.getsockopt(socket.SOL_SOCKET,socket.SO_PEERCRED,12))[0]
        require(parent==os.getppid() and parent>0,'controller_parent')
        original=packet(control)
        current_net=namespace('/proc/self/ns/net');current_user=namespace('/proc/self/ns/user')
        original_net=(os.fstat(args.parent_net_fd).st_dev,os.fstat(args.parent_net_fd).st_ino)
        original_user=(os.fstat(args.parent_user_fd).st_dev,os.fstat(args.parent_user_fd).st_ino)
        namespace_proof(original_net,original_user,
                        current_net,current_user,Path('/proc/self/uid_map').read_text(),original.get('uid'))
        control.sendall(b'{"ready":true}\n')
        approved=packet(control)
        require(approved==dict(net=list(current_net),user=list(current_user),uid=original['uid']),'controller_not_approved')
    args.phase='namespace_inventory'
    fixture_api() # Reject missing reviewed cleanup before even configuring lo.
    ip=approved_tool(original.get('ip'),original.get('ip_identity'))
    scenario=IsolatedScenario(args.change,original_net,original_user,current_net,current_user,original['uid'],ip)
    args.phase='namespace_addresses'
    scenario.configure()
    args.family='ipv4' if scenario.family==socket.AF_INET else 'ipv6'
    # A controller interrupt must enter the existing runner's owned cleanup.
    def interrupt(_signal,_frame):raise InterruptedError('owned_controller_interrupted')
    signal.signal(signal.SIGTERM,interrupt)
    args.phase='owned_business'
    try:
        if args.change=='native-dual':run_network(args,original['uid'])
        else:run_case(args,isolated=scenario)
    finally:
        os.close(args.parent_net_fd);os.close(args.parent_user_fd)



def run_network(args,uid):
    require(args.network_test_bin is not None and sys.byteorder=='little','network_test_binary_required')
    root=args.root.resolve();root.mkdir(mode=0o700)
    gate=root/'dual.udp'
    fd=os.open(gate,os.O_CREAT|os.O_EXCL|os.O_WRONLY,0o600)
    try:os.write(fd,struct.pack('QQQ',0,0,0))
    finally:os.close(fd)
    env=clean_environment()
    env.update(LD_PRELOAD=str(args.gate),KHOR_TEST_UDP_GATE=str(gate),KHOR_G6_DUAL_GATE=str(gate),
               KHOR_G6_DUAL_PARENT_NET=str(args.parent_net_fd),KHOR_G6_DUAL_PARENT_USER=str(args.parent_user_fd),
               KHOR_G6_DUAL_UID=str(uid),KHOR_G6_DUAL_CASE=args.case)
    name=('p2p::recovery_tests::dual_pool::same_native_pool_endpoint_crosses_families_without_redial'
          if args.case.startswith('pool-') else
          'p2p::recovery_tests::dual_stack::same_native_endpoint_crosses_families_without_redial')
    process=None
    def private(name):return os.fdopen(os.open(root/name,os.O_WRONLY|os.O_CREAT|os.O_EXCL,0o600),'wb')
    with private('network.stdout') as out,private('network.stderr') as err:
        try:
            process=subprocess.Popen([str(args.network_test_bin),'--ignored','--exact',name,'--nocapture','--test-threads=1'],
                env=env,pass_fds=(args.parent_net_fd,args.parent_user_fd),stdin=subprocess.DEVNULL,stdout=out,stderr=err)
            process.wait(timeout=90)
        finally:
            if process is not None and process.poll() is None:
                process.kill();process.wait() # Only the single owned test process; its Relay/tasks die with it.
    with (root/'network.stdout').open('rb') as stream:output=stream.read(1048577)
    marker=network_result(output,process.returncode,args.case)
    result=dict(marker,scope='isolated_native_authenticated_network_stream',pty='unmeasured',host_grant='unmeasured',nat64='unmeasured')
    (root/'result.json').write_text(json.dumps(result,indent=2)+'\n')
    print(json.dumps(dict(passed=True,case=args.case,scope='isolated_native_authenticated_network_stream')))

def network_result(output,code,case):
    require(len(output)<=1048576,'network_output_size')
    require(code==0 and b'1 passed; 0 failed; 0 ignored;' in output,'network_test_failed')
    markers=[json.loads(line[len(b'G6_DUAL_RESULT='):]) for line in output.splitlines() if line.startswith(b'G6_DUAL_RESULT=')]
    require(len(markers)==1 and markers[0].get('passed') is True and markers[0].get('case')==case,'network_proof_missing')
    if case.startswith('pool-'):
        proof=markers[0]
        require(type(proof.get('real_pool_sources')) is int and proof['real_pool_sources']==2,
                'real_two_origin_pool_proof_missing')
        require(all(proof.get(key) is True for key in ('same_endpoint_and_connection','relay_retained',
                    'policy_denied_without_dispatch','reply_permission_denied_without_delivery')), 'pool_identity_or_revocation_proof_missing')
        require(proof.get('application_requests_received')==3 and proof.get('request_calls')==3 and
                proof.get('held_dispatches')==1, 'pool_original_request_count')
        require(type(proof.get('after_change_reply_ms')) is int and 0<=proof['after_change_reply_ms']<5000 and
                type(proof.get('fault_dropped_packets')) is int and proof['fault_dropped_packets']>0,
                'pool_original_deadline_or_fault_missing')
    return markers[0]

def launch(args):
    require(sys.platform.startswith('linux') and __debug__ and os.getuid()==os.geteuid() and os.getuid()>0,'ordinary_linux_user_required')
    fixture_api()
    names=('network_test_bin','gate') if args.change=='native-dual' else ('peer','node','host','gate')
    for name in names:
        require(isinstance(getattr(args,name,None),Path),'missing_owned_binary')
        setattr(args,name,getattr(args,name).resolve(strict=True))
    unshare=system_tool('unshare');ip=system_tool('ip');ip_record=ip.stat()
    tool_identity=[ip_record.st_dev,ip_record.st_ino,stat.S_IMODE(ip_record.st_mode)]
    parent_net=os.open('/proc/self/ns/net',os.O_RDONLY|os.O_CLOEXEC)
    parent_user=os.open('/proc/self/ns/user',os.O_RDONLY|os.O_CLOEXEC)
    parent,owned=socket.socketpair(socket.AF_UNIX,socket.SOCK_STREAM)
    process=None
    try:
        command=[str(unshare),'-Urn','--',sys.executable,'-BS',str(Path(__file__).resolve()),'--namespace-child',
                 '--control-fd',str(owned.fileno()),'--parent-net-fd',str(parent_net),'--parent-user-fd',str(parent_user),
                 '--change',args.change,'--case',args.case,'--root',str(args.root)]
        for name in names:command+=['--'+name.replace('_','-'),str(getattr(args,name))]
        args.phase='namespace_launch'
        process=subprocess.Popen(command,pass_fds=(owned.fileno(),parent_net,parent_user),stdin=subprocess.DEVNULL,
                                 stdout=subprocess.PIPE,stderr=subprocess.PIPE,start_new_session=True,env=clean_environment())
        owned.close();parent.settimeout(10)
        parent.sendall((json.dumps(dict(uid=os.getuid(),ip=str(ip),ip_identity=tool_identity))+'\n').encode())
        try:
            require(packet(parent)==dict(ready=True),'namespace_not_ready')
        except (IsolationFailure,TimeoutError):
            if process.poll() is not None:
                args.child_exit_code=process.returncode
                raise IsolationFailure('namespace_launch_unavailable') from None
            raise
        args.phase='namespace_confirmation'
        # Only this Popen-owned child is inspected, never enumerated processes.
        net=namespace(f'/proc/{process.pid}/ns/net');user=namespace(f'/proc/{process.pid}/ns/user')
        namespace_proof(namespace('/proc/self/ns/net'),namespace('/proc/self/ns/user'),net,user,
                        Path(f'/proc/{process.pid}/uid_map').read_text(),os.getuid())
        parent.sendall((json.dumps(dict(net=list(net),user=list(user),uid=os.getuid()))+'\n').encode())
        parent.close()
        args.phase='owned_business'
        output,error=process.communicate()
        args.child_exit_code=process.returncode
        require(process.returncode==0,'owned_case_failed')
        require(len(output)<=65536 and len(error)<=1048576,'owned_output_size')
        # The business runner prints only its fixed result summary. Do not copy
        # arbitrary child stderr, components, namespace IDs or addresses.
        rows=[json.loads(line) for line in output.splitlines()]
        require(len(rows)==1 and rows[0].get('passed') is True,'owned_result_shape')
        scope='isolated_native_authenticated_network_stream' if args.change=='native-dual' else 'owned_new_namespace_documentation_addresses'
        if args.change=='native-dual':require(rows[0].get('case')==args.case and rows[0].get('scope')==scope,'owned_result_case')
        print(json.dumps(dict(passed=True,change=args.change,case=args.case,scope=scope)))
    finally:
        parent.close();owned.close();os.close(parent_net);os.close(parent_user)
        if process is not None and process.poll() is None:
            try:process.send_signal(signal.SIGTERM)
            except ProcessLookupError:pass
            try:process.communicate(timeout=60)
            except subprocess.TimeoutExpired:
                try:os.killpg(process.pid,signal.SIGKILL)
                except ProcessLookupError:pass
                process.communicate()
                raise IsolationFailure('owned_cleanup_timeout') from None
        if process is not None:
            if process.stdout is not None:process.stdout.close()
            if process.stderr is not None:process.stderr.close()


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    for name in ('peer','node','host','network-test-bin'):parser.add_argument('--'+name,type=Path)
    for name in ('gate','root'):parser.add_argument('--'+name,type=Path,required=True)
    parser.add_argument('--change',choices=tuple(CHANGES),required=True)
    parser.add_argument('--case',choices=('stable','rebind','blackhole','v4-v6','v6-v4','no-path','monitor-v4-v6','monitor-v6-v4','monitor-relay','pool-monitor-v4-v6','pool-monitor-v6-v4','pool-monitor-relay'),required=True)
    parser.add_argument('--namespace-child',action='store_true',help=argparse.SUPPRESS)
    for name in ('control-fd','parent-net-fd','parent-user-fd'):parser.add_argument('--'+name,type=int,help=argparse.SUPPRESS)
    args=parser.parse_args();args.phase='preflight';args.child_exit_code=None
    try:
        require((args.case in ('v4-v6','v6-v4','no-path','monitor-v4-v6','monitor-v6-v4','monitor-relay','pool-monitor-v4-v6','pool-monitor-v6-v4','pool-monitor-relay'))==(args.change=='native-dual'),'case_scope')
        require((args.network_test_bin is not None)==(args.change=='native-dual'),'binary_scope')
        if args.change=='native-dual':require(all(value is None for value in (args.peer,args.node,args.host)),'unused_business_binary')
        if args.namespace_child:child(args)
        else:
            require(all(value is None for value in (args.control_fd,args.parent_net_fd,args.parent_user_fd)),'unexpected_controller')
            launch(args)
    except (Exception,KeyboardInterrupt) as error:
        # Only fixed failure kinds are public; existing business details stay in
        # the new private fixture root. No raw command output escapes.
        labels={PermissionError:'namespace_permission',FileNotFoundError:'missing_prerequisite',
                subprocess.TimeoutExpired:'preparation_command_timeout',TimeoutError:'namespace_handshake_timeout',
                KeyboardInterrupt:'controller_interrupted'}
        label=str(error) if type(error) is IsolationFailure else labels.get(type(error),'preparation_or_owned_case')
        print(json.dumps(dict(passed=False,stage=args.phase,failure=label,child_exit_code=args.child_exit_code)),file=sys.stderr)
        return 1
    return 0

if __name__=='__main__':raise SystemExit(main())
