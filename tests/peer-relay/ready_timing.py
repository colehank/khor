"""Ready fixture accounting. No runtime, I/O, request or clock manipulation."""


def confirm_original_deadline(sent, received):
    elapsed_ms=(received-sent)*1000
    assert 0 <= elapsed_ms < 5000, 'original Read exceeded its unchanged five-second business budget'
    return elapsed_ms


def segments(times):
    pairs={'dispatch_to_buffered':('original_read_sent','node_read_buffered'),
           'buffered_to_fault_begin':('node_read_buffered','fault_write_started'),
           'fixture_fault_write':('fault_write_started','fault_write_finished'),
           'fault_to_business':('fault_installed','business_received'),
           'original_read_to_business':('original_read_sent','business_received')}
    result={}
    for name,(begin,end) in pairs.items():
        if begin not in times or end not in times:
            result[name]=None
        else:
            elapsed=(times[end]-times[begin])*1000
            result[name]=elapsed if elapsed>=0 else None
    return result
