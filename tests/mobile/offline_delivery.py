"""Same-Run offline delivery/authority control; not a physical-phone verdict."""
import argparse
from copy import deepcopy
import json
import os
import time
from uuid import uuid4
from pathlib import Path

from detached import verify
from transport import BIND, Bridge, Request, run
from file_ttl import clock_consistent, wait_expiry

# Public khor_mobile_transport.h / ffi::Request::parse: unknown Intent is format failure.
MALFORMED = -4
STAGE = 'setup'


def mark(stage):
    global STAGE
    allowed = {'offline-reader-boundary', 'original-receipt-recovered', 'creator-prepare-controls',
               'creator-original-manifest', 'independent-approval', 'natural-review-expiry',
               'withdraw-original-authority'}
    STAGE = stage if stage in allowed else 'unknown'
    print(json.dumps(dict(scope='mobile-offline-delivery-review', stage=STAGE)), flush=True)


def require_denied(reply):
    # Missing, unknown, rejected and unavailable are not a permission proof.
    if not isinstance(reply, dict) or reply.get("state") != "denied":
        raise RuntimeError("independent reader was not explicitly denied")


def original_artifact(task, run, artifact):
    """Pin the actual completed version; never substitute the newest Run."""
    if (not isinstance(task, dict) or set(task) != {"node", "store", "task"}
            or run.get("phase") != "completed" or run.get("task_revision") != 2
            or not isinstance(run.get("artifacts"), list)
            or not run["artifacts"] or run["artifacts"][0] != artifact
            or artifact.get("run") != run.get("id")
            or artifact.get("task_revision") != 2
            or artifact.get("input_version") != run.get("input_version")
            or artifact.get("reference", {}).get("task") != task):
        raise RuntimeError("original completed artifact mismatch")
    return deepcopy(artifact["reference"])


class ReaderBoundary:
    def __init__(self):
        self.observed = False

    def __call__(self, action, task, run, artifact, choice):
        if self.observed:
            raise RuntimeError("completed observer invoked twice")
        mark('offline-reader-boundary')
        reference = original_artifact(task, run, artifact)
        initialized = action("coordination", admin=True, action=dict(op="initialize"))
        if initialized.get("initialized") is not True:
            raise RuntimeError("coordination initialization missing")
        request = dict(task=task, revision=2, artifact=reference, request="offline-reader-prepare",
                       target=dict(node=choice["exit"]["node"], resource="publisher",
                                   generation="fixture-generation", capability="fixture_publish"))
        # This point has independently confirmed progress AND explicitly granted
        # body access. Neither grants Task creator/manifest authority.
        require_denied(action("coordination", action=dict(op="prepare", request=request)))
        require_denied(action("coordination", admin=True, expected="denied",
                              action=dict(op="prepare", request=dict(request, request="owner-not-creator"))))
        self.observed = True
        print(json.dumps(dict(scope="mobile-offline-delivery-boundary",
                              same_task_run_artifact=True, independent_body_reader=True,
                              reader_prepare_denied=True, owner_impersonation_denied=True,
                              blocked_task_claim=False, physical_phone=False)), flush=True)


def confirmed(reply):
    if not isinstance(reply, dict) or reply.get('state') != 'confirmed' or 'value' not in reply:
        raise RuntimeError('original operation was not confirmed')
    return reply['value']


def require_stale_revision_rejected(reply):
    if reply.get('state') != 'rejected':
        raise RuntimeError('old Task version was not rejected')


def require_unknown_artifact_denied(reply):
    # Host resolves artifact_origin before Store::prepare_manifest. An unknown
    # artifact is NotVisible -> denied, not the later revision Conflict.
    if reply.get('state') != 'denied':
        raise RuntimeError('unselected artifact was not explicitly denied')


def unsupported_mobile_prepare(call, request):
    # A non-existent Intent is rejected at parsing, before authorization.
    call('coordination', MALFORMED, action=dict(op='prepare', request=request))


def original_receipt(final, original):
    saved = final.get('detached', {}).get('receipt')
    if (not isinstance(saved, dict) or saved.get('id') != original['id']
            or saved.get('revision') != original['task_revision'] or saved.get('phase') != 'completed'
            or saved.get('operation') != original['operation']
            or type(saved.get('artifacts')) is not int or saved['artifacts'] != len(original['artifacts'])):
        raise RuntimeError('reconnect substituted the original receipt')
    return deepcopy(saved)


def pin_review(row, manifest, request, outcome):
    binding = manifest['binding']
    expected = dict(manifest=manifest['id'], request=request, artifact=binding['artifact'],
                    revision=binding['revision'], operation=binding['operation'],
                    content_digest=binding['content_digest'], byte_len=binding['byte_len'],
                    target=binding['target'])
    if (not isinstance(row, dict) or any(row.get(key) != value for key, value in expected.items())
            or row.get('outcome', {}).get('state') != outcome or row.get('applicable') is not True):
        raise RuntimeError('review substituted the original manifest selection')


def pin_native_creator(prepared, status, accepted, run, artifact, target, actor):
    """A native page's exact original selection, checked against real authority metadata."""
    reference = original_artifact(accepted['task'], run, artifact)
    manifest = status.get('manifest', {})
    binding = manifest.get('binding', {})
    if (status.get('applicable') is not True or prepared.get('applicable') is not True
            or prepared.get('task') != accepted['task'] or prepared.get('run') != accepted['run']
            or accepted['run'] != run['id'] or accepted['attempt']['revision'] != 2
            or str(accepted['attempt']['operation']) != run['operation']
            or prepared.get('artifact') != reference or prepared.get('target') != target
            or prepared.get('manifest') != manifest.get('id')
            or not isinstance(prepared.get('request'), str) or not prepared['request']
            or binding.get('task') != accepted['task'] or binding.get('artifact') != reference
            or binding.get('revision') != 2 or binding.get('input_version') != run['input_version']
            or binding.get('target') != target or binding.get('initiator', {}).get('device') != actor):
        raise RuntimeError('native UI substituted original artifact or configured target')
    return manifest


class ReconnectedReview(ReaderBoundary):
    """Protocol counterpart only: creator prepare is explicitly CLI, not iOS UI."""
    def __init__(self, binary, *, mobile_creator=False):
        super().__init__()
        self.binary = binary
        self.mobile_creator = mobile_creator
        self.created_task, self.creator_origin = None, None
        self.clock_origin = time.time() * 1000, time.monotonic()
        self.finished = False
        self.reviewed = False
        self.source_step = 0

    def created(self, task, origin):
        if self.created_task is not None or not isinstance(origin, str) or not origin:
            raise RuntimeError('creator origin must be recorded once after a real Task submission')
        self.created_task, self.creator_origin = deepcopy(task), origin

    def mobile_action(self, call, action):
        operation = action.get('action', {})
        kind = operation.get('op')
        if action.get('op') != 'coordination' or kind not in ('prepare', 'manifest_lookup'):
            raise RuntimeError('mobile creator fixture cannot forward generic coordination')
        selected = deepcopy(self.mobile_selection)
        if kind == 'prepare':
            request = operation['request']
            if request['task'] != selected['original']['task'] or request['revision'] != selected['original']['attempt']['revision']:
                raise RuntimeError('mobile selection changed its original Task/version')
            selected.update(artifact=deepcopy(request['artifact']), target=deepcopy(request['target']), request=request['request'])
        else:
            selected['request'] = operation['request']
        command = dict(kind='prepare' if kind == 'prepare' else 'lookup', selection=selected)
        if kind == 'prepare': command['confirmed'] = True
        result = call('creator', command=command)
        page = result.get('creator', {})
        if result.get('task') != selected['original']['task'] or page.get('run') != selected['original']['run']:
            raise RuntimeError('native creator reply substituted Task/Run')
        status = page.get('manifest')
        if kind == 'prepare':
            if not isinstance(status, dict) or status.get('applicable') is not True or type(page.get('applied')) is not bool:
                raise RuntimeError('native creator preparation was not confirmed')
            return dict(state='confirmed', value=dict(applied=page['applied'], manifest=status['manifest']))
        return dict(state='confirmed', value=status)

    def __call__(self, action, task, completed, artifact, choice):
        super().__call__(action, task, completed, artifact, choice)
        self.action, self.task, self.run = action, deepcopy(task), deepcopy(completed)
        self.artifact, self.choice = deepcopy(artifact), deepcopy(choice)

    def recover(self, call, final, source, launch, query):
        clock_consistent(self.clock_origin)
        if not self.observed or self.finished:
            raise RuntimeError('reconnect must follow one completed offline delivery')
        original_receipt(final, self.run)
        mark('original-receipt-recovered')
        selection, directory = launch['selection'], source.parent
        viewer = run(self.binary / 'khor-route', 'id', directory / 'reader')['id']
        def creator(action):
            if self.mobile_creator and action.get('op') == 'coordination' and action.get('action', {}).get('op') in ('prepare', 'manifest_lookup'):
                return self.mobile_action(call, action)
            path = directory / (uuid4().hex + '.json')
            fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
            with os.fdopen(fd, 'w') as output: json.dump(action, output)
            return run(self.binary / 'khor-task', 'call', launch['store'], BIND,
                       selection['node'], selection['hint'], path)
        def coord(action, *, owner=False):
            reply = self.action('coordination', admin=owner, action=action)
            return reply if owner else confirmed(reply)
        reference = original_artifact(self.task, self.run, self.artifact)
        target = dict(node=self.choice['exit']['node'], resource='publisher',
                      generation='fixture-generation', capability='fixture_publish')
        request = dict(task=self.task, revision=2, artifact=reference,
                       request='creator-original-manifest', target=target)
        # No generic mobile coordination/admin tunnel exists. This is an ABI
        # capability control; preparation below uses only its selected narrow entry.
        mark('creator-prepare-controls')
        unsupported_mobile_prepare(call, request)
        if self.mobile_creator:
            if self.created_task != self.task or self.creator_origin is None:
                raise RuntimeError('mobile creator lacks its original creation receipt')
            original = dict(task=deepcopy(self.task), origin=self.creator_origin, run=self.run['id'], attempt=deepcopy(query['attempt']))
            self.mobile_selection = dict(original=original, artifact=deepcopy(reference), input_version=self.run['input_version'], target=deepcopy(target), request=request['request'])
            choices = call('creator', command=dict(kind='choices', original=original, offset=0))
            if choices.get('creator', {}).get('run') != self.run['id'] or choices['creator'].get('artifacts') != [self.artifact]:
                raise RuntimeError('native creator choices did not select the original artifact')
            call('creator', -1, command=dict(kind='prepare', selection=self.mobile_selection, confirmed=False))
            absent = call('creator', command=dict(kind='lookup', selection=self.mobile_selection))
            if absent.get('creator', {}).get('manifest') is not None:
                raise RuntimeError('unconfirmed selection prepared a manifest')
            wrong = deepcopy(original); wrong['origin'] = 'not-the-original-submit'
            call('creator', -1, command=dict(kind='choices', original=wrong, offset=0))
            wrong = deepcopy(original); wrong['run'] = 'not-the-original-run'
            call('creator', -8, command=dict(kind='choices', original=wrong, offset=0))
            wrong = deepcopy(self.mobile_selection); wrong['input_version'] = '0' * 64
            call('creator', -8, command=dict(kind='prepare', selection=wrong, confirmed=True))
            wrong = deepcopy(self.mobile_selection); wrong['artifact']['artifact'] = 'not-the-original-artifact'
            call('creator', -1, command=dict(kind='prepare', selection=wrong, confirmed=True))
            # The independently paired progress/body reader knows the original
            # locator but still cannot pass the creator-scoped Submit lookup.
            reader_bridge = Bridge(self.binary)
            reader_bridge.task_reset()
            reader_selection = dict(selection, actor=viewer, write=False)
            reader_launch = dict(launch, store=str(directory / 'reader'), selection=reader_selection,
                                 epoch=reader_bridge.task_epoch())
            denied = reader_bridge.task(Request.packet(dict(launch=reader_launch,
                action=dict(op='creator', command=dict(kind='choices', original=original, offset=0)))))
            if denied.code != -1 or denied.length != 0 or any(denied.data):
                raise RuntimeError('native reader was not explicitly refused creator preparation')
            reader_bridge.task_reset()
        else:
            wrong_revision = creator(dict(op='coordination', action=dict(op='prepare',
                request=dict(request, revision=1, request='wrong-original-version'))))
            require_stale_revision_rejected(wrong_revision)
            changed = deepcopy(reference)
            changed['artifact'] = 'not-the-original-artifact'
            wrong_artifact = creator(dict(op='coordination', action=dict(op='prepare',
                request=dict(request, artifact=changed, request='wrong-original-artifact'))))
            require_unknown_artifact_denied(wrong_artifact)
        mark('creator-original-manifest')
        prepared = confirmed(creator(dict(op='coordination', action=dict(op='prepare', request=request))))
        manifest = prepared['manifest']
        binding = manifest['binding']
        if (prepared.get('applied') is not True or binding['task'] != self.task or binding['revision'] != 2
                or binding['artifact'] != reference or binding['input_version'] != self.run['input_version']):
            raise RuntimeError('manifest substituted the original completed selection')
        looked_up = confirmed(creator(dict(op='coordination', action=dict(op='manifest_lookup',
                                                                        request=request['request']))))
        if looked_up.get('manifest') != manifest or looked_up.get('applicable') is not True:
            raise RuntimeError('original manifest lookup mismatch')
        mid = manifest['id']
        mark('independent-approval')
        if coord(dict(op='approval_inbox')) != dict(entry=None):
            raise RuntimeError('ungranted reviewer inferred an approval')
        require_denied(self.action('coordination', action=dict(op='approve', request=dict(
            manifest=mid, request='ungranted-reviewer', until=int(time.time()) + 10))))
        coord(dict(op='grant_approver', manifest=mid, device=viewer, ttl_seconds=30), owner=True)
        rid = coord(dict(op='request_approval', manifest=mid, device=viewer), owner=True)['request']
        entry = coord(dict(op='approval_inbox'))['entry']
        pin_review(entry, manifest, rid, 'pending')
        answer = dict(op='resolve_review', manifest=mid, request=rid, approve=True)
        require_denied(creator(dict(op='coordination', action=answer)))
        # Exactly one actual reviewer decision. Discard its reply; reconcile the
        # original request only. Never repeat ResolveReview after uncertainty.
        self.action('coordination', action=answer)
        status = dict(op='review_status', manifest=mid, request=rid)
        reviewed = coord(status)
        pin_review(reviewed, manifest, rid, 'approved')
        decision = reviewed['outcome']['decision']
        approved = coord(dict(op='approval', decision=decision))
        if (approved.get('id') != decision or approved.get('manifest') != mid
                or approved.get('approver', {}).get('device') != viewer
                or approved.get('until') != entry['until'] or approved.get('applicable') is not True):
            raise RuntimeError('original decision was not applicable')
        require_denied(creator(dict(op='coordination', action=status)))
        creator_manifest = confirmed(creator(dict(op='coordination', action=dict(
            op='manifest_lookup', request=request['request']))))
        if creator_manifest.get('manifest') != manifest or creator_manifest.get('applicable') is not True:
            raise RuntimeError('creator did not recover the original live manifest')
        activity = confirmed(creator(dict(op='activity', task=self.task, run=self.run['id'])))
        matching = [row for row in activity['handoffs'] if row['operation'] == binding['operation']]
        if (activity['task'] != self.task or activity['revision'] != 2 or activity['run'] != self.run
                or len(matching) != 1 or matching[0]['artifact'] != reference
                or matching[0]['current'] is not True or matching[0]['review'] is not None
                or matching[0]['phase'] is not None or matching[0]['publication'] is not None):
            raise RuntimeError('creator observation inferred another reviewer or a publication')
        if call('detached', command=query) != final:
            raise RuntimeError('approval changed the original Run receipt')
        # Same grant, actual server-supplied until; no revoke/regrant or timeout
        # can count as natural expiry. Existing clock discontinuity guard reused.
        mark('natural-review-expiry')
        wait_expiry(dict(until_ms=entry['until'] * 1000))
        clock_consistent(self.clock_origin)
        require_denied(self.action('coordination', action=status))
        if coord(dict(op='approval_inbox')) != dict(entry=None):
            raise RuntimeError('expired review remained in the inbox')
        coord(dict(op='grant_approver', manifest=mid, device=viewer, ttl_seconds=0), owner=True)
        self.creator, self.manifest, self.prepare_request = creator, manifest, request
        self.call, self.final, self.query = call, deepcopy(final), deepcopy(query)
        self.launch = deepcopy(launch)
        self.reviewed = True

    def source_authority(self, before):
        if not self.reviewed or self.finished or type(before) is not bool or self.source_step != (0 if before else 1):
            raise RuntimeError('source withdrawal did not follow the original live preparation')
        reference = self.artifact['reference']
        if before:
            mark('withdraw-original-authority')
            # This is the creator's current original source, not the reader's
            # earlier 30s body grant, which may already have naturally expired.
            visible = confirmed(self.creator(dict(op='body_check', reference=reference)))
            if (visible.get('reference') != reference or type(visible.get('display_ms')) is not int
                    or not 0 < visible['display_ms'] <= 5000):
                raise RuntimeError('original creator source was not live before withdrawal')
            self.source_step = 1
            return
        require_denied(self.creator(dict(op='body_check', reference=reference)))
        # Prove the independent route authority is STILL current after denial;
        # route expiry cannot masquerade as the body_access policy withdrawal.
        selection = self.launch['selection']
        routes = run(self.binary / 'khor-route', 'routes', self.launch['store'], BIND,
                     selection['node'], selection['hint'])
        if routes != [self.choice]:
            raise RuntimeError('route expiry cannot prove source policy withdrawal')
        withdrawn = confirmed(self.creator(dict(op='coordination', action=dict(
            op='manifest_lookup', request=self.prepare_request['request']))))
        if withdrawn.get('manifest') != self.manifest or withdrawn.get('applicable') is not False:
            raise RuntimeError('withdrawn creator body authority remained applicable')
        if self.call('detached', command=self.query) != self.final:
            raise RuntimeError('withdrawal replaced the original Run receipt')
        self.source_step = 2
        self.finished = True
        print(json.dumps(dict(scope='mobile-offline-delivery-review', same_original_version=True,
                              one_creator_prepare=True, one_review_decision=True,
                              original_receipt_recovered=True, natural_review_expiry=True,
                              creator_source_live_before_withdrawal=True, creator_body_withdrawn=True,
                              original_route_still_current=True,
                              creator_prepare_transport='shared_rust_abi' if self.mobile_creator else 'authenticated_cli', mobile_prepare_entry=self.mobile_creator,
                              other_reviewer_decision_not_inherited=True,
                              physical_phone=False, published=0)), flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=["headless-boundary", "headless-review", "headless-mobile-creator"])
    parser.add_argument("--bins", required=True, type=Path)
    parser.add_argument("--root", required=True, type=Path)
    args = parser.parse_args()
    root = args.root.absolute()
    root.mkdir(mode=0o700)  # Never adopt an existing fixture or user store.
    probe = ReconnectedReview(args.bins.resolve(), mobile_creator=args.mode == 'headless-mobile-creator') if args.mode != 'headless-boundary' else ReaderBoundary()
    verify(args.bins.resolve(), root, completed_probe=probe,
           recovered_probe=probe.recover if isinstance(probe, ReconnectedReview) else None,
           source_probe=probe.source_authority if isinstance(probe, ReconnectedReview) else None,
           created_probe=probe.created if isinstance(probe, ReconnectedReview) and probe.mobile_creator else None)
    if not probe.observed or isinstance(probe, ReconnectedReview) and not probe.finished:
        raise RuntimeError("original completed delivery was not observed")
    print(json.dumps(dict(scope="mobile-offline-delivery-boundary", passed=True,
                          original_request_recovered=True, real_http_gets=1,
                          physical_phone=False, full_approval_chain=False,
                          protocol_review_chain=isinstance(probe, ReconnectedReview) and probe.finished)), flush=True)


if __name__ == "__main__":
    try:
        main()
    except Exception:
        # Do not export action payloads, identities, paths or private exceptions.
        print(json.dumps(dict(scope="mobile-offline-delivery-boundary", passed=False, stage=STAGE)))
        raise SystemExit(1)
