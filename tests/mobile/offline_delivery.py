"""Same-Run offline delivery/authority control; not a physical-phone verdict."""
import argparse
from copy import deepcopy
import json
import os
import time
from uuid import uuid4
from pathlib import Path

from detached import verify
from transport import BIND, run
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


class ReconnectedReview(ReaderBoundary):
    """Protocol counterpart only: creator prepare is explicitly CLI, not iOS UI."""
    def __init__(self, binary):
        super().__init__()
        self.binary = binary
        self.clock_origin = time.time() * 1000, time.monotonic()
        self.finished = False
        self.reviewed = False
        self.source_step = 0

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
        # capability control; successful creator preparation below uses CLI.
        mark('creator-prepare-controls')
        unsupported_mobile_prepare(call, request)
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
                              creator_prepare_transport='authenticated_cli', mobile_prepare_entry=False,
                              other_reviewer_decision_not_inherited=True,
                              physical_phone=False, published=0)), flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=["headless-boundary", "headless-review"])
    parser.add_argument("--bins", required=True, type=Path)
    parser.add_argument("--root", required=True, type=Path)
    args = parser.parse_args()
    root = args.root.absolute()
    root.mkdir(mode=0o700)  # Never adopt an existing fixture or user store.
    probe = ReconnectedReview(args.bins.resolve()) if args.mode == 'headless-review' else ReaderBoundary()
    verify(args.bins.resolve(), root, completed_probe=probe,
           recovered_probe=probe.recover if isinstance(probe, ReconnectedReview) else None,
           source_probe=probe.source_authority if isinstance(probe, ReconnectedReview) else None)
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
