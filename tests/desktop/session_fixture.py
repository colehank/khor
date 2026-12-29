"""Private QA discovery and fault injection. The actual Host record is never edited."""

import concurrent.futures
import json
import socket
import struct
import threading


def mirror_session(runtime, discovery, session, proxy=None):
    source = runtime / "sessions" / session["id"] / "session.json"
    target = discovery / "sessions" / session["id"] / "session.json"
    target.parent.mkdir(parents=True, mode=0o700)
    record = json.loads(source.read_bytes())
    if record["id"] != session["id"] or record["generation"] != session["generation"]:
        raise ValueError("session changed before discovery")
    if proxy:
        if record["endpoint"] != proxy.endpoint:
            raise ValueError("session endpoint changed before discovery")
        record["endpoint"]["port"] = proxy.port
    with target.open("x") as output:
        json.dump(record, output)
    target.chmod(0o600)
    return target


def exact(stream, count):
    data = b""
    while len(data) < count:
        piece = stream.recv(count - len(data))
        if not piece:
            raise EOFError("incomplete reply")
        data += piece
    return data


def call(endpoint, op):
    payload = json.dumps(
        {"version": 1, "cookie": endpoint["cookie"], "op": op}
    ).encode()
    return exchange(endpoint, payload)


def exchange(endpoint, payload):
    with socket.create_connection(("127.0.0.1", endpoint["port"]), timeout=3) as stream:
        stream.settimeout(5)
        stream.sendall(struct.pack(">I", len(payload)) + payload)
        count = struct.unpack(">I", exact(stream, 4))[0]
        if count > 8 * 1024 * 1024:
            raise RuntimeError("oversized reply")
        return json.loads(exact(stream, count))


class ControlledProxy:
    # Owned test-only transport; every admitted business request goes to the real Host.
    def __init__(self, endpoint, scope):
        self.scope = dict(scope)
        self.endpoint = dict(endpoint)
        self.mode = "on"
        self.stopped = False
        self.counts = {}
        self.counts_lock = threading.Lock()
        self.listener = socket.socket()
        self.listener.bind(("127.0.0.1", 0))
        self.listener.listen(16)
        self.listener.settimeout(0.1)
        self.port = self.listener.getsockname()[1]
        self.pool = concurrent.futures.ThreadPoolExecutor(max_workers=8)
        self.capacity = threading.BoundedSemaphore(8)
        self.thread = threading.Thread(target=self.run, daemon=True)
        self.thread.start()

    def run(self):
        while not self.stopped:
            try:
                stream, _ = self.listener.accept()
            except socket.timeout:
                continue
            except OSError:
                break
            if not self.capacity.acquire(False):
                stream.close()
                continue
            self.pool.submit(self.forward, stream)

    def forward(self, stream):
        try:
            with stream:
                stream.settimeout(3)
                if self.mode == "off":
                    return
                count = struct.unpack(">I", exact(stream, 4))[0]
                if count > 256 * 1024:
                    raise RuntimeError("oversized test request")
                payload = exact(stream, count)
                request = json.loads(payload)
                if (
                    not isinstance(request, dict)
                    or set(request) != {"version", "cookie", "op"}
                    or request["version"] != self.endpoint["version"]
                    or request["cookie"] != self.endpoint["cookie"]
                ):
                    return
                op = request["op"]
                if not isinstance(op, dict) or len(op) != 1:
                    return
                name, fields = next(iter(op.items()))
                if (
                    name
                    not in (
                        "Read",
                        "WriteOffer",
                        "TerminalInfo",
                        "InputOffered",
                        "ReceiptOffered",
                    )
                    or not isinstance(fields, dict)
                    or any(
                        fields.get(key) != value for key, value in self.scope.items()
                    )
                ):
                    return
                with self.counts_lock:
                    self.counts[name] = self.counts.get(name, 0) + 1
                busy = (self.mode == "read_busy" and name == "Read") or (
                    self.mode == "offer_busy" and name in ("WriteOffer", "TerminalInfo")
                )
                reply = (
                    {
                        "ok": False,
                        "value": "temporary lane overload; request not accepted",
                    }
                    if busy
                    else exchange(self.endpoint, payload)
                )
                data = json.dumps(reply).encode()
                stream.sendall(struct.pack(">I", len(data)) + data)
        except (OSError, EOFError, ValueError):
            pass
        finally:
            self.capacity.release()

    def close(self):
        self.stopped = True
        self.listener.close()
        self.thread.join(timeout=5)
        self.pool.shutdown(wait=True)


def verify_proxy_scope(proxy):
    """A wrong cookie or session must not reach even a synthetic busy response."""
    endpoint = {**proxy.endpoint, "port": proxy.port}
    scope = dict(proxy.scope)
    proxy.mode = "offer_busy"
    try:
        for bad, op in (
            ({**endpoint, "cookie": "not-the-original-cookie"}, {"WriteOffer": scope}),
            (endpoint, {"WriteOffer": {**scope, "session": "different-session"}}),
            (endpoint, {"WriteOffer": {**scope, "generation": "different-generation"}}),
            (endpoint, {"End": scope}),
        ):
            try:
                call(bad, op)
            except EOFError:
                continue
            raise AssertionError(
                "fault proxy admitted the wrong authority or operation"
            )
        with proxy.counts_lock:
            assert not proxy.counts
        assert call(endpoint, {"WriteOffer": scope}) == {
            "ok": False,
            "value": "temporary lane overload; request not accepted",
        }
        with proxy.counts_lock:
            assert proxy.counts == {"WriteOffer": 1}
    finally:
        proxy.mode = "on"
