#!/usr/bin/env python3
"""Isolated installed-backend/CLI acceptance scheduler; never a GUI-render pass.

No shell execution, global configuration, agent launch, prompt or real message.
The caller launches the installed GUI on the freshly prepared fixture root.
"""
import argparse
import asyncio
import hashlib
import json
import math
import os
from pathlib import Path
import re
import subprocess
import tempfile
import sys
import time
import urllib.error
import urllib.parse
import urllib.request

SCOPE = "rc44-isolated-read-fixture-v1"


def percentile(values, percent):
    return sorted(values)[max(0, math.ceil(len(values) * percent / 100) - 1)] if values else None


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def fixture(root):
    root = root.resolve(strict=True)
    marker = json.loads((root / "rc44-fixture.json").read_text())
    if marker.get("scope") != SCOPE or Path(marker["root"]).resolve() != root or root == Path.home().resolve():
        raise ValueError("refusing an unowned/non-isolated root")
    return root, marker


def environment(root):
    env = dict(os.environ)
    env.update(KHOR_HOME=str(root), KHOR_VENDOR_HOME=str(root / "vendors"), KHOR_READ_TRACE="1")
    return env


def prepare(args):
    if not re.fullmatch(r"[a-fA-F0-9]{40}", args.candidate_sha or ""):
        raise ValueError("prepare requires the exact 40-character candidate SHA")
    base = args.evidence_dir.resolve()
    base.mkdir(parents=True, exist_ok=True)
    root = Path(tempfile.mkdtemp(prefix="rc44-isolated-", dir=base)).resolve()
    marker = {"scope": SCOPE, "root": str(root), "candidate": args.candidate_sha,
              "instance": os.urandom(4).hex(), "cli_sha256": digest(args.cli), "helper_sha256": digest(args.helper)}
    (root / "rc44-fixture.json").write_text(json.dumps(marker, indent=2) + "\n")
    (root / "vendors").mkdir()
    answer = subprocess.run([str(args.helper), "init", str(root), str(args.rows)], env=environment(root),
                            stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=120, check=True)
    seed = json.loads(answer.stdout.decode().strip().splitlines()[-1])
    if seed.get("listed", 0) < args.rows or seed.get("seeded") != args.rows:
        raise RuntimeError("fixture row count did not reach its declared scale")
    marker["seed"] = seed
    (root / "rc44-fixture.json").write_text(json.dumps(marker, indent=2) + "\n")
    print(json.dumps({"root": str(root), "candidate": marker["candidate"], "seed": seed}, indent=2))


class Run:
    def __init__(self, args):
        self.args = args
        self.root, self.marker = fixture(args.root)
        if digest(args.cli) != self.marker["cli_sha256"] or digest(args.helper) != self.marker["helper_sha256"]:
            raise ValueError("CLI/helper changed since fixture preparation")
        url = urllib.parse.urlsplit(args.backend_url)
        if url.scheme not in ("http", "https") or url.hostname not in ("127.0.0.1", "localhost", "::1") or url.username or url.password or url.query or url.fragment:
            raise ValueError("backend must be a credential-free loopback URL")
        self.base = args.backend_url.rstrip("/")
        self.headers = {"Content-Type": "application/json"}
        token = os.environ.get("RC44_API_TOKEN")
        if token:
            self.headers["X-Khor-Window-Token" if args.transport == "window" else "Authorization"] = token if args.transport == "window" else "Bearer " + token
        if args.transport == "window":
            self.headers["Origin"] = "http://tauri.localhost"
        self.args.evidence_dir.mkdir(parents=True, exist_ok=True)
        self.output = (args.evidence_dir / "read-stability.jsonl").open("x", buffering=1)
        self.started = time.monotonic()
        self.phase = "starting"
        self.sequence = 0
        self.samples = []
        self.expected_draft = None
        self.write_attempts = 0
        self.write_confirmations = 0
        self.write_unconfirmed = 0
        self.metrics = []
        self.process_start = None
        self.lock_recovered = False
        self.final_draft_confirmed = False

    def emit(self, **row):
        row.update(at_ms=round((time.monotonic() - self.started) * 1000, 3), phase=self.phase)
        self.output.write(json.dumps(row, separators=(",", ":")) + "\n")
        return row

    def fetch(self, command, args):
        data = json.dumps(args).encode()
        request = urllib.request.Request(self.base + "/" + command, data=data, headers=self.headers, method="POST")
        try:
            with urllib.request.urlopen(request, timeout=30) as response:
                return response.status, json.loads(response.read(32 * 1024 * 1024 + 1))
        except urllib.error.HTTPError as error:
            # Parse for classification only. Never put response/error text in evidence.
            body = error.read(8192).decode(errors="replace")
            return error.code, "busy" if "document transfer state busy" in body else "business"

    async def read(self, command, args=None, reader=0):
        self.sequence += 1
        serial = self.sequence
        started = time.monotonic()
        row = {"request": serial, "transport": "http", "operation": command, "reader": reader}
        value = None
        try:
            status, value = await asyncio.to_thread(self.fetch, command, args or {})
            row["status"] = status
            row["outcome"] = "ok" if status == 200 else value
            if status == 200 and command == "sessions":
                ids = [item["id"] for item in value]
                expected = {f"shell/rc44-{self.marker['instance']}-{index:04}" for index in range(self.marker["seed"]["seeded"])}
                row.update(rows=len(ids), duplicates=len(ids) - len(set(ids)), missing_fixture_rows=len(expected - set(ids)))
            if status == 200 and command == "session_drafts":
                row["drafts"] = len(value)
        except (urllib.error.URLError, TimeoutError, OSError, ValueError) as error:
            row["outcome"] = "timeout" if isinstance(error, TimeoutError) else "transport"
        row["duration_ms"] = round((time.monotonic() - started) * 1000, 3)
        self.samples.append(self.emit(**row))
        return value if row["outcome"] == "ok" else None

    async def beat(self, period, until, action, offset=0):
        scheduled = time.monotonic() + offset
        while scheduled < until:
            await asyncio.sleep(max(0, scheduled - time.monotonic()))
            if time.monotonic() >= until:
                break
            await action()
            # One request per owner; record real request counts instead of
            # stacking work when an operation outlives its normal beat.
            scheduled = max(scheduled + period, time.monotonic())

    async def cli(self):
        started = time.monotonic()
        process = await asyncio.create_subprocess_exec(str(self.args.cli), "sessions", "--all", env=environment(self.root),
                                                       stdout=asyncio.subprocess.DEVNULL, stderr=asyncio.subprocess.PIPE)
        try:
            _, stderr = await asyncio.wait_for(process.communicate(), 90)
            result = "ok" if process.returncode == 0 else "busy" if b"document transfer state busy" in stderr else "error"
            for line in stderr.decode(errors="replace").splitlines():
                if line.startswith("KHOR_READ_METRICS "):
                    try:
                        self.metrics.append(json.loads(line.removeprefix("KHOR_READ_METRICS ")))
                    except ValueError:
                        pass
        except asyncio.TimeoutError:
            process.kill()
            await process.wait()
            result = "timeout"
        self.samples.append(self.emit(transport="cli", operation="sessions", outcome=result,
                                      duration_ms=round((time.monotonic() - started) * 1000, 3)))

    async def write_draft(self):
        self.sequence += 1
        serial = self.sequence
        rows = await self.read("session_drafts")
        if rows is None:
            return
        key = f"term:shell/rc44-{self.marker['instance']}-0000"
        revision = {"id": f"fixture-write-{serial}", "key": key, "text": f"Synthetic revision {serial}", "at_ms": serial + 2}
        parents = [row["id"] for row in rows if row["key"] == key]
        self.write_attempts += 1
        answer = await self.read("session_draft_edit", {"revision": revision, "parents": parents})
        if answer is not None:
            confirmed = any(row["id"] == revision["id"] for row in answer)
            self.emit(operation="draft_confirmation", confirmed=confirmed)
            if confirmed:
                self.expected_draft = revision["id"]
                self.write_confirmations += 1
            else:
                self.write_unconfirmed += 1
        else:
            self.write_unconfirmed += 1
        # A write is never retried. Timeout/ambiguous receipts stay explicit.

    async def resources(self):
        if not self.args.gui_pid:
            return
        def sample():
            if sys.platform == "win32":
                command = f"$rc44p=Get-Process -Id {int(self.args.gui_pid)}; @{{start=$rc44p.StartTime.Ticks;cpu_seconds=$rc44p.CPU;rss_bytes=$rc44p.WorkingSet64}} | ConvertTo-Json -Compress"
                body = subprocess.check_output(["powershell", "-NoProfile", "-NonInteractive", "-Command", command], stderr=subprocess.DEVNULL, timeout=3)
                return json.loads(body)
            fields = subprocess.check_output(["ps", "-p", str(self.args.gui_pid), "-o", "lstart=", "-o", "%cpu=", "-o", "rss="], stderr=subprocess.DEVNULL, timeout=3).decode().split()
            return {"start": " ".join(fields[:-2]), "cpu_percent": float(fields[-2]), "rss_bytes": int(fields[-1]) * 1024}
        try:
            values = await asyncio.to_thread(sample)
            start = values.pop("start")
            if self.process_start is None:
                self.process_start = start
            if self.process_start != start:
                self.emit(operation="resources", outcome="process_replaced")
            else:
                self.emit(operation="resources", process_role="gui", outcome="ok", **values)
        except (subprocess.SubprocessError, ValueError, IndexError, OSError):
            self.emit(operation="resources", outcome="unavailable")

    async def phase_run(self, name, seconds, readers, sync_offset=None, cli_count=0):
        self.phase = name
        self.emit(operation="phase_begin", duration_s=seconds, readers=readers, sync_offset_s=sync_offset)
        until = time.monotonic() + seconds
        tasks = []
        if not self.args.gui_owned_readers:
            tasks = [self.beat(2, until, lambda i=i: self.read("sessions", {"by": "recent" if i == 0 else "category"}, i)) for i in range(readers)]
            tasks += [self.beat(2, until, lambda: self.read("session_drafts")), self.beat(10, until, lambda: self.read("devices"))]
        if self.args.gui_pid:
            tasks += [self.beat(10, until, self.resources)]
        if sync_offset is not None:
            tasks += [self.beat(5, until, lambda: self.read("sync_now"), sync_offset), self.beat(7, until, self.write_draft, 0.25)]
        async def cli_series():
            for _ in range(cli_count):
                await self.cli()
                await asyncio.sleep(min(7, max(0, until - time.monotonic())))
        await asyncio.gather(*tasks, cli_series())
        self.emit(operation="phase_end")

    async def lock_case(self):
        self.phase = "forced_lock_22s"
        process = await asyncio.create_subprocess_exec(str(self.args.helper), "hold", str(self.root), env=environment(self.root),
                                                       stdout=asyncio.subprocess.PIPE, stderr=asyncio.subprocess.DEVNULL)
        held = json.loads(await asyncio.wait_for(process.stdout.readline(), 8))
        if held.get("lock") != "held":
            raise RuntimeError("22s lock was not established")
        self.emit(operation="lock_held", seconds=22)
        async def switch():
            await asyncio.sleep(5)
            self.emit(operation="navigation_depart", note="GUI owner must mirror this event")
            await asyncio.sleep(7)
            self.emit(operation="navigation_return", note="GUI owner must mirror this event")
        async def released():
            row = json.loads(await asyncio.wait_for(process.stdout.readline(), 25))
            if row.get("lock") != "released":
                raise RuntimeError("lock release was not observed")
            self.emit(operation="lock_released")
            await asyncio.wait_for(process.wait(), 3)
            started = time.monotonic()
            while time.monotonic() - started <= 5:
                if await self.read("sessions", {"by": "recent"}) is not None:
                    elapsed = round((time.monotonic() - started) * 1000, 3)
                    self.lock_recovered = elapsed <= 5000
                    self.emit(operation="lock_recovery", recovered=self.lock_recovered, duration_ms=elapsed)
                    return
                await asyncio.sleep(0.25)
            self.emit(operation="lock_recovery", recovered=False)
        try:
            await asyncio.gather(self.beat(2, time.monotonic() + 28, lambda: self.read("sessions", {"by": "recent"})), switch(), released())
        finally:
            if process.returncode is None:
                process.kill()
                await process.wait()

    async def run(self):
        self.emit(operation="scope", candidate=self.marker["candidate"], evidence_kind="gui_owned_readers_external_evidence_required" if self.args.gui_owned_readers else "installed_backend_and_cli_equivalent_readers", gui_render_verified=False, provider_history=False)
        await self.phase_run("single_30m", self.args.single_seconds, 1, cli_count=20)
        await self.phase_run("double_sync_same_phase", self.args.stress_seconds / 2, 2, 0, 10)
        await self.phase_run("double_sync_offset_1s", self.args.stress_seconds / 2, 2, 1, 10)
        await self.lock_case()
        rows = await self.read("session_drafts")
        self.final_draft_confirmed = self.expected_draft is not None and rows is not None and any(row["id"] == self.expected_draft for row in rows)
        self.emit(operation="final_draft", confirmed=self.final_draft_confirmed, attempts=self.write_attempts, receipts=self.write_confirmations, unconfirmed=self.write_unconfirmed)
        (self.args.evidence_dir / "cli-read-metrics.json").write_text(json.dumps(self.metrics, indent=2) + "\n")
        summary = {"candidate": self.marker["candidate"], "gui_render_verified": False, "cold_start_verified": False, "lock_recovered_within_5s": self.lock_recovered, "writes": {"attempts":self.write_attempts,"confirmed":self.write_confirmations,"unconfirmed":self.write_unconfirmed}, "phases": {}}
        for phase in ("single_30m", "double_sync_same_phase", "double_sync_offset_1s"):
            selected = [row for row in self.samples if row["phase"] == phase]
            summary["phases"][phase] = {}
            for transport in ("http", "cli"):
                readings = [row for row in selected if row["transport"] == transport and row["operation"] == "sessions"]
                durations = [row["duration_ms"] for row in readings if row["outcome"] == "ok"]
                summary["phases"][phase][transport] = {"requests": len(readings), "success": len(durations), "busy": sum(row["outcome"] == "busy" for row in readings), "failures": sum(row["outcome"] != "ok" for row in readings), "row_integrity_failures": sum(bool(row.get("duplicates", 0) or row.get("missing_fixture_rows", 0)) for row in readings), "p50_ms": percentile(durations, 50), "p95_ms": percentile(durations, 95), "max_ms": max(durations, default=None)}
        normal = [row for row in self.samples if row["phase"] != "forced_lock_22s"]
        summaries = list(summary["phases"].values())
        summary["background_checks_pass"] = (all(row["outcome"] == "ok" for row in normal)
            and summary["phases"]["single_30m"]["cli"]["success"] >= 20
            and all(phase["cli"]["p95_ms"] is not None and phase["cli"]["p95_ms"] <= 2000 for phase in summaries)
            and self.write_attempts > 0 and self.write_unconfirmed == 0 and self.final_draft_confirmed and self.lock_recovered)
        summary["backend_gate_pass"] = None if self.args.gui_owned_readers else summary["background_checks_pass"] and all(phase["http"]["success"] >= 100 and phase["http"]["p95_ms"] <= 500 and phase["http"]["row_integrity_failures"] == 0 for phase in summaries)
        summary["gui_read_metrics_required"] = self.args.gui_owned_readers
        (self.args.evidence_dir / "read-stability-summary.json").write_text(json.dumps(summary, indent=2) + "\n")
        self.output.close()
        print(json.dumps(summary, indent=2))
        if not summary["background_checks_pass"] or summary["backend_gate_pass"] is False:
            raise SystemExit(1)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--prepare", action="store_true")
    parser.add_argument("--self-test", action="store_true")
    parser.add_argument("--candidate-sha")
    parser.add_argument("--cli", type=Path)
    parser.add_argument("--helper", type=Path)
    parser.add_argument("--evidence-dir", type=Path)
    parser.add_argument("--root", type=Path)
    parser.add_argument("--rows", type=int, default=139)
    parser.add_argument("--backend-url")
    parser.add_argument("--gui-pid", type=int)
    parser.add_argument("--gui-owned-readers", action="store_true", help="real GUI owns periodic reads; frontend evidence is required separately")
    parser.add_argument("--transport", choices=("web", "window", "bridge"), default="web")
    parser.add_argument("--single-seconds", type=float, default=1800)
    parser.add_argument("--stress-seconds", type=float, default=1800)
    args = parser.parse_args()
    if args.self_test:
        assert percentile(list(range(1, 21)), 95) == 19
        assert percentile([], 95) is None
        assert environment(Path("isolated"))["KHOR_VENDOR_HOME"] == str(Path("isolated/vendors"))
        print("scheduler pure helpers passed; no backend, process, lock or user data was touched")
        return
    if not args.cli or not args.helper or not args.evidence_dir:
        parser.error("--cli, --helper and --evidence-dir are required")
    args.cli, args.helper = args.cli.resolve(strict=True), args.helper.resolve(strict=True)
    if args.prepare:
        prepare(args)
    elif not args.root or not args.backend_url:
        parser.error("run requires --root and --backend-url; launch the installed app on the prepared root first")
    else:
        asyncio.run(Run(args).run())


if __name__ == "__main__":
    main()
