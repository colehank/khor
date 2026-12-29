#!/usr/bin/env python3
"""Pair isolated Windows and Unix labs over SSH control, using iroh for all product traffic."""
import argparse
import base64
import json
from pathlib import PureWindowsPath
import re
import selectors
import shlex
import subprocess


def ssh(host, command):
    return ["ssh", "-S", "none", "-T", "-o", "BatchMode=yes", "-o", "ConnectTimeout=30", "--", host, command]


def powershell(script):
    body = "$ErrorActionPreference='Stop'\n$ProgressPreference='SilentlyContinue'\n" + script
    return "powershell.exe -NoProfile -NonInteractive -EncodedCommand " + base64.b64encode(body.encode("utf-16le")).decode()


def quote(value):
    return "'" + str(value).replace("'", "''") + "'"


def receive(process, keys):
    with selectors.DefaultSelector() as poll:
        poll.register(process.stdout, selectors.EVENT_READ)
        assert poll.select(160), "control timeout"
    line = process.stdout.readline(2049)
    assert line.endswith(b"\n") and len(line) <= 2048, "missing or oversized control reply"
    reply = json.loads(line)
    assert set(reply) == set(keys.split()), "unexpected control response"
    return reply


def verify(options):
    script = PureWindowsPath(options.windows_src) / "tests/tasks/windows-client.ps1"
    run = (f"& {quote(script)} -Mailbox -Bin {quote(options.windows_bin)} "
           f"-Parent {quote(options.windows_parent)} -Relay {quote(options.relay)}")
    remote = shlex.join(["env", "TMPDIR=" + options.linux_parent, "python3", "-BSu",
                         options.linux_src + "/tests/tasks/windows-host.py",
                         "--parent", options.linux_parent, "--bin", options.linux_bin, "--relay", options.relay])
    with subprocess.Popen(ssh(options.windows, powershell(run)), stdin=subprocess.DEVNULL, stdout=subprocess.PIPE) as client, \
         subprocess.Popen(ssh(options.linux, remote), stdin=subprocess.PIPE, stdout=subprocess.PIPE) as provider:
        try:
            for step, keys in [(None, "node session generation shell_pid"), ("revoke", "step"),
                               ("readonly", "step"), ("finish", "passed shell_pid inputs_once")]:
                request = receive(client, "step nonce" if step else "nonce client other")
                nonce = request.pop("nonce")
                assert re.fullmatch("[0-9a-f]{32}", nonce) and request.get("step") == step
                provider.stdin.write(json.dumps(request).encode() + b"\n")
                provider.stdin.flush()
                response = receive(provider, keys)
                if not step:
                    shell_pid = response["shell_pid"]
                # Windows OpenSSH can withhold console input. Publish one public
                # response at a time inside the client's unique, user-only root.
                path = PureWindowsPath(options.windows_parent) / ("win client " + nonce) / "host.json"
                payload = base64.b64encode(json.dumps(response).encode()).decode()
                publish = (f"$path={quote(path)}\n"
                           f"[IO.File]::WriteAllBytes($path+'.tmp',[Convert]::FromBase64String('{payload}'))\n"
                           "[IO.File]::Move($path+'.tmp',$path)")
                subprocess.run(ssh(options.windows, powershell(publish)), check=True, timeout=40,
                               stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL)
            result = receive(client, "passed same_pid original_receipt after_revoke observer relay_only")
            assert result["passed"] and result["same_pid"] == shell_pid
            assert client.wait(timeout=20) == 0 and provider.wait(timeout=20) == 0
            print(json.dumps(result))
        finally:
            provider.stdin.close()
            for process in (client, provider):
                try:
                    process.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    process.terminate()


if __name__ == "__main__":
    if not __debug__:
        raise RuntimeError("Do not run acceptance with -O")
    parser = argparse.ArgumentParser()
    for platform in ("windows", "linux"):
        for suffix in ("", "-src", "-parent", "-bin"):
            parser.add_argument("--" + platform + suffix, required=True)
    parser.add_argument("--relay", required=True)
    verify(parser.parse_args())
