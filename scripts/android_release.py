"""Build receipts for signed Android RCs, including same-source supplements."""
import argparse
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import zipfile


def version_code(tag):
    number = r"(0|[1-9]\d*)"
    match = re.fullmatch(rf"v{number}\.{number}\.{number}-rc\.([1-9]\d*)", tag)
    if not match:
        raise ValueError("Android candidates require vX.Y.Z-rc.N")
    major, minor, patch, rc = map(int, match.groups())
    if minor >= 100 or patch >= 100 or rc >= 5000:
        raise ValueError("Version exceeds the Android release numbering range")
    code = major * 100_000_000 + minor * 1_000_000 + patch * 10_000 + rc * 2
    if not 0 < code <= 2_100_000_000:
        raise ValueError("Invalid Android version code")
    return ".".join(match.groups()[:3]), code


CERTIFICATE_SHA256 = "6bc3b45a13ae3c1a1b1e6bd187efab7e74e5079e48365f2669a315829f414c0c"


def validate_build(record, build, *, frontend_run_id=None):
    numeric, code = version_code(record["tag"])
    expected = {
        "schema": 1, "tag": record["tag"], "source_sha": record["source_sha"],
        "version": numeric, "version_code": code, "run_id": record["run_id"],
        "frontend_run_id": frontend_run_id or record["run_id"], "package": "io.github.colehank.khor",
        "abi": "arm64-v8a", "certificate_sha256": CERTIFICATE_SHA256,
        "debuggable": False, "min_sdk": 24,
    }
    if build != expected:
        raise ValueError("Android signing or candidate provenance differs")
    return build


def output(path, value):
    path.write_text(json.dumps(value, sort_keys=True, indent=2) + "\n")


def command(*args):
    return subprocess.check_output(args, text=True, stderr=subprocess.STDOUT)


def verify_signer(report, expected):
    # Detailed apksigner output labels signers by scheme or Android SDK
    # range. Every application signer must match, including older ranges.
    pattern = (r"(?:Signer (?:#\d+|\(minSdkVersion=\d+, maxSdkVersion=\d+\))|V[1-4](?:\.\d+)? Signer:) "
               r"certificate SHA-256 digest: ([0-9a-fA-F]{64})")
    observed = set()
    for line in report.splitlines():
        if "certificate SHA-256 digest:" not in line:
            continue
        if re.fullmatch(r"Source Stamp Signer:? certificate SHA-256 digest: [0-9a-fA-F]{64}", line.strip()):
            continue
        match = re.fullmatch(pattern, line.strip())
        if not match:
            raise ValueError("Unsupported APK signing certificate report format")
        observed.add(match[1].lower())
    if observed != {expected}:
        raise ValueError(f"APK signer fingerprints {sorted(observed)} differ from {expected}")
    return observed


def verify_badging(report, tag):
    numeric, code = version_code(tag)
    lines = report.splitlines()
    expected = f"package: name='io.github.colehank.khor' versionCode='{code}' versionName='{numeric}'"
    sdks = [line for line in lines if line.startswith(("sdkVersion:", "minSdkVersion:"))]
    native = [line for line in lines if line.startswith("native-code:")]
    if (not lines or not (lines[0] == expected or lines[0].startswith(expected + " "))
            or any(line.startswith("application-debuggable") for line in lines)
            or native != ["native-code: 'arm64-v8a'"]
            or not sdks or any(line not in {"sdkVersion:'24'", "minSdkVersion:'24'"} for line in sdks)):
        raise ValueError("APK must be the non-debuggable ARM64 Khor release at this version")


def validate_reuse(run, jobs, artifacts, *, ancestor):
    if (type(run.get("id")) is not int or run["id"] <= 0
            or run.get("repository", {}).get("full_name") != "colehank/khor"
            or run.get("event") != "workflow_dispatch" or run.get("status") != "completed"
            or run.get("conclusion") != "failure" or ancestor is not True
            or run.get("path", "").split("@")[0] != ".github/workflows/android.yml"
            or not re.fullmatch(r"[0-9a-f]{40}", run.get("head_sha", ""))):
        raise ValueError("APK reuse requires a completed, reviewed Android compilation")
    compiled = [job for job in jobs if job.get("name") == "signed-supplement / apk"]
    required = {"Mobile source contracts", "Bind the exact source, frontend and Android version", "Build signed release APK"}
    if (len(compiled) != 1 or compiled[0].get("status") != "completed"
            or not required.issubset({step.get("name") for step in compiled[0].get("steps", [])
                                    if step.get("conclusion") == "success"})):
        raise ValueError("APK reuse requires successful source binding and compilation")
    if (len(artifacts) != 1 or type(artifacts[0].get("id")) is not int or artifacts[0]["id"] <= 0
            or artifacts[0].get("name") != "android-release-diagnostics"
            or artifacts[0].get("expired") is not False
            or artifacts[0].get("workflow_run", {}).get("id") != run.get("id")
            or artifacts[0].get("workflow_run", {}).get("head_sha") != run["head_sha"]
            or not re.fullmatch(r"sha256:[0-9a-f]{64}", artifacts[0].get("digest", ""))):
        raise ValueError("APK reuse requires one immutable diagnostic artifact from that compilation")
    return artifacts[0]


def reuse(run_id, tag, frontend):
    from release_manifest import source_sha, verify
    if not re.fullmatch(r"[1-9][0-9]*", run_id):
        raise ValueError("Invalid APK compilation run")
    base = f"repos/colehank/khor/actions/runs/{run_id}"
    run = json.loads(command("gh", "api", base))
    if run.get("id") != int(run_id):
        raise ValueError("APK compilation response differs from requested run")
    jobs = json.loads(command("gh", "api", base + "/jobs?per_page=100"))["jobs"]
    artifacts = json.loads(command("gh", "api", base + "/artifacts?name=android-release-diagnostics"))["artifacts"]
    driver = run.get("head_sha", "")
    if not re.fullmatch(r"[0-9a-f]{40}", driver):
        raise ValueError("Invalid APK compilation driver")
    tools_root = str(Path(__file__).resolve().parent.parent)
    ancestor = subprocess.run(["git", "-C", tools_root, "merge-base", "--is-ancestor", driver, "HEAD"]).returncode == 0
    artifact = validate_reuse(run, jobs, artifacts, ancestor=ancestor)
    receipt = verify(frontend, source_sha(), kind="frontend")
    output(Path("android-reuse-origin.json"), {"run_id": run["id"], "driver": driver,
           "artifact_id": artifact["id"], "artifact_digest": artifact["digest"],
           "tag": tag, "source_sha": source_sha(), "frontend_run_id": receipt["run_id"]})
    with open(os.environ["GITHUB_OUTPUT"], "a") as result:
        result.write(f"artifact_id={artifact['id']}\n")
    print(f"Revalidating APK compiled by run {run_id}, driver {driver}; all APK checks still required")


def prepare(tag, frontend):
    from release_manifest import source_sha, verify, version
    numeric, code = version_code(tag)
    if version() != numeric:
        raise ValueError("Tag and source package version differ")
    sha = source_sha()
    if command("git", "rev-parse", f"refs/tags/{tag}^{{commit}}").strip() != sha:
        raise ValueError("Android must use the exact RC source commit")
    receipt = verify(frontend, sha, kind="frontend")
    gui = Path("apps/gui")
    shutil.copytree(frontend / "dist", gui / "dist", dirs_exist_ok=True)
    shutil.copytree(frontend / "gen", gui / "src/gen", dirs_exist_ok=True)
    shutil.copyfile(frontend / "lab-world.generated.json", gui / "dev/lab/data/world.generated.json")
    output(gui / "src-tauri/tauri.android-release.json", {
        "build": {"beforeBuildCommand": ""},
        "bundle": {"android": {"versionCode": code}},
    })
    with Path(os.environ["GITHUB_ENV"]).open("a") as env:
        env.write(f"KHOR_BUILD_SOURCE={sha}\nKHOR_RELEASE_TAG={tag}\n")
        env.write(f"KHOR_RELEASE_BUILD={receipt['run_id']}\n")
    print(f"Android {tag}, versionCode {code}, source {sha}, frontend {receipt['ui_revision']}")


def package(tag, frontend, apk, tools, certificate):
    from release_manifest import create, digest, source_sha, verify
    numeric, code = version_code(tag)
    if not re.fullmatch(r"[0-9a-f]{64}", certificate):
        raise ValueError("A pinned Android signing certificate is required")
    signing = command(str(tools / "apksigner"), "verify", "--verbose", "--print-certs", str(apk))
    # This report contains public certificates, never keystore credentials.
    Path(os.environ["RUNNER_TEMP"], "android-signature.txt").write_text(signing)
    print(signing, end="")
    verify_signer(signing, certificate)
    command(str(tools / "zipalign"), "-c", "-P", "16", "4", str(apk))
    badging = command(str(tools / "aapt2"), "dump", "badging", str(apk))
    Path(os.environ["RUNNER_TEMP"], "android-badging.txt").write_text(badging)
    print("\n".join(line for line in badging.splitlines() if line.startswith(
        ("package:", "sdkVersion:", "minSdkVersion:", "native-code:", "application-debuggable"))))
    verify_badging(badging, tag)
    receipt = verify(frontend, source_sha(), kind="frontend")
    root = Path("android-product")
    root.mkdir(exist_ok=True)
    target = root / "khor-android-arm64.apk"
    shutil.copyfile(apk, target)
    with zipfile.ZipFile(apk) as archive:
        native = archive.read("lib/arm64-v8a/libkhor_gui.so")
    # Check the actual native library, not just the separate frontend receipt.
    if receipt["ui_revision"].encode() not in native:
        raise ValueError("APK does not embed the verified frontend")
    (root / (target.name + ".sha256")).write_text(digest(target) + "  " + target.name + "\n")
    output(root / "android-build.json", {
        "schema": 1, "tag": tag, "source_sha": source_sha(), "version": numeric,
        "version_code": code, "package": "io.github.colehank.khor", "abi": "arm64-v8a",
        "certificate_sha256": certificate, "debuggable": False, "min_sdk": 24,
        "run_id": os.environ["GITHUB_RUN_ID"], "frontend_run_id": receipt["run_id"],
    })
    create(root, "khor-android-arm64-app", frontend)
    print(f"Verified {target.name}, signing certificate {certificate}, versionCode {code}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["prepare", "package", "reuse"])
    parser.add_argument("--tag", required=True)
    parser.add_argument("--frontend", type=Path, required=True)
    parser.add_argument("--apk", type=Path)
    parser.add_argument("--tools", type=Path)
    parser.add_argument("--certificate")
    parser.add_argument("--reuse-run", default="")
    args = parser.parse_args()
    sys.path.insert(0, str(Path("scripts").resolve()))
    if args.action == "prepare":
        prepare(args.tag, args.frontend)
    elif args.action == "reuse":
        reuse(args.reuse_run, args.tag, args.frontend)
    else:
        package(args.tag, args.frontend, args.apk, args.tools, args.certificate)
