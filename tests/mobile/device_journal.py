"""Offline schema-1 DeviceQA reducer. No device or transport dependencies."""
import json
import sys
from input_timing import reduce_timing

EVENTS = set('pathChanged inactive foreground opening attached reconnecting recovered inputDispatch receiptChecking receiptConfirmed receiptUnknown fileStarted fileCompleted revoked response'.split())
OPS = set('read input receipt file reconnect suspend detach'.split())
OPTIONAL = {'operation', 'selected_path_after_response', 'successful_response_ms', 'first_read', 'aggregated_reads'}


def uint(value):
    return type(value) is int and 0 <= value <= 2**64 - 1


def reduce_document(doc):
    """Validate one snapshot; never infer missing history or original receipts."""
    def require(ok):
        if not ok:
            raise ValueError('invalid device journal')
    require(type(doc) is dict and type(doc.get('schema')) is int and doc['schema'] in {1, 2})
    fields = {'schema', 'actual_route', 'first_network_packet_ms', 'events'}
    require(set(doc) == (fields | {'input_timing'} if doc['schema'] == 2 else fields))
    timing = reduce_timing(doc['input_timing']) if doc['schema'] == 2 else None
    require(doc['actual_route'] == 'unavailable' and doc['first_network_packet_ms'] is None)
    rows = doc['events']
    require(type(rows) is list and len(rows) <= 256)
    previous = 0
    responses = 0
    boundaries = []
    active = None
    for event_index, row in enumerate(rows):
        require(type(row) is dict and {'event', 'elapsed_ms'} <= set(row) <= {'event', 'elapsed_ms'} | OPTIONAL)
        require(type(row['event']) is str and row['event'] in EVENTS and uint(row['elapsed_ms']))
        require(row['elapsed_ms'] >= previous)
        previous = row['elapsed_ms']
        for key in OPTIONAL & set(row):
            value = row[key]
            require(value is None or (type(value) is str and value in OPS if key == 'operation' else
                    type(value) is str and value in {'ip', 'relay', 'peer', 'unknown'} if key == 'selected_path_after_response' else
                    type(value) is bool if key == 'first_read' else uint(value)))
        response = row['event'] == 'response'
        require(not (OPTIONAL & set(row)) if not response else
                {'operation', 'selected_path_after_response', 'first_read', 'aggregated_reads'} <= set(row))
        if response:
            require(row['operation'] in OPS and type(row['first_read']) is bool and uint(row['aggregated_reads']))
            require(row['selected_path_after_response'] in {'ip', 'relay', 'peer', 'unknown'})
            require('successful_response_ms' not in row or uint(row['successful_response_ms']))
            require(row['selected_path_after_response'] == 'unknown' or 'successful_response_ms' in row)
            require(not row['first_read'] or row['operation'] == 'read')
        if row['event'] in {'foreground', 'pathChanged', 'recovered'}:
            if active is not None:
                active['uncertainty'] = 'overlapping_boundary'
            active = dict(boundary_index=len(boundaries), event_index=event_index,
                          event=row['event'], uncertainty='no_sample', first_subsequent_record=None)
            boundaries.append(active)
        if row['event'] == 'inactive' and active is not None:
            active['uncertainty'] = 'inactive_interruption'
            active = None
        if response:
            responses += 1
            if active is not None and row.get('successful_response_ms') is not None and row['operation'] in {'read', 'input', 'receipt', 'file'}:
                active['first_subsequent_record'] = {key: row[key] for key in
                    ('operation', 'selected_path_after_response', 'successful_response_ms', 'first_read')}
                active['uncertainty'] = 'dispatch_time_unknown_bounded_history'
                active = None
    require(responses <= 128)
    result = dict(source='device_qa_schema_' + str(doc['schema']) + '_snapshot', history='bounded_may_be_rotated',
                events=len(rows), responses=responses,
                boundaries=boundaries,
                original_input_receipt='not_supplied_by_journal',
                physical_route='unmeasured', first_packet='unmeasured', energy='unmeasured')
    if timing is not None:
        result['input_timing'] = timing
    return result


def unique(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError('invalid device journal')
        result[key] = value
    return result


def main():
    try:
        if len(sys.argv) != 2:
            raise ValueError('invalid device journal')
        with open(sys.argv[1], 'rb') as source:
            raw = source.read(65536)
        if len(raw) >= 65536:
            raise ValueError('invalid device journal')
        result = reduce_document(json.loads(raw, object_pairs_hook=unique))
    except (ValueError, OSError, TypeError, RecursionError):
        print('invalid device journal', file=sys.stderr)
        return 1
    print(json.dumps(result, sort_keys=True))
    return 0


if __name__ == '__main__':
    sys.exit(main())
