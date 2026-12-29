"""Pure UI predicates for copy QA. Never format clipboard, labels or identities."""
import json

COPY = '复制任务引用'
COPIED = '任务引用已复制'
FAILED = '暂时无法复制任务引用'


def fields(rows):
    return [row for row in rows if row.get('class') == 'android.widget.EditText']


def source_ready(rows):
    return not fields(rows) and any(row.get('text') == COPY and row.get('clickable') == 'true'
                                   and row.get('enabled') == 'true' for row in rows)


def copy_result(rows):
    texts = {row.get('text') for row in rows}
    if FAILED in texts: return 'failed'
    if COPIED in texts and source_ready(rows): return 'copied'
    if fields(rows): return 'form'
    return 'waiting'


def target_field(rows):
    found = [row for row in fields(rows) if row.get('content-desc') == '目标']
    if len(found) != 1:
        raise AssertionError('expected one foreground reference test field')
    return found[0]


def validate_reference(value, node, expected=None):
    try:
        ref = json.loads(value)
    except (ValueError, TypeError):
        raise AssertionError('reference paste is not structured') from None
    assert isinstance(ref, dict) and set(ref) == {'node', 'store', 'task'}, 'reference shape mismatch'
    assert all(isinstance(item, str) and item for item in ref.values()), 'reference field missing'
    assert ref['node'] == node, 'reference executor mismatch'
    assert expected is None or ref == expected, 'reference changed'
    return ref


def unchanged_sentinel(before, after, sentinel):
    # A hint or empty control cannot stand in for delivery of the sentinel.
    return bool(sentinel) and before == sentinel and after == sentinel
