#!/usr/bin/env python3
"""Build the optional native editor from pinned, locally supplied sources.

Requires Python 3.12+ and an already populated, trusted Cargo cache.
No registry resolution, network fetch, modification of Khor's workspace,
post-install hook, signing or installation into the user's system.
"""
import argparse
import hashlib
import io
import os
from pathlib import Path
import shutil
import subprocess
import tarfile
import tempfile

ZED = '3b41dc26161f439597e42a189131869c46775d8c'
ARCHIVE = '0b2cc8c8edd8450d229f25804bd5f7c26043c41dd39985bad0af2f2798d825a7'
UPSTREAM_LOCK = '80fe49d135274b31626af4a32d8f70127d9e805d9f7aaeb8b241e9532f64d112'
MANIFEST = '947bde59fe37addf30503ad2208133590cc42b134d9f6ca83e9a5a034f30aa3d'
LOCK = '0e1df935b36b780d88b449fdd6c2bcd26c68101c5c13664e0cc5daa2d6a17c70'


def checked(path, digest):
    data = path.read_bytes()
    if hashlib.sha256(data).hexdigest() != digest:
        raise ValueError(f"unrecognized source: {path.name}")
    return data


def stage(root, archive):
    here = Path(__file__).resolve().parent
    source = root / "zed"
    prefix = "zed-" + ZED
    # Extract exactly the bytes we hashed, into a fresh private directory.
    with tarfile.open(fileobj=io.BytesIO(checked(archive, ARCHIVE))) as upstream:
        if any(Path(item.name).parts[:1] != (prefix,) for item in upstream):
            raise ValueError("unexpected source tree")
        upstream.extractall(root, filter="data")
    (root / prefix).rename(source)
    checked(source / "Cargo.lock", UPSTREAM_LOCK)
    project = root / "component"
    rust = project / "src"
    rust.mkdir(parents=True)
    (project / "Cargo.toml").write_bytes(checked(here / "manifest.toml", MANIFEST))
    (project / "Cargo.lock").write_bytes(checked(here / "component.lock", LOCK))
    shutil.copyfile(here / "view.rs", rust / "main.rs")
    shutil.copyfile(here.parent / "src/appearance.rs", rust / "appearance.rs")
    shutil.copyfile(here.parents[2] / "crates/theme/src/lib.rs", rust / "colors.rs")
    return project / "Cargo.toml"


def build(args):
    os.umask(0o077)
    out = args.output.absolute()
    if out.name != "khor-zed" or out.exists() or out.is_symlink():
        raise ValueError("output must be a new khor-zed file")
    parent = out.parent
    if (parent.is_symlink() or parent.stat().st_uid != os.getuid()
            or parent.stat().st_mode & 0o022):
        raise ValueError("unsafe output directory")
    with tempfile.TemporaryDirectory(prefix="khor-zed-") as raw:
        root = Path(raw).resolve()
        manifest = stage(root, args.archive)
        target = Path(os.environ.get("CARGO_TARGET_DIR", root / "target")).absolute()
        command = ["cargo", "build", "--offline", "--locked", "--jobs", "2",
                   "--target-dir", target, "--manifest-path", manifest]
        if args.qa_image:
            command += ["--features", "qa-image"]
        if args.release:
            command.append("--release")
        env = dict(os.environ, CARGO_NET_OFFLINE="true", GIT_TERMINAL_PROMPT="0",
                   CARGO_INCREMENTAL="0")
        # The component uses the upstream cache, independent of the app's
        # Cargo source redirects. Never use a downloaded .cargo/config.toml.
        subprocess.run(command, cwd="/", env=env, check=True)
        binary = target / ("release" if args.release else "debug") / "khor-zed"
        with tempfile.NamedTemporaryFile(dir=parent) as tmp:
            with binary.open("rb") as built:
                shutil.copyfileobj(built, tmp)
            tmp.flush()
            os.fchmod(tmp.fileno(), 0o700)
            os.link(tmp.name, out)
    with out.open("rb") as binary:
        print("built", out, hashlib.file_digest(binary, "sha256").hexdigest())


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--archive", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--qa-image", action="store_true")
    parser.add_argument("--release", action="store_true")
    build(parser.parse_args())
