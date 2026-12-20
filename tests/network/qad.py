#!/usr/bin/env python3
"""Explicit native QAD over TLS on one bound IP; never configures machine networking."""
import json
import ipaddress
import hashlib
import mmap
import os
from pathlib import Path
import select
import shutil
import signal
import socket
import struct
import subprocess
import sys
import time

if not __debug__:
    raise RuntimeError('run without Python -O')
peer, relay, observer = [str(Path(p).resolve()) for p in sys.argv[1:4]]
root = Path(sys.argv[4]).resolve()
assert len(sys.argv) == 5 or sys.argv[5:] == ['--without-global-ipv6']
without_global_ipv6 = len(sys.argv) == 6
os.umask(0o077)
root.mkdir(mode=0o700)
children, buffers, observations = [], {}, []
secret = os.urandom(24).hex()
current_case, stage, diagnostics = None, 'setup', []


def digest(path):
    result = hashlib.sha256()
    with Path(path).open('rb') as source:
        for chunk in iter(lambda: source.read(1024 * 1024), b''):
            result.update(chunk)
    return result.hexdigest()


def interface_diagnostic():
    def disabled(interface):
        path = Path('/proc/sys/net/ipv6/conf') / interface / 'disable_ipv6'
        return path.read_text().strip() == '1' if path.exists() else None
    result = {'linux_ipv6_disabled_all': disabled('all'),
              'linux_ipv6_disabled_loopback': disabled('lo'),
              'python_socket_ipv6_supported': socket.has_ipv6}
    path = Path('/proc/net/if_inet6')
    if not path.exists():
        return dict(result, linux_nonlocal_ipv6_present=None)
    addresses = [ipaddress.IPv6Address(int(row.split()[0], 16))
                 for row in path.read_text().splitlines()]
    return dict(result, linux_nonlocal_ipv6_present=any(
        not (a.is_loopback or a.is_link_local or a.is_multicast or a.is_unspecified)
        for a in addresses))


def launch(arguments, env=None):
    with (root / ('process-%s.stderr' % len(children))).open('wb') as log:
        process = subprocess.Popen(list(map(str, arguments)), stdin=subprocess.PIPE,
                                   stdout=subprocess.PIPE, stderr=log, env=env)
    children.append(process)
    buffers[process.pid] = b''
    return process


def receive(process, within=10):
    end = time.monotonic() + within
    while b'\n' not in buffers[process.pid]:
        remaining = end - time.monotonic()
        if remaining <= 0 or not select.select([process.stdout], [], [], remaining)[0]:
            raise TimeoutError('native QAD fixture or status response missing')
        data = os.read(process.stdout.fileno(), 262144)
        if not data:
            raise RuntimeError('process closed before response')
        assert secret.encode() not in data
        buffers[process.pid] += data
    line, buffers[process.pid] = buffers[process.pid].split(b'\n', 1)
    return json.loads(line)


def command(*arguments):
    result = subprocess.run([peer, *map(str, arguments)], capture_output=True, timeout=10)
    assert result.returncode == 0, 'peer setup command failed'
    return [json.loads(line) for line in result.stdout.splitlines()]


def observation(name, port):
    path = root / (name + '.udp')
    path.write_bytes(struct.pack('QQQQQ', 3 | (port << 16), 0, 0, 0, 0))
    file = path.open('r+b')
    mapping = mmap.mmap(file.fileno(), 40)
    observations.append((file, mapping))
    return dict(os.environ, LD_PRELOAD=observer, KHOR_TEST_UDP_GATE=str(path)), mapping


def certificates(directory):
    directory.mkdir(mode=0o700)
    (directory/'ca.cnf').write_text('[req]\nprompt=no\ndistinguished_name=dn\nx509_extensions=ca_ext\n[dn]\nCN=Private QAD fixture CA\n[ca_ext]\nbasicConstraints=critical,CA:TRUE,pathlen:0\nkeyUsage=critical,keyCertSign,cRLSign\nsubjectKeyIdentifier=hash\n')
    (directory/'leaf.cnf').write_text('[req]\nprompt=no\ndistinguished_name=dn\n[dn]\nCN=Loopback QAD fixture\n')
    (directory/'leaf.ext').write_text('basicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature,keyEncipherment\nextendedKeyUsage=serverAuth\nsubjectAltName=IP:127.0.0.1,IP:::1\nauthorityKeyIdentifier=keyid,issuer\nsubjectKeyIdentifier=hash\n')
    commands = [
        ['req','-x509','-newkey','rsa:2048','-nodes','-sha256','-days','2','-config','ca.cnf','-keyout','ca.key','-out','ca.pem'],
        ['req','-new','-newkey','rsa:2048','-nodes','-config','leaf.cnf','-keyout','leaf.key','-out','leaf.csr'],
        ['x509','-req','-in','leaf.csr','-CA','ca.pem','-CAkey','ca.key','-CAcreateserial','-days','1','-sha256','-extfile','leaf.ext','-out','leaf.pem'],
        ['verify','-CAfile','ca.pem','-verify_ip','127.0.0.1','leaf.pem'],
        ['verify','-CAfile','ca.pem','-verify_ip','::1','leaf.pem'],
        ['x509','-in','ca.pem','-outform','DER','-out','ca.der'],
    ]
    for args in commands:
        subprocess.run(['openssl', *args], cwd=directory, check=True, capture_output=True, timeout=20)


def close(process):
    if process.poll() is None:
        process.stdin.close()
        try:
            process.wait(timeout=8)
        except subprocess.TimeoutExpired:
            process.send_signal(signal.SIGINT)
            process.wait(timeout=8)


try:
    print(json.dumps({'qad_environment': {
        'binary_sha256': {name: digest(path)
                          for name, path in [('peer', peer), ('relay', relay), ('observer', observer)]},
        'profile_directory_hint': next((part for part in Path(peer).parts if part in ['debug', 'release']), 'unknown'),
        'native_net_report_observation_required': True, **interface_diagnostic()}}), flush=True)
    certs = root / 'certificates'
    certificates(certs)
    passed = []
    for family in ['ipv4', 'ipv6']:
        bind = '127.0.0.1:0' if family == 'ipv4' else '[::1]:0'
        config = root / family
        config.mkdir(mode=0o700)
        (config / 'relay.token').write_text(secret + '\n')
        shutil.copyfile(certs / 'ca.der', config / 'ca.der')
        serving_relay = launch([relay, 'https-qad', config / 'relay.token', certs / 'leaf.pem',
                                certs / 'leaf.key', bind, '0'])
        ready = receive(serving_relay)
        port = ready['qad_port']
        assert 0 < port <= 65535
        # Strict IPv6-literal HTTPS registration also fails on frozen 999;
        # keep that separate limitation, not a false QAD success requirement.
        modes = ['disabled', 'enabled', 'strict', 'direct'] if family == 'ipv4' else ['disabled', 'enabled', 'direct']
        for mode in modes:
            name = family + '-' + mode
            current_case, stage = name, 'setup'
            a, b = root / (name + '-a'), root / (name + '-b')
            aid, bid = [command('init', path)[0]['id'] for path in [a, b]]
            command('pair', a, bid)
            command('pair', b, aid)
            value = {'mode': 'relay_only' if mode == 'strict' else 'auto_direct_relay',
                     'relay_url': ready['relay_url'], 'token_file': 'relay.token', 'ca_file': 'ca.der'}
            if mode == 'enabled':
                value['qad_port'] = port
            profile = config / (mode + '.json')
            profile.write_text(json.dumps(value))
            options = [] if mode == 'direct' else ['--network', profile]
            server_env, server_counts = observation(name + '-server', port)
            server = launch([peer, '--observe-network', *options, 'serve', b,
                             'relay' if mode == 'strict' else bind], server_env)
            available = receive(server)
            hint = 'relay' if mode == 'strict' else available['addresses'][0]
            client_env, client_counts = observation(name + '-client', port)
            client = launch([peer, '--observe-network', *options, 'probe', a,
                             'relay' if mode == 'strict' else bind, bid, hint, '14', '300'], client_env)
            reports = []
            stage = 'authenticated-status'
            for _ in range(14):
                reply = receive(client)
                assert reply['ok'] and reply['reply']['node'] == bid and reply['reply']['subject'] == aid
                info = reply['_network']['after']['address_discovery']
                assert all(isinstance(info[key], bool) for key in
                           ['qad_enabled', 'mapped_ipv4_observed', 'mapped_ipv6_observed'])
                assert not any('global_v' in key for key in info), 'mapping values must stay private'
                reports.append(info)
            assert client.wait(timeout=8) == 0
            server_attempts = struct.unpack('QQQQQ', server_counts[:])[1]
            client_attempts = struct.unpack('QQQQQ', client_counts[:])[1]
            server_replies = struct.unpack('QQQQQ', server_counts[:])[3]
            client_replies = struct.unpack('QQQQQ', client_counts[:])[3]
            summary = {'case': name, 'stage': 'qad-assertions',
                       'server_tx': server_attempts, 'client_tx': client_attempts,
                       'server_rx': server_replies, 'client_rx': client_replies,
                       'report_ready': any(r['primary_endpoint_report_ready'] for r in reports),
                       'native_ipv4_round_trip': any(r['qad_ipv4_round_trip'] for r in reports),
                       'native_ipv6_round_trip': any(r['qad_ipv6_round_trip'] for r in reports),
                       'mapped_ipv4_observed': any(r['mapped_ipv4_observed'] for r in reports),
                       'mapped_ipv6_observed': any(r['mapped_ipv6_observed'] for r in reports),
                       'expected_no_global_ipv6': without_global_ipv6,
                       **interface_diagnostic()}
            diagnostics.append(summary)
            (root / 'diagnostics.json').write_text(json.dumps(diagnostics, indent=2) + '\n')
            print(json.dumps({'qad_case': summary}), flush=True)
            stage = 'qad-assertions'
            if mode == 'enabled' and family == 'ipv6' and without_global_ipv6:
                # Separate native interface-gating negative control. This does
                # not replace the seven unmodified dual-stack positive checks.
                assert not summary['linux_nonlocal_ipv6_present']
                assert server_attempts == client_attempts == server_replies == client_replies == 0
                assert not summary['native_ipv6_round_trip'] and not summary['mapped_ipv6_observed']
            elif mode == 'enabled':
                assert server_replies > 0 and client_replies > 0, 'native QAD UDP reply was not observed'
                assert server_attempts > 0 and client_attempts > 0, 'explicit QAD port was not contacted'
                assert any(r['qad_ipv4_round_trip' if family == 'ipv4' else 'qad_ipv6_round_trip'] for r in reports), 'single-IP QAD TLS round trip failed'
                assert any(r['mapped_ipv4_observed' if family == 'ipv4' else 'mapped_ipv6_observed'] for r in reports)
            else:
                assert server_attempts == client_attempts == server_replies == client_replies == 0, 'QAD was not opted in'
                assert all(not r['qad_enabled'] for r in reports)
            passed.append({'case': name, 'passed': True, 'qad_server_udp_attempts': server_attempts,
                           'qad_client_udp_attempts': client_attempts, 'qad_server_udp_replies': server_replies,
                           'qad_client_udp_replies': client_replies, 'single_bound_ip': True,
                           'control': 'without-global-ipv6' if without_global_ipv6 else 'dual-stack',
                           'mapping_values_redacted': True})
            server.send_signal(signal.SIGINT)
            assert server.wait(timeout=8) == 0
        close(serving_relay)
    (root / 'results.json').write_text(json.dumps(passed, indent=2) + '\n')
    print(json.dumps({'passed': True, 'cases': passed, 'not_covered': ['IPv6-literal HTTPS strict Relay registration: frozen 999 baseline also fails']}))
except BaseException as error:
    print(json.dumps({'qad_failure': {'case': current_case, 'stage': stage,
                                     'exception': type(error).__name__, **interface_diagnostic()}}), flush=True)
    raise
finally:
    for process in reversed(children):
        if process.poll() is None:
            process.send_signal(signal.SIGINT)
            try:
                process.wait(timeout=8)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait(timeout=3)
    for file, mapping in observations:
        mapping.close()
        file.close()
