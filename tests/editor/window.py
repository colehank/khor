"""Drive a synthetic QA document through the actual desktop and pinned Zed view.

Run on the Mac client only, inside a private, disposable two-machine lab.
The owner's generation comes from its authenticated workspace publication.
"""
import json
import os
import subprocess
import sys
import time
from pathlib import Path

SAMPLE = "khor-editor-sample\n"


PHASES = {
    "opening", "opened", "editor_initial_sent", "save_confirmed", "diff_confirmed",
    "unconfirmed_access_draft_kept", "child_stream_closed", "serve_returned", "child_exited",
}


def readiness(errors, latest, captured):
    """Only fixed phase tokens enter diagnostics, never raw child output."""
    phases = [line[len("khor-editor-qa:"): ]
              for line in errors.splitlines()
              if line.startswith("khor-editor-qa:")
              and line[len("khor-editor-qa:"): ] in PHASES]
    if latest and latest.get("result") == "编辑窗口已关闭":
        state = "workbench_closed" if latest.get("image_ready") else "workbench_image_missing"
    elif "unconfirmed_access_draft_kept" in phases:
        state = "unconfirmed_access_draft_kept"
    elif "diff_confirmed" in phases and not captured:
        state = "no_image_after_diff_confirmation"
    else:
        state = phases[-1] if phases else "no_editor_phase_observed"
    return {"phase": state, "observed": phases, "editor_image": captured}


def assert_running(returncode, diagnostic):
    assert returncode is None, dict(diagnostic, failure="workbench_exited")


def assert_report(latest, diagnostic):
    assert latest and latest["task_count"] == 1 and latest["active_task"] is not None, diagnostic
    assert latest.get("result") == "编辑窗口已关闭", diagnostic
    assert latest["image_ready"] and latest["glyph_pixels"] > 0, diagnostic


def run(root, name, node, generation):
    if not __debug__:
        raise RuntimeError("run without -O")
    os.umask(0o077)
    assert name.isidentifier() and root.stat().st_uid == os.getuid()
    assert root.stat().st_mode & 0o077 == 0
    lab = root / name
    lab.mkdir(mode=0o700)
    runtime = lab / "node"
    runtime.mkdir(mode=0o700)
    report = lab / "workbench.json"
    desktop = root / "desktop" / "khor-desktop"
    target = ["--editor-node", node, "--editor-file", "one.txt"]
    if node == "local":
        repo = lab / "repo"
        subprocess.run(["git", "init", "-q", repo], check=True)
        (repo / "one.txt").write_text(SAMPLE)
        subprocess.run(["git", "-C", repo, "add", "one.txt"], check=True)
        target += ["--editor-workspace", repo]
    else:
        target += [
            "--editor-workspace", "repo", "--editor-generation", generation,
            "--editor-identity", root / "identity", "--editor-network", root / "network.json",
            "--editor-bind", "relay", "--editor-hint", "relay",
        ]
    with (lab / "stderr").open("x") as errors:
        process = subprocess.Popen(
            [desktop, "--node-data", runtime, "--acceptance-report", report,
             "--appearance", "dark", "--acceptance-image", lab / "workbench.png",
             "--editor-exercise", "true", *target],
            cwd=lab, stderr=errors, env={"HOME": str(lab), "TMPDIR": str(lab),
                                      "PATH": "/usr/bin:/bin:/usr/sbin:/sbin"},
        )
        try:
            started = time.monotonic()
            deadline = started + 36
            cache = runtime / "editor-cache"
            capture = lab / "editor.png"
            latest = None
            while time.monotonic() < deadline:
                assert_running(process.poll(), readiness(
                    (lab / "stderr").read_text(errors="replace"), latest, capture.exists()))
                if report.exists():
                    try:
                        latest = json.loads(report.read_bytes())
                    except json.JSONDecodeError:
                        # A QA snapshot is replaced in place by the writer.
                        pass
                for path in cache.glob("editor-*/editor.png"):
                    data = path.read_bytes()
                    if not capture.exists() and data.endswith(b"IEND\xaeB\x60\x82"):
                        capture.write_bytes(data)
                if latest and latest.get("result") == "编辑窗口已关闭" and latest["image_ready"]:
                    break
                time.sleep(0.1)
            diagnostic = readiness((lab / "stderr").read_text(errors="replace"), latest, capture.exists())
            assert_report(latest, diagnostic)
            assert capture.exists(), dict(diagnostic, failure="editor_image_missing")
            assert (lab / "workbench.png").exists(), dict(diagnostic, failure="workbench_image_missing")
            for image in (capture, lab / "workbench.png"):
                subprocess.run([desktop, "--verify-image", image], check=True, timeout=8)
            assert capture.stat().st_size > 1024
            assert not list(cache.iterdir()), "editor cache was not released"
            if node == "local":
                assert (repo / "one.txt").read_text() == "界面验收\n" + SAMPLE
            elapsed = round((time.monotonic() - started) * 1000)
            print(json.dumps({"task": latest["active_task"], "result": "closed", "window_ms":elapsed,
                              "source": "local" if node == "local" else "peer",
                              "captured": capture.stat().st_size, "clean": True}))
        finally:
            if process.poll() is None:
                process.terminate()
            process.wait(timeout=5)


if __name__ == "__main__":
    run(Path(sys.argv[1]).resolve(), *sys.argv[2:])
