"""Normal owner reconfiguration evidence; only explicitly supplied fixture reports."""
import json
import threading
import time


class EvidenceError(RuntimeError):
    pass


def require(value, label):
    if not value:
        raise EvidenceError(label)


class Retention:
    def __init__(self, initial):
        require(set(initial) == {'wide', 'narrow', 'other'}, 'three_owned_views_required')
        self.initial = initial
        self.latest = initial
        self.samples = 0
        self.transitions = dict(wide=0, narrow=0)
        self.old = initial['wide'].get('source')
        require(isinstance(self.old, str) and self.old == initial['narrow'].get('source')
                and self.old != initial['other'].get('source'), 'original_scopes_unconfirmed')
        for name, value in initial.items():
            require(value.get('reloading') is False and value.get('stream_confirmed') is True,
                    'initial_ready_capability_missing')
        self.observe(initial)

    def observe(self, rows):
        for name in ('wide', 'narrow', 'other'):
            value, before = rows[name], self.initial[name]
            require(value.get('profile') == 'cli-records' and value.get('visible') is True
                    and value.get('retired') is False, 'record_body_not_visible')
            require(type(before.get('output_bytes')) is int and before['output_bytes'] > 0
                    and value.get('output_bytes') == before['output_bytes'], 'record_body_length_changed')
            require(value.get('input_bytes') == before.get('input_bytes')
                    and type(before.get('input_bytes')) is int, 'terminal_draft_changed')
            require(all(before.get(key) is not None and value.get(key) == before[key]
                        for key in ('session', 'generation', 'host_pid', 'shell_pid')),
                    'original_session_or_process_changed')
            marker = 'fixture_profile1' if name == 'other' else 'fixture_profile0'
            require(value.get(marker) is True, 'original_synthetic_body_marker_missing')
            if name == 'other':
                require(value.get('source') == before.get('source')
                        and value.get('reloading') is False and value.get('stream_confirmed') is True,
                        'unrelated_view_changed')
            else:
                require(type(value.get('reloading')) is bool, 'reload_capability_missing')
                if value['reloading']:
                    self.transitions[name] += 1
        self.samples += 1
        self.latest = rows

    def complete(self, new):
        require(isinstance(new, str) and new != self.old, 'configuration_did_not_create_new_binding')
        return all(value.get('source') == new and value.get('stream_confirmed') is True
                   and value.get('reloading') is False for name, value in self.latest.items() if name != 'other')

    def result(self, new):
        require(self.complete(new), 'new_binding_not_displayed')
        require(all(self.transitions.values()), 'replacement_transition_not_observed')
        return dict(passed=True, samples=self.samples, transition_samples=self.transitions.copy(),
                    observed_body_marker_and_length_retained=True, unrelated_view_retained=True,
                    new_binding_confirmed=True, continuously_rendered_pixels_proven=False)


def reassociate(call, endpoint, scope, spec, read, output, within=20):
    """One owner Configure, only its Receipt queries; never edits authorization files."""
    end = time.monotonic() + within
    initial = read()
    while True:
        require(all(type(value.get('reloading')) is bool for value in initial.values()),
                'initial_qa_capability_missing')
        if all(value.get('stream_confirmed') is True and value.get('reloading') is False
               for value in initial.values()):
            break
        require(time.monotonic() < end, 'initial_records_not_ready')
        time.sleep(min(.025, max(0, end-time.monotonic())))
        initial = read()
    tracker = Retention(initial)
    require(all(initial[name].get('session') == scope['session']
                and initial[name].get('generation') == scope['generation']
                for name in ('wide', 'narrow')), 'original_gui_session_scope_changed')
    lock, stop = threading.Lock(), threading.Event()
    errors = []
    unavailable = [0]
    request = 'records-normal-owner-reassociation'
    evidence = dict(passed=False, configuration_requests=0)

    def observe():
        while not stop.is_set() and time.monotonic() < end:
            try:
                rows = read()
                with lock:
                    tracker.observe(rows)
            except (OSError, ValueError, KeyError):
                # A report being atomically replaced supplies no observation.
                unavailable[0] += 1
            except Exception as error:
                errors.append(str(error) if isinstance(error, EvidenceError) else type(error).__name__)
                stop.set()
            stop.wait(.025)

    worker = threading.Thread(target=observe, daemon=True)
    worker.start()
    try:
        require(time.monotonic() < end, 'original_reassociation_deadline')
        evidence['configuration_requests'] = 1
        reply = call(endpoint, {'CliObservationConfigure': dict(scope, request=request,
                     expected=tracker.old, spec=spec)})
        require(reply.get('ok') is True, 'normal_owner_configuration_not_accepted')
        new = None
        while time.monotonic() < end:
            require(not errors, errors[0] if errors else 'observer_failed')
            if new is None:
                receipt = call(endpoint, {'CliObservationReceipt': dict(scope, request=request)})
                require(receipt.get('ok') is True, 'original_configuration_receipt_unconfirmed')
                value = receipt.get('value') or {}
                if value.get('state') == 'configured':
                    binding = value.get('binding') or {}
                    require(binding.get('generation') == scope['generation']
                            and binding.get('native_id') == spec['native_id'], 'configured_scope_changed')
                    new = binding.get('id')
                    require(isinstance(new, str) and new != tracker.old, 'new_binding_missing')
            require(time.monotonic() < end, 'original_reassociation_deadline')
            with lock:
                complete = new is not None and tracker.complete(new)
                if complete:
                    evidence.update(tracker.result(new))
                    break
            time.sleep(min(.025, max(0, end-time.monotonic())))
        require(evidence['passed'], 'original_reassociation_deadline')
    except Exception as error:
        evidence['failure'] = str(error) if isinstance(error, EvidenceError) else type(error).__name__
        raise
    finally:
        stop.set()
        worker.join(1)
        if worker.is_alive() or errors:
            evidence['passed'] = False
            evidence['observer_failure'] = errors[0] if errors else 'observer_not_stopped'
        with lock:
            evidence['samples'] = tracker.samples
            evidence['transition_samples'] = tracker.transitions.copy()
            evidence['unavailable_report_samples'] = unavailable[0]
            # Diagnostic only: do not replace the original sampled-transition gate.
            fields = ('old_body_visible','old_body_bytes','old_fixture','new_body_visible',
                      'new_body_bytes','new_fixture','new_confirmed','new_retired','complete_ready_snapshot')
            evidence['production_replacement_commits'] = {
                name: {key: value.get(key) for key in fields} if isinstance(value, dict) else None
                for name in ('wide','narrow')
                for value in [tracker.latest[name].get('replacement_commit')]
            }
        with output.open('x') as file:
            json.dump(evidence, file, indent=2)
        require(not worker.is_alive() and not errors, 'owned_observer_unconfirmed')
    return evidence


def manual_refresh_retained(observation, serial):
    require(isinstance(observation, dict) and observation.get('serial') == serial,
            'actual_manual_refresh_handler_not_observed')
    require(observation.get('before_visible') is True and observation.get('before_confirmed') is True
            and observation.get('before_retired') is False
            and observation.get('before_fixture') is True
            and type(observation.get('before_bytes')) is int and observation['before_bytes'] > 0,
            'manual_refresh_requires_original_verified_body')
    require(observation.get('after_visible') is True and observation.get('after_retired') is False
            and observation.get('after_fixture') is True
            and observation.get('after_bytes') == observation['before_bytes'],
            'actual_manual_refresh_cleared_original_body_before_replacement')
    require(observation.get('same_scroll') is True and observation.get('same_focus') is True,
            'manual_refresh_changed_scroll_or_focus')
    require(observation.get('reloading') is True, 'manual_refresh_did_not_start_replacement')


def confirmed_cold_wait(value):
    return (isinstance(value, dict) and value.get('profile') == 'cli-records'
            and value.get('source') is None and value.get('source_seen') is False
            and value.get('records_active') is True and value.get('blocked') is False
            and value.get('waiting_for_first_source') is True
            and value.get('retired') is False and value.get('visible') is False
            and value.get('output_bytes') == 0 and value.get('stream_confirmed') is False
            and value.get('reloading') is False
            and type(value.get('cold_wait_confirmations')) is int
            and value['cold_wait_confirmations'] > 0)


def first_association(before, after, binding):
    old, fresh = before['active_session'], after['active_session']
    require(confirmed_cold_wait(old), 'completed_cold_info_wait_not_observed')
    require(type(before.get('pid')) is int and before['pid'] == after.get('pid'), 'cold_window_replaced')
    require(all(old.get(key) is not None and fresh.get(key) == old[key]
                for key in ('session','generation','host_pid','shell_pid','input_bytes')),
            'first_association_changed_original_session_or_draft')
    require(binding.get('generation') == old['generation'] and binding.get('native_id') == fresh.get('native_id')
            and isinstance(binding.get('id'), str) and fresh.get('source') == binding['id'],
            'first_association_did_not_use_confirmed_binding')
    require(fresh.get('profile') == 'cli-records' and fresh.get('visible') is True
            and fresh.get('retired') is False and fresh.get('blocked') is False
            and fresh.get('records_active') is True and fresh.get('source_seen') is True
            and fresh.get('stream_confirmed') is True and fresh.get('fixture_profile1') is True
            and type(fresh.get('output_bytes')) is int and fresh['output_bytes'] > 0,
            'first_configuration_not_automatically_displayed')
    return dict(passed=True, completed_info_none_observations=old['cold_wait_confirmations'],
                configuration_requests=1, same_window_and_original_session=True,
                same_host_shell_and_draft=True, first_configured_body_displayed=True)
