"""Observe an unsigned archive at the failed source. Never a release producer."""
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import threading
import time

SOURCE = "f074cb9b611466502544d6ee05ee526e34e9295f"
OUTPUT = Path(os.environ["RUNNER_TEMP"]) / "ios-archive-observer"
OUTPUT.mkdir(parents=True, exist_ok=True)
assert subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip() == SOURCE
sys.path.insert(0, str(Path("scripts").resolve()))
import apple_release

started = time.monotonic()
report = {"source": SOURCE, "observer_workflow_source": os.environ.get("OBSERVER_SOURCE"),
          "frontend_run": "48894765354", "signed": False, "publication_proof": False,
          "build_timeout_seconds": 80 * 60, "samples": 0}


def sample(root_pid):
    # Never record arguments, which may contain credentials in a signed build.
    raw = subprocess.check_output(
        ["ps", "-axo", "pid=,ppid=,%cpu=,rss=,etime=,comm="], text=True, timeout=5
    )
    rows = []
    for line in raw.splitlines():
        f = line.strip().split(None, 5)
        if len(f) == 6:
            rows.append({"pid": int(f[0]), "ppid": int(f[1]), "cpu": f[2],
                         "rss_kb": f[3], "elapsed": f[4], "executable": f[5]})
    owned = {root_pid}
    while True:
        expanded = owned | {r["pid"] for r in rows if r["ppid"] in owned}
        if expanded == owned:
            break
        owned = expanded
    data = {"elapsed_seconds": round(time.monotonic() - started, 2),
            "processes": [r for r in rows if r["pid"] in owned]}
    with (OUTPUT / "processes.jsonl").open("a") as stream:
        stream.write(json.dumps(data) + "\n")
    report["samples"] += 1
    print("archive-process-sample " + json.dumps(data), flush=True)


def terminate(process):
    if process.poll() is None:
        try:
            os.killpg(process.pid, signal.SIGTERM)
        except ProcessLookupError:
            pass
        try:
            process.wait(timeout=10)
        except subprocess.TimeoutExpired:
            try:
                os.killpg(process.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            process.wait()


def observe(command, **kwargs):
    if list(command[:6]) != ["npm", "run", "tauri", "--", "ios", "build"] or "--no-sign" not in command:
        raise ValueError("Only the unsigned iOS archive command is permitted")
    command = [*command[:4], "-vv", *command[4:]]
    report["command"] = command
    process = subprocess.Popen(command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                               text=True, errors="replace", bufsize=1,
                               start_new_session=True, **kwargs)
    reader_errors = []

    def collect():
        try:
            with (OUTPUT / "archive.log").open("w") as stream:
                for line in process.stdout:
                    stream.write(line)
                    stream.flush()
                    print(line, end="", flush=True)
        except Exception as error:
            reader_errors.append(type(error).__name__)

    reader = threading.Thread(target=collect, daemon=True)
    reader.start()
    deadline = time.monotonic() + report["build_timeout_seconds"]
    next_sample = 0.0
    try:
        while process.poll() is None:
            if reader_errors:
                raise RuntimeError("Archive log capture failed")
            now = time.monotonic()
            if now >= next_sample:
                sample(process.pid)
                next_sample = now + 30
            if now >= deadline:
                report["diagnostic_timeout"] = True
                terminate(process)
                break
            time.sleep(1)
    finally:
        terminate(process)
        reader.join(timeout=15)
        report["returncode"] = process.returncode
        report["log_reader_errors"] = reader_errors
    if process.returncode or report.get("diagnostic_timeout") or reader_errors or reader.is_alive():
        raise RuntimeError("Unsigned archive diagnostic did not complete")


apple_release.run = observe
try:
    apple_release.archive_ios(False, number="1062.1")
    report["completed"] = True
finally:
    report["elapsed_seconds"] = round(time.monotonic() - started, 2)
    (OUTPUT / "report.json").write_text(json.dumps(report, indent=2) + "\n")
