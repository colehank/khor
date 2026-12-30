"""Strict scalar-only native QA timing reducer; never calls a device."""
UINT = 2**64 - 1


def uint(value):
    return type(value) is int and 0 <= value <= UINT


def reduce_timing(doc):
    def require(ok):
        if not ok:
            raise ValueError('invalid input timing')
    counters = {'evicted', 'unobserved_commits', 'rejected_commits', 'discarded_commits', 'interrupted_presentations'}
    require(type(doc) is dict and set(doc) == counters | {'clock', 'output_causality', 'presentation', 'rows'})
    require(doc['clock'] == 'process_monotonic_relative_us'
            and doc['output_causality'] == 'unproven'
            and doc['presentation'] == 'main_thread_vt_frame_not_pixels')
    require(all(uint(doc[key]) for key in counters))
    rows = doc['rows']
    require(type(rows) is list and len(rows) <= 48)
    required = {'commits', 'commit_first_us', 'commit_last_us', 'enqueue_first_us', 'enqueue_last_us',
                'pump_begin_us', 'shared_read_batches', 'state'}
    optional = {'input_return_us', 'confirmed_us', 'read_begin_us', 'read_end_us', 'vt_feed_us', 'frame_applied_us'}
    results = []
    previous = 0
    for row in rows:
        require(type(row) is dict and required <= set(row) <= required | optional)
        require(type(row['state']) is str and row['state'] in {'waiting', 'confirmed', 'unknown', 'interrupted'})
        require(type(row['commits']) is int and 1 <= row['commits'] <= 32
                and type(row['shared_read_batches']) is int and 0 <= row['shared_read_batches'] <= 48)
        require(all(uint(row[key]) for key in set(row) - {'state'}))
        require(row['pump_begin_us'] >= previous)
        previous = row['pump_begin_us']
        require(row['commit_first_us'] <= row['commit_last_us'] <= row['enqueue_last_us'] <= row['pump_begin_us']
                and row['commit_first_us'] <= row['enqueue_first_us'] <= row['enqueue_last_us'])
        if 'input_return_us' in row:
            require(row['input_return_us'] >= row['pump_begin_us'])
        if 'confirmed_us' in row:
            require('input_return_us' in row and row['confirmed_us'] >= row['input_return_us'])
        require(row['state'] != 'confirmed' or 'confirmed_us' in row)
        read = {'read_begin_us', 'read_end_us', 'vt_feed_us'}
        require(not (read & set(row)) or read <= set(row))
        if read <= set(row):
            require(row['pump_begin_us'] <= row['read_begin_us'] <= row['read_end_us'] <= row['vt_feed_us']
                    and row['shared_read_batches'] > 0)
        else:
            require(row['shared_read_batches'] == 0 and 'frame_applied_us' not in row)
        if 'frame_applied_us' in row:
            require(row['state'] != 'interrupted' and row['frame_applied_us'] >= row['vt_feed_us'])
        durations = {'first_commit_to_enqueue_us': row['enqueue_first_us'] - row['commit_first_us'],
                     'last_commit_to_enqueue_us': row['enqueue_last_us'] - row['commit_last_us'],
                     'first_commit_to_pump_us': row['pump_begin_us'] - row['commit_first_us'],
                     'last_enqueue_to_pump_us': row['pump_begin_us'] - row['enqueue_last_us']}
        for name, begin, end in (
            ('input_call_us', 'pump_begin_us', 'input_return_us'),
            ('dispatch_to_confirm_us', 'pump_begin_us', 'confirmed_us'),
            ('input_return_to_confirm_us', 'input_return_us', 'confirmed_us'),
            ('read_call_us', 'read_begin_us', 'read_end_us'),
            ('read_to_vt_feed_us', 'read_end_us', 'vt_feed_us'),
            ('feed_to_frame_application_us', 'vt_feed_us', 'frame_applied_us'),
            ('commit_to_candidate_frame_us', 'commit_first_us', 'frame_applied_us')):
            if begin in row and end in row:
                durations[name] = row[end] - row[begin]
        results.append(dict(commits=row['commits'], state=row['state'],
                            shared_read_batches=row['shared_read_batches'], durations=durations,
                            output_causality='unproven', causal_echo_latency='unmeasured',
                            read_preceded_confirmation=(row['read_begin_us'] < row['confirmed_us']
                                if 'read_begin_us' in row and 'confirmed_us' in row else None),
                            candidate_frame_observed='frame_applied_us' in row))
    return dict(clock=doc['clock'], presentation=doc['presentation'],
                history='partial' if any(doc[key] for key in counters) else 'bounded_snapshot_not_capture_proof',
                counters={key: doc[key] for key in sorted(counters)}, rows=results,
                physical_key_time='unmeasured', physical_pixels='unmeasured',
                original_receipt='not_supplied_by_timing')
