"""Scalar checks for two separate normal native-window groups."""
from views61_evidence import require


def same_window(before, after):
    a, b = before['active_session'], after['active_session']
    require(before['pid'] == after['pid'] and before['view_count'] == after['view_count'] == 1,
            'original_window_changed')
    require(all(a[key] == b[key] for key in ('session', 'generation', 'host_pid', 'shell_pid')),
            'original_pty_scope_changed')
    require(b['retired'] is False and b['stream_confirmed'] is True, 'terminal_not_confirmed')
    require(after['terminal_engine'] == 'libghostty-vt', 'native_vt_required')


def readonly(before, after, initial_info, current_info, horizontal=False):
    same_window(before, after)
    a, b = before['active_session'], after['active_session']
    require(a['grid_open'] and b['grid_open'] and not b['grid_loading'], 'grid_not_ready')
    require(not a['raw_control']['held'] and not b['raw_control']['held']
            and not initial_info['held'] and not current_info['held'], 'observer_acquired_control')
    require(initial_info['geometry'] == current_info['geometry']
            and initial_info['controller_epoch'] == current_info['controller_epoch']
            and a['grid_dimensions'] == b['grid_dimensions'], 'observer_changed_terminal_geometry_or_epoch')
    if horizontal:
        require(b['grid_scroll_max_x'] > 0 and b['grid_scroll_x'] < a['grid_scroll_x']
                and -b['grid_scroll_x'] <= b['grid_scroll_max_x'] + 1, 'rightward_scroll_not_observed')
    return {'same_window_pty': True, 'observer_geometry_unchanged': True,
            'horizontal_scroll_observed': horizontal}


def controller(before, after, info, phase):
    same_window(before, after)
    a, b = before['active_session'], after['active_session']
    if phase in ('acquired', 'blocked-text', 'blocked-records', 'resized'):
        require(b['raw_control']['held'] and info['held'] and b['grid_open']
                and b.get('profile') != 'cli-records', 'controller_or_grid_not_retained')
        require(not b['raw_control']['pending'] and b['raw_control']['queued_bytes'] == 0,
                'unexpected_pending_input')
        require(b['grid_dimensions'] == [info['geometry']['columns'], info['geometry']['rows']],
                'grid_not_at_actual_terminal_geometry')
        if phase.startswith('blocked'):
            require(a['grid_dimensions'] == b['grid_dimensions'], 'blocked_mode_changed_geometry')
    elif phase == 'released-text':
        require(not b['raw_control']['held'] and not info['held'] and not b['grid_open']
                and b['input_focused'], 'release_did_not_allow_text')
    elif phase == 'released-grid':
        require(not b['raw_control']['held'] and not info['held'] and b['grid_open'],
                'observer_return_acquired_control')
    else:
        raise RuntimeError('unknown_controller_phase')
    return {'phase': phase, 'same_window_pty': True, 'ordinary_control_confirmed': True}


def right_endpoint(frame):
    # Extracted original polling predicate, before the endpoint fix.
    return frame if frame['active_session']['grid_scroll_x'] < -10 else None
