"""Only scalar, same-window evidence; a live idle process cannot pass."""
DRAFT = 'VIEWS61_UNSENT_DRAFT'


def require(value, label):
    if not value:
        raise RuntimeError(label)


def validate(before, after, first, last, mode, serial, withdrawn=False):
    a, b = before['active_session'], after['active_session']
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
