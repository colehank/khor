"""Runtime lab only. Issue one write, reconcile a matching pending outcome by reads."""
import hashlib
import json
import time

if not __debug__:
    raise RuntimeError("run acceptance without -O")


def submit_once(invoke, operation, remember, timeout=8, clock=time.monotonic, pause=time.sleep,
                *, receipt_only=False):
    deadline = clock() + timeout
    (kind, body), = operation.items()
    assert kind in ("Create", "Input")
    token = body["request"]
    create = kind == "Create"
    if create:
        query = {"CreateReceipt": {"request": token}}
    else:
        query = {"Receipt": {k: body[k] for k in ("session", "generation", "request")}}
        # Legacy InputReceipt has no request field. Check the bytes and generation
        # as well as the exact token used for the read-only Receipt request.
        digest = hashlib.sha256(bytes(body["bytes"])).hexdigest()

    def remaining():
        left = deadline - clock()
        if left <= 0:
            raise TimeoutError("original " + kind + " was not confirmed before the deadline")
        return left

    assert not (receipt_only and create)
    action = query if receipt_only else operation
    while True:
        remaining()
        reply = invoke(action, deadline)
        value = reply["value"]
        assert isinstance(value, dict), reply
        if reply["ok"] is False:
            assert action is operation, reply  # A failed receipt is not a pending write.
            assert value.get("operation") == kind.lower() and value.get("state") == "unknown", reply
            assert value.get("request") == token and value.get("reconcile") == query, reply
        else:
            assert reply["ok"] is True, reply
            if create:
                if action is query:
                    assert value.get("request") == token, reply
                    assert value.get("state") in ("confirmed", "unknown", "not_found"), reply
                if action is operation or value["state"] == "confirmed":
                    session = value if action is operation else value["session"]
                    assert isinstance(session, dict) and not {"operation", "request", "state", "reconcile"}.intersection(session)
                    assert all(session.get(k) for k in ("id", "generation", "host_pid", "shell_pid"))
                    assert "cookie" not in json.dumps(session)
                    remember(session)  # Clean up a late confirmation even though the test fails.
                    remaining()
                    return session
            else:
                assert set(value) == {"generation", "digest", "state"}, reply
                assert value.get("generation") == body["generation"] and value.get("digest") == digest, reply
                assert value.get("state") in ("unknown", "delivered"), reply
                if value["state"] == "delivered":
                    remaining()
                    return value
        if action is query:
            pause(min(.02, remaining()))
        action = query


def controls():
    session = dict(id="shell", generation="gen", host_pid=1, shell_pid=2)
    create = {"Create": {"request": "make"}}
    creation = {"CreateReceipt": {"request": "make"}}
    target = dict(session="shell", generation="gen", request="7")
    write = {"Input": dict(target, bytes=[65])}
    receipt = {"Receipt": target}
    delivered = dict(generation="gen", digest=hashlib.sha256(b"A").hexdigest(), state="delivered")

    def confirmed(value):
        return dict(ok=True, value=value)

    def pending(kind, token, query):
        return dict(ok=False, value=dict(operation=kind, request=token, state="unknown", reconcile=query))

    def check(op, query, replies, error=None, delay=0, receipt_only=False):
        now, calls, remembered = [0.0], [], []
        def advance(seconds):
            now[0] += seconds
        def send(action, deadline):
            assert now[0] < deadline == .1
            calls.append(action)
            advance(delay)
            reply = replies[min(len(calls)-1, len(replies)-1)]
            if isinstance(reply, Exception):
                raise reply
            return reply
        try:
            result = submit_once(send, op, remembered.append, .1, lambda: now[0], advance,
                                 receipt_only=receipt_only)
        except (AssertionError, TimeoutError, OSError) as caught:
            assert error and isinstance(caught, error), caught
        else:
            assert error is None and result == (session if op == create else delivered)
            assert remembered == ([session] if op == create else [])
        assert calls and calls[0] == (query if receipt_only else op)
        assert all(call == query for call in calls[1:]), calls
        return calls, remembered

    ready = confirmed(dict(request="make", state="confirmed", session=session))
    for op, query, token, kind, done, waiting in (
        (create, creation, "make", "create", ready, dict(request="make", state="unknown")),
        (write, receipt, "7", "input", confirmed(delivered), dict(delivered, state="unknown")),
    ):
        initial = pending(kind, token, query)
        direct = confirmed(session if op == create else delivered)
        assert len(check(op, query, [direct])[0]) == 1
        assert len(check(op, query, [initial, confirmed(waiting), done])[0]) == 3
        for bad in (dict(operation="other"), dict(request="other"), dict(state="denied"),
                    dict(state="not_sent"), dict(reconcile=op), dict(reconcile={})):
            rejected = dict(ok=False, value=dict(initial["value"], **bad))
            assert len(check(op, query, [rejected], AssertionError)[0]) == 1
        check(op, query, [initial, initial], AssertionError)
        check(op, query, [initial, confirmed(dict(done["value"], request="other"))], AssertionError)
        check(op, query, [initial, confirmed(waiting)], TimeoutError)
        check(op, query, [OSError("broken write")], OSError)
        check(op, query, [initial, OSError("lost receipt")], OSError)
        assert len(check(op, query, [initial], TimeoutError, delay=.11)[0]) == 1
        late = check(op, query, [initial, done], TimeoutError, delay=.06)
        assert late[1] == ([session] if op == create else [])

    missing = confirmed(dict(request="make", state="not_found"))
    unknown = pending("create", "make", creation)
    check(create, creation, [unknown, missing, ready])
    check(create, creation, [unknown, missing], TimeoutError)
    pending_input = pending("input", "7", receipt)
    writing = confirmed(dict(delivered, state="unknown"))
    check(write, receipt, [writing, confirmed(delivered)])
    check(write, receipt, [writing, confirmed(delivered)], receipt_only=True)
    check(write, receipt, [writing], TimeoutError, receipt_only=True)
    check(write, receipt, [pending_input], AssertionError, receipt_only=True)
    check(write, receipt, [confirmed(delivered)], TimeoutError, delay=.11, receipt_only=True)
    for bad in (dict(generation="stale"), dict(digest="other"), dict(state="not_accepted")):
        check(write, receipt, [pending_input, confirmed(dict(delivered, **bad))], AssertionError)
        check(write, receipt, [confirmed(dict(delivered, **bad))], AssertionError, receipt_only=True)
    for bad in (dict(generation="stale"), dict(session="other"), dict(request="8")):
        wrong = pending("input", "7", {"Receipt": dict(target, **bad)})
        assert len(check(write, receipt, [wrong], AssertionError)[0]) == 1


if __name__ == "__main__":
    controls()
    print("Create and Input fixture controls passed")
