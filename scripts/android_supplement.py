"""Publish an Android companion for an immutable RC, using verified CI artifacts."""
import argparse
import json
import os
from pathlib import Path
import subprocess

from android_release import CERTIFICATE_SHA256, validate_build
from release_manifest import digest, verify
from release_policy import parse_tag
from release_store import api, gh, release_info, repository, validate_manifest, verify_remote_assets


def validate_product(root, candidate, source_run):
    validate_manifest(candidate)
    receipt = verify(root, candidate["source_sha"], kind="khor-android-arm64-app", run_id=source_run)
    if (receipt["version"] != candidate["version"]
            or receipt["ui_revision"] != candidate["artifacts"]["ios-archive"]["ui_revision"]):
        raise ValueError("Android source or frontend differs from the original candidate")
    build = json.loads((root / "android-build.json").read_text())
    validate_build({**candidate, "run_id": source_run}, build, frontend_run_id=candidate["run_id"])
    apk = root / "khor-android-arm64.apk"
    if (root / (apk.name + ".sha256")).read_text() != digest(apk) + "  " + apk.name + "\n":
        raise ValueError("Android checksum file differs")
    return receipt, build


def publish(root, candidate_tag, source_run):
    if repository() != "colehank/khor" or os.environ.get("GITHUB_REF") != "refs/heads/main":
        raise ValueError("Publish Android companions only from the maintained main workflow")
    if not parse_tag(candidate_tag).prerelease or not source_run.isascii() or not source_run.isdecimal():
        raise ValueError("Select a numbered RC and its Android workflow run")
    repo = "repos/" + repository()
    run = api(repo + "/actions/runs/" + source_run)
    if (run["status"] != "completed" or run["conclusion"] != "success"
            or run["path"] != ".github/workflows/android.yml" or run["event"] != "workflow_dispatch"):
        raise ValueError("Android source run must be a successful signed workflow dispatch")
    subprocess.run(["git", "merge-base", "--is-ancestor", run["head_sha"], "origin/main"], check=True)
    base = api(repo + "/releases/tags/" + candidate_tag)
    if base["draft"] or not base["prerelease"] or not base.get("immutable"):
        raise ValueError("The original RC must be published and immutable")
    manifest_asset = next(asset for asset in base["assets"] if asset["name"] == "manifest.json")
    manifest_file = root.parent / "original-manifest.json"
    with manifest_file.open("wb") as stream:
        subprocess.run(["gh", "api", "-H", "Accept: application/octet-stream",
                        repo + "/releases/assets/" + str(manifest_asset["id"])], stdout=stream, check=True)
    if "sha256:" + digest(manifest_file) != manifest_asset["digest"]:
        raise ValueError("Original RC manifest changed in transit")
    candidate = json.loads(manifest_file.read_text())
    if candidate["tag"] != candidate_tag:
        raise ValueError("Original candidate tag differs")
    receipt, build = validate_product(root, candidate, source_run)
    tag = "android-" + candidate_tag
    descriptor = dict(schema=1, tag=tag, candidate_tag=candidate_tag, source_sha=candidate["source_sha"],
                      version=candidate["version"], run_id=source_run, frontend_run_id=candidate["run_id"],
                      certificate_sha256=CERTIFICATE_SHA256,
                      files={**receipt["files"], "receipt.json": {
                          "sha256": digest(root / "receipt.json"), "bytes": (root / "receipt.json").stat().st_size}})
    (root / "android-release.json").write_text(json.dumps(descriptor, sort_keys=True, indent=2) + "\n")
    assets = {path.name: dict(path=str(path), sha256=digest(path), bytes=path.stat().st_size)
              for path in root.iterdir() if path.is_file()}
    if set(assets) != {"khor-android-arm64.apk", "khor-android-arm64.apk.sha256",
                       "android-build.json", "receipt.json", "android-release.json"}:
        raise ValueError("Unexpected Android publication files")
    current = release_info(tag)
    notes = (f"Android companion package for {candidate_tag}, built from its original source and frontend.\n\n"
             "Download khor-android-arm64.apk for ARM64 devices running Android 7.0 or later. "
             "This is a signed, non-debuggable preview build. The signing key is retained for future APK updates.\n\n"
             "A CI debug installation uses a different signing key and cannot be updated in place with this package.\n\n"
             "The APK passed certificate, source, frontend, package metadata and 16 KB alignment checks. "
             "Android device testing remains pending.\n\n"
             f"Other platforms are available in the [original RC]({base['html_url']}).\n")
    if current is None:
        current = api(repo + "/releases", "POST", dict(tag_name=tag, target_commitish=candidate["source_sha"],
                      name="Khor Android · " + candidate_tag, draft=True, prerelease=True, make_latest="false", body=notes))
    if not current["draft"]:
        if not current.get("immutable") or not current["prerelease"]:
            raise ValueError("Existing Android publication differs")
        verify_remote_assets(current, assets)
    else:
        found = verify_remote_assets(current, assets, complete=False)
        for name, info in assets.items():
            if name not in found:
                gh("api", f"https://uploads.github.com/{repo}/releases/{current['id']}/assets?name={name}",
                   "--method", "POST", "--header", "Content-Type: application/octet-stream", "--input", info["path"])
        verify_remote_assets(api(repo + "/releases/" + str(current["id"])), assets)
        current = api(repo + "/releases/" + str(current["id"]), "PATCH",
                      dict(draft=False, prerelease=True, make_latest="false"))
        if not current.get("immutable"):
            raise ValueError("Android publication did not become immutable")
    updated = api(repo + "/releases/" + str(base["id"]))
    link = current["html_url"]
    if link not in (updated.get("body") or ""):
        api(repo + "/releases/" + str(base["id"]), "PATCH", {
            "body": (updated.get("body") or "") + f"\n\nThe Android ARM64 APK for this RC is available in [the Android supplement]({link}).\n"})
    (root.parent / "android-publication.json").write_text(json.dumps({
        "tag": tag, "url": link, "source_run": source_run, "source_sha": candidate["source_sha"],
        "publisher_run_id": os.environ["GITHUB_RUN_ID"],
        "certificate_sha256": build["certificate_sha256"], "assets": list(assets)}, indent=2) + "\n")
    print("Published " + link)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, required=True)
    parser.add_argument("--tag", required=True)
    parser.add_argument("--source-run", required=True)
    args = parser.parse_args()
    publish(args.root, args.tag, args.source_run)
