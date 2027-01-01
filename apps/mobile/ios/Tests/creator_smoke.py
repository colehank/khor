"""One iOS-created offline Run, explicit original-artifact prepare, independent review."""
from contextlib import contextmanager
import json
import os
from pathlib import Path
import sys
import time
from uuid import uuid4

sys.dont_write_bytecode = True
from detached_smoke import exercise
from remote_smoke import BUNDLE, devices, simulator
from detached import check_reader, resources
from transport import run
from offline_delivery import ReaderBoundary, confirmed, pin_review, require_denied, pin_native_creator
from file_ttl import wait_expiry
sys.path.insert(0, str(Path(__file__).resolve().parents[4] / 'tests/tasks'))
from publisher import Publisher


@contextmanager
def configured_target(binary, source, expected_node, *, invoke=None):
    """The existing owner configures an actual isolated adapter; no new public discovery."""
    home = source.parent / 'exit'
    publisher = Publisher(source.parent / 'creator-publisher').start()
    def admin(action):
        path = source.parent / (uuid4().hex + '.json')
        fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
        with os.fdopen(fd, 'w') as output: json.dump(action, output)
        reply = (run(binary / 'khor-task', 'admin', home, path) if invoke is None else
                 invoke(action['action']['op'], home, path))
        return confirmed(reply)
    try:
        admin(dict(op='coordination', action=dict(op='initialize')))
        target = admin(dict(op='delegation', action=dict(op='configure', resource='publisher',
            address=publisher.address, publisher=publisher.publisher)))
        if (set(target) != {'node', 'resource', 'generation', 'capability'}
                or target['node'] != expected_node or target['resource'] != 'publisher'
                or target['capability'] != 'fixture_publish' or not target['generation']):
            raise RuntimeError('configured synthetic target locator mismatch')
        yield target, publisher
    finally:
        publisher.close()


def main(sim, binary, evidence):
    booted = json.loads(simulator('list', 'devices', 'booted', '-j'))['devices']
    if not any(row['udid'] == sim and row['name'].startswith('Khor-P45-')
               for entries in booted.values() for row in entries):
        raise RuntimeError('requires a disposable lab simulator')
    data = Path(simulator('get_app_container', sim, BUNDLE, 'data'))
    support, docs = data / 'Library/Application Support', data / 'Documents'
    for path in (support, docs):
        path.mkdir(parents=True, exist_ok=True)
        if any(path.iterdir()): raise RuntimeError('requires a fresh installation')
    parent = Path.home() / 'Khor/mobile-test'
    parent.mkdir(mode=0o700, parents=True, exist_ok=True)
    with devices(binary.resolve(), parent, support / 'device', tasks=True) as fixture:
        launch, _, _, permit, source, _ = fixture
        permit()
        selection = launch['selection']
        profile = support / 'mobile-selection.json'
        with profile.open('x') as output: json.dump(selection, output)
        with resources(binary, source, selection, task_exit=True) as (choice, entered, release, calls, reader, viewer):
            with configured_target(binary, source, choice['exit']['node']) as (target, publisher):
                exercise(sim, docs, selection, choice, 'submit')
                if not entered.wait(5): raise RuntimeError('original GET did not enter')
                accepted = json.loads((docs / 'accepted.json').read_text())
                boundary = ReaderBoundary()
                original = {}
                def observed(action, task, completed, artifact):
                    boundary(action, task, completed, artifact, choice)
                    original.update(action=action, task=task, run=completed, artifact=artifact)
                def continuity(allowed):
                    action = original['action']
                    def coord(operation, *, owner=False):
                        reply = action('coordination', admin=owner, action=operation)
                        return reply if owner else confirmed(reply)
                    if allowed:
                        permit(False)
                        profile.unlink()
                        exercise(sim, docs, selection, choice, 'creator', creator_target=target)
                        prepared = json.loads((docs / 'creator-accepted.json').read_text())
                        status = coord(dict(op='manifest', manifest=prepared['manifest']), owner=True)
                        manifest = pin_native_creator(prepared, status, accepted, original['run'],
                            original['artifact'], target, selection['actor'])
                        require_denied(action('coordination', action=dict(op='approve', request=dict(
                            manifest=manifest['id'], request='ungranted-native-review', until=int(time.time()) + 10))))
                        coord(dict(op='grant_approver', manifest=manifest['id'], device=viewer, ttl_seconds=30), owner=True)
                        request = coord(dict(op='request_approval', manifest=manifest['id'], device=viewer), owner=True)['request']
                        entry = coord(dict(op='approval_inbox'))['entry']
                        pin_review(entry, manifest, request, 'pending')
                        # Discard exactly one real decision's immediate reply.
                        action('coordination', action=dict(op='resolve_review', manifest=manifest['id'], request=request, approve=True))
                        reviewed = coord(dict(op='review_status', manifest=manifest['id'], request=request))
                        pin_review(reviewed, manifest, request, 'approved')
                        exercise(sim, docs, selection, choice, 'creator-status', creator_target=target)
                        wait_expiry(dict(until_ms=entry['until'] * 1000))
                        require_denied(action('coordination', action=dict(op='review_status', manifest=manifest['id'], request=request)))
                        if coord(dict(op='approval_inbox')) != dict(entry=None):
                            raise RuntimeError('naturally expired review remained visible')
                        original.update(manifest=manifest, request=request, decision=reviewed['outcome']['decision'])
                    else:
                        exercise(sim, docs, selection, choice, 'creator-withdrawn', creator_target=target)
                        status = coord(dict(op='manifest', manifest=original['manifest']['id']), owner=True)
                        if status['manifest'] != original['manifest'] or status['applicable'] is not False:
                            raise RuntimeError('withdrawal did not invalidate the same original manifest')
                check_reader(binary, source, selection, accepted, reader, viewer, release,
                    completed_probe=observed, source_probe=continuity)
                if calls != ['/detached'] or publisher.posts() != 0 or publisher.count() != 0:
                    raise RuntimeError('original GET repeated or preparation caused publication')
                outcome = dict(scope='ios-original-creator', simulator=True, physical_phone=False,
                    real_roles=4, gets=1, native_task_created=True, native_original_prepare=True,
                    configured_target=True, independent_review=True, original_request_recovered=True,
                    natural_review_expiry=True, source_withdrawal=True, publication_posts=0)
                evidence.mkdir(parents=True, exist_ok=True)
                (evidence / 'creator.json').write_text(json.dumps(outcome) + '\n')
                print(json.dumps(outcome))


if __name__ == '__main__':
    main(sys.argv[1], Path(sys.argv[2]), Path(sys.argv[3]))
