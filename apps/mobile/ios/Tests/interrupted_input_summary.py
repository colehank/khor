"""Fixed synthetic interruption evidence only; no device access."""
import json
import os
import stat

PROOFS = {
    'disconnect_discards_unsent': set('prefix_held text_latched return_latched background_latched empty_queue_writable same_session_revalidated old_callbacks_rejected replacement_isolated revocation_cleared prefix_once no_replay acknowledgement_sent_no_bytes'.split()),
    'preoffer_refusal_discards_unsent': set('prefix_held rejected_before_offer text_latched return_latched failed_edit_latched_without_queue refusal_status_preserved unknown_not_misclassified revoked_retired stale_retired old_callbacks_rejected prefix_once no_replay acknowledgement_sent_no_bytes'.split()),
}


def unique(pairs):
    result={}
    for key,value in pairs:
        if key in result:raise ValueError('invalid interrupted-input report')
        result[key]=value
    return result


def capture_interruption_controls(docs,evidence):
    fd=os.open(docs/'interrupted-input-controls.json',os.O_RDONLY|os.O_NOFOLLOW)
    with os.fdopen(fd,'rb') as source:
        if not stat.S_ISREG(os.fstat(source.fileno()).st_mode):raise ValueError('invalid interrupted-input report')
        raw=source.read(8193)
    if len(raw)>8192:raise ValueError('invalid interrupted-input report')
    value=json.loads(raw,object_pairs_hook=unique)
    def require(condition):
        if not condition:raise ValueError('invalid interrupted-input report')
    require(type(value) is dict and set(value)=={'schema','controlled_backend','real_network','checks'})
    require(type(value['schema']) is int and value['schema']==1 and value['controlled_backend'] is True and value['real_network'] is False)
    rows=value['checks']
    require(type(rows) is list and len(rows)==2)
    names=set()
    for row in rows:
        require(type(row) is dict and set(row)=={'name','passed','native_error','proofs'})
        name=row['name']
        require(type(name) is str and name in PROOFS and name not in names)
        names.add(name)
        require(type(row['passed']) is bool and type(row['native_error']) is bool)
        proof=row['proofs']
        require(type(proof) is dict and set(proof)==PROOFS[name] and all(type(item) is bool for item in proof.values()))
        require(not row['passed'] or not row['native_error'] and all(proof.values()))
    evidence.mkdir(parents=True,exist_ok=True)
    fd=os.open(evidence/'interrupted-input-controls.json',os.O_WRONLY|os.O_CREAT|os.O_EXCL|os.O_NOFOLLOW,0o600)
    with os.fdopen(fd,'w') as output:json.dump(value,output);output.write('\n')
