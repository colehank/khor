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


def run(root, name, node, generation):
    os.umask(0o077)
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
            deadline = time.monotonic() + 36
            cache = runtime / "editor-cache"
            capture = lab / "editor.png"
            latest = None
            while time.monotonic() < deadline:
                assert process.poll() is None, process.returncode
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
                if latest and latest.get("result") == "编辑窗口已关闭":
                    break
                time.sleep(0.1)
            assert latest and latest["task_count"] == 1 and latest["active_task"] is not None, latest
            assert latest.get("result") == "编辑窗口已关闭", latest.get("result")
            assert capture.stat().st_size > 1024
            assert not list(cache.iterdir()), "editor cache was not released"
            if node == "local":
                assert (repo / "one.txt").read_text() == "界面验收\n" + SAMPLE
            print(json.dumps({"task": latest["active_task"], "result": "closed",
                              "source": "local" if node == "local" else "peer",
                              "captured": capture.stat().st_size, "clean": True}))
        finally:
            if process.poll() is None:
                process.terminate()
            process.wait(timeout=5)


if __name__ == "__main__":
    run(Path(sys.argv[1]).resolve(), *sys.argv[2:])
