"""Fail closed before opening an AVD or issuing any device commands."""
import json
import os
from pathlib import Path
import re

REPOSITORY = "colehank/khor"


def require_hosted():
    env = os.environ
    if not __debug__ or any(env.get(key) != value for key, value in {
        "KHOR_HOSTED_ENV": "github-hosted",
        "RUNNER_OS": "Linux",
        "RUNNER_ARCH": "X64",
        "GITHUB_REPOSITORY": REPOSITORY,
    }.items()):
        raise RuntimeError("hosted isolated job required")
    event = env.get("GITHUB_EVENT_NAME")
    ref = env.get("GITHUB_REF", "")
    if event in {"push", "workflow_dispatch"} and ref == "refs/heads/rebuild":
        return
    if event == "pull_request" and re.fullmatch(r"refs/pull/[1-9][0-9]*/merge", ref):
        payload = json.loads(Path(env["GITHUB_EVENT_PATH"]).read_text())
        pr = payload.get("pull_request") or {}
        head = (pr.get("head") or {}).get("repo") or {}
        if ((pr.get("base") or {}).get("ref") == "rebuild"
                and head.get("full_name") == REPOSITORY and head.get("fork") is False):
            return
    raise RuntimeError("expected a rebuild run or a same-repository rebuild pull request")


if __name__ == "__main__":
    require_hosted()
