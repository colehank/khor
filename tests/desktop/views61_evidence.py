"""Only scalar, same-window evidence; a live idle process cannot pass."""
DRAFT = 'VIEWS61_UNSENT_DRAFT'


def require(value, label):
    if not value:
        raise RuntimeError(label)


class SessionFrames:
    """Null is startup-only; once usable, loss is a failure, never a retry."""
    def __init__(self):
        self.expected = None
        self.usable = False

    def bind(self, session):
        self.expected = (session['id'], session['generation'], session['host_pid'], session['shell_pid'])

    def observe(self, report):
        require(isinstance(report, dict), 'invalid_owned_window_report')
        value = report.get('active_session')
        if value is None:
            require(not self.usable, 'original_session_disappeared')
            return None
        require(isinstance(value, dict), 'invalid_active_session_report')
        identity = tuple(value.get(key) for key in ('session', 'generation', 'host_pid', 'shell_pid'))
        require(self.expected is not None and identity == self.expected, 'unexpected_active_session_scope')
        if value.get('stream_confirmed') is True:
            self.usable = True
        return value


def view_ready(value, mode, withdrawn=False):
    if value is None:
        return False
    require(isinstance(value, dict), 'invalid_active_session_report')
    if mode == 'records':
        return value.get('profile') == 'cli-records' and (
            value.get('retired') is True if withdrawn else value.get('visible') is True
            and value.get('stream_confirmed') is True and value.get('fixture_profile0') is True
            and value.get('view_focused') is True)
    return (value.get('profile') != 'cli-records' and value.get('stream_confirmed') is True
            and value.get('grid_open') is (mode == 'vt')
            and (mode != 'vt' or value.get('grid_loading') is False
                 and isinstance(value.get('grid'), dict) and value['grid'].get('nonblank', 0) > 0))


def validate(before, after, first, last, mode, serial, withdrawn=False):
    a, b = before['active_session'], after['active_session']
    require(isinstance(a, dict) and isinstance(b, dict), 'original_session_not_observed')
    require(before['pid'] == after['pid'] and before['view_count'] == after['view_count'] == 1,
            'different_window_or_extra_view')
    require(all(a[key] == b[key] for key in ('session', 'generation', 'host_pid', 'shell_pid')),
            'original_process_or_scope_changed')
    require(first['pid'] == last['pid'] == b['shell_pid'] and first['running'] and last['running']
            and first['ticks'] < last['ticks'] and first['starts'] == last['starts'] == 1
            and first['unexpected'] == last['unexpected'] == 0, 'original_work_not_advancing_once')
    require(b.get('fixture_draft_present') is True and b['input_bytes'] == len(DRAFT), 'draft_not_retained')
    event = after.get('refresh_view') or {}
    require(event == {'serial': serial, 'mode': mode, 'refresh_pending': True, 'dispatched': True},
            'refresh_not_pending_at_same_view_dispatch')
    if mode == 'records':
        require(b.get('profile') == 'cli-records', 'records_not_selected')
        if withdrawn:
            require(b['retired'] and not b['visible'] and b['output_bytes'] == 0
                    and not b['fixture_profile0'], 'withdrawn_records_not_cleared')
        else:
            require(b['visible'] and b['stream_confirmed'] and not b['retired']
                    and b['fixture_profile0'] and b['view_focused'], 'fresh_records_not_observed')
    else:
        require(not b['retired'] and b['stream_confirmed'] and b['output_bytes'] > 0,
                'original_terminal_not_live')
        require(bool(b['grid_open']) == (mode == 'vt'), 'wrong_terminal_mode')
        require(b['view_focused'] if mode == 'vt' else b['input_focused'], 'own_view_not_focused')
        if mode == 'vt':
            require(after['terminal_engine'] == 'libghostty-vt' and not b['grid_loading']
                    and (b.get('grid') or {}).get('nonblank', 0) > 0, 'real_vt_not_observed')
    return {'mode': mode, 'same_window_process_scope': True, 'work_advanced': True,
            'draft_retained': True, 'refresh_pending_at_dispatch': True, 'withdrawn': withdrawn}
