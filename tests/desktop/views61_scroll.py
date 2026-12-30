"""Same-report-frame evidence for a real, laid out record scroll region."""
import math
from views61_evidence import require, view_ready


def metrics(frame):
    value = frame['active_session']
    return {'serial': frame['command_serial'], 'width': frame['width'],
            'y': value['scroll_y'], 'max_y': value['scroll_max_y'],
            'visible': value['visible'], 'confirmed': value['stream_confirmed'],
            'reading': value['reading'], 'reloading': value['reloading'],
            'cursor': value['cursor'], 'bytes': value['output_bytes']}


class RecordFrames:
    def __init__(self, serial, target=None, minimum=128):
        self.serial, self.target, self.minimum = serial, target, minimum
        self.tokens = set()
        self.accepted = []

    def consider(self, frame, token):
        value = frame['active_session']
        if (frame['command_serial'] != self.serial or not view_ready(value, 'records')
                or value['reading'] or value['reloading']):
            return None
        y, extent = value['scroll_y'], value['scroll_max_y']
        if not (math.isfinite(y) and math.isfinite(extent)
                and extent >= self.minimum and -extent <= y <= 0):
            return None
        if self.target is not None and y != self.target:
            self.tokens.clear()
            self.accepted.clear()
            return None
        if token not in self.tokens:
            self.tokens.add(token)
            self.accepted.append(frame)
        return self.accepted if len(self.accepted) == 2 else None


def preserved(before, returned):
    require(len(before) == len(returned) == 2, 'record_layout_frames_missing')
    original = before[0]['active_session']['scroll_y']
    require(original < 0 and all(frame['active_session']['scroll_y'] == original for frame in before),
            'record_scroll_not_stably_established')
    # No wait for the desired return offset: the first two independently fresh,
    # completed and scrollable returned layouts must both preserve it.
    require(all(frame['active_session']['scroll_y'] == original for frame in returned),
            'records_scroll_changed_on_return')
    return {'passed': True, 'before': [metrics(frame) for frame in before],
            'returned': [metrics(frame) for frame in returned]}
