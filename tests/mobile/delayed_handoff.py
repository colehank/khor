#!/usr/bin/env python3
"""Two foreground phases; native Simulator creator, independent CLI result reader.

Executor stdout is a private live-process channel, never a public log. No body,
credential or admission value may cross it. Only the outer mode prints summaries.
"""
import argparse
import base64
import json
import os
from pathlib import Path
import select
import signal
import stat
import subprocess
import sys
import time
from uuid import UUID, uuid4

sys.dont_write_bytecode = True
from device_handoff import Fixture, FixtureCleanup, actor_id, private_json, relay_origin
from taskref_handoff import Simulator, BUNDLE, read_event, check_single_session, task_reference
from ios_discovery import native_json, working, accepted_matches, completed_matches, original_hold, exit_resource as ordinary_exit_resource
from detached import BODY
from offline_delivery import confirmed, pin_native_creator, pin_review, require_denied
from file_ttl import clock_consistent

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / 'apps/mobile/ios/Tests'))
from detached_smoke import exercise
from creator_smoke import configured_target

PHASE = 'setup'
FORBIDDEN = {'bytes_base64', 'body', 'token', 'secret', 'private_key', 'admission', 'authorization'}


def require(value):
    if not value:
        raise RuntimeError('fixed delayed handoff invariant')


ATTACHMENT = 'mobile-view'  # Existing DetachedTests pin, not a new attachment.
NATIVE_STEPS = frozenset({'pin', 'fresh', 'bound', 'authorized route', 'preview invalidated',
    'acknowledge', 'recover', 'revoked terminal', 'local receipt journal', 'live receipt',
    'original artifact page without terminal authority', 'artifact refusal',
    'copy verified Run reference', 'retire pending reference verification'})


class NativeFailure(RuntimeError):
    def __init__(self, observation):
        super().__init__('native fixture did not complete')
        self.observation = observation


def native_status(docs):
    try:
        descriptor = os.open(docs / 'detached-result', os.O_RDONLY | os.O_NOFOLLOW)
        with os.fdopen(descriptor, 'rb') as source:
            info = os.fstat(source.fileno())
            require(stat.S_ISREG(info.st_mode) and info.st_uid == os.getuid()
                    and not info.st_mode & 0o022 and info.st_size <= 128)
            value = source.read(129).decode('utf-8')
        if value == 'PASS': return dict(native_result='passed', native_step='none')
        if value.startswith('FAIL '):
            step = value[5:]
            return dict(native_result='failed', native_step=step if step in NATIVE_STEPS else 'unrecognized')
        return dict(native_result='invalid', native_step='unobserved')
    except FileNotFoundError:
        return dict(native_result='missing', native_step='unobserved')
    except Exception:
        return dict(native_result='unreadable', native_step='unobserved')


def native_exercise(sim, docs, selection, route, phase, **fields):
    start = time.monotonic()
    try:
        return exercise(sim, docs, selection, route, phase, **fields)
    except Exception as error:
        observation = native_status(docs)
        observation['native_elapsed_ms'] = max(0, int((time.monotonic() - start) * 1000))
        operation = 'unobserved'
        command = getattr(error, 'cmd', None)
        if isinstance(command, (tuple, list)) and len(command) >= 3 and command[1] == 'simctl':
            if command[2] in {'launch', 'terminate'}: operation = command[2]
        observation['native_command'] = operation
        raise NativeFailure(observation) from None


def creator_selection(actor, node, session, document):
    return dict(actor=actor, node=node, session=session['id'], generation=session['generation'],
        attachment=ATTACHMENT, write=True, bind='relay', hint='relay',
        file=dict(resource=document['resource'], generation=document['generation']))


def wait_creator(entered, started, counts, stream, *, clock=time.monotonic):
    # Observe EOF/abort even when the native pin failed before issuing any GET.
    # No product requests or renewal: only these two owned fixture signals.
    end = clock() + 100
    stopped = None
    while clock() < end:
        if entered.is_set():
            original_hold(started, counts, clock())
            end = min(end, started[0] + 12)
            if stopped is not None: return stopped
        if select.select([stream], [], [], min(.05, max(0, end - clock())))[0]:
            require(stopped is None)
            stopped = receive(stream, 'creator_stopped', max(0, end - clock()))
    raise TimeoutError('original creator/GET coordination deadline')


def save_failure(root, report):
    FixtureCleanup._directory(root)
    temporary = root / ('.outer-failure-' + uuid4().hex)
    try:
        private_json(temporary, report)
        os.replace(temporary, root / 'outer-failure.json')
    finally:
        temporary.unlink(missing_ok=True)


def failure_record(error, phase):
    result = dict(passed=False, phase=phase, cleanup_confirmed=False,
        failure_kind=('native_fixture' if isinstance(error, NativeFailure) else
            'timeout' if isinstance(error, (TimeoutError, subprocess.TimeoutExpired)) else
            'role_eof' if isinstance(error, EOFError) else 'fixture_or_channel'))
    if isinstance(error, NativeFailure): result.update(error.observation)
    return result


def cleanup_owned(sim, reading, owner):
    result = dict(simulator_closed=False, reader_reaped=False, executor_reaped=False,
        simulator_cleanup_failed=False, reader_cleanup_failed=False, executor_cleanup_failed=False)
    for name, action in [('simulator', sim.close), ('reader', lambda:stop(reading)),
                         ('executor', lambda:stop(owner))]:
        try:
            action()
            result[name + ('_closed' if name == 'simulator' else '_reaped')] = True
        except Exception:
            result[name + '_cleanup_failed'] = True
    return result


def safe_channel(value):
    if isinstance(value, dict):
        require(all(isinstance(key, str) and key not in FORBIDDEN for key in value))
        for child in value.values(): safe_channel(child)
    elif isinstance(value, list):
        for child in value: safe_channel(child)
    else:
        require(value is None or type(value) in (str, int, bool))
    return value


def send(stream, event, **fields):
    packet = safe_channel(dict(event=event, **fields))
    encoded = json.dumps(packet, separators=(',', ':'))
    require(len(encoded) <= 16384 and not stream.isatty())
    stream.write(encoded + '\n'); stream.flush()


def receive(stream, event, seconds=30):
    deadline = time.monotonic() + seconds
    value = read_event(stream, event, seconds=seconds)
    require(time.monotonic() < deadline)
    return safe_channel(value)


def gap_observation(start, minimum, maximum, *, now=time.monotonic):
    elapsed = now() - start
    require(65 <= minimum < maximum <= 86400 and minimum <= elapsed < maximum)
    return dict(gap_seconds=int(elapsed), hours_observed=elapsed >= 3600)


def check_original(task, run, expected_task, expected_run):
    require(task == expected_task and run == expected_run)
    require(run.get('phase') == 'completed' and len(run.get('artifacts', [])) == 2)
    return run['artifacts'][0]['reference']


def body_confirmed(reply, reference):
    value = confirmed(reply)
    require(value.get('reference') == reference)
    require(base64.b64decode(value['bytes_base64'], validate=True) == BODY)


class CLI:
    def __init__(self, bins, root, store, origin, *, env=None):
        self.bins, self.root, self.store, self.origin = bins, root, store, origin
        self.serial = 0
        self.env = env or dict(os.environ)
        self.network = root / 'network.json'
        expected = dict(mode='relay_only', relay_url=origin)
        if not self.network.exists() and not self.network.is_symlink():
            private_json(self.network, expected)
        else:
            require(FixtureCleanup._load(self.network) == expected)

    def run(self, name, *args):
        result = subprocess.run([str(self.bins / name), *map(str, args)],
            capture_output=True, timeout=15, env=self.env)
        require(result.returncode == 0 and len(result.stdout) <= 262144)
        return json.loads(result.stdout)

    def call(self, node, action):
        self.serial += 1
        path = self.root / ('request-' + str(self.serial) + '.json')
        private_json(path, action)
        return self.run('khor-task', '--network', self.network, 'call', self.store,
                        'relay', node, 'relay', path)


def owner_rpc(fixture):
    serial = 0
    def call(action):
        nonlocal serial
        require(action.get('op') in {'info', 'context', 'inspect', 'run', 'body',
            'progress_access', 'body_grant', 'body_access', 'coordination'})
        if action.get('op') == 'coordination':
            require(action['action'].get('op') in {'initialize', 'manifest', 'grant_approver', 'request_approval'})
        serial += 1
        path = fixture.root / ('owner-action-' + str(serial) + '.json')
        private_json(path, action)
        return confirmed(fixture.run('khor-task', 'admin', fixture.store, path))
    return call


def exit_resource(fixture):
    # The original discovery helper remains route-only by default. Creator
    # preparation needs its already supported Task management service from start.
    return ordinary_exit_resource(fixture, task_exit=True)


def target_invoker(fixture, report):
    def invoke(operation, home, path):
        global PHASE
        require(operation in {'initialize', 'configure'})
        PHASE = 'target_' + operation
        report.update(target_stage=operation, target_cli_exit=None,
                      target_reply_state='unobserved', target_failure_kind='none')
        try:
            result = subprocess.run([str(fixture.binary / 'khor-task'), 'admin', str(home), str(path)],
                env=fixture.env, capture_output=True, timeout=15)
        except subprocess.TimeoutExpired:
            report['target_failure_kind'] = 'command_timeout'
            raise RuntimeError('target administration unconfirmed') from None
        except OSError:
            report['target_failure_kind'] = 'command_unavailable'
            raise RuntimeError('target administration unconfirmed') from None
        report['target_cli_exit'] = result.returncode
        if result.returncode != 0:
            report['target_failure_kind'] = 'command_exit'
            raise RuntimeError('target administration unconfirmed')
        if len(result.stdout) > 262144:
            report['target_failure_kind'] = 'reply_oversized'
            raise RuntimeError('target administration unconfirmed')
        try:
            reply = json.loads(result.stdout)
        except (ValueError, UnicodeError):
            report['target_failure_kind'] = 'reply_invalid'
            raise RuntimeError('target administration unconfirmed') from None
        state = reply.get('state') if isinstance(reply, dict) else None
        if state == 'confirmed' and 'value' not in reply:
            state = None
        report['target_reply_state'] = state if state in {'confirmed','denied','rejected','unknown'} else 'invalid'
        if state != 'confirmed':
            report['target_failure_kind'] = 'reply_not_confirmed'
            raise RuntimeError('target administration unconfirmed')
        return reply
    return invoke


def executor(args):
    global PHASE
    require(not sys.stdin.isatty() and not sys.stdout.isatty())
    fixture = Fixture(args.bins, args.root, origin=args.relay_origin)
    report = dict(passed=False, native_simulator=False, creator_terminated=False,
        original_task=False, original_run=False, original_body=False, gets=None, gets_observed=False,
        target_stage='unreached', target_cli_exit=None, target_reply_state='unobserved', target_failure_kind='none',
        old_body_grant_denied=False, explicit_body_regrant=False, body_withdrawn=False,
        old_review_not_revived=False, progress_withdrawn=False, published=0,
        physical_phone=False, real_gpui=False, cleanup_confirmed=False)
    observed_gets = None
    try:
        PHASE = 'executor_prepare'
        fixture.start()
        rpc = owner_rpc(fixture)
        send(sys.stdout, 'executor_ready', node=fixture.node_id)
        people = receive(sys.stdin, 'identities', 300)
        creator, reader = actor_id(people['creator']), actor_id(people['reader'])
        require(len({creator, reader, fixture.node_id}) == 3)
        fixture.pair(creator); fixture.grant()
        fixture.run('khor-route', 'pair', fixture.store, reader)
        before = (fixture.lab.root / 'sessions' / fixture.session['id'] / 'session.json').read_bytes()
        generation = rpc(dict(op='info'))['identity']['generation']
        with exit_resource(fixture) as (choice, entered, release, counts, started):
            observed_gets = counts
            PHASE = 'native_submit'
            send(sys.stdout, 'creator_ready', node=fixture.node_id,
                 session={key: fixture.session[key] for key in ('id', 'generation')},
                 route=choice)
            stopped = wait_creator(entered, started, counts, sys.stdin)
            require(stopped.get('terminated') is True)
            accepted = stopped['accepted']
            task = task_reference(accepted['task'], fixture.node_id, generation)
            original = working(rpc(dict(op='inspect', task=task)), task)
            accepted_matches(accepted, task, fixture.session, original)
            original_hold(started, counts, time.monotonic())
            release.set()
            from task_discovery_gui import wait
            final = wait(lambda: (value if (value := rpc(dict(op='run', task=task,
                run=original['id'])))['phase'] == 'completed' else None), 10)
            reference = completed_matches(original, final, task)
            body_confirmed(dict(state='confirmed', value=rpc(dict(op='body', reference=reference))), reference)
            fixture.run('khor-peer', 'revoke-terminal', fixture.store, creator, fixture.session['id'])
            rpc(dict(op='coordination', action=dict(op='initialize')))
            PHASE = 'target_prepare'
            with configured_target(args.bins, fixture.store, choice['exit']['node'],
                    invoke=target_invoker(fixture, report)) as (target, publisher):
                PHASE = 'native_prepare'
                send(sys.stdout, 'prepare_original', target=target)
                prepared = receive(sys.stdin, 'creator_prepared', 100)
                require(prepared.get('terminated') is True)
                native = prepared['prepared']
                status = rpc(dict(op='coordination', action=dict(op='manifest', manifest=native['manifest'])))
                manifest = pin_native_creator(native, status, accepted, final, final['artifacts'][0], target, creator)
                approver_home = args.root / 'approver'
                approver = fixture.run('khor-route', 'init', approver_home)['id']
                require(approver not in {creator, reader, fixture.node_id, choice['exit']['node']})
                fixture.run('khor-route', 'pair', fixture.store, approver)
                fixture.run('khor-route', 'pair', approver_home, fixture.node_id)
                local = args.root / 'approver-calls'; local.mkdir(mode=0o700)
                client = CLI(args.bins, local, approver_home, args.relay_origin, env=fixture.env)
                def coord(action):
                    return client.call(fixture.node_id, dict(op='coordination', action=action))
                rpc(dict(op='coordination', action=dict(op='grant_approver', manifest=manifest['id'], device=approver, ttl_seconds=30)))
                review = rpc(dict(op='coordination', action=dict(op='request_approval', manifest=manifest['id'], device=approver)))['request']
                entry = confirmed(coord(dict(op='approval_inbox')))['entry']
                pin_review(entry, manifest, review, 'pending')
                answered = confirmed(coord(dict(op='resolve_review', manifest=manifest['id'], request=review, approve=True)))
                pin_review(answered, manifest, review, 'approved')
                rpc(dict(op='progress_access', task=task, allowed=True))
                rpc(dict(op='body_grant', reference=reference, device=reader, ttl_seconds=60))
                clock_origin = time.time() * 1000, time.monotonic()
                gap_start = time.monotonic()
                private_json(args.root / 'phase-a-private.json', dict(task=task, run=final,
                    reference=reference, manifest=manifest['id'], review=review))
                report.update(native_simulator=True, creator_terminated=True, original_task=True,
                    original_run=True, gets=len(counts))
                private_json(args.root / 'phase-a-summary.json', dict(report, phase_a_complete=True))
                PHASE = 'offline_gap'
                send(sys.stdout, 'phase_a_complete')
                receive(sys.stdin, 'begin_b', args.maximum_gap + 5)
                clock_consistent(clock_origin)
                report.update(gap_observation(gap_start, args.minimum_gap, args.maximum_gap))
                require(time.time() >= entry['until'])
                require_denied(coord(dict(op='review_status', manifest=manifest['id'], request=review)))
                require(confirmed(coord(dict(op='approval_inbox')))['entry'] is None)
                report['old_review_not_revived'] = True
                PHASE = 'independent_reader'
                send(sys.stdout, 'reader_ready', node=fixture.node_id)
                observation = receive(sys.stdin, 'original_observed')
                require(observation['actor'] == reader)
                check_original(observation['task'], observation['run'], task, final)
                require(observation.get('body_denied') is True)
                report['old_body_grant_denied'] = True
                rpc(dict(op='body_grant', reference=reference, device=reader, ttl_seconds=60))
                send(sys.stdout, 'body_regranted')
                receive(sys.stdin, 'body_read')
                report.update(explicit_body_regrant=True, original_body=True)
                rpc(dict(op='body_access', reference=reference, allowed=False))
                send(sys.stdout, 'body_withdrawn')
                receive(sys.stdin, 'body_denied')
                report['body_withdrawn'] = True
                require_denied(coord(dict(op='review_status', manifest=manifest['id'], request=review)))
                rpc(dict(op='progress_access', task=task, allowed=False))
                send(sys.stdout, 'progress_withdrawn')
                receive(sys.stdin, 'reader_closed')
                report['progress_withdrawn'] = True
                require(rpc(dict(op='run', task=task, run=final['id'])) == final)
                require(counts == ['/detached'] and publisher.count() == 0 and publisher.source_gets == 0)
                require((fixture.lab.root / 'sessions' / fixture.session['id'] / 'session.json').read_bytes() == before)
                check_single_session(fixture)
                report['passed'] = True
    except Exception:
        report['failure_phase'] = PHASE
        raise
    finally:
        if observed_gets is not None:
            report.update(gets=len(observed_gets), gets_observed=True)
        PHASE = 'executor_cleanup'
        for number in (signal.SIGINT, signal.SIGTERM, signal.SIGHUP): signal.signal(number, signal.SIG_IGN)
        try:
            fixture.close()
            cleanup = FixtureCleanup._load(args.root / 'fixture-cleanup.json')
            require(cleanup.get('confirmed') == 1 and cleanup.get('ended') == 1 and cleanup.get('failures') == [])
            report['cleanup_confirmed'] = True
        except Exception:
            report['passed'] = False
            report['cleanup_confirmed'] = False
            raise
        finally:
            if args.root.is_dir(): private_json(args.root / 'executor-summary.json', report)
    send(sys.stdout, 'executor_closed', report=report)


def reader(args):
    require(not sys.stdin.isatty() and not sys.stdout.isatty())
    owned = FixtureCleanup._load(args.root / 'reader-owned.json')
    require(owned.get('schema') == 1 and owned.get('root') == list(FixtureCleanup._directory(args.root))
        and owned.get('store') == list(FixtureCleanup._directory(args.root / 'device')))
    cli = CLI(args.bins, args.root, args.root / 'device', args.relay_origin)
    actor = cli.run('khor-route', 'id', cli.store)['id']
    require(actor == owned.get('actor'))
    ready = receive(sys.stdin, 'reader_ready')
    node = actor_id(ready['node'])
    cli.run('khor-route', 'pair', cli.store, node)
    discovered = confirmed(cli.call(node, dict(op='discover', after=None)))
    require(isinstance(discovered, list) and len(discovered) == 1)
    task = discovered[0]
    context = confirmed(cli.call(node, dict(op='context', task=task)))
    require(context['progress']['task'] == task and context['progress']['phase'] == 'results_available')
    latest = context['progress']['latest_run']
    run = confirmed(cli.call(node, dict(op='run', task=task, run=latest['id'])))
    require(run['phase'] == 'completed' and len(run['artifacts']) == 2)
    reference = run['artifacts'][0]['reference']
    require_denied(cli.call(node, dict(op='body', reference=reference)))
    send(sys.stdout, 'original_observed', actor=actor, task=task, run=run, body_denied=True)
    receive(sys.stdin, 'body_regranted')
    body_confirmed(cli.call(node, dict(op='body', reference=reference)), reference)
    send(sys.stdout, 'body_read')
    receive(sys.stdin, 'body_withdrawn')
    require_denied(cli.call(node, dict(op='body', reference=reference)))
    send(sys.stdout, 'body_denied')
    receive(sys.stdin, 'progress_withdrawn')
    require_denied(cli.call(node, dict(op='context', task=task)))
    require(confirmed(cli.call(node, dict(op='discover', after=None))) == [])
    send(sys.stdout, 'reader_closed')


def stop(process):
    if process is None: return
    if process.stdin:
        try: process.stdin.close()
        except (BrokenPipeError, OSError): pass
    try: process.wait(timeout=20)
    except subprocess.TimeoutExpired:
        process.terminate()
        try: process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            process.kill(); process.wait(timeout=5)
        raise RuntimeError('owned process cleanup unconfirmed')


def continuation(owner, minimum, maximum):
    # No product read, heartbeat, grant renewal or schedule during the gap.
    print(json.dumps(dict(phase_a_complete=True, waiting_for_explicit_continue=True)), flush=True)
    start = time.monotonic()
    ready, _, _ = select.select([sys.stdin, owner.stdout], [], [], maximum)
    require(sys.stdin in ready and owner.stdout not in ready)
    require(sys.stdin.readline(32) == 'continue\n')
    gap_observation(start, minimum, maximum)


def outer(args):
    global PHASE
    require(args.command and args.command[0] == '--' and len(args.command) > 1)
    args.root.mkdir(mode=0o700)  # No adoption of previous stores or Simulators.
    for name in ('home', 'tmp', 'reader'): (args.root / name).mkdir(mode=0o700)
    env = dict(HOME=str(args.root / 'home'), TMPDIR=str(args.root / 'tmp'),
               PATH='/usr/bin:/bin:/usr/sbin:/sbin', LANG='C.UTF-8')
    sim = Simulator(str(args.app), args.model)
    owner = reading = None
    cleanup = False
    failure = None
    final = None
    try:
        owner = subprocess.Popen(args.command[1:], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                 stderr=subprocess.DEVNULL, text=True)
        PHASE = 'executor_prepare'
        ready = receive(owner.stdout, 'executor_ready', 300)
        node = actor_id(ready['node'])
        PHASE = 'simulator_create'
        sim.device = str(UUID(sim.call('create', 'Khor-P45-Delayed-' + uuid4().hex[:12], sim.model)))
        PHASE = 'simulator_boot'
        sim.call('bootstatus', sim.device, '-b')
        PHASE = 'simulator_install'
        sim.call('install', sim.device, sim.app)
        data = Path(sim.call('get_app_container', sim.device, BUNDLE, 'data'))
        support, docs = data / 'Library/Application Support', data / 'Documents'
        for path in (support, docs):
            path.mkdir(parents=True, exist_ok=True); require(not any(path.iterdir()))
        PHASE = 'local_identity'
        client_dir = args.root / 'creator-calls'; client_dir.mkdir(mode=0o700)
        cli = CLI(args.bins, client_dir, support / 'device', args.relay_origin, env=env)
        actor = cli.run('khor-route', 'init', cli.store)['id']
        reader_dir = args.root / 'reader'
        reader_cli = CLI(args.bins, reader_dir, reader_dir / 'device', args.relay_origin, env=env)
        reader_actor = reader_cli.run('khor-route', 'init', reader_cli.store)['id']
        private_json(reader_dir / 'reader-owned.json', dict(schema=1, actor=reader_actor,
            root=list(FixtureCleanup._directory(reader_dir)),
            store=list(FixtureCleanup._directory(reader_cli.store))))
        require(len({actor, reader_actor, node}) == 3)
        private_json(cli.store / 'network.json', dict(mode='relay_only', relay_url=args.relay_origin))
        cli.run('khor-route', 'pair', cli.store, node)
        PHASE = 'pairing'
        send(owner.stdin, 'identities', creator=actor, reader=reader_actor)
        prepared = receive(owner.stdout, 'creator_ready', 300)
        require(prepared['node'] == node)
        catalog = cli.run('khor-route', '--network', cli.network, 'catalog', cli.store, 'relay', node, 'relay')
        document = next(row for row in catalog['entries'] if row['kind'] == 'file')
        session = prepared['session']
        selection = creator_selection(actor, node, session, document)
        private_json(support / 'mobile-selection.json', selection)
        PHASE = 'native_submit'
        native_exercise(sim.device, docs, selection, prepared['route'], 'submit')
        accepted = native_json(docs / 'accepted.json')
        send(owner.stdin, 'creator_stopped', accepted=accepted, terminated=True)
        target = receive(owner.stdout, 'prepare_original', 100)['target']
        (support / 'mobile-selection.json').unlink()
        PHASE = 'native_prepare'
        native_exercise(sim.device, docs, selection, prepared['route'], 'creator', creator_target=target)
        native = native_json(docs / 'creator-accepted.json')
        send(owner.stdin, 'creator_prepared', prepared=native, terminated=True)
        sim.close(); sim.device = None
        receive(owner.stdout, 'phase_a_complete', 100)
        private_json(args.root / 'phase-a-summary.json', dict(passed=True, native_simulator=True,
            creator_terminated=True, owned_simulator_closed=True, physical_phone=False,
            reader_started=False))
        PHASE = 'offline_gap'
        continuation(owner, args.minimum_gap, args.maximum_gap)
        send(owner.stdin, 'begin_b')
        ready = receive(owner.stdout, 'reader_ready', 30)
        PHASE = 'independent_reader'
        reading = subprocess.Popen([sys.executable, '-BS', str(Path(__file__).resolve()), 'reader',
            '--bins', str(args.bins), '--root', str(reader_dir), '--relay-origin', args.relay_origin],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, env=env)
        send(reading.stdin, 'reader_ready', **{key: value for key, value in ready.items() if key != 'event'})
        value = receive(reading.stdout, 'original_observed', 30)
        send(owner.stdin, 'original_observed', **{key: value for key, value in value.items() if key != 'event'})
        for event, response in [('body_regranted', 'body_read'), ('body_withdrawn', 'body_denied'),
                                ('progress_withdrawn', 'reader_closed')]:
            receive(owner.stdout, event)
            send(reading.stdin, event)
            receive(reading.stdout, response)
            send(owner.stdin, response)
        require(reading.wait(timeout=15) == 0)
        final = receive(owner.stdout, 'executor_closed', 30)['report']
        require(owner.wait(timeout=15) == 0 and final.get('passed') is True and final.get('cleanup_confirmed') is True)
        cleanup = True
    except Exception as error:
        failure = failure_record(error, PHASE)
        # Save the actual original failure before any potentially slow cleanup.
        try: save_failure(args.root, failure)
        except Exception: pass
        raise
    finally:
        for number in (signal.SIGINT, signal.SIGTERM, signal.SIGHUP): signal.signal(number, signal.SIG_IGN)
        closed = cleanup_owned(sim, reading, owner)
        cleanup_failed = any(value for key, value in closed.items() if key.endswith('_failed'))
        if failure is not None or cleanup_failed or not cleanup:
            record = failure or dict(passed=False, phase=PHASE, cleanup_confirmed=False,
                                     failure_kind='cleanup')
            record.update(closed)
            try: save_failure(args.root, record)
            except Exception: pass
        if cleanup_failed and failure is None:
            raise RuntimeError('owned cleanup was not confirmed')
    private_json(args.root / 'delayed-summary.json', dict(final, owned_simulator_closed=True))
    print(json.dumps(final), flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('mode', choices=('run', 'executor', 'reader'))
    parser.add_argument('--bins', type=Path, required=True)
    parser.add_argument('--root', type=Path, required=True)
    parser.add_argument('--relay-origin', required=True)
    parser.add_argument('--app', type=Path)
    parser.add_argument('--model', default='iPhone 17e')
    parser.add_argument('--minimum-gap', type=int, default=65)
    parser.add_argument('--maximum-gap', type=int, default=300)
    args, command = parser.parse_known_args()
    args.command = command
    require(args.mode == 'run' or not command)
    args.root, args.bins = args.root.absolute(), args.bins.absolute()
    relay_origin(args.relay_origin)
    require(65 <= args.minimum_gap < args.maximum_gap <= 86400)
    def interrupted(_signal, _frame): raise RuntimeError('owned fixture interrupted')
    for number in (signal.SIGINT, signal.SIGTERM, signal.SIGHUP): signal.signal(number, interrupted)
    if args.mode == 'executor': executor(args)
    elif args.mode == 'reader': reader(args)
    else:
        require(args.app is not None)
        outer(args)


if __name__ == '__main__':
    try: main()
    except Exception:
        print(json.dumps(dict(passed=False, phase=PHASE)), file=sys.stderr, flush=True)
        raise SystemExit(1)
